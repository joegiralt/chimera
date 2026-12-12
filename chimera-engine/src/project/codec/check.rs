// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::addr::{BlockRef, Blocks};
use crate::block::DiskCode;
use crate::dsp::SendLevel;
use crate::dsp::fx_bus::{FX_SENDS, FxParams};
use crate::hw::MAX_PARTS;
use crate::midi_map::KeptMap;
use crate::name::SoundName;
use crate::orbit::records::read as read_orbit;
use crate::params::EngineType;
use crate::part::PartParams;
use crate::preset::Sound;
use crate::storage::{
    Check, Event, FileError, FileKind, MIGRATIONS, ReadTag, RecordTag, SoundCheck, TRANSLATIONS,
    decode_block,
};

use super::super::arena::{ARENA_BYTES, Cost, MAX_SOURCES};
use super::super::pool::{Stored, entry_len};
use super::super::sources::{SourceRef, SourceSet, ref_cost};
use super::super::{Origin, PartId, PartSet, Project, SlotId};
use super::kit::{KitRead, fill_pad_sounds};
use super::{
    CONTEXT_LEN, Context, Costs, FX_BLOCKS, FxBlocks, MixBlocks, ORIGIN_INIT, ORIGIN_SLOT,
    PART_CODE, Plan, ProjectCheck, ReadOrigin, old_sends, take,
};
use crate::storage::Side;

impl ProjectCheck {
    #[optimize(size)]
    pub fn new() -> Self {
        ProjectCheck {
            sound: SoundCheck::begin(None),
            costs: Costs::EMPTY,
            side: Side::A,
            plan: Plan::ALL,
            dropped_slots: 0,
            dropped_sources: 0,
            to_read: SourceSet::EMPTY,
            to_stream: SourceSet::EMPTY,
            context: Context::None,
            parts: PartSet::EMPTY,
            fx: false,
            fx_blocks: 0,
            mix: false,
            origin: false,
            kit: KitRead::NONE,
            slot_kit: super::super::KitScan::NEW,
            origins: [ReadOrigin::Missing; MAX_PARTS],
            lossy: false,
            over: false,
            old_sends: None,
        }
    }

