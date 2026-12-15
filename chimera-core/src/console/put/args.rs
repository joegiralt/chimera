// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_hal::store::{Dir, FileName};
#[cfg(feature = "source-writer")]
use chimera_hal::units::Bytes;

use super::super::{Arg, Words};
use super::{
    BANK1, BANK2, BEDS, BEDS_MAX_BYTES, MAPS, OVER, PROJECTS, RESUME, SOUNDS, TUNING_MAX_BYTES,
    TUNINGS,
};
#[cfg(feature = "source-writer")]
use super::{PUT_MAX_BYTES, TAPES};
use crate::storage::{AbFile, LibId, ProjectId};
#[cfg(feature = "source-writer")]
use crate::storage::{Stem, source_name};

/// Digits only, at most `max` of them, in `radix`. Out of line: inlined
/// at each of its four calls it doubled `PutArg::parse`.
#[inline(never)]
pub(crate) fn number(w: &[u8], radix: u32, max: usize) -> Option<u32> {
    if w.is_empty() || w.len() > max {
        return None;
    }
    w.iter().try_fold(0u32, |n, &c| {
        let d = char::from(c).to_digit(radix)?;
        n.checked_mul(radix)?.checked_add(d)
    })
}

/// `<dir><letter>#######`, any case: the number. Nothing else parses: no
/// other directory, no `..`, no `//`.
pub(crate) fn numbered(p: &[u8], dir: &[u8], letter: u8) -> Option<u32> {
    let (d, name) = p.split_at_checked(dir.len())?;
    let (&first, digits) = name.split_first()?;
    if !d.eq_ignore_ascii_case(dir) || !first.eq_ignore_ascii_case(&letter) || digits.len() != 7 {
        return None;
    }
    number(digits, 10, 7)
}

/// `.A` or `.B`, any case: the letter names the pair; the unit picks the
/// side it writes.
fn pair_name(p: &[u8]) -> Option<&[u8]> {
    match p {
        [stem @ .., b'.', b'A' | b'B' | b'a' | b'b'] => Some(stem),
        _ => None,
    }
}

/// `/CHIMERA/PROJECTS/P0000014.A` (or `.B`).
fn project(p: &[u8]) -> Option<ProjectId> {
    ProjectId::new(numbered(pair_name(p)?, PROJECTS, b'P')?)
}

/// `/CHIMERA/SOUNDS/S0000012.A` (or `.B`): user and factory ids alike.
fn sound(p: &[u8]) -> Option<LibId> {
    LibId::new(numbered(pair_name(p)?, SOUNDS, b'S')?)
}

/// `/CHIMERA/TAPES/0BADF00D.SRC`, any case: the stem is the source's CRC.
#[cfg(feature = "source-writer")]
pub(crate) fn source(p: &[u8]) -> Option<Stem> {
    let (dir, name) = p.split_at_checked(TAPES.len())?;
    let (stem, ext) = name.split_at_checked(8)?;
    if !dir.eq_ignore_ascii_case(TAPES) || !ext.eq_ignore_ascii_case(b".SRC") {
        return None;
    }
    number(stem, 16, 8).map(Stem::new)
}

/// Where a `put` goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PutTo {
    /// A project's pair, saved the unit's way.
    Project(ProjectId),
    /// A library Sound's pair, the same way. `over`: an id on the card is
    /// replaced, not refused.
    Sound { id: LibId, over: bool },
    /// A TAPE source, by its stem: written once and sealed.
    #[cfg(feature = "source-writer")]
    Source(Stem),
    /// Bank 2's image, staged for `bank2 install` and the boot.
    Bank2,
    /// Bank 1's image, `/CHIMERA.BIN`, for `bank1 install` and the stock
    /// bootloader's FLASH (ADR 0344): whole, judged by the install.
    Bank1,
    /// The bench's check table, replaced whole.
    Beds,
    /// A tuning's `.SCL` or `.KBM`, replaced whole.
    Tuning(FileName),
    /// A controller map's pair, replaced by the file.
    Map(AbFile),
}

/// `/CHIMERA/MAPS/FADE3C04`, any case: the pair.
pub(crate) fn map_pair(p: &[u8]) -> Option<AbFile> {
    let (dir, stem) = p.split_at_checked(MAPS.len())?;
    let mut up = [0u8; 8];
    let up = up.get_mut(..stem.len())?;
    up.copy_from_slice(stem);
    up.make_ascii_uppercase();
    dir.eq_ignore_ascii_case(MAPS)
        .then(|| AbFile::new(Dir::Maps, up))
        .flatten()
}

/// `/CHIMERA/TUNINGS/<stem>.SCL` or `.KBM`, any 8.3 stem, any case (ADR
/// 0259).
pub(crate) fn tuning(p: &[u8]) -> Option<FileName> {
    let (dir, name) = p.split_at_checked(TUNINGS.len())?;
    if !dir.eq_ignore_ascii_case(TUNINGS) {
        return None;
    }
    let mut up = [0u8; 12];
    let up = up.get_mut(..name.len())?;
    up.copy_from_slice(name);
    up.make_ascii_uppercase();
    match up.split_at_checked(up.len().checked_sub(4)?)? {
        (stem, b".SCL") => FileName::new(Dir::Tunings, stem, b"SCL"),
        (stem, b".KBM") => FileName::new(Dir::Tunings, stem, b"KBM"),
        _ => None,
    }
}

