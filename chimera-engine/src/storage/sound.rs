// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! A Sound as card records: `Engine` first, a `Block` per voice block, then
//! `Registry`, `ModDests` and `Routes` (ADR 0045).

use chimera_hal::store::StoreError;

use super::{SourceRef, TapeSource, ZoneTune};
use crate::addr::{BlockRead, BlockRef, Blocks, ParamAddr};
use crate::block::{DiskCode, ParamId};
use crate::dsp::algo::params::AlgoOpParams;
use crate::dsp::voice_fx::legacy::{Legacy, legacy_fx};
use crate::midi_map::MidiMap;
use crate::midi_map::codec::MapRecord;
use crate::mod_path::{LABEL_LEN, MAX_REGISTRY_DESTS, ModDestRegistry};
use crate::modulation::{
    FixedCol, MAX_MOD_DESTS, MAX_MOD_SOURCES, ModSource, ModState, SourceBits,
};
use crate::name::SoundName;
use crate::params::{EngineType, FilterParams, ParamSnapshot};
use crate::preset::Sound;
use crate::taps::{Jack, TapRoutes};

use super::block_codec::{ByteSet, ENTRY_LEN, decode_block, encode_block};
use super::codes::{DiskAddr, MIGRATIONS, TRANSLATIONS, ValidAddr, readdress};
use super::file::{Check, Decode};
use super::frame::{Event, FileError, FileKind};
use super::record::records_crc;
use super::record::{MAX_RECORD_LEN, ReadTag, RecordBuf, RecordTag, RecordWriter};

const REGISTRY_ENTRY_LEN: usize = 2 + LABEL_LEN;
const ROUTE_LEN: usize = 4;
/// The sources `Routes` holds, the first eight (the jacks' too); the
/// performance rows after them go to `PerfRoutes` (ADR 0236).
const ROUTES_SOURCES: usize = 8;
const JACK_SOURCES: SourceBits = (1 << ROUTES_SOURCES) - 1;
/// Every source into every registry column and every fixed one.
const COLS: usize = MAX_MOD_DESTS + FixedCol::ALL.len();
const MAX_ROUTES: usize = ROUTES_SOURCES * COLS;
const MAX_PERF_ROUTES: usize = (MAX_MOD_SOURCES - ROUTES_SOURCES) * COLS;
const _: () = assert!(MAX_ROUTES * ROUTE_LEN <= MAX_RECORD_LEN);
const _: () = assert!(MAX_PERF_ROUTES * ROUTE_LEN <= MAX_RECORD_LEN);
const _: () = assert!(MAX_REGISTRY_DESTS * REGISTRY_ENTRY_LEN <= MAX_RECORD_LEN);

/// The most a Sound costs in the pool: its 16 B name and its sparse records
/// with every param off neutral, a full registry, every route and tap, a
/// `SourceRef`, a 24-zone `ZoneTune`, a full `Bindings` (49 B over
/// `MidiMap`'s 84) and a full `PerfRoutes` (4 + 240 B: ADR 0236's two rows
/// and SLIDE's, ADR 0252), rounded up to 16 B. A PRISM Sound's, the
/// largest: four tones of two blocks each (ALGO's worst is 2 721 B; ADR
/// 0413). It bounds a record, not RAM: no buffer is sized by it.
/// `sparse_bound` pins it.
pub const MAX_SOUND_COST: usize = 3104;

impl Sound {
    /// The frozen base a file decodes onto: every param at its v1 default,
    /// no routes, an empty registry. Not `init`, whose routes may change,
    /// nor today's defaults: OUT LEVEL 0.8 and RR 8, as before ADR 0063
    /// moved INIT's.
    ///
    /// A format contract (ADR 0087): `encode_sound` omits every param at
    /// these values, so changing one changes every saved Sound. It needs a
    /// migration in the same commit; `neutral_v1.txt` pins it.
    // Not size-optimised: its frame grows on the stack check's deepest chain (ADR 0267).
    pub fn neutral(engine: EngineType) -> Sound {
        Sound {
            name: Sound::init_name(),
            params: neutral_params(engine),
            mod_state: ModState::with_sources(MAX_MOD_SOURCES),
            dest_registry: ModDestRegistry::new(),
            source: None,
            map: MidiMap::EMPTY,
        }
    }
}

