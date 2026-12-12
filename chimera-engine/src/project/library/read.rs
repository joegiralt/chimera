// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_hal::store::{Dir, Store, StoreError, VolumeId};

use super::super::arena::Cost;
use super::super::guard::Confirmed;
use super::super::sources::source_cost;
use super::super::store::{CardOut, split};
use super::super::{
    Absence, KitDoor, KitScan, LibraryKit, PartFrom, PartId, PartSource, PoolFull, Project,
    ReadKit, ReplaceError, SlotId, SourceRef,
};
use super::LibNote;
use super::list::{LibFile, peek_pair};
use crate::dsp::drum::types::Kit;
use crate::params::EngineType;
use crate::preset::Sound;
use crate::storage::{
    Card, Check, DecodeInPlace, Event, FileError, FileKind, LibId, LibraryDecoder, LoadError, Note,
    Side, SoundCheck, held_for_file_len, lib_id, library_file, load_ab_in_place, sound_crc,
    source_file,
};

/// EDIT on a library row: the Part it replaces, and the file as listed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LibraryPart {
    pub part: PartId,
    pub file: LibFile,
}

/// A TAPE source a read Sound needs and the pool doesn't hold.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SourceNeed {
    pub r: SourceRef,
    /// From its `.SRC`'s directory size; 0 when not on the card, or on it
    /// at a length no whole file has (damaged).
    pub held: usize,
    pub on_card: bool,
}

impl SourceNeed {
    /// A `.SRC` to read: on the card with bytes. Anything else is stored
    /// absent, at no cost.
    #[optimize(size)]
    pub fn readable(&self) -> bool {
        self.on_card && self.held > 0
    }

    /// Why it is stored absent: damaged on the card, or not there.
    #[optimize(size)]
    fn absence(&self) -> Absence {
        if self.on_card {
            Absence::Missing
        } else {
            Absence::NotOnCard
        }
    }
}

/// A library Sound in the pool's scratch: what it lost, what it needs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LibRead {
    pub skips: u16,
    /// Operator kinds past the formant budget, read as W1.
    pub over: bool,
    pub source: Option<SourceNeed>,
}

/// The source `adopt` commits: staged bytes, or absent.
#[derive(Clone, Copy, Debug)]
pub enum Staged {
    Read(SourceNeed),
    Missing(SourceRef),
    /// Too big whole: absent until the SOURCE cell streams it as its heads
    /// (private #600).
    Streams(SourceRef),
}

#[derive(Debug, PartialEq)]
pub struct Adopted {
    pub slot: SlotId,
    pub deduped: bool,
}

#[derive(Debug, PartialEq)]
pub enum AdoptError {
    /// The Part or its kit moved since it was confirmed, or the scratch
    /// is no longer the read's.
    Changed,
    /// `None`: every slot taken.
    Full(Option<PoolFull>),
}

impl From<AdoptError> for ReplaceError {
    #[optimize(size)]
    fn from(e: AdoptError) -> Self {
        match e {
            AdoptError::Changed => ReplaceError::Changed,
            AdoptError::Full(f) => ReplaceError::Full(f),
        }
    }
}

/// `source`'s pool need now: `None` when the pool holds it with its bytes.
#[optimize(size)]
fn source_need<S: Store>(
    s: &mut S,
    vol: VolumeId,
    p: &Project,
    r: SourceRef,
) -> Result<Option<SourceNeed>, StoreError> {
    let pool = &p.pool;
    if pool
        .find_source(r)
        .and_then(|id| pool.source(id))
        .is_some_and(|e| !e.absent())
    {
        return Ok(None);
    }
    let name = source_file(r);
    let mut size = None;
    match s.list(vol, Dir::Tapes, &mut |f, len| {
        if f == name {
            size = Some(len);
        }
    }) {
        Ok(()) | Err(StoreError::NotFound) => {}
        Err(e) => return Err(e),
    }
    Ok(Some(SourceNeed {
        r,
        held: size.and_then(held_for_file_len).map_or(0, |h| h as usize),
        on_card: size.is_some(),
    }))
}

/// The sizes of `id`'s two sides on `vol`, as the directory has them.
#[optimize(size)]
fn sides_of<S: Store>(s: &mut S, vol: VolumeId, id: LibId) -> Result<[Option<u32>; 2], StoreError> {
    let mut sizes = [None; 2];
    match s.list(vol, Dir::Sounds, &mut |f, size| {
        if lib_id(f) == Some(id) {
            sizes[usize::from(f.ext() == b"B")] = Some(size);
        }
    }) {
        Ok(()) | Err(StoreError::NotFound) => Ok(sizes),
        Err(e) => Err(e),
    }
}