    /// One event, written into `target` if there is one.
    ///
    /// `WrongKind`: not a project. `Corrupt`: a nameless header, a known
    /// record outside any context, a context repeated, a record the context
    /// doesn't hold or holds once read twice, a Sound's rule broken, an
    /// ORBIT record before the six Parts, or anything but ORBIT's after
    /// one, a `PoolSource` outside `Fx` (before it, or after a `Slot` or
    /// `Part`) or repeated. `Bounds`: an index out
    /// of range, a payload of the wrong shape, or a 33rd `PoolSource`.
    /// `BadName`: a context's name. An ORBIT record is never an error past
    /// its place: a bad one keeps the neutral base.
    ///
    /// `stage`: where pass 1 of a load decodes each `Slot`'s Sound whole,
    /// to cost it. Pass 2 decodes into `target`'s pool scratch and stores
    /// it. A check alone holds no Sound.
    #[optimize(size)]
    pub(super) fn step(
        &mut self,
        e: Event<'_>,
        target: Option<&mut Project>,
        stage: Option<&mut Sound>,
    ) -> Result<(), FileError> {
        let (tag, p) = match e {
            Event::Header(h) => {
                if h.kind != FileKind::Project {
                    return Err(FileError::WrongKind);
                }
                let name = h.name.ok_or(FileError::Corrupt)?;
                self.restart();
                if let Some(t) = target {
                    (self.dropped_slots, self.dropped_sources) =
                        (self.plan.dropped_slots, self.plan.dropped_sources);
                    // Every slot cleared: generations only move. The old
                    // sources retire, and their room must be free before
                    // anything is stored: pass 1 planned on the whole
                    // arena. Only an audio that stopped answering since
                    // `begin` leaves one pending.
                    t.pool.clear_all();
                    if !t.pool.sources_drain_timed() {
                        return Err(FileError::Bounds);
                    }
                    t.perf.fx = FxParams::default();
                    t.meta.name = name;
                    t.orbit.clear_for_load();
                }
                return Ok(());
            }
            Event::Record(tag, p) => (tag, p),
        };
        match (tag, self.context) {
            (ReadTag::Known(t), _) if t.is_orbit() => self.orbit(t, p, target, stage),
            (ReadTag::Unknown(_), Context::Orbit) => Ok(()),
            // Informational, skipped wherever it lands (Slot and Part reach
            // `SoundCheck`, which skips it too).
            (
                ReadTag::Known(RecordTag::Build | RecordTag::Note),
                Context::None | Context::Fx | Context::Orbit,
            ) => Ok(()),
            (ReadTag::Known(_), Context::Orbit) => Err(FileError::Corrupt),
            (ReadTag::Known(RecordTag::PoolSource), Context::Fx) => self.pool_source(p, target),
            (ReadTag::Known(RecordTag::PoolSource), _) => Err(FileError::Corrupt),
            (ReadTag::Known(t @ (RecordTag::Fx | RecordTag::Slot | RecordTag::Part)), _) => {
                self.open(t, p, target, stage)
            }
            (ReadTag::Unknown(_), Context::None | Context::Fx) => Ok(()),
            (ReadTag::Known(_), Context::None) => Err(FileError::Corrupt),
            (ReadTag::Known(RecordTag::Block), Context::Fx) => self.fx_block(p, target),
            (ReadTag::Known(_), Context::Fx) => Err(FileError::Corrupt),
            (_, Context::Slot(_)) => {
                let mut target = target;
                let kit = target
                    .as_deref_mut()
                    .map(|project| project.kits.scratch_mut());
                if super::super::KitDoor::scan(&mut self.slot_kit, &e, kit)? {
                    return Ok(());
                }
                let staged = stage.or(target.map(|t| {
                    let (scratch, kept) = t.pool.scratch_kept();
                    if let ReadTag::Known(k) = tag {
                        crate::midi_in::keep_map(kept, k, p);
                    }
                    scratch
                }));
                self.sound.step(e, staged)
            }
            (ReadTag::Known(RecordTag::Block), Context::Part(n))
                if p.first() == Some(&PART_CODE) =>
            {
                if core::mem::replace(&mut self.mix, true) {
                    return Err(FileError::Corrupt);
                }
                if let Some(s) = old_sends(p) {
                    self.old_sends = Some(s);
                    // All 0 moves nothing; every old file holds the ids.
                    self.lossy |= s != [SendLevel::OFF; FX_SENDS];
                }
                let mut mix = target.map(|t| MixBlocks(&mut t.perf.parts[n.index()].mix));
                decode_block(
                    p,
                    MIGRATIONS,
                    TRANSLATIONS,
                    mix.as_mut().map(|m| m as &mut dyn Blocks),
                )
                .map(drop)
            }
            (ReadTag::Known(RecordTag::Origin), Context::Part(n)) => {
                if core::mem::replace(&mut self.origin, true) {
                    return Err(FileError::Corrupt);
                }
                self.origins[n.index()] = match *p {
                    [ORIGIN_SLOT, s] => ReadOrigin::Slot(SlotId::new(s).ok_or(FileError::Bounds)?),
                    [ORIGIN_INIT, code] => ReadOrigin::Init(EngineType::from_disk_code(code)),
                    [_, _] => ReadOrigin::Init(None),
                    _ => return Err(FileError::Bounds),
                };
                Ok(())
            }
            (ReadTag::Known(RecordTag::Kit), Context::Part(n)) => {
                let kit = target.map(|t| t.kits.kit_mut(n));
                self.lossy |= self.kit.kit(p, kit)?;
                Ok(())
            }
            (ReadTag::Known(RecordTag::KitSound), Context::Part(n)) => {
                let kit = target.map(|t| t.kits.kit_mut(n));
                self.lossy |= self.kit.sound(p, kit)?;
                Ok(())
            }
            (ReadTag::Known(RecordTag::KitVariety), Context::Part(part)) => {
                let kit = target.map(|into| into.kits.kit_mut(part));
                // Bank 2's (ADR 0372): closed, kept unread (`Kit::kept_variety`).
                self.lossy |= crate::project::KitDoor::read_variety(&mut self.kit, p, kit)?;
                Ok(())
            }
            (ReadTag::Known(RecordTag::Controller), Context::Part(n)) => {
                let p = <&[u8; 16]>::try_from(p).map_err(|_| FileError::Bounds)?;
                // A name this firmware can't hold: the Part plays none.
                if let Some(c) = target.and_then(|t| t.ctl.get_mut(n.index())) {
                    *c = SoundName::from_padded(p).ok();
                }
                Ok(())
            }
            (ReadTag::Known(RecordTag::Scala), Context::Part(n)) => {
                // The stem, then (since long names, ADR 0259) the shown
                // name's id; a name this firmware can't hold: none.
                let (stem, id) = match p.len() {
                    8 | 12 => p.split_at(8),
                    _ => return Err(FileError::Bounds),
                };
                let stem = <&[u8; 8]>::try_from(stem).map_err(|_| FileError::Bounds)?;
                let id = id.try_into().map_or(0, u32::from_le_bytes);
                if let Some(t) = target {
                    let s = crate::tuning::ScalaName::from_padded(stem).map(|s| s.with_id(id));
                    t.set_scala(n, s);
                }
                Ok(())
            }
            (_, Context::Part(n)) => {
                if let Event::Record(ReadTag::Known(RecordTag::SourceRef), p) = e
                    && let Some(r) = SourceRef::from_bytes(p)
                    && let Some(k) = self.costs().refs().iter().position(|&x| x == r)
                {
                    self.costs_mut().part_used |= 1 << k;
                }
                // Pass 1 decodes the Part's Sound into the stage too, to cost
                // a streamed source's heads by its params (private #600).
                let staged = match target {
                    Some(t) => {
                        if let ReadTag::Known(k) = tag {
                            crate::midi_in::keep_map(&mut t.kept[n.index()], k, p);
                        }
                        Some(&mut *t.perf.parts[n.index()].sound)
                    }
                    None => stage,
                };
                self.sound.step(e, staged)
            }
        }
    }

