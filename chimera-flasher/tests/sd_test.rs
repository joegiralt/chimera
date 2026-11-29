// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The flasher's card (`chimera_flasher::sd`): embedded-sdmmc over the
//! polled byte bus, against a byte-level fake SD card in SPI mode. The
//! register layer under the bus, and a real card's timing, are the unit's
//! G1.

use std::collections::VecDeque;

use chimera_fat::sd_proto::crc16;
use chimera_flasher::sd::{ACQUIRE_RETRIES, Device, Sd, SpiBus};
use chimera_flasher::{Card, CardError};
use chimera_hal::units::Lba;
use embedded_hal::delay::DelayNs;
use embedded_hal::spi::{Operation, SpiDevice};
use embedded_sdmmc::Block;

/// A command as the card took it: its index, argument and the clock then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Command {
    index: u8,
    arg: u32,
    fast: bool,
}

/// An SDHC card in SPI mode, a byte at a time.
struct FakeSd {
    disk: Vec<u8>,
    selected: bool,
    fast: bool,
    frame: Vec<u8>,
    out: VecDeque<u8>,
    app: bool,
    ready: bool,
    crc_on: bool,
    /// ACMD41s answered busy before ready.
    acmd41_busy: u32,
    /// The next block a CMD18 streams.
    streaming: Option<u32>,
    commands: Vec<Command>,
    /// Bytes clocked with CS high at the init clock: the wake.
    woken: u32,
    /// A block whose CRC16 goes out wrong, this many more times.
    corrupt: Option<(u32, u32)>,
    /// Answers nothing: no card.
    absent: bool,
    /// A command's frame whose CRC7 was wrong while CRC was on.
    bad_crc7: bool,
}

/// CRC7 of a command's first five bytes, as the card checks it.
fn crc7(bytes: &[u8]) -> u8 {
    let mut crc = 0u8;
    for &byte in bytes {
        for bit in (0..8).rev() {
            let top = (crc >> 6) ^ ((byte >> bit) & 1);
            crc = (crc << 1) & 0x7F;
            if top & 1 == 1 {
                crc ^= 0x09;
            }
        }
    }
    crc
}

impl FakeSd {
    fn new() -> FakeSd {
        FakeSd {
            disk: (0..64 * 512).map(|at| (at * 7 + at / 512) as u8).collect(),
            selected: false,
            fast: false,
            frame: Vec::new(),
            out: VecDeque::new(),
            app: false,
            ready: false,
            crc_on: false,
            acmd41_busy: 2,
            streaming: None,
            commands: Vec::new(),
            woken: 0,
            corrupt: None,
            absent: false,
            bad_crc7: false,
        }
    }

    fn block(&mut self, block: u32) -> Vec<u8> {
        let at = block as usize * 512;
        let data = &self.disk[at..at + 512];
        let mut crc = crc16(data);
        if let Some((bad, left)) = self.corrupt.as_mut()
            && *bad == block
            && *left > 0
        {
            *left -= 1;
            crc ^= 1;
        }
        let mut stream = vec![0xFF, 0xFE];
        stream.extend_from_slice(data);
        stream.extend_from_slice(&crc.to_be_bytes());
        stream
    }

