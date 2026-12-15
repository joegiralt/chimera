// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! `ls` and `put`: files onto a card that can't leave the unit.
//! `put` takes a whole project file and saves it the way the unit saves
//! (ADR 0045): to the side a load doesn't keep, with the next generation
//! and its own CRC, so the old side stays loadable until the new one is
//! whole. A side a failed `put` wrote is deleted, so the list shows the
//! pair as it was. Every card operation runs under what is left of
//! `PUT_DEADLINE_MS`.
//!
//! A library Sound goes the same way, its own kind's check in place of
//! the project's; an id already on the card refuses unless `--over`.
//!
//! With `source-writer`, `put` also takes a TAPE source (ADR 0106): in
//! 256 KiB chunks, each checked and under its own deadline, written once,
//! read back and sealed. A file already sealed answers `OK PRESENT`.
//!
//! The bench's check table goes to `/CHIMERA/BENCH/BEDS.CHK`, a whole file
//! of at most 9 KiB, the old one replaced.
//!
//! A tuning goes to `/CHIMERA/TUNINGS/<stem>.SCL` or `.KBM` (ADR 0240,
//! 0259), a whole file of at most 4 KiB, the old one replaced; a scale
//! drops its old map. The Parts on Scala files read theirs again.
//!
//! A controller map goes to `/CHIMERA/MAPS/<stem>.A` or `.B` (ADR 0226,
//! 0255), a whole file of at most 4 KiB: to the side a load does not take,
//! whichever the host names, read back as a map whose name makes the stem,
//! then the live side deleted, so the map put is the one that loads. A put
//! that fails leaves the live side as it was. The UI reads its layers
//! again.
//!
//! Bank 2's image goes to `/CHIMERA/SYSTEM/BANK2.BK2`, the old one deleted
//! first, then read back and judged against this build's seal (ADR 0137):
//! one sealed for another build stays (`OK staged: needs firmware <v>`),
//! anything else is deleted.

use core::fmt::{self, Write};

use chimera_hal::Ms;
#[cfg(feature = "source-writer")]
use chimera_hal::store::CHUNK;
use chimera_hal::store::{Dir, FileName, Files, StoreError};

use super::{CardImage, Out, STAGED, Stalled, sound_file::exists};
use crate::bank2::{Seal, Version};
use crate::project::{PartCheck, ProjectCheck, project_file};
#[cfg(feature = "source-writer")]
use crate::storage::SourceCheck;
use crate::storage::{
    Card, Crc32, FileError, FileKind, ProjectId, Side, check_frame, library_file, write_target,
};
use crate::stream::bench::MAX_BED_CHUNKS;
use crate::stream::layout::FRAMED_CHUNK_BYTES;

mod args;
mod fail;
mod incoming;
mod session;

pub(super) use args::number;
#[cfg(feature = "source-writer")]
pub(super) use args::source;
pub use args::{LsArg, PutArg, PutTo};
pub(super) use args::{map_pair, numbered, tuning};
pub use fail::PutFail;
#[cfg(feature = "source-writer")]
use session::source_session;
use session::{judge, judge_pair, map_judge, save, session, whole_session};