/// `file` still the row listed, on the card in the slot (`vol`): its
/// sides re-listed and re-peeked, refused when the card, the pair or its
/// engine moved since; with its description. A load and `peek_note` share it.
#[optimize(size)]
fn recheck<S: Store>(
    s: &mut S,
    vol: VolumeId,
    file: LibFile,
) -> Result<Result<Option<Note>, LibNote>, StoreError> {
    if vol != file.vol {
        return Ok(Err(LibNote::Store(StoreError::VolumeChanged(vol))));
    }
    let sizes = sides_of(s, vol, file.id)?;
    let (now, _, note) = peek_pair(s, vol, file.id, sizes)?;
    Ok(if now.seen.generation.is_none() && now.err.is_none() {
        Err(LibNote::Gone)
    } else if now.seen != file.seen || now.engine != file.engine {
        // The engine too: the kit's question weighed the listed one
        // (ADR 0305, private #1060).
        Err(LibNote::Changed)
    } else {
        Ok(note)
    })
}

/// The description of `file`, a listed factory row, peeked as the listing
/// peeks it: FACTORY keeps the selected row's alone (showcase spec § 1,
/// Cost). Refused as a load is when the card or the file moved since.
#[optimize(size)]
pub fn peek_note<S: Store>(
    card: &mut Card,
    store: &mut S,
    file: LibFile,
) -> CardOut<Result<Option<Note>, LibNote>> {
    let run = card.run(store, |s, r| Ok(recheck(s, r.volume(), file)?));
    let (out, event) = split(run);
    CardOut {
        out: out.and_then(|r| r),
        event,
    }
}

/// A library Sound file's check, with no target: the Sound's
/// (`SoundCheck`), and a DRUM Part's kit records' through `KitDoor` (ADR
/// 0305). The one checker of every library file that is not being
/// loaded: a save's read-back, the console's `put`, its delete and its
/// pair judge. `SoundCheck` itself refuses a kit record, so only here
/// and in a load's `PartDecoder` is one accepted.
pub struct PartCheck {
    sound: SoundCheck,
    scan: KitScan,
}

impl PartCheck {
    #[optimize(size)]
    pub fn new() -> Self {
        PartCheck {
            sound: SoundCheck::new(),
            scan: KitScan::NEW,
        }
    }
}

impl Default for PartCheck {
    #[optimize(size)]
    fn default() -> Self {
        Self::new()
    }
}

impl Check for PartCheck {
    const KIND: FileKind = <SoundCheck as Check>::KIND;

    #[optimize(size)]
    fn event(&mut self, e: Event<'_>) -> Result<(), FileError> {
        if KitDoor::scan(&mut self.scan, &e, None)? {
            return Ok(());
        }
        self.sound.event(e)
    }

    #[optimize(size)]
    fn end(&mut self) -> Result<(), FileError> {
        KitDoor::found(&self.scan, None)?;
        self.sound.end()
    }

    #[optimize(size)]
    fn side(&mut self, s: Side) {
        self.sound.side(s)
    }
}

/// A library file as a Part's load reads it: the Sound onto the pool's
/// scratch (`LibraryDecoder`) and a DRUM Sound's kit onto the scratch
/// kit (ADR 0305). Pass 1 checks every kit record and touches nothing;
/// pass 2 writes the scratch, which only `adopt` reads. A kit record is
/// the kit's alone: the Sound's decoder never sees it.
struct PartDecoder<'a> {
    sound: LibraryDecoder<'a>,
    kit: &'a mut Kit,
    scan: KitScan,
    found: ReadKit,
}

impl Check for PartDecoder<'_> {
    const KIND: FileKind = <LibraryDecoder<'_> as Check>::KIND;

    #[optimize(size)]
    fn event(&mut self, e: Event<'_>) -> Result<(), FileError> {
        if KitDoor::scan(&mut self.scan, &e, None)? {
            return Ok(());
        }
        self.sound.event(e)
    }

    #[optimize(size)]
    fn end(&mut self) -> Result<(), FileError> {
        KitDoor::found(&self.scan, None)?;
        self.sound.end()
    }
}

impl DecodeInPlace for PartDecoder<'_> {
    #[optimize(size)]
    fn apply(&mut self, e: Event<'_>) -> Result<(), FileError> {
        if KitDoor::scan(&mut self.scan, &e, Some(&mut *self.kit))? {
            return Ok(());
        }
        self.sound.apply(e)
    }

    #[optimize(size)]
    fn finish(&mut self) -> Result<(), FileError> {
        self.sound.finish()?;
        // The scratch kit as it would land (ADR 0269): what `adopt` weighs
        // and stores.
        let ready = Some((&mut *self.kit, &self.sound.target().params));
        self.found = KitDoor::found(&self.scan, ready)?;
        Ok(())
    }
}

