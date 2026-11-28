// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! What the firmware hands the ITCM flasher (ADR 0344): where it lives,
//! the blob's header, and the plan, as bytes both sides build from this
//! one definition. Little-endian throughout.

use chimera_hal::units::{BlockCount, Lba};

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
    let mut header = [0u8; BLOB_HEADER_LEN];
    let mut index = 0;
    while index < 8 {
        header[index] = BLOB_MAGIC[index];
        index += 1;
    }
    let format = BLOB_FORMAT.to_le_bytes();
    header[8] = format[0];
    header[9] = format[1];
    header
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
fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// Fills a linked blob's length and CRC. `None` if it has no header or is
/// over `BLOB_MAX`.
pub fn seal_blob(blob: &mut [u8]) -> Option<()> {
    let len = u32::try_from(blob.len())
        .ok()
        .filter(|&length| length <= BLOB_MAX)?;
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    pub lba: Lba,
    pub blocks: BlockCount,
}

impl Run {
    /// A plan's unused slots.
    pub const EMPTY: Run = Run {
        lba: Lba::new(0),
        blocks: BlockCount::ONE,
    };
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
        let mut runs = [Run::EMPTY; MAX_RUNS];
        runs.get_mut(..file_runs.len())?.copy_from_slice(file_runs);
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
            .try_fold(0u32, |sum, run| sum.checked_add(run.blocks.get()));
        self.run_count > 0 && total == Some(self.len.blocks())
    }

    /// File block `block`'s device block.
    pub fn lba(&self, block: u32) -> Option<u32> {
        let mut left = block;
        for run in self.runs() {
            if left < run.blocks.get() {
                return run.lba.get().checked_add(left);
            }
            left -= run.blocks.get();
        }
        None
    }

    pub fn encode(&self) -> [u8; PLAN_LEN] {
        let mut bytes = [0u8; PLAN_LEN];
        bytes[..8].copy_from_slice(&PLAN_MAGIC);
        bytes[0x08..0x0A].copy_from_slice(&PLAN_FORMAT.to_le_bytes());
        bytes[0x0A] = match self.mode {
            Mode::Install => 0,
            Mode::Dry => 1,
        };
        bytes[0x0B] = match self.card_fail {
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
        for (index, word) in words.into_iter().enumerate() {
            bytes[0x0C + 4 * index..0x10 + 4 * index].copy_from_slice(&word.to_le_bytes());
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
        for (index, value) in bar.into_iter().enumerate() {
            bytes[0x20 + 2 * index..0x22 + 2 * index].copy_from_slice(&value.to_le_bytes());
        }
        bytes[0x2E] = match self.pull {
            PullAt::None => 0,
            PullAt::Erased => 1,
            PullAt::Mid => 2,
            PullAt::Vectors => 3,
        };
        for (index, run) in self.runs.iter().enumerate() {
            let at = RUNS_AT + 8 * index;
            bytes[at..at + 4].copy_from_slice(&run.lba.get().to_le_bytes());
            bytes[at + 4..at + 8].copy_from_slice(&run.blocks.get().to_le_bytes());
        }
        let mut crc = Crc32::new();
        crc.update(&bytes[..PLAN_CRC_AT]);
        bytes[PLAN_CRC_AT..].copy_from_slice(&crc.finish().to_le_bytes());
        bytes
    }

    pub fn decode(bytes: &[u8; PLAN_LEN]) -> Result<Plan, PlanFail> {
        if bytes[..8] != PLAN_MAGIC {
            return Err(PlanFail::Magic);
        }
        if bytes[0x08..0x0A] != PLAN_FORMAT.to_le_bytes() {
            return Err(PlanFail::Format);
        }
        let mut crc = Crc32::new();
        crc.update(&bytes[..PLAN_CRC_AT]);
        if u32_at(bytes, PLAN_CRC_AT) != crc.finish() {
            return Err(PlanFail::Crc);
        }
        let mode = match bytes[0x0A] {
            0 => Mode::Install,
            1 => Mode::Dry,
            _ => return Err(PlanFail::Field),
        };
        let card_fail = match bytes[0x0B] {
            0 => CardFail::None,
            1 => CardFail::Once,
            2 => CardFail::Always,
            _ => return Err(PlanFail::Field),
        };
        let pull = match bytes[0x2E] {
            0 => PullAt::None,
            1 => PullAt::Erased,
            2 => PullAt::Mid,
            3 => PullAt::Vectors,
            _ => return Err(PlanFail::Field),
        };
        let len = ImageLen::new(u32_at(bytes, 0x0C)).ok_or(PlanFail::Len)?;
        let run_count = u32_at(bytes, 0x1C);
        if run_count as usize > MAX_RUNS {
            return Err(PlanFail::Runs);
        }
        let half =
            |index: usize| u16::from_le_bytes([bytes[0x20 + 2 * index], bytes[0x21 + 2 * index]]);
        let mut runs = [Run::EMPTY; MAX_RUNS];
        for (index, run) in runs.iter_mut().enumerate() {
            let at = RUNS_AT + 8 * index;
            *run = Run {
                lba: Lba::new(u32_at(bytes, at)),
                blocks: BlockCount::new(u32_at(bytes, at + 4)).ok_or(PlanFail::Runs)?,
            };
        }
        let plan = Plan {
            mode,
            card_fail,
            pull,
            len,
            crc: u32_at(bytes, 0x10),
            cpu_hz: u32_at(bytes, 0x14),
            spi_kernel_hz: u32_at(bytes, 0x18),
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