/// The largest file `put` takes: a project is about 130 KB.
pub const PUT_MAX_BYTES: u32 = 1 << 20;
/// The whole `put`, from its line to its answer, card work included: a
/// 1 MB bank-2 image at 16 KiB/s is 64 s.
pub const PUT_DEADLINE_MS: u32 = 120_000;
/// A source's chunk, from the last one's end to its ACK, and the source's
/// read back and seal after: each its own deadline (ADR 0106).
pub const PUT_CHUNK_DEADLINE_MS: u32 = 30_000;
/// Each 512-byte block of data must arrive within this of the last.
pub const PUT_STALL_MS: u32 = 500;
/// Base64 characters a data line holds at most: 48 bytes.
pub const PUT_LINE: usize = 64;
/// The line that ends a transfer early.
pub const ABORT: &[u8] = b"abort";
/// What the unit says once it will take the data.
pub const READY: &str = "READY\n";
/// A source's data comes in chunks of this many bytes (the last may be
/// shorter), each ended by `end <crc32>` and answered `ACK <bytes so far>`.
#[cfg(feature = "source-writer")]
pub const PUT_CHUNK_BYTES: u32 = 256 * 1024;
/// The word that asks to resume a source: reserved for TRON, refused.
pub const RESUME: &[u8] = b"resume";
/// The word that lets a Sound `put` replace an id on the card.
pub const OVER: &[u8] = b"--over";
/// Kept back from the write for judging the pair, or deleting the side,
/// after it.
const VERIFY_MS: u32 = 3_000;
/// The data stops this long before the write's own cap, so the write ends
/// as `put` decides, its chain linked or freed, never cut by the card's.
const SD_MARGIN_MS: u32 = 1_000;
/// After a failure the rest of the host's data is read and dropped until it
/// goes quiet this long, or for `DRAIN_MS` at most, before the `ERR`.
const QUIET_MS: u32 = 100;
const DRAIN_MS: u32 = 5_000;
/// A header and a trailer: the smallest Chimera file.
const MIN_FILE: u32 = 32;
const DECODED: usize = PUT_LINE / 4 * 3;
const PROJECTS: &[u8] = b"/CHIMERA/PROJECTS/";
pub(super) const SOUNDS: &[u8] = b"/CHIMERA/SOUNDS/";
#[cfg(feature = "source-writer")]
const TAPES: &[u8] = b"/CHIMERA/TAPES/";
const BANK2: &[u8] = b"/CHIMERA/SYSTEM/BANK2.BK2";
const BANK1: &[u8] = b"/CHIMERA.BIN";
const BEDS: &[u8] = b"/CHIMERA/BENCH/BEDS.CHK";
const TUNINGS: &[u8] = b"/CHIMERA/TUNINGS/";
pub(super) const MAPS: &[u8] = b"/CHIMERA/MAPS/";
/// A tuning file: what the UI reads (`ui::file_buf::FILE_MAX`).
pub const TUNING_MAX_BYTES: u32 = crate::ui::file_buf::FILE_MAX as u32;
/// The bench's check table: 8 beds of `MAX_BED_CHUNKS` CRCs fit.
pub const BEDS_MAX_BYTES: u32 = 9 * 1024;
const BEDS_FILE: FileName = match FileName::new(Dir::Bench, b"BEDS", b"CHK") {
    Some(f) => f,
    None => panic!("an 8.3 name"),
};
// A bed `put` takes is a source under `PUT_MAX_BYTES`: its table has room.
const _: () = assert!(PUT_MAX_BYTES / FRAMED_CHUNK_BYTES.get() < MAX_BED_CHUNKS as u32);
const _: () = assert!(5 + 8 * (6 + 4 * MAX_BED_CHUNKS) <= BEDS_MAX_BYTES as usize);
#[cfg(feature = "source-writer")]
const _: () = assert!(PUT_CHUNK_BYTES.is_multiple_of(CHUNK as u32));
// The sweep's cap counts on it (ADR 0094).
const _: () = assert!(PUT_MAX_BYTES <= chimera_hal::store::MAX_CHAIN_BYTES);

const _: () = assert!(PUT_LINE.is_multiple_of(4));
const _: () = assert!(PUT_LINE <= super::MAX_LINE);

/// The one deadline, `PUT_DEADLINE_MS` from its start, on the host link's
/// clock.
#[derive(Clone, Copy)]
struct Due(Ms);

impl Due {
    /// The whole `put`'s: `PUT_DEADLINE_MS` from now.
    fn whole(now: Ms) -> Self {
        Due(now)
    }

    /// A source chunk's, or its read back's: `PUT_CHUNK_DEADLINE_MS` from
    /// now, as a whole put's started that much earlier (no field to carry).
    #[cfg(feature = "source-writer")]
    fn chunk(now: Ms) -> Self {
        Due(Ms(now
            .0
            .wrapping_sub(PUT_DEADLINE_MS - PUT_CHUNK_DEADLINE_MS)))
    }

    fn left_ms(self, port: &impl Out) -> u32 {
        PUT_DEADLINE_MS.saturating_sub(port.now().since(self.0))
    }

    /// Caps the card operations from now at what is left less `reserve_ms`:
    /// `Timeout` if nothing is.
    fn arm<F: Files>(self, files: &mut F, port: &impl Out, reserve_ms: u32) -> Result<(), PutFail> {
        match self.left_ms(port).saturating_sub(reserve_ms) {
            0 => Err(PutFail::Timeout),
            left => {
                files.cap(Some(left));
                Ok(())
            }
        }
    }
}

/// How a `put` ended well.
enum Done {
    Saved,
    /// The source was on the card, sealed and whole: no data taken.
    #[cfg(feature = "source-writer")]
    Present,
    /// A bank-2 image sealed for another build: kept for its firmware.
    Stale(Version),
}