/// `Sound::neutral`'s params, without the rest of a Sound. Out of line:
/// inlined into each caller it cost 1.2 KB of flash.
#[inline(never)]
// Not size-optimised: its frame grows on the stack check's deepest chain (ADR 0267).
fn neutral_params(engine: EngineType) -> ParamSnapshot {
    let mut params = ParamSnapshot::for_engine(engine);
    params.out.volume = 0.8;
    params.legacy_rr = crate::params::LegacyRr::NONE;
    if let Some(algo) = params.algo_mut() {
        for op_params in &mut algo.ops {
            op_params.rr = 8;
        }
    }
    params
}

/// The ALGO operator record another engine's Sound has always written,
/// INIT's RR 5 (ADR 0063: the neutral's stayed 8), if `legacy_rr` holds
/// it (ADR 0413): its files and the factory blob re-encode byte for byte.
#[optimize(size)]
fn legacy_rr_record(params: &ParamSnapshot, block: BlockRef) -> Option<[u8; 6]> {
    let BlockRef::AlgoOp(op) = block else {
        return None;
    };
    match params.engine() {
        // A new engine never writes them (ADR 0413).
        EngineType::Algo | EngineType::Prism => None,
        EngineType::Modal | EngineType::Tape | EngineType::Va | EngineType::Drum => {
            if !params.legacy_rr.has(op) {
                return None;
            }
            let [rr0, rr1, rr2, rr3] = f32::from(AlgoOpParams::DEFAULT.rr).to_le_bytes();
            Some([block.disk_code()?, AlgoOpParams::RR.0, rr0, rr1, rr2, rr3])
        }
    }
}

/// `a`'s (block code, param id). Every address a Sound routes is modulatable,
/// so its block is stored.
#[optimize(size)]
pub(crate) fn addr_code(a: ParamAddr) -> [u8; 2] {
    [a.block.disk_code().expect("a stored block"), a.param.0]
}

/// The stored address with these codes, if this firmware has it; a
/// retired one through `READDRESS` (DRIVE's routes land on LEVEL).
#[optimize(size)]
pub(crate) fn addr_of(block: u8, id: u8) -> Option<ParamAddr> {
    if let Some(a) = readdress(DiskAddr {
        block,
        id: ParamId(id),
    }) {
        return Some(a);
    }
    let b = BlockRef::from_disk_code(block)?;
    ValidAddr::find(b, ParamId(id)).map(ValidAddr::addr)
}

/// `Engine`, a `Block` per voice block holding only the params off
/// `Sound::neutral` (none: no record), then `Registry`, `ModDests`,
/// `Routes`, and its `SourceRef` and `ZoneTune` if it has them.
#[optimize(size)]
pub fn encode_sound(s: &Sound, w: &mut RecordWriter<'_>) -> Result<(), StoreError> {
    w.put(RecordTag::Engine, &[s.engine().disk_code()])?;
    encode_sound_body(s, w)
}

