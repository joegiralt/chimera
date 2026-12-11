// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! A project as card records (projects spec § Format): `Fx` and its five
//! blocks, a `PoolSource` per pool source in slot order (ADR 0087: its
//! ref, never audio), then `Slot` and its Sound per filled slot, then each
//! `Part`: its
//! Sound, `Block(Part)` (the mix) and `Origin`; then ORBIT's records
//! (`orbit::records`). `Slot`, `Part` and `Fx` open a context; the records
//! after one belong to it. An ORBIT record closes the last Part's.
//!
//! A slot's Sound is decoded whole, then encoded into the pool's arena as
//! `encode_sound` writes it today (ADR 0087): a file from before sparse
//! Sounds loads sparse.
//!
//! Pass 1 costs the slots and the sources' refs, with no card read. Before
//! pass 2, one listing of `/CHIMERA/TAPES` tells which refs are on the
//! card, and the picked side's plan takes, against the whole arena: the
//! sources a Part plays, then the slots by index, then the other sources,
//! each while it fits. Then the load's epoch fades every voice, and pass 2
//! starts only once no voice holds a source (ADR 0099). Pass 2
//! retires the old sources into a drained arena and follows the plan; each
//! source becomes an absent entry, and the loader reads the planned ones
//! from the card after it.

use chimera_hal::store::{Dir, Store, StoreError};

use crate::addr::{BlockRead, BlockRef, BlockView, BlockViewMut, Blocks};
use crate::block::Block;
use crate::dsp::SendLevel;
use crate::dsp::fx_bus::{FX_SENDS, FxParams};
use crate::hw::MAX_PARTS;
use crate::params::EngineType;
use crate::part::PartParams;
use crate::storage::{
    Check, DecodeInPlace, ENTRY_LEN, Event, FileError, FileKind, LoadError, Ready, SoundCheck,
    listed_zones, source_file,
};

use super::arena::{Cost, MAX_SOURCES};
use super::sources::{SourceRef, SourceSet};
use super::streamed::HeadsCost;
use super::swap::{LoadLink, Swap};
use super::{Absence, LoadAsk, LoadDoor, PartId, PartSet, Project, SlotId};
use crate::preset::MAX_SOUNDS;
use crate::storage::Side;

mod check;
mod encode;
mod kit;

pub use encode::{encode_new_project, encode_project, project_crc};
pub(super) use kit::{KitRead, fill_pad_sounds, put_kit, put_kit_sounds, put_kit_variety};

const FX_BLOCKS: [BlockRef; 5] = [
    BlockRef::Chorus,
    BlockRef::Delay,
    BlockRef::Reverb,
    BlockRef::Tape,
    BlockRef::Comp,
];

const PART_CODE: u8 = match BlockRef::Part.disk_code() {
    Some(c) => c,
    None => panic!("PART is stored"),
};

/// The sends the Part's mix held before ADR 0123 (PART ids 5-7).
const OLD_SEND_IDS: [u8; FX_SENDS] = [5, 6, 7];

/// A PART payload's old sends: non-finite as 0, the rest in 0..=1; `None`
/// when it holds none.
#[optimize(size)]
fn old_sends(payload: &[u8]) -> Option<[SendLevel; FX_SENDS]> {
    let mut out = [SendLevel::OFF; FX_SENDS];
    let mut any = false;
    for e in payload.get(1..)?.chunks(ENTRY_LEN) {
        let [id, a, b, c, d] = *e else { continue };
        if let Some(k) = OLD_SEND_IDS.iter().position(|&x| x == id) {
            let v = f32::from_le_bytes([a, b, c, d]);
            out[k] = SendLevel::new(if v.is_finite() { v } else { 0.0 });
            any = true;
        }
    }
    any.then_some(out)
}

/// A `Slot` or `Part` payload: the index, then the padded name.
const CONTEXT_LEN: usize = 1 + 16;

pub(super) const ORIGIN_SLOT: u8 = 0;
pub(super) const ORIGIN_INIT: u8 = 1;

