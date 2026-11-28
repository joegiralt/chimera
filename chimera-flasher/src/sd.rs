// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The card in SPI mode: `embedded_sdmmc`'s driver, the one the firmware
//! trusts, over a polled byte bus. The firmware may have left a CMD18 half
//! done when it stopped (a TAPE stream), so nothing it knew about the card
//! is kept: every `init` starts again from the wake clocks and CMD0.

use core::convert::Infallible;

use embedded_hal::delay::DelayNs;
use embedded_hal::spi::{ErrorType, Operation, SpiDevice};
use embedded_sdmmc::{Block, BlockDevice, BlockIdx, SdCard};

use chimera_hal::units::Lba;

use crate::run::{Card, CardError};

/// SPI2 and the card's chip select, one byte each way at a time.
pub trait SpiBus {
    /// One byte out, the byte clocked in. A bus that won't move answers
    /// 0xFF, which reads as an idle card and ends in the driver's timeout.
    fn exchange(&mut self, out: u8) -> u8;
    fn select(&mut self, on: bool);
    /// Init's clock (≤ 400 kHz), or the card's full speed.
    fn fast(&mut self, on: bool);
}

/// ≥ 74 clocks with CS high before CMD0.
const WAKE_BYTES: usize = 10;

/// A `SpiBus` as `embedded_sdmmc` takes it: CS low for each transaction.
pub struct Device<B>(pub B);

impl<B> ErrorType for Device<B> {
    type Error = Infallible;
}

impl<B: SpiBus> SpiDevice<u8> for Device<B> {
    fn transaction(&mut self, ops: &mut [Operation<'_, u8>]) -> Result<(), Infallible> {
        let bus = &mut self.0;
        bus.select(true);
        for op in ops.iter_mut() {
            match op {
                Operation::Read(into) => {
                    into.iter_mut().for_each(|byte| *byte = bus.exchange(0xFF))
                }
                Operation::Write(out) => out.iter().for_each(|&byte| {
                    bus.exchange(byte);
                }),
                Operation::Transfer(into, out) => {
                    for (index, byte) in into.iter_mut().enumerate() {
                        *byte = bus.exchange(out.get(index).copied().unwrap_or(0xFF));
                    }
                }
                Operation::TransferInPlace(both) => {
                    both.iter_mut().for_each(|byte| *byte = bus.exchange(*byte))
                }
                // The driver asks for none.
                Operation::DelayNs(_) => {}
            }
        }
        bus.select(false);
        Ok(())
    }
}

/// The card as the run reads it.
pub struct Sd<B: SpiBus, D: DelayNs>(SdCard<Device<B>, D>);

impl<B: SpiBus, D: DelayNs> Sd<B, D> {
    pub fn new(bus: B, delay: D) -> Self {
        Sd(SdCard::new(Device(bus), delay))
    }
}

impl<B: SpiBus, D: DelayNs> Card for Sd<B, D> {
    fn init(&mut self) -> Result<(), CardError> {
        self.0.mark_card_uninit();
        self.0.spi(|device| {
            device.0.fast(false);
            device.0.select(false);
            for _ in 0..WAKE_BYTES {
                device.0.exchange(0xFF);
            }
        });
        self.0.get_card_type().ok_or(CardError)?;
        self.0.spi(|device| device.0.fast(true));
        Ok(())
    }

    fn read(&mut self, lba: Lba, blocks: &mut [Block]) -> Result<(), CardError> {
        self.0
            .read(blocks, BlockIdx(lba.get()))
            .map_err(|_| CardError)
    }
}
