// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use core::ops::ControlFlow;

use chimera_hal::store::{CHUNK, Dir, FileName, Files, ReadSink, StoreError};

use super::super::{Out, Stalled};
use super::args::PutArg;
use super::fail::PutFail;
#[cfg(feature = "source-writer")]
use super::{Chunk, PUT_CHUNK_BYTES, PUT_CHUNK_DEADLINE_MS, SD_MARGIN_MS};
use super::{DRAIN_MS, Done, Due, Incoming, QUIET_MS, READY, VERIFY_MS};
use crate::project::peek_entry;
use crate::storage::{
    AbFile, Check, Event, FileError, FileKind, Framer, Generation, HEADER_LEN, Header, Pick,
    ProjectId, Ready, SaveError, Side, SideState, check_file, check_frame, peek_header, pick,
    save_target, write_file,
};
#[cfg(feature = "source-writer")]
use crate::storage::{
    SourceCheck, Stem, Wrote, source_changed, source_name, source_target, verify_and_seal,
};

/// A whole file on the mounted card (bank 2's image, the bench's table):
/// `dir`, the old file deleted, `READY`, the data written as it comes, then
/// `judge`d. Any failure past `READY` leaves no file and drains the host
/// before the `ERR`.
#[expect(
    clippy::too_many_arguments,
    reason = "its inputs belong to different owners: a struct would be built only to make this call"
)]
#[inline(never)]
pub(super) fn whole_session<F: Files, P: Out>(
    s: &mut F,
    r: &Ready,
    dir: Dir,
    file: FileName,
    arg: PutArg,
    port: &mut P,
    due: Due,
    judge: impl FnOnce(&mut F, &Ready, &mut P) -> Result<Done, PutFail>,
) -> Result<Done, PutFail> {
    for d in [Dir::Chimera, dir] {
        due.arm(s, port, 0)?;
        s.make_dir(r.volume(), d)?;
    }
    due.arm(s, port, 0)?;
    match s.delete(r.volume(), file) {
        Ok(()) | Err(StoreError::NotFound) => {}
        Err(e) => return Err(e.into()),
    }
    port.fresh();
    port.put(READY.as_bytes())
        .map_err(|Stalled| PutFail::Stalled)?;
    let mut src = Incoming::new(arg, port, due);
    let mut why = None;
    let wrote = src.due.arm(s, src.port, VERIFY_MS).and_then(|()| {
        s.write(r.volume(), file, &mut |sink| {
            copy_body(&mut src, &mut |_| Ok(()), &mut |b| sink.put(b)).map_err(|e| match e {
                PutFail::Store(e) => e,
                e => {
                    why = Some(e);
                    StoreError::Io
                }
            })
        })
        .map_err(|e| why.unwrap_or(PutFail::Store(e)))
    });
    let port = src.port;
    let done = wrote.and_then(|_| judge(s, r, port));
    if done.is_err() {
        s.cap(Some(VERIFY_MS));
        let _ = s.delete(r.volume(), file);
        drain(port);
    }
    done
}

/// A map's side just written: a controller map as a load frames one, its
/// header's name making its stem, else refused (and deleted); then the
/// pair's other side deleted, so this side loads, and the UI's layers read
/// again.
pub(super) fn map_judge<F: Files>(s: &mut F, r: &Ready, file: FileName) -> Result<(), PutFail> {
    match check_frame(s, r, file, FileKind::Controller)? {
        SideState::Present { err: None, .. } => {}
        SideState::Present { err: Some(e), .. } | SideState::Torn(e) | SideState::Headerless(e) => {
            return Err(PutFail::File(e));
        }
        SideState::Missing => return Err(PutFail::File(FileError::Truncated)),
    }
    /// The file's first `HEADER_LEN` bytes.
    struct Head([u8; HEADER_LEN], usize);
    impl ReadSink for Head {
        fn begin(&mut self, _: u32) -> ControlFlow<()> {
            ControlFlow::Continue(())
        }
        fn chunk(&mut self, b: &[u8]) -> ControlFlow<()> {
            let n = (HEADER_LEN - self.1).min(b.len());
            self.0[self.1..self.1 + n].copy_from_slice(&b[..n]);
            self.1 += n;
            match self.1 == HEADER_LEN {
                true => ControlFlow::Break(()),
                false => ControlFlow::Continue(()),
            }
        }
    }
    let mut h = Head([0; HEADER_LEN], 0);
    s.read(r.volume(), file, &mut h)?;
    let name = peek_header(&h.0).map_err(PutFail::File)?.name;
    match name.map(|n| crate::midi_map::stem(&n)) {
        Some((st, n)) if st.get(..n) == Some(file.stem()) => {}
        _ => return Err(PutFail::File(FileError::BadName)),
    }
    let other = if file.ext() == b"A" { b"B" } else { b"A" };
    if let Some(o) = FileName::new(Dir::Maps, file.stem(), other) {
        match s.delete(r.volume(), o) {
            Ok(()) | Err(StoreError::NotFound) => {}
            Err(e) => return Err(e.into()),
        }
    }
    crate::midi_map::map_put();
    Ok(())
}

