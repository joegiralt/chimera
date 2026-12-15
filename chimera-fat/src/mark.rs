// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The sweep mark (ADR 0094), `/CHIMERA/SWEEP.MRK`: one block, `CLEAN`
//! or not. A change that writes turns a clean mark `DIRTY` before its
//! first write and `CLEAN` after its last (`FatStore`); a mark written in
//! place changes no FAT value or entry, so it can strand nothing itself.

use crate::blocks::{BLOCK, Blocks, FsError};
use crate::fs::Fs;
use chimera_hal::store::{DOUBT_HALT, Dir, FileName, Mark, Strike};

/// The mark's block when clean.
pub const CLEAN: [u8; BLOCK] = {
    const TEXT: &[u8] = b"CHIMERA SWEEP MARK: CLEAN. ANY OTHER BLOCK OWES A LOST-CLUSTER SWEEP.\n";
    let mut b = [0; BLOCK];
    let mut i = 0;
    while i < BLOCK {
        b[i] = if i < TEXT.len() {
            TEXT[i]
        } else {
            0x5A ^ (i as u8)
        };
        i += 1;
    }
    b
};

/// The mark's block when dirty: `CLEAN`'s complement, different in every
/// byte, so a write of it torn anywhere, or noise, never reads clean.
pub const DIRTY: [u8; BLOCK] = moved(0);

/// What an asked sweep's mark moves the first byte by, over its count.
const ASKED: u8 = 0x10;
/// And an unfinished one's.
const UNFINISHED: u8 = 0x20;

/// `DIRTY` with its first byte moved by `by`: a mark that says more, still
/// different from `CLEAN` in every byte. A torn write of one reads plain
/// dirty: a shorter streak, one more sweep. Out of line, so the firmware
/// works it out from `CLEAN` and holds no second block.
#[inline(never)]
const fn moved(by: u8) -> [u8; BLOCK] {
    let mut b = [0; BLOCK];
    let mut i = 0;
    while i < BLOCK {
        b[i] = !CLEAN[i];
        i += 1;
    }
    b[0] ^= by;
    b
}

/// `DIRTY`, for a write.
pub(crate) fn dirty() -> [u8; BLOCK] {
    moved(0)
}

/// The mark after `n` doubting boots in a row.
pub const fn doubted(n: u8) -> [u8; BLOCK] {
    moved(n)
}

/// An asked sweep, carrying `n` (0..=`DOUBT_HALT`) doubting boots.
pub const fn asked(n: u8) -> [u8; BLOCK] {
    moved(ASKED | n)
}

/// The card is more than a boot's sweep can walk.
pub const fn unfinished() -> [u8; BLOCK] {
    moved(UNFINISHED)
}

/// What a block holds: `CLEAN`, or `DIRTY` and what its first byte says.
/// Any other block is dirty.
fn parse(b: &[u8; BLOCK]) -> Mark {
    if *b == CLEAN {
        return Mark::Clean;
    }
    let by = b[0] ^ !CLEAN[0];
    if *b != moved(by) {
        return Mark::Dirty;
    }
    match by {
        1..=DOUBT_HALT => Mark::Doubted(by),
        ASKED..=ASKED_HALT => Mark::Asked(by - ASKED),
        UNFINISHED => Mark::Unfinished,
        _ => Mark::Dirty,
    }
}

/// An asked mark with the most it carries.
const ASKED_HALT: u8 = ASKED | DOUBT_HALT;
const _: () = assert!(
    DOUBT_HALT < ASKED && ASKED_HALT < UNFINISHED,
    "what a mark's first byte says overlaps"
);

pub fn name() -> FileName {
    FileName::new(Dir::Chimera, b"SWEEP", b"MRK").expect("an 8.3 name")
}

/// The mark, and its block if the file is one block long.
pub(crate) fn read<B: Blocks>(
    fs: &mut Fs<'_, B>,
) -> Result<(Mark, Option<u32>), FsError<B::Error>> {
    if !fs.has_dir(Dir::Chimera)? {
        return Ok((Mark::Unused, None));
    }
    let at = match fs.one_block(name()) {
        Ok(Some(at)) => at,
        Ok(None) | Err(FsError::Corrupt) => return Ok((Mark::Dirty, None)),
        Err(FsError::NotFound) => return Ok((Mark::Missing, None)),
        Err(e) => return Err(e),
    };
    let mut b = [0; BLOCK];
    fs.blocks().read(at, &mut b).map_err(FsError::Dev)?;
    Ok((parse(&b), Some(at)))
}

