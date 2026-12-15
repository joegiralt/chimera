// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! TAPE's source files (ADR 0087, ADR 0093): `/CHIMERA/TAPES/<CRC>.SRC`,
//! a framed file of kind `Source` holding a `SourceHead`, a `ZoneSet`'s
//! `SourceZones`, then the packed 12-bit samples in `SourceData` records.
//! The host writes one (`write_source`, `write_zone_set`, feature
//! `source-writer`), reads it back, and seals it read-only. The unit takes
//! one only through `put` (ADR 0106): `SourceCheck` judges it as it
//! streams, `source_target` and `verify_and_seal` around the write.

use core::ops::ControlFlow;

use chimera_hal::store::{Dir, ReadSink, Store, StoreError};
use chimera_hal::units::Bytes;

use super::{SourceRef, Stem};
use crate::dsp::tape_engine::read::{DESC_LEN, MAX_ZONES, ZONE_LAYOUT_LEN};

use super::Crc32;
use super::card::Ready;
use super::file::{LoadError, Scan, scan};
use super::frame::{Event, FileError, FileKind, Framer, HEADER_LEN, RECORD_HEAD_LEN};
use super::record::{ReadTag, RecordTag};

mod changes;
mod check;
mod layout;
mod records;
#[cfg(feature = "source-writer")]
mod write;

#[cfg(feature = "source-writer")]
use super::{SaveError, frame, record};
pub use changes::{source_changed, source_changes};
pub use check::PutRefusal;
pub use layout::{
    SourceHead, WholeShape, Zone, data_offset, held_for_file_len, held_len, held_len_zoned,
    listed_zones, source_crc, source_file, source_file_min_len, source_name, write_descriptor,
    zone_set_crc,
};
use records::{Bad, Expect, Step};
#[cfg(feature = "source-writer")]
pub use write::{Wrote, source_target, verify_and_seal, write_source, write_zone_set};

/// A `SourceHead` record's payload.
pub const SOURCE_HEAD_LEN: usize = 34;
/// The most packed bytes one `SourceData` record carries: 168 pairs.
pub const SOURCE_DATA_MAX: usize = 504;
/// One zone in a `SourceZones` record: its layout, then `root` 2 and
/// `period` 4.
pub const ZONE_LEN: usize = ZONE_LAYOUT_LEN + 6;
const MAX_ZONE_COUNT: usize = MAX_ZONES as usize;
const _: () = assert!(ZONE_LEN * MAX_ZONE_COUNT <= super::MAX_RECORD_LEN);

/// A `ZoneSet`'s zones, as its `SourceZones` record (0x0019) holds them:
/// 1 to `MAX_ZONES`, end to end from frame 0, each at least
/// `MIN_SOURCE_FRAMES` (a source a model could play alone), their keys
/// MIDI notes rising, so a note finds one zone. Only `new` makes one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceZones {
    /// Past `n`, `Zone::default()`.
    zones: [Zone; MAX_ZONE_COUNT],
    n: u8,
}

/// A head with the layout its shape needs, that TAPE can play: a
/// `ZoneSet` with the zones it counts, covering its frames; a `Plain` or
/// `Transwave` with none. At least `MIN_SOURCE_FRAMES`, a descriptor
/// `SourceView` takes, and a `held` that fits `usize`. Only `whole` and
/// `zoned` make one, so a head never meets a layout it doesn't describe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceLayout {
    head: SourceHead,
    zones: Option<SourceZones>,
}

/// Card rows listed; past this many files the rest don't show.
pub const MAX_TAPES: usize = 64;

/// `/CHIMERA/TAPES` as listed: each `.SRC` stem and size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TapeList {
    files: [(Stem, u32); MAX_TAPES],
    n: u8,
}

impl TapeList {
    pub const EMPTY: TapeList = TapeList {
        files: [(Stem::new(0), 0); MAX_TAPES],
        n: 0,
    };