/// After a failure past `READY`: the rest of the host's data read and
/// dropped, so the `ERR` reaches a host that has stopped sending.
fn drain(port: &mut impl Out) {
    let start = port.now();
    while port.now().since(start) < DRAIN_MS && port.recv(QUIET_MS).is_some() {}
}

/// On the mounted card: `dir`, `READY`, then the data to `save`. After
/// `READY` any failure drains the host before the `ERR`.
pub(super) fn session<F: Files, P: Out>(
    s: &mut F,
    r: &Ready,
    dir: Dir,
    port: &mut P,
    due: Due,
    save: impl FnOnce(&mut F, &mut P) -> Result<(), PutFail>,
) -> Result<(), PutFail> {
    for d in [Dir::Chimera, dir] {
        due.arm(s, port, 0)?;
        s.make_dir(r.volume(), d)?;
    }
    port.fresh();
    port.put(READY.as_bytes())
        .map_err(|Stalled| PutFail::Stalled)?;
    let saved = save(s, port);
    if saved.is_err() {
        drain(port);
    }
    saved
}

/// A source on the mounted card: `TAPES`, then the file there judged
/// (`OK PRESENT` for one sealed and whole, `damaged` for one sealed and
/// not, a torn one deleted), `READY`, the chunks written as they come,
/// then read back and sealed. Any failure past `READY` deletes the
/// unsealed file and drains the host before the `ERR`.
#[cfg(feature = "source-writer")]
#[inline(never)]
pub(super) fn source_session<F: Files, P: Out>(
    s: &mut F,
    r: &Ready,
    stem: Stem,
    mut check: SourceCheck,
    arg: PutArg,
    port: &mut P,
    due: Due,
) -> Result<Done, PutFail> {
    for d in [Dir::Chimera, Dir::Tapes] {
        due.arm(s, port, 0)?;
        s.make_dir(r.volume(), d)?;
    }
    due.arm(s, port, 0)?;
    if source_target(s, r, stem)? == Wrote::Present {
        return Ok(Done::Present);
    }
    // From here the card differs, whatever comes: a torn file went, or this
    // one stays.
    source_changed();
    port.fresh();
    port.put(READY.as_bytes())
        .map_err(|Stalled| PutFail::Stalled)?;
    let file = source_name(stem);
    let mut src = Incoming::new(arg, port, Due::chunk(port.now()));
    src.chunk = Some(Chunk::after(0, arg.size));
    src.reserve_ms = 0;
    // Each chunk ends within its deadline of the last one's end, so the
    // data is in by the chunks' deadlines from now.
    s.cap(Some(
        arg.size.div_ceil(PUT_CHUNK_BYTES) * PUT_CHUNK_DEADLINE_MS + SD_MARGIN_MS,
    ));
    let mut why = None;
    let wrote = s.write(r.volume(), file, &mut |sink| {
        let check = &mut |b: &[u8]| check.feed(b).map_err(PutFail::Source);
        copy_body(&mut src, check, &mut |b| sink.put(b)).map_err(|e| match e {
            PutFail::Store(e) => e,
            e => {
                why = Some(e);
                StoreError::Io
            }
        })
    });
    let port = src.port;
    let done = match wrote {
        Err(e) => Err(why.unwrap_or(PutFail::Store(e))),
        // The read back and the seal: a deadline of their own.
        Ok(_) => Due::chunk(port.now())
            .arm(s, port, 0)
            .and_then(|()| Ok(verify_and_seal(s, r, stem)?)),
    };
    if let Err(e) = done {
        // Unsealed: a torn or unchecked file never stays.
        s.cap(Some(VERIFY_MS));
        let _ = s.delete(r.volume(), file);
        drain(port);
        return Err(e);
    }
    Ok(Done::Saved)
}