/// Everything `encode_sound` writes after `Engine`.
#[optimize(size)]
pub(crate) fn encode_sound_body(s: &Sound, w: &mut RecordWriter<'_>) -> Result<(), StoreError> {
    // One buffer for every record: this frame is charged to each pointer
    // call (ADR 0025's stack check), so it holds one, not one per record.
    let mut r = RecordBuf::new();
    // A jack at the value `infer_jacks` would give it is omitted like a
    // neutral param, so a sparse round trip reloads it unchanged.
    let mut neutral = neutral_params(s.engine());
    infer_jacks(&mut neutral.filter, &s.mod_state, true, true);
    for b in BlockRef::ALL {
        if let Some(blk) = s.params.block(b) {
            r.clear();
            if encode_block(b, &*blk, neutral.block(b).as_deref(), &mut r) > 0 {
                w.put(RecordTag::Block, r.as_slice())?;
            }
        } else if let Some(record) = legacy_rr_record(&s.params, b) {
            w.put(RecordTag::Block, &record)?;
        }
    }

    r.clear();
    for e in (0..s.dest_registry.len()).filter_map(|i| s.dest_registry.get(i)) {
        r.bytes(&addr_code(e.addr));
        r.bytes(&e.label);
    }
    w.put(RecordTag::Registry, r.as_slice())?;

    let m = &s.mod_state;
    r.clear();
    // `Routes`' sources: decode reads every source whatever this says.
    r.u8(m.num_sources().min(ROUTES_SOURCES) as u8);
    for d in 0..m.num_dests() {
        r.bytes(&addr_code(m.dest(d)));
    }
    w.put(RecordTag::ModDests, r.as_slice())?;

    r.clear();
    encode_routes(m, false, &mut r);
    w.put(RecordTag::Routes, r.as_slice())?;
    r.clear();
    encode_routes(m, true, &mut r);
    if !r.as_slice().is_empty() {
        w.put(RecordTag::PerfRoutes, r.as_slice())?;
    }

    let taps = &s.params.taps;
    if !taps.is_empty() {
        r.clear();
        for (op, c, a) in taps.entries() {
            r.u8(Jack::Tap(op).disk_code());
            r.bytes(&addr_code(c.addr()));
            r.u8(a as u8);
        }
        w.put(RecordTag::TapRoutes, r.as_slice())?;
    }
    if let Some(src) = s.source {
        w.put(RecordTag::SourceRef, &src.r.to_bytes())?;
        if let Some(t) = src.tune {
            w.put(RecordTag::ZoneTune, t.record())?;
        }
    }
    if !s.map.is_empty() {
        // Behind the door: closed, no map record (spec § 6.4).
        r.clear();
        crate::midi_in::encode_map(&s.map, &mut r);
        if !r.as_slice().is_empty() {
            w.put(RecordTag::Bindings, r.as_slice())?;
        }
    }
    Ok(())
}

/// The routes of the performance rows (`perf`) or of the others: registry
/// columns, then the fixed ones, by address (no ModDests).
#[optimize(size)]
fn encode_routes(m: &ModState, perf: bool, r: &mut RecordBuf) {
    let cols = (0..m.num_dests()).map(|d| (m.dest(d), m.present(d)));
    let fixed = FixedCol::ALL.map(|c| (c.addr(), m.fixed_present(c)));
    for (d, (addr, bits)) in cols.chain(fixed).enumerate() {
        for src in ModSource::ALL {
            if src.is_perf() == perf && bits & 1 << src.index() != 0 {
                let a = match FixedCol::of(addr) {
                    Some(c) => m.fixed_amount(src.index(), c),
                    None => m.amount(src.index(), d),
                };
                r.u8(src.disk_code());
                r.bytes(&addr_code(addr));
                r.u8(a as u8);
            }
        }
    }
}

/// The CRC of the Sound's padded name, then `encode_sound`'s bytes: equal
/// for Sounds a card round trip can't tell apart.
#[optimize(size)]
pub fn sound_crc(s: &Sound) -> u32 {
    records_crc(&s.name.padded(), |w| encode_sound(s, w))
}

/// A record's bit in `SoundCheck::seen`; `Block` repeats per block code.
#[optimize(size)]
const fn once_bit(tag: RecordTag) -> u16 {
    match tag {
        RecordTag::Block => 0,
        RecordTag::Engine => 1,
        RecordTag::Registry => 1 << 1,
        RecordTag::ModDests => 1 << 2,
        RecordTag::Routes => 1 << 3,
        RecordTag::LastProject => 1 << 4,
        RecordTag::SourceRef => 1 << 5,
        RecordTag::ZoneTune => 1 << 6,
        RecordTag::TapRoutes => 1 << 7,
        RecordTag::MidiMap => 1 << 8,
        RecordTag::Bindings => 1 << 9,
        RecordTag::PerfRoutes => 1 << 10,
        // Skipped before `once` is asked.
        RecordTag::Build | RecordTag::Note => 0,
        // A project's own records: refused before `once` is asked.
        RecordTag::Slot
        | RecordTag::Part
        | RecordTag::Fx
        | RecordTag::Origin
        | RecordTag::Tempo
        | RecordTag::OrbitBlock
        | RecordTag::OrbitNotes
        | RecordTag::OrbitChord
        | RecordTag::Orbit
        | RecordTag::OrbitScale
        | RecordTag::PoolSource
        | RecordTag::SourceHead
        | RecordTag::SourceData
        | RecordTag::SourceZones
        | RecordTag::Controller
        | RecordTag::Scala
        | RecordTag::Kit
        | RecordTag::KitSound
        | RecordTag::KitVariety
        | RecordTag::MapSection
        | RecordTag::MapRows => 0,
    }
}