#[optimize(size)]
fn fx_block(fx: &FxParams, b: BlockRef) -> Option<&dyn Block> {
    Some(match b {
        BlockRef::Chorus => &fx.chorus,
        BlockRef::Delay => &fx.delay,
        BlockRef::Reverb => &fx.reverb,
        BlockRef::Tape => &fx.tape,
        BlockRef::Comp => &fx.comp,
        _ => return None,
    })
}

/// The FX as the blocks a `Block` record can reach in the `Fx` context.
struct FxBlocks<'a>(&'a mut FxParams);

impl BlockRead for FxBlocks<'_> {
    #[optimize(size)]
    fn block(&self, b: BlockRef) -> Option<BlockView<'_>> {
        fx_block(self.0, b).map(BlockView::Plain)
    }
}

impl Blocks for FxBlocks<'_> {
    #[optimize(size)]
    fn block_mut(&mut self, b: BlockRef) -> Option<BlockViewMut<'_>> {
        let fx = &mut *self.0;
        Some(BlockViewMut::Plain(match b {
            BlockRef::Chorus => &mut fx.chorus,
            BlockRef::Delay => &mut fx.delay,
            BlockRef::Reverb => &mut fx.reverb,
            BlockRef::Tape => &mut fx.tape,
            BlockRef::Comp => &mut fx.comp,
            _ => return None,
        }))
    }
}

/// A Part's mix as the one block `Block(Part)` reaches.
struct MixBlocks<'a>(&'a mut PartParams);

impl BlockRead for MixBlocks<'_> {
    #[optimize(size)]
    fn block(&self, b: BlockRef) -> Option<BlockView<'_>> {
        (b == BlockRef::Part).then_some(BlockView::Plain(&*self.0))
    }
}

impl Blocks for MixBlocks<'_> {
    #[optimize(size)]
    fn block_mut(&mut self, b: BlockRef) -> Option<BlockViewMut<'_>> {
        (b == BlockRef::Part).then_some(BlockViewMut::Plain(&mut *self.0))
    }
}

/// The context the records belong to: the last `Fx`, `Slot` or `Part`,
/// or ORBIT's, which is last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Context {
    None,
    Fx,
    Slot(SlotId),
    Part(PartId),
    Orbit,
}

/// A Part's `Origin` record as read; `finish` resolves it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReadOrigin {
    Missing,
    Slot(SlotId),
    /// `None`: an engine (or an origin kind) this firmware doesn't know.
    Init(Option<EngineType>),
}

/// What a load takes of a file (ADR 0087): its slots and sources (a bit
/// each, sources by `PoolSource` record in file order), the sources not on
/// the card, and how many it leaves out for want of room.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Plan {
    slots: u128,
    sources: u32,
    missing: u32,
    dropped_slots: u8,
    dropped_sources: u8,
    /// Arena bytes the plan leaves over: a slot's kept map record takes
    /// only these, never a planned Sound's or source's (private #862).
    left: u32,
}

impl Plan {
    /// No plan made: take everything the arena does.
    const ALL: Plan = Plan {
        slots: u128::MAX,
        sources: u32::MAX,
        missing: 0,
        dropped_slots: 0,
        dropped_sources: 0,
        left: u32::MAX,
    };
}

/// One side's pass 1, what its plan needs: the slots read and each one's
/// arena bytes, the `PoolSource` refs in file order, and the ones a Part's
/// Sound plays (a bit each in `refs`).
#[derive(Clone, Copy, Debug)]
struct Costs {
    slots: u128,
    slot_costs: [u16; MAX_SOUNDS],
    refs: [SourceRef; MAX_SOURCES],
    n_refs: u8,
    part_used: u32,
    /// What each ref's heads cost the arena, in granules, as a TAPE Part
    /// would stream it (private #600); `None` until one costs it, or if it can't.
    heads: [Option<HeadsCost>; MAX_SOURCES],
}

impl Costs {
    const EMPTY: Costs = Costs {
        slots: 0,
        slot_costs: [0; MAX_SOUNDS],
        refs: [SourceRef {
            crc: 0,
            frames: 0,
            rate: 0,
        }; MAX_SOURCES],
        n_refs: 0,
        part_used: 0,
        heads: [None; MAX_SOURCES],
    };