/// `put`'s whole answer: `READY` once its directory is made, then `OK`, or
/// `ERR put: <why>` with the pair loading as before; for a source already
/// on the card, `OK PRESENT` in place of `READY`.
/// `open`: the project the UI holds, which `put` never writes under it;
/// `seal`: this build's, which a bank-2 image is judged against.
/// Out of line, like `save`: 460 B smaller under fat LTO, measured.
#[inline(never)]
pub fn put<F: Files, P: Out>(
    arg: PutArg,
    open: Option<ProjectId>,
    seal: Option<Seal>,
    files: &mut F,
    port: &mut P,
) -> Result<(), Stalled> {
    let due = Due::whole(port.now());
    let r = transfer(arg, open, seal, files, port, due);
    files.cap(None);
    port.fresh();
    let mut t = super::Text(port);
    match r {
        Ok(Done::Saved) => t.write_str("OK\n"),
        #[cfg(feature = "source-writer")]
        Ok(Done::Present) => t.write_str("OK PRESENT\n"),
        Ok(Done::Stale(v)) => writeln!(t, "OK staged: needs firmware {}", v.as_str()),
        Err(e) => writeln!(t, "ERR put: {}", e.message()),
    }
    .map_err(|fmt::Error| Stalled)
}

fn transfer<F: Files, P: Out>(
    arg: PutArg,
    open: Option<ProjectId>,
    seal: Option<Seal>,
    files: &mut F,
    port: &mut P,
    due: Due,
) -> Result<Done, PutFail> {
    if arg.resume {
        return Err(PutFail::NoResume);
    }
    if arg.size > PUT_MAX_BYTES {
        return Err(PutFail::TooBig);
    }
    // A Scala file is text, a map a few lines: no Chimera header.
    if arg.size < MIN_FILE && !matches!(arg.to, PutTo::Tuning(_)) {
        return Err(PutFail::File(FileError::Truncated));
    }
    match arg.to {
        PutTo::Project(id) => {
            if open == Some(id) {
                return Err(PutFail::ProjectOpen);
            }
            due.arm(files, port, 0)?;
            Card::new()
                .run(files, |s, r| {
                    session(s, r, Dir::Projects, port, due, |s, port| {
                        let mut src = Incoming::new(arg, port, due);
                        save::<_, _, ProjectCheck>(s, r, project_file(id), &mut src, |s, g| {
                            judge(s, r, id, g)
                        })
                    })
                })
                .and_then(|o| o.result)
                .map(|()| Done::Saved)
        }
        PutTo::Sound { id, over } => {
            due.arm(files, port, 0)?;
            let file = library_file(id);
            Card::new()
                .run(files, |s, r| {
                    if !over && exists(s, r, file)? {
                        return Err(PutFail::Exists);
                    }
                    session(s, r, Dir::Sounds, port, due, |s, port| {
                        let mut src = Incoming::new(arg, port, due);
                        save::<_, _, PartCheck>(s, r, file, &mut src, |s, g| {
                            judge_pair::<_, PartCheck>(s, r, file, g)
                        })
                    })
                })
                .and_then(|o| o.result)
                .map(|()| Done::Saved)
        }
        #[cfg(feature = "source-writer")]
        PutTo::Source(stem) => {
            let check = SourceCheck::new(stem, arg.size).map_err(PutFail::Source)?;
            due.arm(files, port, 0)?;
            Card::new()
                .run(files, |s, r| {
                    source_session(s, r, stem, check, arg, port, due)
                })
                .and_then(|o| o.result)
        }
        PutTo::Bank2 => {
            let seal = seal.ok_or(PutFail::Unsealed)?;
            due.arm(files, port, 0)?;
            Card::new()
                .run(files, |s, r| {
                    whole_session(s, r, Dir::System, STAGED, arg, port, due, |s, r, port| {
                        // The read back, 1 MB of card: a whole put's deadline of its own.
                        Due::whole(port.now()).arm(s, port, 0)?;
                        match chimera_image::judge(&mut CardImage::new(s, r.volume()), &seal) {
                            chimera_image::Verdict::Good(_) => Ok(Done::Saved),
                            chimera_image::Verdict::Stale { have } => Ok(Done::Stale(have)),
                            _ => Err(PutFail::NotBank2),
                        }
                    })
                })
                .and_then(|o| o.result)
        }
        // Bank 1's image is judged by `bank1 install`, not here (ADR 0344).
        PutTo::Beds | PutTo::Tuning(_) | PutTo::Map(_) | PutTo::Bank1 => {
            let dir = match arg.to {
                PutTo::Tuning(_) => Dir::Tunings,
                PutTo::Map(_) => Dir::Maps,
                PutTo::Bank1 => Dir::Root,
                _ => Dir::Bench,
            };
            due.arm(files, port, 0)?;
            Card::new()
                .run(files, |s, r| {
                    let file = match arg.to {
                        PutTo::Tuning(f) => f,
                        // Never the live side: it goes once this one is
                        // whole and judged.
                        PutTo::Map(f) => {
                            let st =
                                |s: &mut F, sd| check_frame(s, r, f.side(sd), FileKind::Controller);
                            let (a, b) = (st(s, Side::A)?, st(s, Side::B)?);
                            f.side(write_target(a, b).map_err(PutFail::File)?.0)
                        }
                        PutTo::Bank1 => chimera_hal::store::BANK1_IMAGE,
                        _ => BEDS_FILE,
                    };
                    whole_session(s, r, dir, file, arg, port, due, |s, r, _| {
                        if dir == Dir::Tunings {
                            // A new scale drops its slot's old map: else it
                            // stays applied unseen (`put` the map after).
                            if file.ext() == b"SCL"
                                && let Some(kbm) = FileName::new(dir, file.stem(), b"KBM")
                            {
                                match s.delete(r.volume(), kbm) {
                                    Ok(()) | Err(StoreError::NotFound) => {}
                                    Err(e) => return Err(e.into()),
                                }
                            }
                            crate::tuning::file_put();
                        }
                        if dir == Dir::Maps {
                            map_judge(s, r, file)?;
                        }
                        Ok(Done::Saved)
                    })
                })
                .and_then(|o| o.result)
        }
    }
}

