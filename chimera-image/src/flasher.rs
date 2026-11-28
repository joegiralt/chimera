// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! What the firmware hands the ITCM flasher (ADR 0344): where it lives,
//! the blob's header, and the plan, as bytes both sides build from this
//! one definition. Little-endian throughout.

use crate::bank1::ImageLen;
use crate::crc::Crc32;

/// The blob's link and load address: its vector table, 1 KB aligned for
/// VTOR. 0x0000–0x03FF stays the firmware's guard (`ITCM_ORIGIN`).
pub const ITCM_BLOB: u32 = 0x0000_0400;
/// The blob's ceiling (`just check-flasher`).
pub const BLOB_MAX: u32 = 12 * 1024;
pub const ITCM_PLAN: u32 = 0x0000_E000;
/// The flasher's stack top: ITCM's end.
pub const ITCM_STACK_TOP: u32 = 0x0001_0000;
const _: () = assert!(ITCM_BLOB + BLOB_MAX <= ITCM_PLAN);

/// The blob's header, right after its 16 core vectors.
pub const BLOB_HEADER_AT: usize = 16 * 4;
pub const BLOB_HEADER_LEN: usize = 32;
pub const BLOB_MAGIC: [u8; 8] = *b"CHFLASH1";
pub const BLOB_FORMAT: u16 = 1;
const BLOB_LEN_AT: usize = BLOB_HEADER_AT + 12;
const BLOB_CRC_AT: usize = BLOB_HEADER_AT + 16;

/// A blob's header as the link leaves it: magic and format; the length
/// and CRC are the build's to fill (`seal_blob`).
pub const BLOB_HEADER: [u8; BLOB_HEADER_LEN] = {
    let mut h = [0u8; BLOB_HEADER_LEN];
    let mut i = 0;
    while i < 8 {
        h[i] = BLOB_MAGIC[i];
        i += 1;
    }
    let f = BLOB_FORMAT.to_le_bytes();
    h[8] = f[0];
    h[9] = f[1];
    h
};

/// The blob's CRC-32, its CRC field read as zero.
fn blob_crc(blob: &[u8]) -> u32 {
    let mut crc = Crc32::new();
    crc.update(&blob[..BLOB_CRC_AT]);
    crc.update(&[0; 4]);
    crc.update(&blob[BLOB_CRC_AT + 4..]);
    crc.finish()
}

/// Inline: the machine outliner would share its repeated call from a bank-1
/// outline, which may not reach into bank 2 (ADR 0251).
#[inline(always)]
fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// Fills a linked blob's length and CRC. `None` if it has no header or is
/// over `BLOB_MAX`.
pub fn seal_blob(blob: &mut [u8]) -> Option<()> {
    let len = u32::try_from(blob.len()).ok().filter(|&n| n <= BLOB_MAX)?;
    if blob.get(BLOB_HEADER_AT..BLOB_HEADER_AT + 10)? != &BLOB_HEADER[..10] {
        return None;
    }
    blob[BLOB_LEN_AT..BLOB_LEN_AT + 4].copy_from_slice(&len.to_le_bytes());
    let crc = blob_crc(blob);
    blob[BLOB_CRC_AT..BLOB_CRC_AT + 4].copy_from_slice(&crc.to_le_bytes());
    Some(())
}

/// A copied blob is whole: its magic, format, length and CRC.
pub fn blob_ok(blob: &[u8]) -> bool {
    blob.len() >= BLOB_HEADER_AT + BLOB_HEADER_LEN
        && blob[BLOB_HEADER_AT..BLOB_HEADER_AT + 10] == BLOB_HEADER[..10]
        && u32_at(blob, BLOB_LEN_AT) as usize == blob.len()
        && u32_at(blob, BLOB_CRC_AT) == blob_crc(blob)
}

/// Runs a plan carries: `chimera_hal::store::MAX_RUNS`.
pub const MAX_RUNS: usize = 32;

