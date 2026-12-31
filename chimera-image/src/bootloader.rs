// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Which stock bootloader sits in sector 0 (ADR 0422), read off its own
//! menu title: Ixox's bootloader prints "pfm3 BootLoader " and then its
//! version literal, and the compiler lays the two out one after the other
//! (1.09 at 0x0800E760/0x0800E771, the served 1.10 at 0x0800F033/F044).
//! There is no fixed version address, and USB doesn't say. Pure: the
//! board hands in sector 0; `status` prints what this finds, and the
//! updaters judge it. Bank 2's with the self-update's lines: its words
//! are named statics in `.bank2_boot`, since a `str` literal and a
//! `write!`'s pieces are anonymous rodata that bank 1 would hold, and each
//! function has its own section so LLVM outlines none of it into bank 1
//! (ADR 0285).

use core::fmt;

use crate::crc::Crc32;

/// The bootloader's sector, 0x08000000..0x08020000.
pub const SECTOR_BASE: u32 = 0x0800_0000;
pub const SECTOR_LEN: usize = 0x2_0000;

/// The menu's title before the version.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_boot.title"))]
static TITLE: [u8; 16] = *b"pfm3 BootLoader ";
/// The line's words.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_boot.words"))]
static HEAD: [u8; 11] = *b"bootloader ";
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_boot.words"))]
static UNKNOWN: [u8; 7] = *b"unknown";
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_boot.words"))]
static CRC: [u8; 5] = *b" crc=";
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_boot.words"))]
static HEX: [u8; 16] = *b"0123456789abcdef";
/// NULs the compiler may pad the title's end with before the version.
const MAX_PAD: usize = 8;
/// "MM.mm" and its NUL, the longest version read.
const VERSION_MAX: usize = 6;

/// A version as the menu prints it: "1.09" is 1 and 9.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StockVersion {
    major: u8,
    minor: u8,
}

impl StockVersion {
    pub const fn new(major: u8, minor: u8) -> Self {
        StockVersion { major, minor }
    }

    pub const fn major(self) -> u8 {
        self.major
    }

    pub const fn minor(self) -> u8 {
        self.minor
    }

    /// "M.mm" (one or two digits before the point, two after), and
    /// nothing else.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_boot.parse"))]
    pub fn parse(text: &[u8]) -> Option<Self> {
        let point = text.iter().position(|&byte| byte == b'.')?;
        let (major, minor) = (text.get(..point)?, text.get(point + 1..)?);
        if !(1..=2).contains(&major.len()) || minor.len() != 2 {
            return None;
        }
        Some(StockVersion {
            major: digits(major)?,
            minor: digits(minor)?,
        })
    }
}

#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_boot.digits"))]
fn digits(text: &[u8]) -> Option<u8> {
    let mut value: u8 = 0;
    for &byte in text {
        if !byte.is_ascii_digit() {
            return None;
        }
        value = value * 10 + (byte - b'0');
    }
    Some(value)
}

impl StockVersion {
    /// "M.mm", as the menu prints it.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_boot.write"))]
    pub fn write(self, out: &mut dyn fmt::Write) -> fmt::Result {
        if self.major >= 10 {
            out.write_char(digit(self.major / 10))?;
        }
        out.write_char(digit(self.major % 10))?;
        out.write_char('.')?;
        out.write_char(digit(self.minor / 10 % 10))?;
        out.write_char(digit(self.minor % 10))
    }
}

fn digit(value: u8) -> char {
    char::from(b'0' + value % 10)
}

#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_boot.bytes"))]
fn bytes(text: &[u8], out: &mut dyn fmt::Write) -> fmt::Result {
    text.iter()
        .try_for_each(|&byte| out.write_char(char::from(byte)))
}

impl fmt::Display for StockVersion {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.write(out)
    }
}

/// What sector 0 holds, by its title.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bootloader {
    /// Ixox's, the version after its title.
    Stock(StockVersion),
    /// No title, or none followed by a version: an older stock bootloader
    /// ("Bootloader 1.07"), someone else's, or none.
    Unknown,
}

impl Bootloader {
    /// The first title in `sector` with a version after it.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_boot.find"))]
    pub fn find(sector: &[u8]) -> Self {
        let mut at = 0;
        while let Some(found) = find_from(sector, at) {
            let after = found + TITLE.len();
            if let Some(version) = version_at(sector, after) {
                return Bootloader::Stock(version);
            }
            at = found + 1;
        }
        Bootloader::Unknown
    }
}

/// The first `TITLE` at or after `from`.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_boot.find_from"))]
fn find_from(hay: &[u8], from: usize) -> Option<usize> {
    let last = hay.len().checked_sub(TITLE.len())?;
    let mut at = from;
    while at <= last {
        if hay.get(at..at + TITLE.len()) == Some(&TITLE[..]) {
            return Some(at);
        }
        at += 1;
    }
    None
}

/// The NUL-ended version at `at`, past the title's NUL and any padding.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_boot.version_at"))]
fn version_at(sector: &[u8], at: usize) -> Option<StockVersion> {
    let rest = sector.get(at..)?;
    let pad = rest
        .iter()
        .take(MAX_PAD)
        .take_while(|&&byte| byte == 0)
        .count();
    if pad == 0 {
        return None;
    }
    let text = rest.get(pad..)?;
    let end = text.iter().take(VERSION_MAX).position(|&byte| byte == 0)?;
    StockVersion::parse(text.get(..end)?)
}

/// CRC-32 (ISO-HDLC, as zlib) of the whole sector: which build of a
/// version, against the known files padded with 0xFF to 128 KB (the ROM
/// loader erases the sector before it writes one).
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_boot.sector_crc"))]
pub fn sector_crc(sector: &[u8]) -> u32 {
    let mut crc = Crc32::new();
    crc.update(sector);
    crc.finish()
}

/// `status`'s line: `bootloader 1.10 crc=1a2b3c4d`, or `bootloader
/// unknown crc=…`. The word after `bootloader` is the version or
/// `unknown`; more `key=value` words may follow it later.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_boot.write_line"))]
pub fn write_line(found: Bootloader, crc: u32, out: &mut dyn fmt::Write) -> fmt::Result {
    bytes(&HEAD, out)?;
    match found {
        Bootloader::Stock(version) => version.write(out)?,
        Bootloader::Unknown => bytes(&UNKNOWN, out)?,
    }
    bytes(&CRC, out)?;
    for byte in crc.to_be_bytes() {
        for nibble in [byte >> 4_u8, byte & 0xF_u8] {
            let digit = HEX.get(usize::from(nibble)).copied().unwrap_or(b'?');
            out.write_char(char::from(digit))?;
        }
    }
    out.write_char('\n')
}