/// Checks a Sound file's events: pass 1, which touches nothing. A pass
/// starts at the header. `SoundDecoder` runs the same checks in pass 2,
/// onto the Sound it stages.
pub struct SoundCheck {
    name: Option<SoundName>,
    /// The Engine record was read: every other record may follow.
    engine: bool,
    /// The records read, so none we write once repeats: a bit per singleton
    /// tag, and the block codes.
    seen: u16,
    blocks: ByteSet,
    /// Applied at the end, once the `ModDests` they index are known.
    routes: [u8; MAX_RECORD_LEN],
    routes_len: usize,
    /// The Filter block record held FM3 IN and QM IN: else `infer_jacks`.
    had_fm3: bool,
    had_qm: bool,
    /// DRV's and the folder's retired values, by old id (spec § Loading
    /// old Sounds): applied to the FX slot at `finish`.
    legacy: Legacy,
    /// The file tapped the old fold's FOLD (an ALGO FX tap).
    fold_tap: bool,
    /// Entries pass 2 dropped from this file; 0 in pass 1.
    skips: u16,
    /// Pass 2's codes the formant budget refused in file order, the first
    /// `n_refused`, retried at `finish`: the budget's floor rises with a
    /// FRMT, so a Sound that fits whole needn't fit operator by operator.
    refused: [Refused; REFUSED],
    n_refused: usize,
    /// Pass 2 refused an operator kind over the formant budget.
    over: bool,
}

/// A code refused, and where: its block's disk code and its id.
type Refused = [u8; 3];

/// Six operators' WAVE, and ALG A and B.
const REFUSED: usize = crate::dsp::algo::plan::OPS + 2;

impl SoundCheck {
    #[optimize(size)]
    pub fn new() -> Self {
        Self::begin(None)
    }

    /// A Sound past its header: a project's context, whose record names it.
    #[optimize(size)]
    pub(crate) fn begin(name: Option<SoundName>) -> Self {
        SoundCheck {
            name,
            engine: false,
            seen: 0,
            blocks: ByteSet::new(),
            routes: [0; MAX_RECORD_LEN],
            routes_len: 0,
            had_fm3: false,
            had_qm: false,
            legacy: Legacy::default(),
            fold_tap: false,
            skips: 0,
            refused: [[0; 3]; REFUSED],
            n_refused: 0,
            over: false,
        }
    }

    /// Entries lost: a record, param, enum code, route or destination this
    /// firmware doesn't know and no migration or retirement covers. Counted
    /// in pass 2 only, so zero until it has run.
    #[optimize(size)]
    pub fn skips(&self) -> u16 {
        self.skips
    }

    /// Pass 2 decoded an operator kind past the formant budget as W1 (no
    /// firmware writes one).
    #[optimize(size)]
    pub fn over_budget(&self) -> bool {
        self.over
    }

    #[optimize(size)]
    fn skip(&mut self, n: u16) {
        self.skips = self.skips.saturating_add(n);
    }
}

impl Default for SoundCheck {
    #[optimize(size)]
    fn default() -> Self {
        Self::new()
    }
}

impl Check for SoundCheck {
    const KIND: FileKind = FileKind::Sound;

    #[optimize(size)]
    fn event(&mut self, e: Event<'_>) -> Result<(), FileError> {
        self.step(e, None)
    }

    #[optimize(size)]
    fn end(&mut self) -> Result<(), FileError> {
        self.finish(None)
    }
}

/// Decodes a Sound file onto `target`: pass 1 checks, pass 2 builds the
/// Sound in `staged`, and `commit` swaps it into `target`.
pub struct SoundDecoder<'a> {
    check: SoundCheck,
    target: &'a mut Sound,
    staged: Sound,
}

impl<'a> SoundDecoder<'a> {
    #[optimize(size)]
    pub fn new(target: &'a mut Sound) -> Self {
        SoundDecoder {
            check: SoundCheck::new(),
            target,
            staged: Sound::neutral(EngineType::Algo),
        }
    }
}

