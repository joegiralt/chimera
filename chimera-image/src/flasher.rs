// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! What the firmware hands the ITCM flasher (ADR 0344): where it lives,
//! the blob's header, and the plan, as bytes both sides build from this
//! one definition. Little-endian throughout. Both binaries come from one
//! commit in one image, so neither header carries a format: the magic and
//! the CRC are the checks.

use chimera_hal::store::{Extents, MAX_RUNS, Runs};
use chimera_hal::units::{BlockCount, Hz, Lba};

use crate::bank1::{ImageCrc, ImageLen};
use crate::crc::Crc32;

/// The blob's link and load address: its vector table, 1 KB aligned for
/// VTOR. 0x0000–0x03FF stays the firmware's guard (`ITCM_ORIGIN`).
pub const ITCM_BLOB: u32 = 0x0000_0400;
/// The blob's ceiling: `flasher.x` asserts it, `seal_blob` refuses past it.
pub const BLOB_MAX: u32 = 12 * 1024;
pub const ITCM_PLAN: u32 = 0x0000_E000;
/// The flasher's stack top: ITCM's end.
pub const ITCM_STACK_TOP: u32 = 0x0001_0000;
const _: () = assert!(
    ITCM_BLOB + BLOB_MAX <= ITCM_PLAN,
    "the blob ends under its plan"
);

/// The blob's header, right after its 16 core vectors.
pub const BLOB_HEADER_AT: usize = 16 * 4;
pub const BLOB_HEADER_LEN: usize = 32;
pub const BLOB_MAGIC: [u8; 8] = *b"CHFLASH1";
const BLOB_LEN_AT: usize = BLOB_HEADER_AT + 12;
const BLOB_CRC_AT: usize = BLOB_HEADER_AT + 16;

/// A blob's header as the link leaves it: the magic; the length and CRC
/// are the build's to fill (`seal_blob`).
pub const BLOB_HEADER: [u8; BLOB_HEADER_LEN] = {
    let mut header = [0u8; BLOB_HEADER_LEN];
    header.split_at_mut(8).0.copy_from_slice(&BLOB_MAGIC);
    header
};

/// The blob's CRC-32, its CRC field read as zero. `None` without one.
fn blob_crc(blob: &[u8]) -> Option<u32> {
    let mut crc = Crc32::new();
    crc.update(blob.get(..BLOB_CRC_AT)?);
    crc.update(&[0; 4]);
    crc.update(blob.get(BLOB_CRC_AT + 4..)?);
    Some(crc.finish())
}

/// Inline: the machine outliner would share its repeated call from a bank-1
/// outline, which may not reach into bank 2 (ADR 0251).
#[inline(always)]
fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    let word = bytes.get(at..)?.first_chunk()?;
    Some(u32::from_le_bytes(*word))
}

/// Fills a linked blob's length and CRC. `None` if it has no header or is
/// over `BLOB_MAX`.
pub fn seal_blob(blob: &mut [u8]) -> Option<()> {
    let len = u32::try_from(blob.len())
        .ok()
        .filter(|&length| length <= BLOB_MAX)?;
    if blob.get(BLOB_HEADER_AT..BLOB_HEADER_AT + 8)? != BLOB_MAGIC {
        return None;
    }
    blob.get_mut(BLOB_LEN_AT..BLOB_LEN_AT + 4)?
        .copy_from_slice(&len.to_le_bytes());
    let crc = blob_crc(blob)?;
    blob.get_mut(BLOB_CRC_AT..BLOB_CRC_AT + 4)?
        .copy_from_slice(&crc.to_le_bytes());
    Some(())
}

/// A copied blob is whole: its magic, length and CRC.
pub fn blob_ok(blob: &[u8]) -> bool {
    let Some(header) = blob.get(BLOB_HEADER_AT..BLOB_HEADER_AT + BLOB_HEADER_LEN) else {
        return false;
    };
    header.starts_with(&BLOB_MAGIC)
        && u32_at(blob, BLOB_LEN_AT) == u32::try_from(blob.len()).ok()
        && u32_at(blob, BLOB_CRC_AT) == blob_crc(blob)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Install,
    /// Up to the first erase, then a reset (`bank1 dry`).
    Dry,
}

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