/// The bytes, as they come, through `check` and then to `put` a block at
/// a time. The last block, a source's trailer in it, goes only once every
/// chunk, the host's CRC and the check passed: a put that fails leaves a
/// file no read takes, even before it is deleted.
fn copy_body<P: Out>(
    src: &mut Incoming<'_, P>,
    check: &mut dyn FnMut(&[u8]) -> Result<(), PutFail>,
    put: &mut dyn FnMut(&[u8]) -> Result<(), StoreError>,
) -> Result<(), PutFail> {
    let mut block = [0u8; CHUNK];
    loop {
        let mut fill = 0;
        while fill < CHUNK && src.got < src.size {
            block[fill] = src.next()?;
            fill += 1;
        }
        check(&block[..fill])?;
        if src.got == src.size {
            if src.all.finish() != src.crc {
                return Err(PutFail::BadCrc);
            }
            return Ok(put(&block[..fill])?);
        }
        put(&block[..fill])?;
        src.last_block = src.port.now();
    }
}

/// The header read, then the file saved as the unit saves it while the
/// kind's own check reads it as it comes: a file the check refuses
/// ends before its trailer, a torn side a load never takes. Then `judge`:
/// `OK` only if the pair shows the side just written as the one that loads.
#[inline(never)]
pub(super) fn save<F: Files, P: Out, C: Check + Default>(
    s: &mut F,
    r: &Ready,
    file: AbFile,
    src: &mut Incoming<'_, P>,
    judge: impl FnOnce(&mut F, Generation) -> Result<(), PutFail>,
) -> Result<(), PutFail> {
    let mut framer = Framer::new(src.size).map_err(PutFail::File)?;
    let mut check = C::default();
    let mut head = [0; HEADER_LEN];
    for b in &mut head {
        *b = src.next()?;
    }
    let h = peek_header(&head).map_err(PutFail::File)?;
    if h.kind != C::KIND {
        return Err(PutFail::File(FileError::WrongKind));
    }
    framer
        .push(&head, &mut |e: Event<'_>| check.event(e))
        .map_err(PutFail::File)?;
    let (side, generation) = save_target(s, r, file, &mut C::default()).map_err(|e| match e {
        SaveError::Store(e) => PutFail::Store(e),
        SaveError::File(e) => PutFail::File(e),
        SaveError::Damaged => PutFail::File(FileError::Corrupt),
    })?;
    let h = Header { generation, ..h };
    src.due.arm(s, src.port, VERIFY_MS)?;
    let mut why = None;
    let wrote = s.write(r.volume(), file.side(side), &mut |sink| {
        write_file(sink, &h, &mut |w| {
            src.body(&mut |b| w.copy(b), &mut framer, &mut |e| check.event(e))
                .and_then(|()| check.end().map_err(PutFail::File))
                .map_err(|e| match e {
                    PutFail::Store(e) => e,
                    e => {
                        why = Some(e);
                        StoreError::Io
                    }
                })
        })
    });
    if let Err(e) = wrote {
        // The side is torn, or never got its trailer: gone, the list shows
        // the pair as it was.
        if src.due.arm(s, src.port, 0).is_ok() {
            let _ = s.delete(r.volume(), file.side(side));
        }
        return Err(why.unwrap_or(PutFail::Store(e)));
    }
    src.due.arm(s, src.port, 0)?;
    judge(s, generation)
}

/// `Ok` if the headers, as the project list reads them, show the new
/// generation as the newest readable side, with nothing to refuse.
pub(super) fn judge<F: Files>(
    s: &mut F,
    r: &Ready,
    id: ProjectId,
    g: Generation,
) -> Result<(), PutFail> {
    match peek_entry(s, r.volume(), id)? {
        Some(e) if e.err.is_none() && e.generation == Some(g) => Ok(()),
        Some(e) => Err(PutFail::File(e.err.unwrap_or(FileError::Corrupt))),
        None => Err(PutFail::File(FileError::Corrupt)),
    }
}

/// `Ok` if a load of `file`, as `C` judges both sides, takes the side at
/// generation `g`: the kind's check after the write.
pub(super) fn judge_pair<F: Files, C: Check + Default>(
    s: &mut F,
    r: &Ready,
    file: AbFile,
    g: Generation,
) -> Result<(), PutFail> {
    let mut c = C::default();
    let [a, b] = [Side::A, Side::B].map(|sd| {
        c.side(sd);
        check_file(s, r, file.side(sd), &mut c)
    });
    let (a, b) = (a?, b?);
    let loads = match pick(a, b) {
        Pick::Load(Side::A) => a,
        Pick::Load(Side::B) => b,
        Pick::Refuse(_, e) => return Err(PutFail::File(e)),
        Pick::Missing => return Err(PutFail::File(FileError::Corrupt)),
    };
    match loads {
        SideState::Present { generation, .. } if generation == g => Ok(()),
        _ => Err(PutFail::File(FileError::Corrupt)),
    }
}