impl SoundDecoder<'_> {
    /// `SoundCheck::over_budget`.
    #[optimize(size)]
    pub fn over_budget(&self) -> bool {
        self.check.over_budget()
    }
}

impl Check for SoundDecoder<'_> {
    const KIND: FileKind = FileKind::Sound;

    #[optimize(size)]
    fn event(&mut self, e: Event<'_>) -> Result<(), FileError> {
        self.check.event(e)
    }

    #[optimize(size)]
    fn end(&mut self) -> Result<(), FileError> {
        self.check.end()
    }
}

impl Decode for SoundDecoder<'_> {
    #[optimize(size)]
    fn apply(&mut self, e: Event<'_>) -> Result<(), FileError> {
        self.check.step(e, Some(&mut self.staged))
    }

    #[optimize(size)]
    fn commit(&mut self) -> Result<(), FileError> {
        self.check.finish(Some(&mut self.staged))?;
        core::mem::swap(self.target, &mut self.staged);
        Ok(())
    }
}

impl SoundCheck {
    /// One event, applied to `staged` if there is one.
    ///
    /// `NeedsNewerFirmware`: an unknown engine. `Corrupt`: a record before
    /// `Engine`, one we write once read twice, or a project's record.
    /// `Bounds`: a payload of the wrong shape, or more entries than the
    /// Sound holds. `WrongKind`: not a Sound file.
    // Not size-optimised: its frame grows on the stack check's deepest chain (ADR 0267).
    pub fn step(&mut self, e: Event<'_>, mut staged: Option<&mut Sound>) -> Result<(), FileError> {
        let (tag, p) = match e {
            Event::Header(h) => {
                if h.kind != FileKind::Sound {
                    return Err(FileError::WrongKind);
                }
                self.name = h.name;
                self.engine = false;
                self.seen = 0;
                self.blocks = ByteSet::new();
                self.routes_len = 0;
                (self.had_fm3, self.had_qm) = (false, false);
                self.legacy = Legacy::default();
                self.fold_tap = false;
                self.skips = 0;
                self.n_refused = 0;
                self.over = false;
                return Ok(());
            }
            Event::Record(ReadTag::Known(tag), p) => (tag, p),
            Event::Record(ReadTag::Unknown(_), _) if self.engine => {
                if staged.is_some() {
                    self.skip(1);
                }
                return Ok(());
            }
            Event::Record(ReadTag::Unknown(_), _) => return Err(FileError::Corrupt),
        };
        if matches!(
            tag,
            RecordTag::Slot
                | RecordTag::Part
                | RecordTag::Fx
                | RecordTag::Origin
                | RecordTag::Controller
                | RecordTag::Scala
                | RecordTag::Kit
                | RecordTag::KitSound
                | RecordTag::KitVariety
                | RecordTag::MapSection
                | RecordTag::MapRows
        ) || tag.is_orbit()
        {
            return Err(FileError::Corrupt);
        }
        // Engine first, and once.
        if (tag == RecordTag::Engine) == self.engine {
            return Err(FileError::Corrupt);
        }
        // Informational: any build, any repeat, any length.
        if matches!(tag, RecordTag::Build | RecordTag::Note) {
            return Ok(());
        }
        let once = match tag {
            RecordTag::Block => p.first().is_none_or(|&b| self.blocks.insert(b)),
            _ => {
                let bit = once_bit(tag);
                let fresh = self.seen & bit == 0;
                self.seen |= bit;
                fresh
            }
        };
        if !once {
            return Err(FileError::Corrupt);
        }
        match tag {
            RecordTag::Engine => self.engine_record(p, staged),
            RecordTag::Block => {
                if let Some(&b @ (DRIVE_BLOCK | FOLDER_BLOCK)) = p.first() {
                    let l = if b == DRIVE_BLOCK {
                        &mut self.legacy.drive
                    } else {
                        &mut self.legacy.fold
                    };
                    for e in p[1..].as_chunks::<ENTRY_LEN>().0 {
                        let v = f32::from_le_bytes([e[1], e[2], e[3], e[4]]);
                        if let Some(x) = l.get_mut(usize::from(e[0])) {
                            *x = v.is_finite().then_some(v);
                        }
                    }
                }
                if p.first() == BlockRef::Filter.disk_code().as_ref() {
                    let has = |id: ParamId| p[1..].chunks(ENTRY_LEN).any(|e| e[0] == id.0);
                    self.had_fm3 = has(FilterParams::FM3_IN);
                    self.had_qm = has(FilterParams::QM_IN);
                }
                // Another engine's Sound keeps its INIT RR records (ADR 0413).
                if let (Some(s), Some((&code, entries))) = (staged.as_deref_mut(), p.split_first())
                    && let Some(BlockRef::AlgoOp(op)) = BlockRef::from_disk_code(code)
                    && s.engine() != EngineType::Algo
                    && entries
                        .chunks(ENTRY_LEN)
                        .any(|e| e.first() == Some(&AlgoOpParams::RR.0))
                {
                    s.params.legacy_rr.insert(op);
                }
                let a = decode_block(
                    p,
                    MIGRATIONS,
                    TRANSLATIONS,
                    staged.map(|s| &mut s.params as &mut dyn Blocks),
                )?;
                self.skip(a.count);
                for (id, c) in a.refused.into_iter().flatten() {
                    if let Some(r) = self.refused.get_mut(self.n_refused) {
                        (*r, self.n_refused) = ([p[0], id.0, c], self.n_refused + 1);
                    }
                }
                Ok(())
            }
            RecordTag::Registry => {
                self.skip(registry(p, staged)?);
                Ok(())
            }
            RecordTag::ModDests => {
                self.skip(mod_dests(p, staged)?);
                Ok(())
            }
            RecordTag::Routes => {
                if !p.len().is_multiple_of(ROUTE_LEN) || p.len() / ROUTE_LEN > MAX_ROUTES {
                    return Err(FileError::Bounds);
                }
                self.routes[..p.len()].copy_from_slice(p);
                self.routes_len = p.len();
                Ok(())
            }
            // Applied now, onto the `ModDests` written before it: `Routes`'
            // staging is full. A source other than WHEEL or PRESSURE, an
            // unknown address or one past a full matrix is dropped and counted.
            RecordTag::PerfRoutes => {
                let (routes, []) = p.as_chunks::<ROUTE_LEN>() else {
                    return Err(FileError::Bounds);
                };
                if routes.len() > MAX_PERF_ROUTES {
                    return Err(FileError::Bounds);
                }
                let mut lost = 0;
                if let Some(s) = staged {
                    for &[src, block, id, amount] in routes {
                        match (ModSource::from_disk_code(src), addr_of(block, id)) {
                            // No column left for it: dropped, counted.
                            (Some(src), Some(addr)) if src.is_perf() => {
                                lost += u16::from(!s.mod_state.set_route_addr(
                                    src.index(),
                                    addr,
                                    amount as i8,
                                ));
                            }
                            _ => lost += 1,
                        }
                    }
                }
                self.skip(lost);
                Ok(())
            }
            RecordTag::LastProject => Ok(()),
            RecordTag::TapRoutes => {
                self.fold_tap = p
                    .as_chunks::<ROUTE_LEN>()
                    .0
                    .iter()
                    .any(|r| r[1] == FOLDER_BLOCK && r[2] == 0 && r[3] != 0);
                self.skip(tap_routes(p, staged.map(|s| &mut s.params.taps))?);
                Ok(())
            }
            RecordTag::SourceRef => {
                let r = SourceRef::from_bytes(p).ok_or(FileError::Bounds)?;
                if let Some(s) = staged {
                    s.source = Some(TapeSource::from(r));
                }
                Ok(())
            }
            // Only after the `SourceRef` it tunes.
            RecordTag::ZoneTune if self.seen & once_bit(RecordTag::SourceRef) == 0 => {
                Err(FileError::Corrupt)
            }
            RecordTag::ZoneTune => {
                let t = ZoneTune::from_record(p).ok_or(FileError::Bounds)?;
                if let Some(src) = staged.and_then(|s| s.source.as_mut()) {
                    src.tune = Some(t);
                }
                Ok(())
            }
            // `Bindings` wins: an older map after it is not read.
            RecordTag::MidiMap if self.seen & once_bit(RecordTag::Bindings) != 0 => Ok(()),
            RecordTag::MidiMap => self.map(MapRecord::Legacy, p, staged),
            RecordTag::Bindings => self.map(MapRecord::Bindings, p, staged),
            RecordTag::Slot
            | RecordTag::Part
            | RecordTag::Fx
            | RecordTag::Origin
            | RecordTag::Tempo
            | RecordTag::OrbitBlock
            | RecordTag::OrbitNotes
            | RecordTag::OrbitChord
            | RecordTag::Orbit
            | RecordTag::OrbitScale
            | RecordTag::PoolSource
            | RecordTag::SourceHead
            | RecordTag::SourceData
            | RecordTag::SourceZones
            | RecordTag::Controller
            | RecordTag::Scala
            | RecordTag::Kit
            | RecordTag::KitSound
            | RecordTag::KitVariety
            | RecordTag::MapSection
            | RecordTag::MapRows => Err(FileError::Corrupt),
            RecordTag::Build | RecordTag::Note => Ok(()),
        }
    }

