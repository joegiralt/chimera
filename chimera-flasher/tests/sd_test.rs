// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The flasher's own card init and CMD18 reads against a byte-level fake
//! SD card in SPI mode.

mod fakes;

use std::collections::VecDeque;

use chimera_fat::sd_proto::crc16;
use chimera_flasher::sd::{SdCard, SpiBus};
use chimera_flasher::{Card, CardError};
use fakes::{FakeClock, Time};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// SDHC: v2, CCS set, block addressing.
    High,
    /// SDSC v2: byte addressing after CMD16.
    Standard,
    /// v1: CMD8 illegal.
    Old,
}

struct FakeSd {
    kind: Kind,
    disk: Vec<u8>,
    selected: bool,
    fast: bool,
    frame: Vec<u8>,
    out: VecDeque<u8>,
    app: bool,
    acmd41_left: u32,
    ready: bool,
    /// The next block CMD18 streams, and the address mode used.
    streaming: Option<u32>,
    /// Arguments CMD18 was given.
    pub reads: Vec<u32>,
    /// A block whose CRC goes out wrong.
    corrupt: Option<u32>,
    /// Never answers CMD0.
    absent: bool,
    /// Every command while the init clock ran.
    slow_commands: u32,
}

impl FakeSd {
    fn new(kind: Kind) -> FakeSd {
        let disk = (0..64 * 512).map(|at| (at * 7 + at / 512) as u8).collect();
        FakeSd {
            kind,
            disk,
            selected: false,
            fast: false,
            frame: Vec::new(),
            out: VecDeque::new(),
            app: false,
            acmd41_left: 3,
            ready: false,
            streaming: None,
            reads: Vec::new(),
            corrupt: None,
            absent: false,
            slow_commands: 0,
        }
    }

    fn block_bytes(&self, block: u32) -> Vec<u8> {
        let at = block as usize * 512;
        let data = &self.disk[at..at + 512];
        let mut crc = crc16(data);
        if self.corrupt == Some(block) {
            crc ^= 1;
        }
        let mut stream = vec![0xFF, 0xFF, 0xFE];
        stream.extend_from_slice(data);
        stream.extend_from_slice(&crc.to_be_bytes());
        stream
    }

    fn respond(&mut self, frame: &[u8]) {
        let index = frame[0] & 0x3F;
        let arg = u32::from_be_bytes([frame[1], frame[2], frame[3], frame[4]]);
        if !self.fast {
            self.slow_commands += 1;
        }
        let idle = if self.ready { 0x00 } else { 0x01 };
        let app = std::mem::take(&mut self.app);
        let answer: Vec<u8> = match (index, app) {
            (0, _) if self.absent => vec![],
            (0, _) => {
                // Back to idle: a read in progress ends with it.
                self.ready = false;
                self.streaming = None;
                self.out.clear();
                vec![0xFF, 0x01]
            }
            (8, _) if self.kind == Kind::Old => vec![0x05],
            (8, _) => vec![0x01, 0x00, 0x00, 0x01, 0xAA],
            (55, _) => {
                self.app = true;
                vec![idle]
            }
            (41, true) => {
                if self.acmd41_left > 0 {
                    self.acmd41_left -= 1;
                    vec![0x01]
                } else {
                    self.ready = true;
                    vec![0x00]
                }
            }
            (58, _) => {
                let ccs = if self.kind == Kind::High { 0xC0 } else { 0x80 };
                vec![0x00, ccs, 0xFF, 0x80, 0x00]
            }
            (16, _) => vec![0x00],
            (18, _) => {
                self.reads.push(arg);
                let block = if self.kind == Kind::High {
                    arg
                } else {
                    arg / 512
                };
                self.streaming = Some(block);
                vec![0x00]
            }
            (12, _) => {
                self.streaming = None;
                self.out.clear();
                vec![0xAA, 0x00, 0x00, 0x00]
            }
            _ => vec![0x04],
        };
        self.out.extend(answer);
    }
}

impl SpiBus for FakeSd {
    fn exchange(&mut self, out: u8) -> u8 {
        if !self.selected {
            return 0xFF;
        }
        if !self.frame.is_empty() || (out & 0xC0 == 0x40 && out != 0xFF) {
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
            let bytes = self.block_bytes(block);
            self.out.extend(bytes);
            self.streaming = Some(block + 1);
        }
        self.out.pop_front().unwrap_or(0xFF)
    }

    fn select(&mut self, on: bool) {
        self.selected = on;
        if !on {
            self.frame.clear();
        }
    }

    fn fast(&mut self, on: bool) {
        self.fast = on;
    }
}

fn read(card: &mut SdCard<FakeSd>, lba: u32, count: u32) -> Result<Vec<u8>, CardError> {
    let time = Time::default();
    let mut clock = FakeClock::new(&time);
    let mut got = Vec::new();
    card.read(lba, count, &mut clock, &mut |block| {
        got.extend_from_slice(block);
        true
    })?;
    Ok(got)
}

fn ready(kind: Kind) -> SdCard<FakeSd> {
    let time = Time::default();
    let mut clock = FakeClock::new(&time);
    let mut card = SdCard::new(FakeSd::new(kind), 1_000_000);
    card.init(&mut clock).expect("init");
    card
}

#[test]
fn each_kind_of_card_inits_and_reads_its_blocks() {
    for (kind, arg) in [
        (Kind::High, 5),
        (Kind::Standard, 5 * 512),
        (Kind::Old, 5 * 512),
    ] {
        let mut card = ready(kind);
        assert!(card.bus().fast);
        assert!(card.bus().slow_commands >= 4);
        let got = read(&mut card, 5, 3).expect("read");
        assert_eq!(got, card.bus().disk[5 * 512..8 * 512]);
        assert_eq!(card.bus().reads, [arg]);
        assert_eq!(card.bus().streaming, None, "CMD12 sent");
    }
}

#[test]
fn a_card_left_mid_read_starts_again_from_cmd0() {
    let mut card = ready(Kind::High);
    card.bus().streaming = Some(9);
    card.bus().out.extend([0x12, 0x34]);
    let time = Time::default();
    let mut clock = FakeClock::new(&time);
    card.bus().out.clear();
    card.init(&mut clock).expect("init again");
    assert_eq!(
        read(&mut card, 1, 1).expect("read"),
        card.bus().disk[512..1024]
    );
}

#[test]
fn a_bad_crc_is_an_error() {
    let mut card = ready(Kind::High);
    card.bus().corrupt = Some(6);
    assert_eq!(read(&mut card, 5, 3), Err(CardError::Crc));
}

#[test]
fn no_card_fails_init_and_a_stuck_card_times_out() {
    let time = Time::default();
    let mut clock = FakeClock::new(&time);
    let mut absent = FakeSd::new(Kind::High);
    absent.absent = true;
    let mut card = SdCard::new(absent, 1_000_000);
    assert_eq!(card.init(&mut clock), Err(CardError::Init));
    let mut stuck = FakeSd::new(Kind::High);
    stuck.acmd41_left = u32::MAX;
    let mut card = SdCard::new(stuck, 1_000_000);
    assert_eq!(card.init(&mut clock), Err(CardError::Init));
    assert!(clock.worst_gap <= 50_000);
}

#[test]
fn a_read_before_init_refuses() {
    let mut card = SdCard::new(FakeSd::new(Kind::High), 1_000_000);
    assert_eq!(read(&mut card, 0, 1), Err(CardError::Init));
}