    fn respond(&mut self, frame: &[u8]) {
        let index = frame[0] & 0x3F;
        let arg = u32::from_be_bytes([frame[1], frame[2], frame[3], frame[4]]);
        let checked = index == 0 || index == 8 || self.crc_on;
        if checked && frame[5] != (crc7(&frame[..5]) << 1) | 1 {
            self.bad_crc7 = true;
        }
        self.commands.push(Command {
            index,
            arg,
            fast: self.fast,
        });
        if self.absent {
            return;
        }
        let idle = u8::from(!self.ready);
        let app = std::mem::take(&mut self.app);
        // A stream cut by a command leaves a few of its bytes on the line
        // before the answer, as a card mid-CMD18 does.
        let stray: Vec<u8> = self.out.drain(..).take(3).collect();
        let answer: Vec<u8> = match (index, app) {
            (0, _) => {
                self.ready = false;
                self.crc_on = false;
                self.streaming = None;
                [stray, vec![0xFF, 0x01]].concat()
            }
            (59, _) => {
                self.crc_on = arg & 1 == 1;
                vec![idle]
            }
            (8, _) => vec![idle, 0x00, 0x00, 0x01, 0xAA],
            (55, _) => {
                self.app = true;
                vec![idle]
            }
            (41, true) if self.acmd41_busy > 0 => {
                self.acmd41_busy -= 1;
                vec![0x01]
            }
            (41, true) => {
                self.ready = true;
                vec![0x00]
            }
            (58, _) => vec![0x00, 0xC0, 0xFF, 0x80, 0x00],
            (17, _) if self.ready => {
                let mut answer = vec![0x00];
                answer.extend(self.block(arg));
                answer
            }
            (18, _) if self.ready => {
                self.streaming = Some(arg);
                vec![0x00]
            }
            (12, _) => {
                self.streaming = None;
                vec![0xFF, 0x00]
            }
            _ => vec![0x04],
        };
        self.out.extend(answer);
    }

    /// The card as the firmware may leave it: mid-CMD18, streaming.
    fn mid_read(&mut self) {
        self.ready = true;
        self.streaming = Some(5);
        let bytes = self.block(5);
        self.out.extend(&bytes[7..]);
        self.streaming = Some(6);
    }
}

impl SpiBus for FakeSd {
    fn exchange(&mut self, out: u8) -> u8 {
        if !self.selected {
            self.woken += u32::from(!self.fast);
            return 0xFF;
        }
        if !self.frame.is_empty() || out & 0xC0 == 0x40 {
            self.frame.push(out);
            if self.frame.len() == 6 {
                let frame = std::mem::take(&mut self.frame);
                self.respond(&frame);
            }
            return 0xFF;
        }
        if self.out.is_empty()
            && let Some(block) = self.streaming
        {
            let bytes = self.block(block);
            self.out.extend(bytes);
            self.streaming = Some(block + 1);
        }
        self.out.pop_front().unwrap_or(0xFF)
    }

    fn select(&mut self, on: bool) {
        self.selected = on;
    }

    fn fast(&mut self, on: bool) {
        self.fast = on;
    }
}

/// Waits cost nothing on the host.
struct NoWait;

impl DelayNs for NoWait {
    fn delay_ns(&mut self, _: u32) {}
}

fn card(fake: FakeSd) -> Sd<FakeSd, NoWait> {
    Sd::new(fake, NoWait)
}

fn read(card: &mut Sd<FakeSd, NoWait>, lba: u32, count: usize) -> Result<Vec<u8>, CardError> {
    let mut blocks = vec![Block::new(); count];
    card.read(Lba::new(lba), &mut blocks)?;
    Ok(blocks.iter().flat_map(|block| block.contents).collect())
}

fn indices(card: &Sd<FakeSd, NoWait>) -> Vec<u8> {
    card.with_bus(|fake| fake.commands.iter().map(|command| command.index).collect())
}

#[test]
fn init_wakes_slow_then_reads_fast_with_crc_on() {
    let mut sd = card(FakeSd::new());
    assert_eq!(sd.init(), Ok(()));
    sd.with_bus(|fake| {
        assert!(fake.woken >= 10, "≥ 74 clocks with CS high first");
        assert!(!fake.bad_crc7);
        let init: Vec<_> = fake.commands.iter().map(|command| command.index).collect();
        assert_eq!(init, [0, 59, 8, 55, 41, 55, 41, 55, 41, 58]);
        assert!(
            fake.commands.iter().all(|command| !command.fast),
            "init at the slow clock"
        );
        assert!(fake.fast, "fast once acquired");
    });
    let expected = sd.with_bus(|fake| fake.disk[3 * 512..6 * 512].to_vec());
    assert_eq!(read(&mut sd, 3, 3), Ok(expected));
    let one = sd.with_bus(|fake| fake.disk[9 * 512..10 * 512].to_vec());
    assert_eq!(read(&mut sd, 9, 1), Ok(one));
    sd.with_bus(|fake| {
        let reads: Vec<_> = fake.commands[10..]
            .iter()
            .map(|c| (c.index, c.arg, c.fast))
            .collect();
        assert_eq!(reads, [(18, 3, true), (12, 0, true), (17, 9, true)]);
    });
}