    #[optimize(size)]
    fn refs(&self) -> &[SourceRef] {
        &self.refs[..self.n_refs as usize]
    }
}

/// Takes `c` from `left` if it fits.
#[optimize(size)]
fn take(left: &mut u32, c: Option<Cost>) -> bool {
    match c {
        Some(c) if c.bytes() <= *left => {
            *left -= c.bytes();
            true
        }
        _ => false,
    }
}

/// Checks a project file's events: pass 1, which touches nothing.
/// `ProjectDecoder` runs the same checks in pass 2, writing its target.
pub struct ProjectCheck {
    /// The open context's Sound: a fresh one per `Slot` and `Part`.
    sound: SoundCheck,
    /// The pass 1 of `side`, the side read now (`ProjectDecoder` keeps the
    /// other's).
    costs: Costs,
    side: Side,
    /// Pass 2's plan, made before it (`ProjectDecoder::begin`), and what
    /// it left out so far.
    plan: Plan,
    dropped_slots: u8,
    dropped_sources: u8,
    /// Pass 2's absent entries the plan takes: the loader reads them.
    to_read: SourceSet,
    /// Pass 2's absent entries the plan left out for room: the loader
    /// streams those a TAPE Part plays (slice 1 § 5.6).
    to_stream: SourceSet,
    context: Context,
    parts: PartSet,
    fx: bool,
    /// The FX blocks read, a bit each in `FX_BLOCKS` order.
    fx_blocks: u8,
    /// The open Part's mix, Origin and kit were read, and the pads whose
    /// `KitSound` was.
    mix: bool,
    origin: bool,
    kit: KitRead,
    /// The open `Slot`'s kit (ADR 0391), and its records' bytes.
    slot_kit: super::KitScan,
    slot_kit_bytes: u16,
    origins: [ReadOrigin; MAX_PARTS],
    /// The open Part's pre-ADR-0123 sends (PART ids 5-7), for its Sound.
    old_sends: Option<[SendLevel; FX_SENDS]>,
    /// Pass 2 took less than the file holds: an ORBIT record skipped or a
    /// value in it defaulted, or no ORBIT records at all (ADR 0078). A save
    /// would write other bytes, so the load is not Saved.
    lossy: bool,
    /// Pass 2 read a Sound's operator kinds past the formant budget as W1.
    over: bool,
}

const _: () = assert!(SlotId::ALL.len() <= u128::BITS as usize);

impl Default for ProjectCheck {
    #[optimize(size)]
    fn default() -> Self {
        Self::new()
    }
}

/// Decodes a project file into `target` in place: pass 1 checks, pass 2
/// writes as it reads. There is no staging copy, so a pass 2 that fails
/// leaves `target` part written (the loader falls back to NEW).
///
/// It replaces the whole project, so only the guarded load makes one:
///
/// ```compile_fail,E0624
/// use chimera_engine::project::{Project, ProjectDecoder};
/// fn f(p: &mut Project) {
///     let _ = ProjectDecoder::new(p);
/// }
/// ```
pub struct ProjectDecoder<'a> {
    check: ProjectCheck,
    /// The pass 1 costs of the side `check` isn't on: the plan is made for
    /// the side picked, after both are read.
    other: Costs,
    target: &'a mut Project,
    /// The epoch `begin` bumps; none at boot, where nothing sounds.
    link: Option<&'a LoadLink>,
    swap: Option<Swap>,
}

impl<'a> ProjectDecoder<'a> {
    #[optimize(size)]
    pub(crate) fn new(target: &'a mut Project, link: Option<&'a LoadLink>) -> Self {
        target.bump();
        ProjectDecoder {
            check: ProjectCheck::new(),
            other: Costs::EMPTY,
            target,
            link,
            swap: None,
        }
    }

    /// `new` with no epoch, for tests.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    #[optimize(size)]
    pub fn new_for_test(target: &'a mut Project) -> Self {
        Self::new(target, None)
    }