    /// A pass's fresh start, in place: no whole `ProjectCheck` built on
    /// the stack. The side and the plan stay.
    #[optimize(size)]
    fn restart(&mut self) {
        self.sound = SoundCheck::begin(None);
        let c = self.costs_mut();
        (c.slots, c.n_refs, c.part_used) = (0, 0, 0);
        c.slot_costs.fill(0);
        c.heads.fill(None);
        (self.dropped_slots, self.dropped_sources) = (0, 0);
        (self.to_read, self.to_stream) = (SourceSet::EMPTY, SourceSet::EMPTY);
        (self.context, self.parts) = (Context::None, PartSet::EMPTY);
        (self.fx, self.fx_blocks, self.mix, self.origin) = (false, 0, false, false);
        self.kit = KitRead::NONE;
        self.origins = [ReadOrigin::Missing; MAX_PARTS];
        self.old_sends = None;
        (self.lossy, self.over) = (false, false);
    }

    #[optimize(size)]
    pub(super) fn costs(&self) -> &Costs {
        &self.costs
    }

    #[optimize(size)]
    fn costs_mut(&mut self) -> &mut Costs {
        &mut self.costs
    }

    /// A `PoolSource`: its ref, each once. Pass 2 makes it an absent
    /// entry, and marks it for the card read if the plan takes it.
    #[optimize(size)]
    fn pool_source(&mut self, p: &[u8], target: Option<&mut Project>) -> Result<(), FileError> {
        let r = SourceRef::from_bytes(p).ok_or(FileError::Bounds)?;
        let c = self.costs_mut();
        let k = c.refs().len();
        if k == MAX_SOURCES {
            return Err(FileError::Bounds);
        }
        if c.refs().contains(&r) {
            return Err(FileError::Corrupt);
        }
        (c.refs[k], c.n_refs) = (r, c.n_refs + 1);
        let Some(t) = target else { return Ok(()) };
        let bit = 1 << k;
        let planned = self.plan.sources & bit != 0;
        match t.pool.source_absent(r) {
            Some(id) if planned => self.to_read = self.to_read.with(id),
            Some(id) if self.plan.missing & bit != 0 => {
                t.pool.mark_absent(id, super::Absence::NotOnCard)
            }
            // Too big for the room: streamed if a TAPE Part plays it.
            Some(id) if cfg!(feature = "tape") => self.to_stream = self.to_stream.with(id),
            Some(_) => {}
            // No slot free: the ref is lost, and a save would drop it. A
            // ref the plan left out for room is counted already.
            None => {
                if planned || self.plan.missing & bit != 0 {
                    self.dropped_sources += 1;
                }
                self.lossy = true;
            }
        }
        Ok(())
    }

