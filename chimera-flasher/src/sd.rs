// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The card in SPI mode over a byte bus, its own init and CMD18 reads. The
//! firmware may have left a CMD18 half done when it stopped (a TAPE
//! stream), so nothing it knew about the card is trusted: the flasher
//! starts from CMD0, as at power-on.

use chimera_fat::sd_addr::{AddrMode, CmdArg};
use chimera_fat::sd_proto::{
    ACMD41, BLOCK_BYTES, CMD0, CMD8, CMD12, CMD16, CMD18, CMD55, CMD58, CmdIndex, DATA_TOKEN,
    command, crc16,
};
use chimera_hal::units::Lba;

use crate::clock::{Clock, Deadline};
use crate::run::{Card, CardError};

/// SPI2 and the card's chip select, one byte each way at a time.
pub trait SpiBus {
    /// One byte out, the byte clocked in. A bus that won't move answers
    /// 0xFF, which reads as an idle card and ends in a timeout.
    fn exchange(&mut self, out: u8) -> u8;
    fn select(&mut self, on: bool);
    /// Init's clock (≤ 400 kHz), or the card's full speed.
    fn fast(&mut self, on: bool);
}

/// Bytes a command's R1 may take to come (NCR).
const NCR: usize = 8;
/// CMD0 tries before the card counts as absent.
const CMD0_TRIES: usize = 10;
/// R1's idle bit, and CMD8's illegal-command bit (a v1 card).
const R1_IDLE: u8 = 0x01;
const R1_ILLEGAL: u8 = 0x04;
/// OCR's card capacity status: block addressing.
const OCR_CCS: u8 = 0x40;
/// ACMD41 until ready; the token of each block; the busy after CMD12.
const READY_MS: u32 = 1_000;
const TOKEN_MS: u32 = 100;
const BUSY_MS: u32 = 500;

pub struct SdCard<B: SpiBus> {
    bus: B,
    cpu_hz: u32,
    mode: Option<AddrMode>,
}

impl<B: SpiBus> SdCard<B> {
    pub fn new(bus: B, cpu_hz: u32) -> Self {
        SdCard {
            bus,
            cpu_hz,
            mode: None,
        }
    }

    pub fn bus(&mut self) -> &mut B {
        &mut self.bus
    }

    /// CS low, a spacer byte, the frame, then R1 within NCR; CS stays low
    /// for what follows R1.
    fn command(&mut self, idx: CmdIndex, arg: CmdArg) -> Option<u8> {
        self.bus.select(true);
        self.bus.exchange(0xFF);
        for byte in command(idx, arg) {
            self.bus.exchange(byte);
        }
        (0..NCR)
            .map(|_| self.bus.exchange(0xFF))
            .find(|r1| r1 & 0x80 == 0)
    }

    /// CS high and one byte, so the card lets go of DO.
    fn end(&mut self) {
        self.bus.select(false);
        self.bus.exchange(0xFF);
    }

    fn tail<const N: usize>(&mut self) -> [u8; N] {
        core::array::from_fn(|_| self.bus.exchange(0xFF))
    }

    fn reset(&mut self) -> Result<(), CardError> {
        self.bus.select(false);
        self.bus.fast(false);
        for _ in 0..10 {
            self.bus.exchange(0xFF);
        }
        for _ in 0..CMD0_TRIES {
            let r1 = self.command(CMD0, CmdArg::ZERO);
            self.end();
            if r1 == Some(R1_IDLE) {
                return Ok(());
            }
        }
        Err(CardError::Init)
    }

    /// CMD8: a v2 card echoes the check pattern; a v1 card calls it
    /// illegal.
    fn version_two(&mut self) -> Result<bool, CardError> {
        let r1 = self.command(CMD8, CmdArg::IF_COND);
        let r7: [u8; 4] = self.tail();
        self.end();
        match r1 {
            Some(r1) if r1 & R1_ILLEGAL != 0 => Ok(false),
            Some(R1_IDLE) if r7[3] == 0xAA => Ok(true),
            _ => Err(CardError::Init),
        }
    }