fn put_to(p: &[u8]) -> Option<PutTo> {
    // `put` names files itself: plain 8.3, never a computer's `~` short
    // name for a long one (`rm` and `get` take those, ADR 0259).
    if p.contains(&b'~') {
        return None;
    }
    if p.eq_ignore_ascii_case(BANK2) {
        return Some(PutTo::Bank2);
    }
    if p.eq_ignore_ascii_case(BANK1) {
        return Some(PutTo::Bank1);
    }
    if p.eq_ignore_ascii_case(BEDS) {
        return Some(PutTo::Beds);
    }
    if let Some(f) = tuning(p) {
        return Some(PutTo::Tuning(f));
    }
    if let Some(f) = pair_name(p).and_then(map_pair) {
        return Some(PutTo::Map(f));
    }
    let to = project(p)
        .map(PutTo::Project)
        .or_else(|| sound(p).map(|id| PutTo::Sound { id, over: false }));
    #[cfg(feature = "source-writer")]
    let to = to.or_else(|| source(p).map(PutTo::Source));
    to
}

/// `put`'s argument: where, how many bytes and their CRC-32/ISO-HDLC, and
/// whether it asked to resume.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PutArg {
    pub to: PutTo,
    pub size: u32,
    pub crc: u32,
    pub resume: bool,
}

impl PutArg {
    /// The TAPE source whose data this asks to write, and its size: what
    /// the card makes room for first. `None` for any other file, a resumed
    /// one and one `put` refuses for its size.
    #[cfg(feature = "source-writer")]
    #[inline(always)]
    pub fn new_source(&self) -> Option<(FileName, Bytes)> {
        if let PutTo::Source(stem) = self.to
            && !self.resume
            && self.size <= PUT_MAX_BYTES
        {
            Some((source_name(stem), Bytes::new(self.size)))
        } else {
            None
        }
    }
}

impl Arg for PutArg {
    #[cfg(not(feature = "source-writer"))]
    const USAGE: &'static str = "/CHIMERA/PROJECTS/P#######.A, /CHIMERA/SOUNDS/S#######.A \
        [--over], /CHIMERA/BENCH/BEDS.CHK, /CHIMERA/TUNINGS/<stem>.SCL|KBM, /CHIMERA/MAPS/<stem>.A, or /CHIMERA/SYSTEM/BANK2.BK2, its size and CRC-32 \
        in hex";
    #[cfg(feature = "source-writer")]
    const USAGE: &'static str = "/CHIMERA/PROJECTS/P#######.A, /CHIMERA/SOUNDS/S#######.A \
        [--over], /CHIMERA/TAPES/<CRC>.SRC, /CHIMERA/BENCH/BEDS.CHK, /CHIMERA/TUNINGS/<stem>.SCL|KBM, /CHIMERA/MAPS/<stem>.A, or /CHIMERA/SYSTEM/BANK2.BK2, \
        its size and CRC-32 in hex";
    fn parse(mut words: Words<'_>) -> Option<Self> {
        let mut to = put_to(words.next()?)?;
        let size = number(words.next()?, 10, 10)?;
        if (to == PutTo::Bank2 && size > chimera_image::BANK2_LEN)
            || (to == PutTo::Bank1 && size > chimera_image::bank1::IMAGE_MAX)
            || (to == PutTo::Beds && size > BEDS_MAX_BYTES)
            || (matches!(to, PutTo::Tuning(_) | PutTo::Map(_)) && size > TUNING_MAX_BYTES)
        {
            return None;
        }
        let crc = number(words.next()?, 16, 8)?;
        let resume = match (words.next(), &mut to) {
            (None, _) => false,
            (Some(w), _) if w.eq_ignore_ascii_case(RESUME) => true,
            (Some(w), PutTo::Sound { over, .. }) if w.eq_ignore_ascii_case(OVER) => {
                *over = true;
                false
            }
            (Some(_), _) => return None,
        };
        words.next().is_none().then_some(PutArg {
            to,
            size,
            crc,
            resume,
        })
    }
}

/// `ls`'s argument: PROJECTS, `tapes`, `sounds` or `maps`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LsArg {
    Projects,
    Tapes,
    Sounds,
    Maps,
}

impl Arg for LsArg {
    const USAGE: &'static str = "tapes, sounds, maps or nothing";
    fn parse(mut words: Words<'_>) -> Option<Self> {
        let got = match words.next() {
            None => LsArg::Projects,
            Some(w) if w.eq_ignore_ascii_case(b"tapes") => LsArg::Tapes,
            Some(w) if w.eq_ignore_ascii_case(b"sounds") => LsArg::Sounds,
            Some(w) if w.eq_ignore_ascii_case(b"maps") => LsArg::Maps,
            Some(_) => return None,
        };
        words.next().is_none().then_some(got)
    }
}
