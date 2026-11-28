// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_hal::store::{Dir, Store, StoreError};

use super::super::Stem;

use super::super::card::Ready;
use super::super::file::LoadError;
use super::super::frame::{FileError, FileKind};
use super::super::record::RecordTag;
use super::layout::{SourceHead, source_file, source_name};
use super::records::Expect;
use super::{SOURCE_DATA_MAX, SourceLayout, SourceZones, read_back};

/// What a source write found and did: `source_target` before it,
/// `write_source` after.
#[cfg(feature = "source-writer")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wrote {
    /// No file: written, verified, sealed.
    New,
    /// A file that verifies: nothing written, sealed if it wasn't (a cut
    /// at the seal, or a host copy that dropped the attribute).
    Present,
    /// An unsealed file that fails its check, the torn remains of a cut
    /// write: deleted, then written, verified and sealed.
    Replaced,
}

/// Writes source `head` with its packed samples `data`, reads it back,
/// checks the head and the CRC, then seals it (ADR 0087). Host and `put`
/// only: `source-writer`.
///
/// `File(Bounds)` with nothing written for a head and data that disagree
/// or that TAPE couldn't play, a `ZoneSet` included (its zones go through
/// `write_zone_set`); `Damaged`, nothing written, for a sealed file that
/// fails its check, which only the user may remove. A file is checked
/// before anything else: only one that fails is deleted.
#[cfg(feature = "source-writer")]
#[optimize(size)]
pub fn write_source<S: Store>(
    s: &mut S,
    r: &Ready,
    head: &SourceHead,
    data: &[u8],
) -> Result<Wrote, super::SaveError> {
    let l = SourceLayout::whole(*head).ok_or(super::SaveError::File(FileError::Bounds))?;
    write_layout(s, r, &l, data)
}

/// `write_source` for a `ZoneSet`: its head, then its `zones` in a
/// `SourceZones` record, then the samples.
#[cfg(feature = "source-writer")]
#[optimize(size)]
pub fn write_zone_set<S: Store>(
    s: &mut S,
    r: &Ready,
    head: &SourceHead,
    zones: &SourceZones,
    data: &[u8],
) -> Result<Wrote, super::SaveError> {
    let l = SourceLayout::zoned(*head, *zones).ok_or(super::SaveError::File(FileError::Bounds))?;
    write_layout(s, r, &l, data)
}

/// Before a source is written as `<stem>.SRC`, the file already
/// there: `Present` if it verifies (sealed now if it wasn't: nothing to
/// write); `Replaced` for an unsealed one that fails, the torn remains of
/// a cut write, deleted; `New` for none. `Damaged` for a sealed file that
/// fails: never rewritten. `TAPES` must exist.
#[cfg(feature = "source-writer")]
#[optimize(size)]
pub fn source_target<S: Store>(
    s: &mut S,
    r: &Ready,
    stem: Stem,
) -> Result<Wrote, super::SaveError> {
    target(s, r, Expect::Stem(stem))
}

/// `source_target` for the file `e` names; `write_source` asks for its
/// whole ref, so another rate under the same stem is no match.
#[cfg(feature = "source-writer")]
#[optimize(size)]
fn target<S: Store>(s: &mut S, r: &Ready, e: Expect) -> Result<Wrote, super::SaveError> {
    use super::SaveError;
    let (vol, file) = (r.volume(), e.file());
    match read_back(s, r, e) {
        Ok(_) => {
            s.seal(vol, file)?;
            Ok(Wrote::Present)
        }
        Err(LoadError::Missing) => Ok(Wrote::New),
        Err(LoadError::Store(e)) => Err(e.into()),
        // A load's refusal: `read_source` never says it.
        Err(LoadError::Busy) => Err(StoreError::Io.into()),
        // Only a sealed file refuses the delete: that one is never
        // rewritten.
        Err(LoadError::File(_)) => match s.delete(vol, file) {
            Ok(()) => Ok(Wrote::Replaced),
            Err(StoreError::ReadOnly) => Err(SaveError::Damaged),
            Err(e) => Err(e.into()),
        },
    }
}

/// After a write of `<stem>.SRC`: read back whole, its head naming
/// the stem, its samples hashing to it, then sealed. Unsealed on any
/// `Err`, so the next write replaces it.
#[cfg(feature = "source-writer")]
#[optimize(size)]
pub fn verify_and_seal<S: Store>(s: &mut S, r: &Ready, stem: Stem) -> Result<(), super::SaveError> {
    verify(s, r, Expect::Stem(stem))?;
    s.seal(r.volume(), source_name(stem))?;
    Ok(())
}

#[cfg(feature = "source-writer")]
#[optimize(size)]
fn verify<S: Store>(s: &mut S, r: &Ready, e: Expect) -> Result<SourceLayout, super::SaveError> {
    use super::SaveError;
    read_back(s, r, e).map_err(|e| match e {
        LoadError::Store(e) => e.into(),
        LoadError::File(e) => SaveError::File(e),
        LoadError::Missing => StoreError::NotFound.into(),
        // A load's refusal: `read_source` never says it.
        LoadError::Busy => StoreError::Io.into(),
    })
}

#[cfg(feature = "source-writer")]
#[optimize(size)]
fn write_layout<S: Store>(
    s: &mut S,
    r: &Ready,
    l: &SourceLayout,
    data: &[u8],
) -> Result<Wrote, super::SaveError> {
    use super::SaveError;
    use super::frame::{Generation, Header};
    use super::record::write_file;

    let sref = l.head.sref;
    if data.len() != l.data_len() || l.crc(data) != sref.crc {
        return Err(SaveError::File(FileError::Bounds));
    }
    let (vol, file) = (r.volume(), source_file(sref));
    s.make_dir(vol, Dir::Chimera)?;
    s.make_dir(vol, Dir::Tapes)?;
    let wrote = target(s, r, Expect::Ref(sref))?;
    if wrote == Wrote::Present {
        return Ok(wrote);
    }
    let h = Header {
        kind: FileKind::Source,
        generation: Generation::FIRST,
        name: None,
    };
    s.write(vol, file, &mut |sink| {
        write_file(sink, &h, &mut |w| {
            w.put(RecordTag::SourceHead, &l.head.to_bytes())?;
            if let Some(z) = &l.zones {
                w.put(RecordTag::SourceZones, z.to_record().as_slice())?;
            }
            data.chunks(SOURCE_DATA_MAX)
                .try_for_each(|c| w.put(RecordTag::SourceData, c))
        })
    })?;
    // Unsealed until it reads back whole and as written: a failure here is
    // replaced by the next write.
    if verify(s, r, Expect::Ref(sref))? != *l {
        return Err(SaveError::File(FileError::Corrupt));
    }
    s.seal(vol, file)?;
    Ok(wrote)
}