/// A library file read into the scratch for one confirmed load: what
/// `adopt` takes, and the only thing it takes. Not `Copy`: one read, one
/// adopt. It holds the confirmation, what the read said, the file's kit
/// and the scratch's epoch, which every scratch writer moves, so a kit
/// or Sound from another file or an earlier read can't land.
#[must_use]
#[derive(Debug)]
pub struct ReadPart {
    go: Confirmed<LibraryKit>,
    read: LibRead,
    kit: ReadKit,
    epoch: u16,
}

impl ReadPart {
    #[optimize(size)]
    pub fn part(&self) -> PartId {
        self.go.target().part()
    }

    #[optimize(size)]
    pub fn file(&self) -> LibFile {
        self.go.target().file()
    }

    #[optimize(size)]
    pub fn read(&self) -> LibRead {
        self.read
    }

    #[optimize(size)]
    pub fn kit(&self) -> ReadKit {
        self.kit
    }

    /// A read that never ran, for a pending load's tests.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn for_test(p: &Project, go: Confirmed<LibraryKit>, read: LibRead) -> ReadPart {
        ReadPart {
            go,
            read,
            kit: ReadKit::Closed,
            epoch: p.pool.scratch_epoch(),
        }
    }
}

/// `go`'s file decoded into the pool's scratch, nothing else touched: its
/// sides re-peeked first, so a pair gone or re-written since the listing
/// refuses. A clobbered scratch is harmless: only `adopt` reads it, and
/// only through this read's `ReadPart`.
#[optimize(size)]
pub fn read_library_sound<S: Store>(
    card: &mut Card,
    store: &mut S,
    p: &mut Project,
    go: Confirmed<LibraryKit>,
) -> CardOut<Result<ReadPart, LibNote>> {
    let file = go.target().file();
    let run = card.run(store, |s, r| {
        let vol = r.volume();
        if let Err(n) = recheck(s, vol, file)? {
            return Ok(Err(n));
        }
        let ab = library_file(file.id);
        let (scratch, kept) = p.pool.scratch_kept();
        let mut d = PartDecoder {
            sound: LibraryDecoder::new(scratch, kept),
            kit: p.kits.scratch_mut(),
            scan: KitScan::NEW,
            found: ReadKit::Closed,
        };
        match load_ab_in_place(s, r, ab, &mut d) {
            // The newer side failing its CRC leaves the older: not the row.
            Ok(h) => {
                if Some(h.generation) != file.seen.generation || h.name != file.seen.name {
                    return Ok(Err(LibNote::Changed));
                }
            }
            Err(e) => {
                return match e.err {
                    LoadError::Store(e) => Err(e.into()),
                    LoadError::File(e) => Ok(Err(LibNote::File(e))),
                    // Busy: no `begin`, never.
                    LoadError::Missing | LoadError::Busy => Ok(Err(LibNote::Gone)),
                };
            }
        }
        let (mut skips, over, kit) = (d.sound.skips(), d.sound.over_budget(), d.found);
        // A kit value read as another is a skip, as a Sound's is.
        if matches!(kit, ReadKit::Found(f) if f.lossy()) {
            skips = skips.saturating_add(1);
        }
        let source = match p.pool.scratch_ref().source_ref() {
            Some(sr) => source_need(s, vol, p, sr)?,
            None => None,
        };
        Ok(Ok((
            LibRead {
                skips,
                over,
                source,
            },
            kit,
        )))
    });
    let (out, event) = split(run);
    let epoch = p.pool.scratch_epoch();
    CardOut {
        out: out.and_then(|r| r).map(|(read, kit)| ReadPart {
            go,
            read,
            kit,
            epoch,
        }),
        event,
    }
}

impl Project {
    /// What adopting the scratch Sound takes: `Ok(Some(slot))` for a slot
    /// already holding it, `Ok(None)` when it fits. Its slot cost and a
    /// free Sound slot, plus, for a source on the card, its cost and a
    /// free source slot. A source not on the card is stored absent: no
    /// cost, no slot.
    /// Closed, a Sound with a kept map record never dedupes: a slot
    /// equal to it but for the map would lose it (private #862).
    /// A library TAPE Sound whose source `need` is too big for the room
    /// whole, though the load fits without it (private #600): it lands with the
    /// source absent (`Staged::Streams`) and the SOURCE cell streams it.
    /// Only bank 2's `notes::lib_stream` asks: inlined there.
    #[inline(always)]
    pub fn library_streams_in(&self, need: SourceNeed) -> bool {
        need.readable()
            && self.pool.scratch_ref().engine() == EngineType::Tape
            && self.library_needs(Some(need)).is_err()
            && self
                .library_needs(Some(SourceNeed {
                    on_card: false,
                    ..need
                }))
                .is_ok()
    }