#[test]
fn a_card_left_mid_read_starts_over_from_cmd0() {
    let mut fake = FakeSd::new();
    fake.mid_read();
    let mut sd = card(fake);
    assert_eq!(sd.init(), Ok(()));
    let expected = sd.with_bus(|fake| fake.disk[..512].to_vec());
    assert_eq!(read(&mut sd, 0, 1), Ok(expected));
    assert_eq!(indices(&sd)[0], 0);
}

#[test]
fn a_retrys_init_resends_cmd0_at_the_slow_clock() {
    let mut sd = card(FakeSd::new());
    assert_eq!(sd.init(), Ok(()));
    assert!(read(&mut sd, 2, 2).is_ok());
    let before = indices(&sd).len();
    assert_eq!(sd.init(), Ok(()));
    sd.with_bus(|fake| {
        let again = &fake.commands[before..];
        assert_eq!(again[0].index, 0, "the card starts over");
        assert!(again.iter().all(|command| !command.fast));
        assert!(fake.fast);
    });
}

#[test]
fn a_bad_data_crc_is_an_error_and_a_reread_takes() {
    let mut fake = FakeSd::new();
    fake.corrupt = Some((4, 1));
    let mut sd = card(fake);
    assert_eq!(sd.init(), Ok(()));
    assert_eq!(read(&mut sd, 3, 3), Err(CardError));
    assert_eq!(sd.init(), Ok(()));
    let expected = sd.with_bus(|fake| fake.disk[3 * 512..6 * 512].to_vec());
    assert_eq!(read(&mut sd, 3, 3), Ok(expected));
}

#[test]
fn no_card_fails_init_after_the_firmwares_tries() {
    let mut fake = FakeSd::new();
    fake.absent = true;
    let mut sd = card(fake);
    assert_eq!(sd.init(), Err(CardError));
    let cmd0s = indices(&sd).iter().filter(|&&index| index == 0).count();
    // The first try, then the firmware's retries: seconds, not half a
    // minute (embedded-sdmmc's default is 50).
    assert_eq!(cmd0s as u32, 1 + ACQUIRE_RETRIES);
    let mut blocks = vec![Block::new(); 1];
    assert_eq!(sd.read(Lba::new(0), &mut blocks), Err(CardError));
}

/// Echoes each byte plus one, and logs CS.
#[derive(Default)]
struct Echo {
    log: Vec<String>,
}

impl SpiBus for Echo {
    fn exchange(&mut self, out: u8) -> u8 {
        self.log.push(format!("{out:02x}"));
        out.wrapping_add(1)
    }

    fn select(&mut self, on: bool) {
        self.log.push(if on { "cs-low" } else { "cs-high" }.into());
    }

    fn fast(&mut self, _: bool) {}
}

#[test]
fn the_device_maps_each_op_inside_one_select() {
    let mut device = Device(Echo::default());
    let (mut read, mut short, mut both) = ([0u8; 2], [0u8; 1], [7u8, 9]);
    device
        .transaction(&mut [
            Operation::Write(&[1, 2]),
            Operation::Read(&mut read),
            Operation::Transfer(&mut short, &[3, 4]),
            Operation::TransferInPlace(&mut both),
        ])
        .unwrap();
    assert_eq!(
        device.0.log,
        [
            "cs-low", "01", "02", "ff", "ff", "03", "04", "07", "09", "cs-high"
        ]
    );
    assert_eq!((read, short, both), ([0, 0], [4], [8, 10]));
}