    /// `Corrupt` without an Engine record. Retries the refused codes on
    /// `staged` until none lands, the rest over budget; adds the routes.
    #[optimize(size)]
    pub fn finish(&mut self, staged: Option<&mut Sound>) -> Result<(), FileError> {
        if !self.engine {
            return Err(FileError::Corrupt);
        }
        if let Some(s) = staged {
            // Each pass lands one at least, or none will: `REFUSED` passes.
            let n = self.n_refused.min(REFUSED);
            for _ in 0..REFUSED {
                for r in &mut self.refused[..n] {
                    let [b, id, c] = *r;
                    if let Some(b) = BlockRef::from_disk_code(b)
                        && s.params
                            .block_mut(b)
                            .is_some_and(|mut blk| blk.set_enum_code(ParamId(id), c))
                    {
                        // No block has code 0: never retried.
                        r[0] = 0;
                    }
                }
            }
            self.over = self.refused[..n].iter().any(|r| r[0] != 0);
            let m = &mut s.mod_state;
            let (routes, _) = self.routes[..self.routes_len].as_chunks::<ROUTE_LEN>();
            let mut lost = 0;
            for &[src, block, id, amount] in routes {
                let (Some(src), Some(addr)) = (ModSource::from_disk_code(src), addr_of(block, id))
                else {
                    lost += 1;
                    continue;
                };
                // A fixed column's route lands there; any other finds or
                // takes its registry column, else is dropped.
                m.set_route_addr(src.index(), addr, amount as i8);
            }
            // A routed stage ran at 0 too (DRIVE and the fold's first pot).
            let routed = |block: u8| {
                routes
                    .iter()
                    .any(|r| r[1] == block && r[2] == 0 && r[3] != 0)
            };
            let fold_moved = routed(FOLDER_BLOCK) || self.fold_tap;
            if !BlockRef::VoiceFx
                .disk_code()
                .is_some_and(|c| self.blocks.contains(c))
                && let Some(fx) = legacy_fx(&self.legacy, routed(DRIVE_BLOCK), fold_moved)
            {
                s.params.fx = fx;
            }
            infer_jacks(&mut s.params.filter, m, !self.had_fm3, !self.had_qm);
            self.skip(lost);
        }
        Ok(())
    }

