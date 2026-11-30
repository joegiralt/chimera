// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Bank 1's firmware area as the self-update writes it (ADR 0344):
//! sectors 1–7 only, so the bootloader's sector 0 can't be named; the
//! image's length; the vector-table check; and the outcome the flasher
//! leaves in RTC_BKP15R for the next boot.

use chimera_hal::units::{BlockCount, FileBlock};

use crate::Version;
use crate::crc::Crc32;
use crate::header::{COMMIT, COMMIT_OFF, FLASH_WORD, FORMAT_OFF, MAGIC, SEAL_OFF, VERSION_OFF};

/// The firmware's vector table: where bootloader 1.09 jumps.
pub const BANK1_BASE: u32 = 0x0802_0000;
/// Bank 1 ends here; bank 2 starts.
pub const BANK1_END: u32 = 0x0810_0000;
/// The firmware area, 917,504 B: also the stock bootloader's SD-flash limit.
pub const BANK1_MAX: u32 = BANK1_END - BANK1_BASE;
pub const SECTOR_LEN: u32 = 128 * 1024;

const _: () = assert!(BANK1_MAX == 7 * SECTOR_LEN, "S1 to S7");

/// A bank-1 sector the self-update may erase. There is no S0: the
/// bootloader's sector can't be named.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Bank1Sector {
    S1,
    S2,
    S3,
    S4,
    S5,
    S6,
    S7,
}

impl Bank1Sector {
    pub const ALL: [Bank1Sector; 7] = [
        Bank1Sector::S1,
        Bank1Sector::S2,
        Bank1Sector::S3,
        Bank1Sector::S4,
        Bank1Sector::S5,
        Bank1Sector::S6,
        Bank1Sector::S7,
    ];

    /// FLASH_CR1.SNB's value.
    pub const fn index(self) -> u8 {
        match self {
            Bank1Sector::S1 => 1,
            Bank1Sector::S2 => 2,
            Bank1Sector::S3 => 3,
            Bank1Sector::S4 => 4,
            Bank1Sector::S5 => 5,
            Bank1Sector::S6 => 6,
            Bank1Sector::S7 => 7,
        }
    }

    /// Bytes from `BANK1_BASE` to the sector's start.
    pub fn offset(self) -> u32 {
        (u32::from(self.index()) - 1) * SECTOR_LEN
    }
}

/// One flash word's bytes: what a program writes at once.
pub type FlashWordBytes = [u8; 32];
const _: () = assert!(FLASH_WORD == 32, "FlashWordBytes is a flash word");

/// A flash word in bank 1's firmware area, 32-byte aligned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bank1Word(u32);

impl Bank1Word {
    pub const fn new(addr: u32) -> Option<Self> {
        if addr >= BANK1_BASE && addr < BANK1_END && addr.is_multiple_of(FLASH_WORD) {
            Some(Bank1Word(addr))
        } else {
            None
        }
    }

    /// The word `offset` bytes into the image.
    pub const fn at(offset: u32) -> Option<Self> {
        match BANK1_BASE.checked_add(offset) {
            Some(address) => Self::new(address),
            None => None,
        }
    }

    pub const fn get(self) -> u32 {
        self.0
    }

    pub const fn is_vectors(self) -> bool {
        self.0 == BANK1_BASE
    }
}

/// A bank-1 word that isn't the vector word: the only words a sector's
/// write programs. The vector word is `seal_vectors`' alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BodyWord(Bank1Word);

impl BodyWord {
    /// The word `offset` bytes into the image; `None` for the vector word.
    pub const fn at(offset: u32) -> Option<Self> {
        match Bank1Word::at(offset) {
            Some(word) if !word.is_vectors() => Some(BodyWord(word)),
            _ => None,
        }
    }

    pub const fn get(self) -> Bank1Word {
        self.0
    }
}

/// The vector table's word, programmed last.
pub const VECTOR_WORD: Bank1Word = match Bank1Word::new(BANK1_BASE) {
    Some(word) => word,
    None => panic!("a bank-1 word"),
};

/// The longest image: the stock bootloader's SD flash erases
/// `len / 128K + 1` sectors from S1, so at `BANK1_MAX` it reaches sector 8,
/// which wraps to its own S0 (`just check-bin-size`). Its FLASH is the
/// recovery path, so the image stays under that.
pub const IMAGE_MAX: u32 = BANK1_MAX - 1;

/// An image's length: at least the vector word, under `BANK1_MAX`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageLen(u32);

impl ImageLen {
    pub const fn new(len: u32) -> Option<Self> {
        if len >= FLASH_WORD && len <= IMAGE_MAX {
            Some(ImageLen(len))
        } else {
            None
        }
    }