impl PullAt {
    /// Its one byte, in the plan and the gate's arming alike.
    pub const fn code(self) -> u8 {
        match self {
            PullAt::None => 0,
            PullAt::Erased => 1,
            PullAt::Mid => 2,
            PullAt::Vectors => 3,
        }
    }

    pub const fn from_code(code: u8) -> Option<PullAt> {
        match code {
            0 => Some(PullAt::None),
            1 => Some(PullAt::Erased),
            2 => Some(PullAt::Mid),
            3 => Some(PullAt::Vectors),
            _ => None,
        }
    }
}

/// A rectangle of the panel, in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Band {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

/// The progress bar's band, under the install screen's version line: the
/// handoff leaves it clear, the flasher paints it.
pub const BAR: Band = Band {
    x: 20,
    y: 272,
    width: 200,
    height: 8,
};

/// The install screen's DON'T POWER OFF lines (`ui::installing`, its
/// test holds them here): blanked when the write fails, for then powering
/// off is the way out.
pub const WARN: Band = Band {
    x: 0,
    y: 80,
    width: 240,
    height: 112,
};
// The failure's blank leaves the bar alone.
const _: () = assert!(
    WARN.y + WARN.height <= BAR.y,
    "the warning's band is clear of the bar"
);

/// An RGB565 colour as the panel takes it: the theme's palette applied,
/// in the panel's byte order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct PanelRgb565(pub u16);

/// The flasher's colours: the bar's empty track it paints first, the
/// fill, the failure's, and the background it blanks the warning with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct BarColours {
    pub track: PanelRgb565,
    pub fill: PanelRgb565,
    pub alert: PanelRgb565,
    pub bg: PanelRgb565,
}

/// What the checks found for the flasher: the image, where it lies on the
/// card, and the clocks it runs at. Read-only once made: `new` checked the
/// runs against `len`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    mode: Mode,
    pull: PullAt,
    len: ImageLen,
    crc: ImageCrc,
    cpu: Hz,
    spi_kernel: Hz,
    ext: Extents,
}

pub const PLAN_MAGIC: [u8; 8] = *b"CHFPLAN1";
pub const PLAN_LEN: usize = 0x12C;
const RUNS_AT: usize = 0x28;
const PLAN_CRC_AT: usize = RUNS_AT + 8 * MAX_RUNS;
const _: () = assert!(
    PLAN_CRC_AT + 4 == PLAN_LEN,
    "the CRC is the plan's last word"
);

/// The flasher's stack room, from ITCM's end down to its plan: the worst
/// depth measured 3,516 B (`chimera-tools stack-depth` over the flasher's ELF,
/// its thread with a fault's handler on top, 2026-12-02) and stack-check's
/// 2 KB margin, rounded up. The flasher's image asserts only that the room
/// fits (`main.rs`); no build checks the depth. Re-measured by hand when
/// the flasher changes: link it without `--oformat=binary`
/// (`chimera-flasher/build.rs`), disassemble it with `flasher_reset`
/// named `main` and `fault` named `HardFault`, and pipe that to
/// `chimera-tools stack-depth`.
pub const FLASHER_STACK: u32 = 6 * 1024;

impl Plan {
    /// `None` unless the file's runs hold all of `len`'s blocks.
    pub fn new(
        mode: Mode,
        len: ImageLen,
        crc: ImageCrc,
        cpu: Hz,
        spi_kernel: Hz,
        ext: Extents,
    ) -> Option<Plan> {
        let blocks = ext
            .kept()
            .iter()
            .try_fold(0u32, |sum, (_, blocks)| sum.checked_add(blocks.get()))?;
        (blocks >= len.blocks().get()).then_some(Plan {
            mode,
            pull: PullAt::None,
            len,
            crc,
            cpu,
            spi_kernel,
            ext,
        })
    }