    fn wait_ready(&mut self, v2: bool, clock: &mut dyn Clock) -> Result<(), CardError> {
        let arg = if v2 { CmdArg::HCS } else { CmdArg::ZERO };
        let end = Deadline::after_ms(clock, self.cpu_hz, READY_MS);
        loop {
            let app = self.command(CMD55, CmdArg::ZERO);
            self.end();
            let r1 = app.and_then(|_| self.command(ACMD41, arg));
            self.end();
            if r1 == Some(0) {
                return Ok(());
            }
            if end.over(clock) {
                return Err(CardError::Init);
            }
        }
    }

    fn addressing(&mut self, v2: bool) -> Result<AddrMode, CardError> {
        if v2 {
            let r1 = self.command(CMD58, CmdArg::ZERO);
            let ocr: [u8; 4] = self.tail();
            self.end();
            if r1 != Some(0) {
                return Err(CardError::Init);
            }
            if ocr[0] & OCR_CCS != 0 {
                return Ok(AddrMode::Block);
            }
        }
        let r1 = self.command(CMD16, CmdArg::BLOCK_LEN);
        self.end();
        if r1 == Some(0) {
            Ok(AddrMode::Byte)
        } else {
            Err(CardError::Init)
        }
    }

    /// The token before a block's data, over idle bytes.
    fn token(&mut self, clock: &mut dyn Clock) -> Result<(), CardError> {
        let end = Deadline::after_ms(clock, self.cpu_hz, TOKEN_MS);
        loop {
            match self.bus.exchange(0xFF) {
                DATA_TOKEN => return Ok(()),
                0xFF if !end.over(clock) => {}
                0xFF => return Err(CardError::Timeout),
                _ => return Err(CardError::Token),
            }
        }
    }

    /// CMD12, its R1 after the stuff byte, then the busy until 0xFF.
    fn stop(&mut self, clock: &mut dyn Clock) -> Result<(), CardError> {
        for byte in command(CMD12, CmdArg::ZERO) {
            self.bus.exchange(byte);
        }
        self.bus.exchange(0xFF);
        let r1 = (0..NCR)
            .map(|_| self.bus.exchange(0xFF))
            .find(|r1| r1 & 0x80 == 0);
        let end = Deadline::after_ms(clock, self.cpu_hz, BUSY_MS);
        let idle = loop {
            if self.bus.exchange(0xFF) == 0xFF {
                break true;
            }
            if end.over(clock) {
                break false;
            }
        };
        self.end();
        match (r1, idle) {
            (Some(0), true) => Ok(()),
            _ => Err(CardError::Stop),
        }
    }

    fn blocks(
        &mut self,
        count: u32,
        clock: &mut dyn Clock,
        sink: &mut dyn FnMut(&[u8; BLOCK_BYTES]) -> bool,
    ) -> Result<(), CardError> {
        let mut data = [0u8; BLOCK_BYTES];
        for _ in 0..count {
            self.token(clock)?;
            for byte in data.iter_mut() {
                *byte = self.bus.exchange(0xFF);
            }
            let sent = u16::from_be_bytes([self.bus.exchange(0xFF), self.bus.exchange(0xFF)]);
            if sent != crc16(&data) {
                return Err(CardError::Crc);
            }
            clock.kick();
            if !sink(&data) {
                return Ok(());
            }
        }
        Ok(())
    }
}

impl<B: SpiBus> Card for SdCard<B> {
    fn init(&mut self, clock: &mut dyn Clock) -> Result<(), CardError> {
        self.mode = None;
        self.reset()?;
        let v2 = self.version_two()?;
        self.wait_ready(v2, clock)?;
        self.mode = Some(self.addressing(v2)?);
        self.bus.fast(true);
        Ok(())
    }

    fn read(
        &mut self,
        lba: u32,
        count: u32,
        clock: &mut dyn Clock,
        sink: &mut dyn FnMut(&[u8; BLOCK_BYTES]) -> bool,
    ) -> Result<(), CardError> {
        let arg = self
            .mode
            .ok_or(CardError::Init)?
            .arg(Lba::new(lba))
            .ok_or(CardError::Range)?;
        if self.command(CMD18, arg) != Some(0) {
            self.end();
            return Err(CardError::Command);
        }
        let read = self.blocks(count, clock, sink);
        let stop = self.stop(clock);
        read.and(stop)
    }
}