/// One run of the file's card blocks: its first device block and length.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Run {
    pub lba: u32,
    pub blocks: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Install,
    /// Up to the first erase, then a reset (`bank1 dry`).
    Dry,
}

/// The gate's injected card fault (`bank1-gate`); `None` in a shipping
/// build's plans.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardFail {
    None,
    /// One write-phase read of `FAIL_BLOCK` fails, once.
    Once,
    /// Every write-phase read of it fails.
    Always,
}

/// The file block the gate's card fault hits: sector 3's first.
pub const FAIL_BLOCK: u32 = 2 * 256;

/// Where the gate's install holds 3 s for a hand on the power.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PullAt {
    None,
    /// Sector 1 erased.
    Erased,
    /// Sector 4 written.
    Mid,
    /// Just before the vector word.
    Vectors,
}

/// The progress bar's band on the panel, and its colours as the panel
/// takes them (the theme's palette already applied): the empty track the
/// flasher paints first, the fill, and the failure's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct BarSpec {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
    pub track: u16,
    pub fill: u16,
    pub alert: u16,
}

/// Everything the flasher is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    pub mode: Mode,
    pub card_fail: CardFail,
    pub pull: PullAt,
    pub len: ImageLen,
    pub crc: u32,
    pub cpu_hz: u32,
    pub spi_kernel_hz: u32,
    pub bar: BarSpec,
    runs: [Run; MAX_RUNS],
    run_count: u8,
}

pub const PLAN_MAGIC: [u8; 8] = *b"CHFPLAN1";
pub const PLAN_FORMAT: u16 = 1;
pub const PLAN_LEN: usize = 0x134;
const RUNS_AT: usize = 0x30;
const PLAN_CRC_AT: usize = RUNS_AT + 8 * MAX_RUNS;
const _: () = assert!(PLAN_CRC_AT + 4 == PLAN_LEN);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanFail {
    Magic,
    Format,
    Crc,
    Len,
    Runs,
    Field,
}