    #[optimize(size)]
    pub fn library_needs(
        &self,
        src: Option<SourceNeed>,
    ) -> Result<Option<SlotId>, Option<PoolFull>> {
        let dedupe = !self.pool.scratch_record();
        let kit = Some(self.kits.scratch());
        self.needs(self.pool.scratch_ref(), kit, src, dedupe)
    }

    /// `library_needs` for `snd`: the host's demo build places a Sound as
    /// a library load would.
    #[optimize(size)]
    pub fn needs_for(
        &self,
        snd: &Sound,
        src: Option<SourceNeed>,
    ) -> Result<Option<SlotId>, Option<PoolFull>> {
        self.needs(snd, None, src, true)
    }

    #[optimize(size)]
    fn needs(
        &self,
        snd: &Sound,
        kit: Option<&Kit>,
        src: Option<SourceNeed>,
        dedupe: bool,
    ) -> Result<Option<SlotId>, Option<PoolFull>> {
        let pool = &self.pool;
        // The Sound and its kit both (ADR 0391): a slot with another
        // kit would land that one.
        let crc = sound_crc(snd);
        let dedupe = SlotId::ALL.into_iter().filter(|_| dedupe).find(|&slot| {
            pool.get(slot).is_some_and(|entry| {
                entry.crc() == crc && KitDoor::same_kit(entry.split_kit().1, snd, kit)
            })
        });
        let mut needs = Cost::default();
        if dedupe.is_none() {
            let slot = pool.first_free().ok_or(None)?;
            needs = needs + pool.needs(slot, snd, kit);
        }
        if let Some(src) = src.filter(SourceNeed::readable) {
            match pool.find_source(src.r).and_then(|id| pool.source(id)) {
                Some(e) if !e.absent() => {}
                found => {
                    if found.is_none() && pool.free_source().is_none() {
                        return Err(None);
                    }
                    needs = needs + source_cost(src.held);
                }
            }
        }
        if !pool.fits(needs) {
            return Err(Some(PoolFull {
                needs,
                free: pool.free(),
            }));
        }
        Ok(dedupe)
    }

    /// `r`'s Sound, in the scratch, into the first free slot (or the one
    /// holding it), with `staged`'s source, the Part loaded from it and,
    /// for a DRUM Sound, the Part's kit replaced by the file's: both
    /// confirmations re-checked and the scratch still this read's, then
    /// the budget, before anything moves. A refusal changes nothing.
    /// Only a read adopts, and only once:
    ///
    /// ```compile_fail,E0308
    /// use chimera_engine::project::{LibraryPart, Project, ReplaceGuard, TemplateCrc};
    /// fn f(p: &mut Project, t: TemplateCrc, s: LibraryPart) {
    ///     if let Ok(c) = ReplaceGuard::check(p, t, s) {
    ///         let _ = p.adopt(c, None);
    ///     }
    /// }
    /// ```
    #[optimize(size)]
    pub fn adopt(&mut self, r: ReadPart, staged: Option<Staged>) -> Result<Adopted, AdoptError> {
        if !r.go.still(self) || r.epoch != self.pool.scratch_epoch() {
            return Err(AdoptError::Changed);
        }
        let part = r.go.target().part();
        let need = staged.map(|s| match s {
            Staged::Read(n) => n,
            Staged::Missing(r) => SourceNeed {
                r,
                held: 0,
                on_card: false,
            },
            // On the card, absent until it streams: SOURCE MISSING, BUSY
            // over it while it loads (private #600).
            Staged::Streams(r) => SourceNeed {
                r,
                held: 0,
                on_card: true,
            },
        });
        let dedupe = self.library_needs(need).map_err(AdoptError::Full)?;
        match need {
            Some(n) if n.readable() => {
                self.pool
                    .source_commit(n.r, n.held)
                    .map_err(|f| AdoptError::Full(Some(f)))?;
            }
            // Absent; its slot, if every one is taken, refuses here:
            // nothing moved.
            Some(n) => {
                let id = self.pool.source_absent(n.r).ok_or(AdoptError::Full(None))?;
                self.pool.mark_absent(id, n.absence());
            }
            None => {}
        }
        let slot = match dedupe {
            Some(s) => s,
            None => {
                let s = self.pool.first_free().expect("library_needs found one");
                self.pool
                    .store_scratch(s, true, Some(self.kits.scratch()))
                    .expect("library_needs: it fits");
                s
            }
        };
        self.load_part(
            PartSource {
                part,
                from: PartFrom::Slot(slot),
            },
            crate::project::KitLanding::Keep,
        )
        .expect("a slot just checked or stored decodes");
        match r.kit {
            ReadKit::Found(found) => KitDoor::land(self, part, found),
            // Bank 2 closed at the read: the Part's kit stays.
            ReadKit::Closed => {}
        }
        Ok(Adopted {
            slot,
            deduped: dedupe.is_some(),
        })
    }
}