    /// An ORBIT record: the first closes the last Part, so all six must be
    /// read; then into the song.
    #[optimize(size)]
    fn orbit(
        &mut self,
        tag: RecordTag,
        p: &[u8],
        mut target: Option<&mut Project>,
        stage: Option<&mut Sound>,
    ) -> Result<(), FileError> {
        if self.context != Context::Orbit {
            if PartId::ALL.iter().any(|&n| !self.parts.contains(n)) {
                return Err(FileError::Corrupt);
            }
            self.close(target.as_deref_mut(), stage)?;
            self.context = Context::Orbit;
        }
        if !read_orbit(tag, p, target.map(|t| &mut t.orbit)) {
            self.lossy = true;
        }
        Ok(())
    }

    /// Closes the open context, then opens `tag`'s.
    #[optimize(size)]
    fn open(
        &mut self,
        tag: RecordTag,
        p: &[u8],
        mut target: Option<&mut Project>,
        mut stage: Option<&mut Sound>,
    ) -> Result<(), FileError> {
        self.close(target.as_deref_mut(), stage.as_deref_mut())?;
        if tag == RecordTag::Fx {
            if !p.is_empty() {
                return Err(FileError::Bounds);
            }
            if core::mem::replace(&mut self.fx, true) {
                return Err(FileError::Corrupt);
            }
            self.context = Context::Fx;
            return Ok(());
        }
        let Ok(&[index, ref name @ ..]) = <&[u8; CONTEXT_LEN]>::try_from(p) else {
            return Err(FileError::Bounds);
        };
        let name = SoundName::from_padded(name).map_err(|_| FileError::BadName)?;
        if tag == RecordTag::Slot {
            let s = SlotId::new(index).ok_or(FileError::Bounds)?;
            let bit = 1 << s.index();
            let c = self.costs_mut();
            if c.slots & bit != 0 {
                return Err(FileError::Corrupt);
            }
            c.slots |= bit;
            let kit = match target {
                Some(t) => {
                    t.pool.scratch_kept().1.clear();
                    Some(t.kits.scratch_mut())
                }
                None => None,
            };
            super::super::KitDoor::restart(&mut self.slot_kit, kit);
            self.context = Context::Slot(s);
        } else {
            let n = PartId::new(index).ok_or(FileError::Bounds)?;
            if self.parts.contains(n) {
                return Err(FileError::Corrupt);
            }
            self.parts = self.parts.with(n);
            if let Some(t) = target {
                let part = &mut t.perf.parts[n.index()];
                *part.sound = Sound::neutral(EngineType::Algo);
                t.kept[n.index()].clear();
                if let Some(c) = t.ctl.get_mut(n.index()) {
                    *c = None;
                }
                part.mix = PartParams::for_part(n.index());
                part.expression = crate::part::Expression::FULL;
                part.env = [0; 2];
                part.origin = Origin::Init(EngineType::Algo);
                t.set_scala(n, None);
                // A file from before kits has none: the default.
                t.kits.kit_mut(n).reset();
            }
            // Pass 1's stage: no source left from the last context.
            if let Some(st) = stage {
                st.source = None;
            }
            (self.mix, self.origin) = (false, false);
            self.kit = KitRead::NONE;
            self.old_sends = None;
            self.context = Context::Part(n);
        }
        self.sound = SoundCheck::begin(Some(name));
        Ok(())
    }

    /// A `Block` in `Fx`: an FX block, each once. A block this firmware
    /// doesn't know is checked and skipped.
    #[optimize(size)]
    fn fx_block(&mut self, p: &[u8], target: Option<&mut Project>) -> Result<(), FileError> {
        let &code = p.first().ok_or(FileError::Bounds)?;
        match FX_BLOCKS.iter().position(|b| b.disk_code() == Some(code)) {
            Some(i) => {
                let bit = 1 << i;
                if self.fx_blocks & bit != 0 {
                    return Err(FileError::Corrupt);
                }
                self.fx_blocks |= bit;
            }
            None if BlockRef::from_disk_code(code).is_some() => return Err(FileError::Corrupt),
            None => {}
        }
        let mut fx = target.map(|t| FxBlocks(&mut t.perf.fx));
        decode_block(
            p,
            MIGRATIONS,
            TRANSLATIONS,
            fx.as_mut().map(|f| f as &mut dyn Blocks),
        )
        .map(drop)
    }