    /// The epoch `begin` bumped, if it did: the caller settles it and
    /// publishes, whatever came of the load.
    #[optimize(size)]
    pub(crate) fn take_swap(&mut self) -> Option<Swap> {
        self.swap.take()
    }

    /// After pass 2: the sources the loader reads from the card, each an
    /// absent entry until it does.
    #[optimize(size)]
    pub(crate) fn to_read(&self) -> SourceSet {
        self.check.to_read
    }

    /// After pass 2: the sources too big for the arena's room, each an
    /// absent entry: the loader streams those a TAPE Part plays.
    #[optimize(size)]
    pub(crate) fn to_stream(&self) -> SourceSet {
        self.check.to_stream
    }

    /// After `begin`: the refs `/CHIMERA/TAPES` doesn't list.
    #[optimize(size)]
    pub(crate) fn missing(&self) -> u8 {
        self.check.plan.missing.count_ones() as u8
    }

    /// After pass 2: the Sounds and sources the arena didn't take.
    #[optimize(size)]
    pub(crate) fn dropped(&self) -> (u8, u8) {
        (self.check.dropped_slots, self.check.dropped_sources)
    }

    /// After pass 2: the project holds less than the file, or other bytes
    /// than a save would write (ADR 0078). The load is then not Saved.
    #[optimize(size)]
    pub fn lossy(&self) -> bool {
        self.check.lossy
    }

    /// After pass 2: a Sound's operator kinds past the formant budget read
    /// as W1 (`SoundCheck::over_budget`).
    #[optimize(size)]
    pub fn over_budget(&self) -> bool {
        self.check.over
    }
}

impl Check for ProjectDecoder<'_> {
    const KIND: FileKind = FileKind::Project;

    #[optimize(size)]
    fn event(&mut self, e: Event<'_>) -> Result<(), FileError> {
        // The pool's scratch only: nothing a pass 1 refusal could leave.
        self.check.step(e, None, Some(self.target.pool.scratch()))
    }

    #[optimize(size)]
    fn end(&mut self) -> Result<(), FileError> {
        self.check.finish(None, Some(self.target.pool.scratch()))
    }

    /// Keeps each side's costs: the side read last moves to `other`.
    #[optimize(size)]
    fn side(&mut self, s: Side) {
        if s != self.check.side {
            core::mem::swap(&mut self.check.costs, &mut self.other);
        }
        self.check.side = s;
    }
}

impl DecodeInPlace for ProjectDecoder<'_> {
    /// Plans the picked side against the refs `/CHIMERA/TAPES` lists (names
    /// and sizes, no data read), then bumps the epoch (ADR 0046's kill) and
    /// waits for every voice to let go of its source. `Busy` when one
    /// doesn't: nothing is touched, and the caller still publishes.
    #[optimize(size)]
    fn begin<S: Store>(&mut self, s: &mut S, r: &Ready) -> Result<(), LoadError> {
        let (mut present, mut zones) = (0u32, [0u8; MAX_SOURCES]);
        let refs = self.check.costs().refs();
        let listed = s.list(r.volume(), Dir::Tapes, &mut |name, size| {
            for (k, &x) in refs.iter().enumerate() {
                if name != source_file(x) {
                    continue;
                }
                if let Some(n) = listed_zones(x, size) {
                    present |= 1 << k;
                    zones[k] = n;
                }
            }
        });
        match listed {
            Ok(()) | Err(StoreError::NotFound) => {}
            Err(e) => return Err(LoadError::Store(e)),
        }
        self.check.plan = self.check.plan_load(present, &zones);
        self.swap = self.link.map(LoadLink::bump);
        let acked = |s: &Swap| self.link.is_some_and(|l| l.acked(s.epoch()));
        if !self
            .target
            .pool
            .quiet_timed(|| self.swap.as_ref().is_none_or(acked))
        {
            return Err(LoadError::Busy);
        }
        Ok(())
    }

    #[optimize(size)]
    fn apply(&mut self, e: Event<'_>) -> Result<(), FileError> {
        self.check.step(e, Some(self.target), None)
    }

    #[optimize(size)]
    fn finish(&mut self) -> Result<(), FileError> {
        self.check.finish(Some(self.target), None)
    }
}