/// What `put` does where the mark has no block of its own.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Absent {
    Make,
    Leave,
}

impl Absent {
    /// Only a `Missing` mark is made: one of another length stays.
    fn of(seen: Mark) -> Self {
        if seen == Mark::Missing {
            Absent::Make
        } else {
            Absent::Leave
        }
    }
}

/// The mark as `to`, where `seen` found it; `absent` says what to do
/// without one. Returns the mark as it is now: `to`, or as seen where there
/// was none to write.
#[inline(never)]
fn put<B: Blocks>(
    fs: &mut Fs<'_, B>,
    seen: (Mark, Option<u32>),
    to: Mark,
    absent: Absent,
) -> Result<Mark, FsError<B::Error>> {
    let block = match to {
        Mark::Clean => CLEAN,
        Mark::Doubted(n) => moved(n),
        Mark::Asked(n) => moved(ASKED | n),
        Mark::Unfinished => moved(UNFINISHED),
        Mark::Dirty | Mark::Missing | Mark::Unused => moved(0),
    };
    match seen {
        (_, Some(at)) => fs.blocks().write(at, &block).map_err(FsError::Dev)?,
        (_, None) if absent == Absent::Make => _ = fs.write(name(), &mut |w| w.put(&block))?,
        (m, None) => return Ok(m),
    }
    Ok(to)
}

/// A sweep that ran without a doubt but left work: a doubt count back to
/// plain `DIRTY`, in place. Any other mark is as it should be.
pub(crate) fn unsettled<B: Blocks>(fs: &mut Fs<'_, B>) -> Result<(), FsError<B::Error>> {
    let seen = read(fs)?;
    if let Mark::Doubted(_) | Mark::Asked(_) = seen.0 {
        put(fs, seen, Mark::Dirty, Absent::Leave)?;
    }
    Ok(())
}

/// After a sweep's doubt: the mark as `strike` says, returned as it is now.
/// In place, so a missing mark, one of another length or one whose chain
/// doesn't hold it stays as it was (the boot goes on sweeping). But
/// `GiveUp` makes a missing one: a card too big to walk is in no doubt, and
/// a save allocates on it just the same.
pub(crate) fn doubt<B: Blocks>(
    fs: &mut Fs<'_, B>,
    strike: Strike,
) -> Result<Mark, FsError<B::Error>> {
    let seen = read(fs)?;
    let to = match (strike, seen.0) {
        (_, Mark::Unused) => return Ok(seen.0),
        (Strike::GiveUp, _) => Mark::Unfinished,
        (Strike::PutBack, Mark::Asked(0)) => Mark::Dirty,
        (Strike::PutBack, Mark::Asked(n)) => Mark::Doubted(n),
        (Strike::PutBack, m) => return Ok(m),
        (Strike::Count, Mark::Doubted(n) | Mark::Asked(n)) => {
            Mark::Doubted((n + 1).min(DOUBT_HALT))
        }
        (Strike::Count, _) => Mark::Doubted(1),
    };
    let absent = match strike {
        Strike::GiveUp => Absent::of(seen.0),
        Strike::Count | Strike::PutBack => Absent::Leave,
    };
    put(fs, seen, to, absent)
}

/// The mark `Asked`, keeping its doubt count; made if it is missing.
pub(crate) fn request<B: Blocks>(fs: &mut Fs<'_, B>) -> Result<Mark, FsError<B::Error>> {
    let seen = read(fs)?;
    let n = match seen.0 {
        Mark::Unused => return Ok(seen.0),
        Mark::Doubted(n) | Mark::Asked(n) => n,
        Mark::Clean | Mark::Dirty | Mark::Missing | Mark::Unfinished => 0,
    };
    put(fs, seen, Mark::Asked(n), Absent::of(seen.0))
}

/// The mark clean, after a settled sweep: in place, or made (a settled
/// sweep found every chain whole, the mark's old one included). No
/// `/CHIMERA`: nothing to mark, `false`.
pub(crate) fn clear<B: Blocks>(fs: &mut Fs<'_, B>) -> Result<bool, FsError<B::Error>> {
    match read(fs)? {
        (Mark::Unused, _) => Ok(false),
        (Mark::Clean, _) => Ok(true),
        seen => put(fs, seen, Mark::Clean, Absent::Make).map(|_| true),
    }
}