    /// A map record, through the door: closed, it is not read and the
    /// Sound keeps an empty map (spec § 6.4).
    #[optimize(size)]
    fn map(
        &mut self,
        which: MapRecord,
        p: &[u8],
        staged: Option<&mut Sound>,
    ) -> Result<(), FileError> {
        let lost = crate::midi_in::decode_map(which, p, staged.map(|s| &mut s.map))
            .map_err(|_| FileError::Bounds)?;
        self.skip(lost);
        Ok(())
    }

    #[optimize(size)]
    fn engine_record(&mut self, p: &[u8], staged: Option<&mut Sound>) -> Result<(), FileError> {
        let &[code] = p else {
            return Err(FileError::Bounds);
        };
        let engine = EngineType::from_disk_code(code).ok_or(FileError::NeedsNewerFirmware)?;
        self.engine = true;
        if let Some(s) = staged {
            *s = Sound::neutral(engine);
            if let Some(n) = self.name {
                s.name = n;
            }
        }
        Ok(())
    }
}

/// The retired blocks DRV (9) and the folder (11).
const DRIVE_BLOCK: u8 = 9;
const FOLDER_BLOCK: u8 = 11;

/// A patch saved before the jacks (filter-types spec § 2), or a jack the
/// sparse encoder left out: FM3 IN is the single fixed-FREQ route that is
/// neither FM1's ENV 1 nor FM2's NOTE, QM IN the single fixed-Q route;
/// otherwise each keeps its value. Only the jacks `fm3`/`qm` asks for.
#[optimize(size)]
fn infer_jacks(f: &mut FilterParams, m: &ModState, fm3: bool, qm: bool) {
    // A jack's sources only: a WHEEL or PRESSURE route is never one.
    let single = |bits: SourceBits| {
        let bits = bits & JACK_SOURCES;
        (bits.count_ones() == 1).then(|| bits.trailing_zeros() as usize)
    };
    let fm1_fm2 = 1 << ModSource::Env1.index() | 1 << ModSource::Note.index();
    if fm3 && let Some(i) = single(m.fixed_present(FixedCol::Freq) & !fm1_fm2) {
        f.set_fm3_src(Jack::Mod(ModSource::ALL[i]));
    }
    if qm && let Some(i) = single(m.fixed_present(FixedCol::Q)) {
        f.set_qm_src(Jack::Mod(ModSource::ALL[i]));
    }
}