/// The chunk being read: its bytes' CRC so far, and where it ends.
#[cfg(feature = "source-writer")]
struct Chunk {
    crc: Crc32,
    end: u32,
}

/// The host's data: base64 lines, decoded a line at a time, the stall
/// measured from the last whole block handed on.
struct Incoming<'p, P: Out> {
    port: &'p mut P,
    /// The whole put's, or with chunks the chunk's.
    due: Due,
    /// Kept back from `due` for the card work after the data.
    reserve_ms: u32,
    /// A source's chunk; `None` for a project, which has none.
    #[cfg(feature = "source-writer")]
    chunk: Option<Chunk>,
    size: u32,
    crc: u32,
    line: [u8; PUT_LINE],
    out: [u8; DECODED],
    at: usize,
    len: usize,
    /// Bytes handed out, and their CRC.
    got: u32,
    all: Crc32,
    last_block: Ms,
}

impl<'p, P: Out> Incoming<'p, P> {
    /// The chunk's `end <crc32>` line, checked, then `ACK <bytes so far>`;
    /// the next chunk's deadline starts.
    #[cfg(feature = "source-writer")]
    fn close_chunk(&mut self, end: u32) -> Result<(), PutFail> {
        let n = self.read_line()?;
        let said = self
            .line
            .get(..n)
            .and_then(|l| l.strip_prefix(b"end "))
            .and_then(|h| number(h, 16, 8))
            .ok_or(PutFail::BadData)?;
        let c = self.chunk.as_mut().ok_or(PutFail::Chunk)?;
        if c.crc.finish() != said {
            return Err(PutFail::Chunk);
        }
        *c = Chunk::after(end, self.size);
        self.port.fresh();
        writeln!(super::Text(&mut *self.port), "ACK {end}")
            .map_err(|fmt::Error| PutFail::Stalled)?;
        self.due = Due::chunk(self.port.now());
        Ok(())
    }
}

/// A name as the card shows it: `STEM.EXT`, or `STEM`.
struct Shown(FileName);

impl fmt::Display for Shown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = |b| core::str::from_utf8(b).unwrap_or("?");
        f.write_str(text(self.0.stem()))?;
        match self.0.ext() {
            [] => Ok(()),
            ext => write!(f, ".{}", text(ext)),
        }
    }
}

/// `ls`'s whole answer: one `NAME size` line a file in PROJECTS (or
/// TAPES), then `OK`, or `ERR ls: <why>`. A write that stalls ends the
/// listing's text, not the card operation.
#[inline(never)]
pub fn ls<F: Files>(arg: LsArg, f: &mut F, out: &mut impl Out) -> Result<(), Stalled> {
    let dir = match arg {
        LsArg::Projects => Dir::Projects,
        LsArg::Tapes => Dir::Tapes,
        LsArg::Sounds => Dir::Sounds,
        LsArg::Maps => Dir::Maps,
    };
    let mut t = super::Text(out);
    let mut wrote = Ok(());
    let listed = f.mount().and_then(|vol| {
        t.0.fresh();
        f.list(vol, dir, &mut |name, len| {
            if wrote.is_ok() {
                wrote = writeln!(t, "{} {len}", Shown(name));
            }
        })
    });
    match listed {
        Ok(()) => wrote.and_then(|()| t.write_str("OK\n")),
        Err(e) => writeln!(t, "ERR ls: {}", e.message()),
    }
    .map_err(|fmt::Error| Stalled)
}