    /// The gate's hold for a hand on the power, at `pull`.
    pub fn with_pull(self, pull: PullAt) -> Plan {
        Plan { pull, ..self }
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn pull(&self) -> PullAt {
        self.pull
    }

    pub fn len(&self) -> ImageLen {
        self.len
    }

    pub fn crc(&self) -> ImageCrc {
        self.crc
    }

    /// The core clock the cycle counter runs at.
    pub fn cpu(&self) -> Hz {
        self.cpu
    }

    /// SPI2's kernel clock, its dividers' input.
    pub fn spi_kernel(&self) -> Hz {
        self.spi_kernel
    }

    /// The file's runs on the card.
    pub fn ext(&self) -> &Extents {
        &self.ext
    }

    /// The plan as the flasher reads it, with the bar's colours.
    pub fn encode(&self, colours: BarColours) -> [u8; PLAN_LEN] {
        let mut bytes = [0u8; PLAN_LEN];
        bytes[..8].copy_from_slice(&PLAN_MAGIC);
        bytes[0x08] = match self.mode {
            Mode::Install => 0,
            Mode::Dry => 1,
        };
        bytes[0x09] = self.pull.code();
        let runs = self.ext.kept();
        let words = [
            self.len.get(),
            self.crc.get(),
            self.cpu.get(),
            self.spi_kernel.get(),
            // At most `MAX_RUNS`.
            u32::try_from(runs.len()).unwrap_or(u32::MAX),
        ];
        let (slots, _) = bytes[0x0C..0x20].as_chunks_mut::<4>();
        for (slot, word) in slots.iter_mut().zip(words) {
            *slot = word.to_le_bytes();
        }
        let colours = [colours.track, colours.fill, colours.alert, colours.bg];
        let (slots, _) = bytes[0x20..RUNS_AT].as_chunks_mut::<2>();
        for (slot, PanelRgb565(value)) in slots.iter_mut().zip(colours) {
            *slot = value.to_le_bytes();
        }
        let (slots, _) = bytes[RUNS_AT..PLAN_CRC_AT].as_chunks_mut::<8>();
        for (slot, (lba, blocks)) in slots.iter_mut().zip(runs) {
            let (first, count) = slot.split_at_mut(4);
            first.copy_from_slice(&lba.get().to_le_bytes());
            count.copy_from_slice(&blocks.get().to_le_bytes());
        }
        let mut crc = Crc32::new();
        crc.update(&bytes[..PLAN_CRC_AT]);
        bytes[PLAN_CRC_AT..].copy_from_slice(&crc.finish().to_le_bytes());
        bytes
    }

    /// `None` unless the magic, the CRC and every field hold.
    pub fn decode(bytes: &[u8; PLAN_LEN]) -> Option<(Plan, BarColours)> {
        let mut crc = Crc32::new();
        crc.update(&bytes[..PLAN_CRC_AT]);
        if bytes[..8] != PLAN_MAGIC || u32_at(bytes, PLAN_CRC_AT)? != crc.finish() {
            return None;
        }
        let mode = match bytes[0x08] {
            0 => Mode::Install,
            1 => Mode::Dry,
            _ => return None,
        };
        let pull = PullAt::from_code(bytes[0x09])?;
        let run_count = usize::try_from(u32_at(bytes, 0x1C)?).ok()?;
        if run_count == 0 || run_count > MAX_RUNS {
            return None;
        }
        let mut runs = Runs::new();
        for index in 0..run_count {
            let at = RUNS_AT + 8 * index;
            let blocks = BlockCount::new(u32_at(bytes, at + 4)?)?;
            runs.push(Lba::new(u32_at(bytes, at)?), blocks);
        }
        let (halves, _) = bytes[0x20..RUNS_AT].as_chunks::<2>();
        let &[track, fill, alert, bg] = halves else {
            return None;
        };
        let colour = |half| PanelRgb565(u16::from_le_bytes(half));
        let plan = Plan::new(
            mode,
            ImageLen::new(u32_at(bytes, 0x0C)?)?,
            ImageCrc::new(u32_at(bytes, 0x10)?),
            Hz::new(u32_at(bytes, 0x14)?),
            Hz::new(u32_at(bytes, 0x18)?),
            runs.finish().ok()?,
        )?
        .with_pull(pull);
        let colours = BarColours {
            track: colour(track),
            fill: colour(fill),
            alert: colour(alert),
            bg: colour(bg),
        };
        Some((plan, colours))
    }
}