    #[optimize(size)]
    pub fn files(&self) -> &[(Stem, u32)] {
        &self.files[..self.n as usize]
    }

    /// One directory read; no file is opened. No `TAPES` is an empty list.
    #[optimize(size)]
    pub fn list(s: &mut dyn Store, r: &Ready) -> Result<TapeList, StoreError> {
        let mut l = TapeList::EMPTY;
        let listed = s.list(r.volume(), Dir::Tapes, &mut |f, size| {
            let stem = core::str::from_utf8(f.stem()).ok();
            let stem = stem.filter(|t| t.len() == 8 && f.ext() == b"SRC");
            if let Some(crc) = stem.and_then(|t| u32::from_str_radix(t, 16).ok())
                && (l.n as usize) < MAX_TAPES
            {
                l.files[l.n as usize] = (Stem::new(crc), size);
                l.n += 1;
            }
        });
        match listed {
            Ok(()) | Err(StoreError::NotFound) => Ok(l),
            Err(e) => Err(e),
        }
    }
}

/// A source file's records as they stream: each checked as it comes, the
/// samples hashed and, with `out` (`held`, lent each call), written where
/// `held` keeps them.
struct Records {
    expect: Expect,
    step: Step,
    crc: Crc32,
    /// Sample bytes so far.
    len: usize,
}

/// One read of the file `expect` names: its head must name it, and with
/// any zones be a layout TAPE can play; the samples must be exactly its
/// frames and hash to its CRC. With `out`, `held` lands in it as it
/// streams; the caller trusts `out` only on `Ok`. Returns the layout as
/// stored.
#[optimize(size)]
fn read_source<S: Store>(
    s: &mut S,
    r: &Ready,
    expect: Expect,
    mut out: Option<&mut [u8]>,
) -> Result<SourceLayout, SourceReadError> {
    let mut rec = Records::new(expect);
    let mut room = false;
    let mut on = |e: Event<'_>| match e {
        Event::Header(_) | Event::Record(ReadTag::Unknown(_), _) => Ok(()),
        Event::Record(ReadTag::Known(t), p) => rec.record(t, p, out.as_deref_mut()).map_err(|b| {
            room |= b == Bad::Room;
            b.file()
        }),
    };
    let load = |e| Err(SourceReadError::Load(e));
    match scan(s, r, expect.file(), Some(FileKind::Source), &mut on) {
        // Out of room only if the file is whole: a torn one is torn.
        Ok(Scan::Failed { err, .. }) if room && !err.is_torn() => {
            return Err(SourceReadError::NoRoom);
        }
        Ok(Scan::Passed { .. }) => {}
        Ok(Scan::Failed { err, .. }) => return load(LoadError::File(err)),
        Err(StoreError::NotFound) => return load(LoadError::Missing),
        // A broken or short chain: what a cut can leave.
        Err(StoreError::Corrupt) => return load(LoadError::File(FileError::Truncated)),
        Err(e) => return load(LoadError::Store(e)),
    }
    rec.end(out)
        .map_err(|b| SourceReadError::Load(LoadError::File(b.file())))
}

/// A read back with no `out`, which has no room to run out of.
#[cfg(feature = "source-writer")]
#[optimize(size)]
fn read_back<S: Store>(s: &mut S, r: &Ready, e: Expect) -> Result<SourceLayout, LoadError> {
    read_source(s, r, e, None).map_err(|e| match e {
        SourceReadError::Load(e) => e,
        SourceReadError::NoRoom => LoadError::File(FileError::Bounds),
    })
}

/// Why `read_source_into` read no source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceReadError {
    /// A whole file whose `held` is more than `out`: it didn't fit.
    NoRoom,
    /// Missing, damaged, another ref's, or a card fault.
    Load(LoadError),
}

impl From<LoadError> for SourceReadError {
    #[optimize(size)]
    fn from(e: LoadError) -> Self {
        SourceReadError::Load(e)
    }
}