    pub const fn get(self) -> u32 {
        self.0
    }

    /// The card blocks (512 B) the file spans: at least one.
    pub const fn blocks(self) -> BlockCount {
        match BlockCount::new(self.0.div_ceil(512)) {
            Some(blocks) => blocks,
            None => BlockCount::ONE,
        }
    }

    /// The sectors the image spans, S1 first.
    pub fn sectors(self) -> impl Iterator<Item = Bank1Sector> {
        Bank1Sector::ALL
            .into_iter()
            .take_while(move |sector| sector.offset() < self.0)
    }

    /// The image bytes inside `sector`, as offsets from `BANK1_BASE`.
    pub fn within(self, sector: Bank1Sector) -> core::ops::Range<u32> {
        let start = sector.offset().min(self.0);
        start..(sector.offset() + SECTOR_LEN).min(self.0)
    }
}

/// The CRC-32 (ISO-HDLC, `put`'s) of a whole bank-1 image: the value the
/// host sends, the checks match, the plan carries and the outcome records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageCrc(u32);

impl ImageCrc {
    pub const fn new(crc: u32) -> Self {
        ImageCrc(crc)
    }

    pub const fn get(self) -> u32 {
        self.0
    }

    /// The bytes `crc` has been fed, as an image's CRC.
    pub fn of(crc: &Crc32) -> Self {
        ImageCrc(crc.finish())
    }
}

impl core::fmt::LowerHex for ImageCrc {
    fn fmt(&self, out: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        core::fmt::LowerHex::fmt(&self.0, out)
    }
}

/// The image's vector word, checked: an SP and a reset handler the
/// bootloader can jump to (`vectors_valid`). Only a checked word is ever
/// programmed at `VECTOR_WORD`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VectorWord(FlashWordBytes);

impl VectorWord {
    pub fn new(word: FlashWordBytes) -> Option<Self> {
        let head: &[u8; 8] = word.first_chunk()?;
        vectors_valid(head).then_some(VectorWord(word))
    }

    pub const fn bytes(&self) -> &FlashWordBytes {
        &self.0
    }
}

/// RAM regions an initial SP may sit in (RM0433 memory map), [base, end).
const DTCM: (u32, u32) = (0x2000_0000, 0x2002_0000);
const AXI_SRAM: (u32, u32) = (0x2400_0000, 0x2408_0000);

const fn sp_in(sp: u32, (base, end): (u32, u32)) -> bool {
    sp.is_multiple_of(8) && sp > base && sp <= end
}

/// A vector table worth jumping to, from its first 8 bytes: an SP in DTCM
/// or AXI, 8-byte aligned, and a Thumb reset handler inside bank 1's
/// firmware area. Erased flash fails. `chimera-bootloader` states the same
/// rule.
pub const fn vectors_valid(head: &[u8; 8]) -> bool {
    let sp = u32::from_le_bytes([head[0], head[1], head[2], head[3]]);
    let reset = u32::from_le_bytes([head[4], head[5], head[6], head[7]]);
    let pc = reset & !1;
    (sp_in(sp, DTCM) || sp_in(sp, AXI_SRAM)) && reset & 1 == 1 && pc >= BANK1_BASE && pc < BANK1_END
}

/// The RTC backup registers the handoff and the flasher share (RTC_BKPxR):
/// both sides name them through this, never by number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackupReg {
    /// The flasher's `Bank1Mark`.
    Mark,
    /// The mark's CRC.
    MarkCrc,
    /// A gate build's armed card fault (`GateCardFail`), written by its
    /// handoff and read once by its flasher; nothing else reads it.
    GateCardFail,
}

impl BackupReg {
    pub const fn index(self) -> usize {
        match self {
            BackupReg::Mark => 15,
            BackupReg::MarkCrc => 16,
            BackupReg::GateCardFail => 17,
        }
    }
}

/// `bank1 card-fail`'s arming (the owner's gate G6): once the dry run has
/// read it, sector 3's first block fails one more read, or every read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GateCardFail {
    None,
    Once,
    Always,
}

impl GateCardFail {
    /// The file block it fails: sector 3's first.
    pub const BLOCK: FileBlock = FileBlock::new(2 * SECTOR_LEN / 512);

    pub const fn word(self) -> u32 {
        match self {
            GateCardFail::None => 0,
            GateCardFail::Once => 1,
            GateCardFail::Always => 2,
        }
    }

    pub const fn read(word: u32) -> Self {
        match word {
            1 => GateCardFail::Once,
            2 => GateCardFail::Always,
            _ => GateCardFail::None,
        }
    }
}