    /// Ends a `Slot` or `Part`: its Sound's `finish`, which adds the routes.
    #[optimize(size)]
    fn close(
        &mut self,
        target: Option<&mut Project>,
        stage: Option<&mut Sound>,
    ) -> Result<(), FileError> {
        let r = self.close_sound(target, stage);
        // A kind read as W1: a save would write other bytes.
        self.over |= self.sound.over_budget();
        // So would a Sound read leniently, an entry skipped or defaulted:
        // one rule for every lossy decode (private #318, ADR 0312).
        self.lossy |= self.over || self.sound.skips() > 0;
        r
    }

    #[optimize(size)]
    fn close_sound(
        &mut self,
        target: Option<&mut Project>,
        stage: Option<&mut Sound>,
    ) -> Result<(), FileError> {
        match self.context {
            Context::Slot(s) => match (target, stage) {
                (Some(t), _) => {
                    self.sound.finish(Some(t.pool.scratch()))?;
                    if self.plan.slots & 1 << s.index() == 0 {
                        return Ok(());
                    }
                    // Its kept map record only in what the plan left over.
                    let record = t.pool.scratch_record_cost();
                    let keep = record <= self.plan.left;
                    if keep {
                        self.plan.left -= record;
                    }
                    let ready = Some((t.kits.scratch_mut(), &t.pool.scratch_ref().params));
                    let end = super::super::KitDoor::kit_end(&self.slot_kit, ready)?;
                    self.lossy |= end.lossy;
                    // A source still sounding from the last project can
                    // hold what the plan counted on: that slot didn't fit,
                    // or fit without its kit (lossy).
                    match t
                        .pool
                        .store_scratch(s, keep, end.cost.map(|_| t.kits.scratch()))
                    {
                        Ok(Stored::Whole) => {}
                        Ok(Stored::KitDropped) => self.lossy = true,
                        Err(_) => self.dropped_slots += 1,
                    }
                    Ok(())
                }
                (None, stage) => {
                    let mut stage = stage;
                    self.sound.finish(stage.as_deref_mut())?;
                    let end = super::super::KitDoor::kit_end(&self.slot_kit, None)?;
                    self.lossy |= end.lossy;
                    if let Some(stage) = stage {
                        let len = entry_len(stage, &KeptMap::EMPTY, None)
                            + end.cost.map_or(0, super::super::KitBytes::get);
                        let c = Cost::of(len).bytes();
                        self.costs_mut().slot_costs[s.index()] = c as u16;
                    }
                    Ok(())
                }
            },
            Context::Part(n) => {
                let Some(t) = target else {
                    return self.part_heads(stage);
                };
                let part = &mut t.perf.parts[n.index()];
                self.sound.finish(Some(&mut *part.sound))?;
                // ADR 0123: a Sound with no sends takes the Part's old ones.
                if let Some(s) = self.old_sends.take()
                    && part.sound.params.out.sends == [SendLevel::OFF; FX_SENDS]
                {
                    part.sound.params.out.sends = s;
                }
                // Here, the Sound finished (ADR 0269).
                let s = &part.sound.params;
                if self.kit.has_kit() && s.engine() == EngineType::Drum {
                    fill_pad_sounds(t.kits.kit_mut(n), self.kit.pads(), s);
                }
                Ok(())
            }
            Context::None | Context::Fx | Context::Orbit => Ok(()),
        }
    }

    /// Pass 1's Part closed into `stage`: if it is the first TAPE Part on
    /// a source, what that source's heads cost as it would stream them
    /// (private #600). The plan takes them for a source too big whole.
    #[inline(never)]
    #[optimize(size)]
    fn part_heads(&mut self, stage: Option<&mut Sound>) -> Result<(), FileError> {
        let Some(stage) = stage else {
            return self.sound.finish(None);
        };
        self.sound.finish(Some(&mut *stage))?;
        let c = self.costs_mut();
        let refs = &c.refs[..usize::from(c.n_refs)];
        let heads = &mut c.heads;
        super::LoadDoor::with(|d| d.ask(super::LoadAsk::PartHeads { stage, refs, heads }));
        Ok(())
    }