impl From<StoreError> for SourceReadError {
    #[optimize(size)]
    fn from(e: StoreError) -> Self {
        SourceReadError::Load(LoadError::Store(e))
    }
}

/// A card fault ends a load's reads; a source that didn't fit is no fault.
impl super::card::CardFault for SourceReadError {
    #[optimize(size)]
    fn store_error(&self) -> Option<StoreError> {
        match self {
            SourceReadError::Load(e) => e.store_error(),
            SourceReadError::NoRoom => None,
        }
    }
}

/// Source `sref` into `out` as the arena holds it: the descriptor, a
/// `ZoneSet`'s layout, then the packed samples. Returns the bytes written,
/// the layout's `held_len`; `NoRoom` if `out` is shorter. A head
/// that names another ref, a short or damaged file, or a missing one is an
/// error, and `out` holds nothing to trust: the source reads as missing,
/// never as other audio.
///
/// The FAT driver copies each block out of its own buffer, so `out` (the
/// arena, in cached AXI) takes CPU writes only: no D-cache upkeep.
#[optimize(size)]
pub fn read_source_into<S: Store>(
    s: &mut S,
    r: &Ready,
    sref: SourceRef,
    out: &mut [u8],
) -> Result<usize, SourceReadError> {
    read_source(s, r, Expect::Ref(sref), Some(out)).map(|l| l.held_len())
}

/// A whole `Plain` file of `r`'s packed bytes: where its first
/// `SourceData` record starts, and how many sample bytes there are.
#[optimize(size)]
fn plain_data(r: SourceRef) -> Option<(u32, u32)> {
    let off = HEADER_LEN + RECORD_HEAD_LEN + SOURCE_HEAD_LEN;
    let len = u32::try_from(held_len(r)? - DESC_LEN).ok()?;
    Some((off as u32, len))
}

/// Takes the samples of `SourceData` records from a record's start, the
/// first `skip` bytes of the first one dropped, into `out`: each record's
/// tag and length checked (a full record but the last), never its
/// samples. A streamed load trusts the seal (Review Focus 2).
struct HeadSink<'a> {
    out: &'a mut [u8],
    got: usize,
    skip: usize,
    /// Sample bytes left in the file from the record being read.
    left: u32,
    head: [u8; RECORD_HEAD_LEN],
    /// Head bytes seen of the record being read, then its samples left.
    at_head: usize,
    body: usize,
    bad: bool,
}

impl ReadSink for HeadSink<'_> {
    #[optimize(size)]
    fn begin(&mut self, _len: u32) -> ControlFlow<()> {
        ControlFlow::Continue(())
    }

    #[optimize(size)]
    fn chunk(&mut self, mut bytes: &[u8]) -> ControlFlow<()> {
        while !bytes.is_empty() && self.got < self.out.len() {
            if self.body == 0 {
                let n = (RECORD_HEAD_LEN - self.at_head).min(bytes.len());
                self.head[self.at_head..][..n].copy_from_slice(&bytes[..n]);
                (self.at_head, bytes) = (self.at_head + n, &bytes[n..]);
                if self.at_head < RECORD_HEAD_LEN {
                    break;
                }
                let tag = u16::from_le_bytes([self.head[0], self.head[1]]);
                let len = u16::from_le_bytes([self.head[2], self.head[3]]) as usize;
                let want = (self.left as usize).min(SOURCE_DATA_MAX);
                if tag != RecordTag::SourceData.code() || len != want || len == 0 {
                    self.bad = true;
                    return ControlFlow::Break(());
                }
                (self.at_head, self.body) = (0, len);
                self.left -= len as u32;
                continue;
            }
            let n = self.body.min(bytes.len());
            let drop = self.skip.min(n);
            let take = (n - drop).min(self.out.len() - self.got);
            self.out[self.got..][..take].copy_from_slice(&bytes[drop..drop + take]);
            self.got += take;
            (self.skip, self.body, bytes) = (self.skip - drop, self.body - n, &bytes[n..]);
        }
        if self.got == self.out.len() {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    }
}