/// Why a flasher run stopped before it erased anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AbortWhy {
    Plan,
    Blob,
    CardInit,
    CardRead,
    Crc,
    Vectors,
    Flash,
    Fault,
}

impl AbortWhy {
    const ALL: [AbortWhy; 8] = [
        AbortWhy::Plan,
        AbortWhy::Blob,
        AbortWhy::CardInit,
        AbortWhy::CardRead,
        AbortWhy::Crc,
        AbortWhy::Vectors,
        AbortWhy::Flash,
        AbortWhy::Fault,
    ];

    /// Its code in the mark's low byte.
    const fn code(self) -> u32 {
        match self {
            AbortWhy::Plan => 1,
            AbortWhy::Blob => 2,
            AbortWhy::CardInit => 3,
            AbortWhy::CardRead => 4,
            AbortWhy::Crc => 5,
            AbortWhy::Vectors => 6,
            AbortWhy::Flash => 7,
            AbortWhy::Fault => 8,
        }
    }

    /// `status`'s word.
    pub const fn word(self) -> &'static str {
        match self {
            AbortWhy::Plan => "plan",
            AbortWhy::Blob => "blob",
            AbortWhy::CardInit => "card-init",
            AbortWhy::CardRead => "card-read",
            AbortWhy::Crc => "crc",
            AbortWhy::Vectors => "vectors",
            AbortWhy::Flash => "flash",
            AbortWhy::Fault => "fault",
        }
    }
}

/// What the flasher left in RTC_BKP15R, with the image's CRC where the
/// outcome has one (in BKP16R).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bank1Mark {
    /// Set before the first erase: read at a boot, the write was cut.
    Writing,
    /// Bank 1 holds the image of this CRC.
    Done(ImageCrc),
    /// `bank1 dry`'s run read the image of this CRC, up to the first erase.
    Dry(ImageCrc),
    Aborted(AbortWhy),
}

const MARK_TAG: u32 = 0xB1A1_0000;

impl Bank1Mark {
    /// BKP15R's word.
    pub const fn word(self) -> u32 {
        MARK_TAG
            | match self {
                Bank1Mark::Writing => 0x100,
                Bank1Mark::Done(_) => 0x200,
                Bank1Mark::Dry(_) => 0x300,
                Bank1Mark::Aborted(why) => 0x400 | why.code(),
            }
    }

    /// BKP16R's word: the CRC, or 0.
    pub const fn crc_word(self) -> u32 {
        match self {
            Bank1Mark::Done(crc) | Bank1Mark::Dry(crc) => crc.get(),
            Bank1Mark::Writing | Bank1Mark::Aborted(_) => 0,
        }
    }

    /// The mark the two words hold; `None` for anything another writer or
    /// a cold boot left.
    pub fn read(word: u32, crc_word: u32) -> Option<Self> {
        let crc = ImageCrc::new(crc_word);
        if word & 0xFFFF_0000 != MARK_TAG {
            return None;
        }
        match (word >> 8) & 0xFF {
            1 if word & 0xFF == 0 => Some(Bank1Mark::Writing),
            2 if word & 0xFF == 0 => Some(Bank1Mark::Done(crc)),
            3 if word & 0xFF == 0 => Some(Bank1Mark::Dry(crc)),
            4 => AbortWhy::ALL
                .into_iter()
                .find(|why| why.code() == word & 0xFF)
                .map(Bank1Mark::Aborted),
            _ => None,
        }
    }
}

/// A staged `.bk2`'s header, raw: its seal, format and version when it is
/// committed and ours, whatever its format. The self-update pairs a newer
/// format on these alone (ADR 0344); the new firmware's boot judges the
/// rest.
pub struct StagedHead {
    pub seal: [u8; 8],
    pub format: u16,
    pub version: Version,
}

impl StagedHead {
    pub fn read(header: &[u8; 256]) -> Option<Self> {
        let commit = usize::try_from(COMMIT_OFF).ok()?;
        let committed = header
            .get(commit..commit + 32)?
            .as_chunks::<4>()
            .0
            .iter()
            .all(|word| *word == COMMIT.to_le_bytes());
        if header[..8] != MAGIC || !committed {
            return None;
        }
        let mut seal = [0u8; 8];
        seal.copy_from_slice(&header[SEAL_OFF..SEAL_OFF + 8]);
        let mut version = [0u8; 32];
        version.copy_from_slice(&header[VERSION_OFF..VERSION_OFF + 32]);
        Some(StagedHead {
            seal,
            format: u16::from_le_bytes([header[FORMAT_OFF], header[FORMAT_OFF + 1]]),
            version: Version::from_bytes(version),
        })
    }
}