    /// The plan of this side's pass 1, against the whole arena: the
    /// sources a Part plays, the slots by index, then the other sources,
    /// each taken while it fits, at its listed size (`zones`, a ref's
    /// layout). A source not `present` on the card is neither taken nor
    /// counted.
    #[optimize(size)]
    pub(super) fn plan_load(&self, present: u32, zones: &[u8; MAX_SOURCES]) -> Plan {
        let c = self.costs();
        let mut left = ARENA_BYTES as u32;
        let refs = ((1u64 << c.n_refs) - 1) as u32;
        let mut p = Plan {
            slots: 0,
            sources: 0,
            missing: refs & !present,
            dropped_slots: 0,
            dropped_sources: 0,
            left: 0,
        };
        let sources = |part: bool, p: &mut Plan, left: &mut u32| {
            for (k, &r) in c.refs().iter().enumerate() {
                if (c.part_used & 1 << k != 0) != part || p.missing & 1 << k != 0 {
                    continue;
                }
                if take(left, ref_cost(r, zones[k])) {
                    p.sources |= 1 << k;
                } else {
                    p.dropped_sources += 1;
                }
            }
        };
        sources(true, &mut p, &mut left);
        // A Part's source too big whole, as it streams it: its heads' room
        // before the slots (private #600). Still counted left out, as pass 2's
        // streamed pass expects.
        let taken = p.sources | p.missing;
        super::LoadDoor::with(|d| {
            d.ask(super::LoadAsk::PlanHeads {
                part_used: c.part_used,
                taken,
                heads: &c.heads,
                left: &mut left,
            })
        });
        for s in SlotId::ALL
            .into_iter()
            .filter(|s| c.slots & 1 << s.index() != 0)
        {
            let cost = Cost::of(c.slot_costs[s.index()] as usize);
            if take(&mut left, Some(cost)) {
                p.slots |= 1 << s.index();
            } else {
                p.dropped_slots += 1;
            }
        }
        sources(false, &mut p, &mut left);
        p.left = left;
        p
    }

    /// Closes the last context; `Corrupt` unless all six Parts were read.
    /// Then resolves each Part's Origin against the pool as loaded.
    #[optimize(size)]
    pub(super) fn finish(
        &mut self,
        mut target: Option<&mut Project>,
        stage: Option<&mut Sound>,
    ) -> Result<(), FileError> {
        self.close(target.as_deref_mut(), stage)?;
        // A file from before ORBIT: a save adds its records.
        self.lossy |= self.context != Context::Orbit;
        self.context = Context::None;
        if PartId::ALL.iter().any(|&n| !self.parts.contains(n)) {
            return Err(FileError::Corrupt);
        }
        let Some(t) = target else {
            return Ok(());
        };
        // A save would write fewer slots than the file holds.
        self.lossy |= self.dropped_slots > 0;
        t.orbit.loaded();
        // A TAPE Part loads as TAPE, silent while bank 2 is closed (ADR 0141).
        for (part, read) in t.perf.parts.iter_mut().zip(self.origins) {
            let engine = part.sound.engine();
            part.origin = match read {
                ReadOrigin::Slot(slot) => match t.pool.get(slot) {
                    Some(s) => Origin::Slot {
                        slot,
                        generation: t.pool.generation(slot),
                        crc: s.crc(),
                    },
                    None => Origin::Init(engine),
                },
                ReadOrigin::Init(Some(e)) => Origin::Init(e),
                ReadOrigin::Init(None) | ReadOrigin::Missing => Origin::Init(engine),
            };
        }
        Ok(())
    }
}

impl Check for ProjectCheck {
    const KIND: FileKind = FileKind::Project;

    #[optimize(size)]
    fn event(&mut self, e: Event<'_>) -> Result<(), FileError> {
        self.step(e, None, None)
    }

    #[optimize(size)]
    fn end(&mut self) -> Result<(), FileError> {
        self.finish(None, None)
    }