/// `out.len()` packed bytes of whole `Plain` source `r` from packed byte
/// `from`, read from the `SourceData` record holding it: a head, or a
/// UI pass's share of one. Framing a record's tag and length don't match
/// fails it (`Corrupt`), as does a file that ends first (`Truncated`).
#[optimize(size)]
pub fn read_packed_into<S: Store + ?Sized>(
    s: &mut S,
    r: &Ready,
    sref: SourceRef,
    from: Bytes,
    out: &mut [u8],
) -> Result<(), SourceReadError> {
    let from = from.get();
    let bad = |e| SourceReadError::Load(LoadError::File(e));
    let (off, len) = plain_data(sref).ok_or(bad(FileError::Bounds))?;
    let end = (from as u64) + out.len() as u64;
    if end > u64::from(len) {
        return Err(bad(FileError::Bounds));
    }
    let k = from / SOURCE_DATA_MAX as u32;
    let mut sink = HeadSink {
        out,
        got: 0,
        skip: (from % SOURCE_DATA_MAX as u32) as usize,
        left: len - k * SOURCE_DATA_MAX as u32,
        head: [0; RECORD_HEAD_LEN],
        at_head: 0,
        body: 0,
        bad: false,
    };
    let at = off + k * (RECORD_HEAD_LEN + SOURCE_DATA_MAX) as u32;
    s.read_at(r.volume(), source_file(sref), at, &mut sink)
        .map_err(|e| match e {
            StoreError::NotFound => SourceReadError::Load(LoadError::Missing),
            e => e.into(),
        })?;
    match (sink.bad, sink.got == sink.out.len()) {
        (true, _) => Err(bad(FileError::Corrupt)),
        (false, false) => Err(bad(FileError::Truncated)),
        (false, true) => Ok(()),
    }
}

/// Feeds a `SourceCheck` until its head came, or `left` bytes went.
struct HeadOnly<'a> {
    check: &'a mut SourceCheck,
    left: u32,
    refused: bool,
}

impl ReadSink for HeadOnly<'_> {
    #[optimize(size)]
    fn begin(&mut self, _len: u32) -> ControlFlow<()> {
        ControlFlow::Continue(())
    }

    #[optimize(size)]
    fn chunk(&mut self, bytes: &[u8]) -> ControlFlow<()> {
        let n = bytes.len().min(self.left as usize);
        self.refused = self.check.feed(&bytes[..n]).is_err();
        self.left -= n as u32;
        if self.refused || self.left == 0 || self.check.head().is_some() {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    }
}

/// The head of card file `stem`, `len` bytes long, from its first records:
/// a streamed load's descriptor, read without the samples.
#[optimize(size)]
pub fn read_source_head<S: Store + ?Sized>(
    s: &mut S,
    r: &Ready,
    stem: Stem,
    len: u32,
) -> Result<SourceHead, SourceReadError> {
    let bad = SourceReadError::Load(LoadError::File(FileError::Corrupt));
    let mut check = SourceCheck::new(stem, len).map_err(|_| bad)?;
    let mut sink = HeadOnly {
        check: &mut check,
        left: 4_096,
        refused: false,
    };
    s.read_at(r.volume(), source_name(stem), 0, &mut sink)
        .map_err(|e| match e {
            StoreError::NotFound => SourceReadError::Load(LoadError::Missing),
            e => e.into(),
        })?;
    check.head().ok_or(bad)
}

/// Judges a source file as `put` streams it, before anything is kept: it
/// must be a `Source`, named by the stem it goes under, its samples its
/// head's frames and hashing to that stem. Each refusal comes from the
/// `feed` whose bytes show it, and sticks.
pub struct SourceCheck {
    framer: Framer,
    rec: Records,
    /// Bytes fed, of `len`.
    fed: u64,
    len: u32,
    refused: Option<PutRefusal>,
}