/// `(Jack code, dest block code, dest param id, amount)` entries. An entry
/// that isn't a tap into a fixed column is dropped, and counted if its
/// address is unknown; a partial one is `Bounds`.
#[optimize(size)]
fn tap_routes(p: &[u8], staged: Option<&mut TapRoutes>) -> Result<u16, FileError> {
    let (entries, []) = p.as_chunks::<ROUTE_LEN>() else {
        return Err(FileError::Bounds);
    };
    let mut lost = 0;
    if let Some(t) = staged {
        for &[jack, block, id, amount] in entries {
            lost += u16::from(addr_of(block, id).is_none());
            if let Some(Jack::Tap(op)) = Jack::from_disk_code(jack)
                && let Some(c) = addr_of(block, id).and_then(FixedCol::of)
            {
                t.set(op, c, amount as i8);
            }
        }
    }
    Ok(lost)
}

/// The entries dropped for an address this firmware lacks.
#[optimize(size)]
fn registry(p: &[u8], staged: Option<&mut Sound>) -> Result<u16, FileError> {
    let (entries, []) = p.as_chunks::<REGISTRY_ENTRY_LEN>() else {
        return Err(FileError::Bounds);
    };
    if entries.len() > MAX_REGISTRY_DESTS {
        return Err(FileError::Bounds);
    }
    let mut lost = 0;
    if let Some(s) = staged {
        for &[block, id, ref label @ ..] in entries {
            let Some(addr) = addr_of(block, id) else {
                lost += 1;
                continue;
            };
            // Refused when not modulatable or a fixed column's: skipped.
            let _ = s.dest_registry.add(addr, *label);
        }
    }
    Ok(lost)
}

/// The destinations dropped for an address this firmware lacks.
#[optimize(size)]
fn mod_dests(p: &[u8], staged: Option<&mut Sound>) -> Result<u16, FileError> {
    // The source count is not read: an older file's 8 would hide WHEEL and
    // PRESSURE.
    let (_, dests) = p.split_first().ok_or(FileError::Bounds)?;
    let (dests, []) = dests.as_chunks::<2>() else {
        return Err(FileError::Bounds);
    };
    if dests.len() > MAX_MOD_DESTS {
        return Err(FileError::Bounds);
    }
    let mut lost = 0;
    if let Some(s) = staged {
        let mut m = ModState::with_sources(MAX_MOD_SOURCES);
        for &[block, id] in dests {
            if addr_of(block, id).is_none() {
                lost += 1;
            }
            // `push` refuses one that isn't modulatable, or is a fixed
            // column's (its routes load there): skipped. One
            // already there (DRIVE's beside LEVEL's) is not added twice.
            if let Some(addr) = addr_of(block, id)
                && m.find(addr).is_none()
            {
                m.push(addr);
            }
        }
        s.mod_state = m;
    }
    Ok(lost)
}