impl Plan {
    /// `None` unless 1..=`MAX_RUNS` runs cover exactly `len`'s blocks.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        mode: Mode,
        len: ImageLen,
        crc: u32,
        cpu_hz: u32,
        spi_kernel_hz: u32,
        bar: BarSpec,
        file_runs: &[Run],
    ) -> Option<Plan> {
        let mut runs = [Run::default(); MAX_RUNS];
        runs.get_mut(..file_runs.len())?
            .copy_from_slice(file_runs);
        let plan = Plan {
            mode,
            card_fail: CardFail::None,
            pull: PullAt::None,
            len,
            crc,
            cpu_hz,
            spi_kernel_hz,
            bar,
            runs,
            run_count: file_runs.len() as u8,
        };
        plan.runs_cover().then_some(plan)
    }

    pub fn runs(&self) -> &[Run] {
        &self.runs[..usize::from(self.run_count)]
    }

    fn runs_cover(&self) -> bool {
        let total = self
            .runs()
            .iter()
            .try_fold(0u32, |sum, r| (r.blocks > 0).then(|| sum.checked_add(r.blocks))?);
        self.run_count > 0 && total == Some(self.len.blocks())
    }

    /// File block `block`'s device block.
    pub fn lba(&self, block: u32) -> Option<u32> {
        let mut left = block;
        for r in self.runs() {
            if left < r.blocks {
                return r.lba.checked_add(left);
            }
            left -= r.blocks;
        }
        None
    }

    pub fn encode(&self) -> [u8; PLAN_LEN] {
        let mut b = [0u8; PLAN_LEN];
        b[..8].copy_from_slice(&PLAN_MAGIC);
        b[0x08..0x0A].copy_from_slice(&PLAN_FORMAT.to_le_bytes());
        b[0x0A] = match self.mode {
            Mode::Install => 0,
            Mode::Dry => 1,
        };
        b[0x0B] = match self.card_fail {
            CardFail::None => 0,
            CardFail::Once => 1,
            CardFail::Always => 2,
        };
        let words = [
            self.len.get(),
            self.crc,
            self.cpu_hz,
            self.spi_kernel_hz,
            u32::from(self.run_count),
        ];
        for (i, w) in words.into_iter().enumerate() {
            b[0x0C + 4 * i..0x10 + 4 * i].copy_from_slice(&w.to_le_bytes());
        }
        let bar = [
            self.bar.x,
            self.bar.y,
            self.bar.width,
            self.bar.height,
            self.bar.track,
            self.bar.fill,
            self.bar.alert,
        ];
        for (i, h) in bar.into_iter().enumerate() {
            b[0x20 + 2 * i..0x22 + 2 * i].copy_from_slice(&h.to_le_bytes());
        }
        b[0x2E] = match self.pull {
            PullAt::None => 0,
            PullAt::Erased => 1,
            PullAt::Mid => 2,
            PullAt::Vectors => 3,
        };
        for (i, r) in self.runs.iter().enumerate() {
            let at = RUNS_AT + 8 * i;
            b[at..at + 4].copy_from_slice(&r.lba.to_le_bytes());
            b[at + 4..at + 8].copy_from_slice(&r.blocks.to_le_bytes());
        }
        let mut crc = Crc32::new();
        crc.update(&b[..PLAN_CRC_AT]);
        b[PLAN_CRC_AT..].copy_from_slice(&crc.finish().to_le_bytes());
        b
    }

    pub fn decode(b: &[u8; PLAN_LEN]) -> Result<Plan, PlanFail> {
        if b[..8] != PLAN_MAGIC {
            return Err(PlanFail::Magic);
        }
        if b[0x08..0x0A] != PLAN_FORMAT.to_le_bytes() {
            return Err(PlanFail::Format);
        }
        let mut crc = Crc32::new();
        crc.update(&b[..PLAN_CRC_AT]);
        if u32_at(b, PLAN_CRC_AT) != crc.finish() {
            return Err(PlanFail::Crc);
        }
        let mode = match b[0x0A] {
            0 => Mode::Install,
            1 => Mode::Dry,
            _ => return Err(PlanFail::Field),
        };
        let card_fail = match b[0x0B] {
            0 => CardFail::None,
            1 => CardFail::Once,
            2 => CardFail::Always,
            _ => return Err(PlanFail::Field),
        };
        let pull = match b[0x2E] {
            0 => PullAt::None,
            1 => PullAt::Erased,
            2 => PullAt::Mid,
            3 => PullAt::Vectors,
            _ => return Err(PlanFail::Field),
        };
        let len = ImageLen::new(u32_at(b, 0x0C)).ok_or(PlanFail::Len)?;
        let run_count = u32_at(b, 0x1C);
        if run_count as usize > MAX_RUNS {
            return Err(PlanFail::Runs);
        }
        let half = |i: usize| u16::from_le_bytes([b[0x20 + 2 * i], b[0x21 + 2 * i]]);
        let mut runs = [Run::default(); MAX_RUNS];
        for (i, r) in runs.iter_mut().enumerate() {
            let at = RUNS_AT + 8 * i;
            *r = Run {
                lba: u32_at(b, at),
                blocks: u32_at(b, at + 4),
            };
        }
        let plan = Plan {
            mode,
            card_fail,
            pull,
            len,
            crc: u32_at(b, 0x10),
            cpu_hz: u32_at(b, 0x14),
            spi_kernel_hz: u32_at(b, 0x18),
            bar: BarSpec {
                x: half(0),
                y: half(1),
                width: half(2),
                height: half(3),
                track: half(4),
                fill: half(5),
                alert: half(6),
            },
            runs,
            run_count: run_count as u8,
        };
        if !plan.runs_cover() {
            return Err(PlanFail::Runs);
        }
        Ok(plan)
    }
}