    #[optimize(size)]
    fn side(&mut self, s: Side) {
        self.side = s;
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use chimera_hal::store::{ByteSink, StoreError};

    use crate::dsp::drum::types::Kit;
    use crate::midi_map::KeptMap;
    use crate::name::ProjectName;
    use crate::params::EngineType;
    use crate::preset::Sound;
    use crate::storage::{
        Check, DecodeInPlace, Event, FileKind, Framer, Generation, Header, ReadTag, RecordTag,
        write_file,
    };

    use super::super::super::arena::Cost;
    use super::super::super::pool::entry_len;
    use super::super::super::test_support::set_free_to;
    use super::super::super::{Project, SlotId};
    use super::super::kit::WHOLE_KIT_BYTES;
    use super::super::{ProjectDecoder, encode_project};

    struct Bytes(Vec<u8>);

    impl ByteSink for Bytes {
        fn put(&mut self, more: &[u8]) -> Result<(), StoreError> {
            self.0.extend_from_slice(more);
            Ok(())
        }
    }

    /// A project whose slot holds a DRUM Sound and `Kit::DEFAULT`, which
    /// doesn't vary: its file has no `KitVariety`.
    fn drum_slot_project(slot: SlotId) -> (Vec<u8>, Sound) {
        crate::bank2::DOOR_CELL.open_host_if_linked();
        let (mut proj, _) = Project::boxed();
        let drum = Sound::init(EngineType::Drum);
        proj.pool
            .store(slot, &drum, &KeptMap::EMPTY, Some(&Kit::DEFAULT))
            .expect("it fits");
        let header = Header {
            kind: FileKind::Project,
            generation: Generation::FIRST,
            name: Some(ProjectName::new("KITS").expect("a name")),
        };
        let mut file = Bytes(Vec::new());
        write_file(&mut file, &header, &mut |writer| {
            encode_project(&proj, writer)
        })
        .expect("a file");
        (file.0, drum)
    }

    /// Pass 1 counts a slot's kit at a whole kit's length, its
    /// `KitVariety` too, never the file's bytes (ADR 0391 point 5).
    #[test]
    fn the_plan_counts_a_slots_kit_whole() {
        let slot = SlotId::ALL[5];
        let (file, drum) = drum_slot_project(slot);
        let (mut into, _) = Project::boxed();
        let mut decoder = ProjectDecoder::new_for_test(&mut into);
        let mut framer = Framer::new(u32::try_from(file.len()).expect("small")).expect("a file");
        framer
            .push(&file, &mut |event| decoder.event(event))
            .expect("pass 1");
        framer.finish().expect("whole");
        decoder.end().expect("pass 1 ends");
        let whole = entry_len(&drum, &KeptMap::EMPTY, None) + WHOLE_KIT_BYTES;
        assert_eq!(
            usize::from(decoder.check.costs().slot_costs[slot.index()]),
            Cost::of(whole).bytes() as usize
        );
    }

    /// A slot that fits pass 2 only without its kit keeps its Sound, and
    /// the load is lossy (ADR 0312, 0391).
    #[test]
    fn a_slot_stored_without_its_kit_makes_the_load_lossy() {
        // The last slot: the template's are stored before it.
        let slot = SlotId::ALL[127];
        let (file, drum) = drum_slot_project(slot);
        let (mut into, _) = Project::boxed();
        let alone = Cost::of(entry_len(&drum, &KeptMap::EMPTY, None));
        let mut decoder = ProjectDecoder::new_for_test(&mut into);
        let mut framer = Framer::new(u32::try_from(file.len()).expect("small")).expect("a file");
        framer
            .push(&file, &mut |event| {
                let ours = matches!(
                    event,
                    Event::Record(ReadTag::Known(RecordTag::Slot), [127, ..])
                );
                decoder.apply(event)?;
                // The slot opened: room for its Sound alone.
                if ours {
                    set_free_to(decoder.target, alone);
                }
                Ok(())
            })
            .expect("pass 2");
        framer.finish().expect("whole");
        DecodeInPlace::finish(&mut decoder).expect("pass 2 ends");
        assert!(decoder.lossy(), "the kit was dropped");
        let entry = into.pool.get(slot).expect("the Sound is stored");
        assert_eq!(entry.split_kit().1, None, "without its kit");
    }
}
