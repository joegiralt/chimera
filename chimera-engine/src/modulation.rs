// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Compact modulation state shared between UI and audio thread.
//!
//! Built only from the destination registry (`from_registry`) or the UI's
//! matrix (`sync_from_matrix`), both of which admit only modulatable
//! addresses (spec §4). FREQ, Q, VCA and FOLD are four permanent columns
//! beside the registry's (filter-types spec § 7). The audio ISR reads routes
//! + source values to compute per-destination offsets.

use crate::addr::{BlockRef, ParamAddr};
use crate::dsp::algo::params::{AlgoOpParams, AlgoParams};
use crate::dsp::algo::plan::OPS;
use crate::dsp::clampf;
use crate::dsp::modulator::{EnvSlot, EnvType, FuncMode, LfoType};
use crate::hw::Cost;
use crate::mod_path::ModDestRegistry;
use crate::params::{EnvParams, FilterParams, ParamSnapshot};

pub const MAX_MOD_SOURCES: usize = 11;
/// A bit a source: a column's route presence.
pub type SourceBits = u16;
const _: () = assert!(MAX_MOD_SOURCES <= SourceBits::BITS as usize);
pub const MAX_MOD_DESTS: usize = 16;

/// CUTOFF: the default routes' column, and the filter knobs' (spec § 2, § 6).
pub const CUTOFF: ParamAddr = ParamAddr::new(BlockRef::Filter, FilterParams::CUTOFF);
/// The VCA: a hidden destination, the voice's output level (spec § 4).
pub const VCA: ParamAddr = ParamAddr::new(BlockRef::Out, crate::params::OutParams::VCA);

/// The four permanent matrix columns, before the registry's (filter-types
/// spec § 7): every Sound has them, and they take no registry slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum FixedCol {
    Freq = 0,
    Q = 1,
    Vca = 2,
    /// The FX slot's first pot, whatever its type (ADR 0155).
    Fx = 3,
}

impl FixedCol {
    pub const ALL: [FixedCol; 4] = [FixedCol::Freq, FixedCol::Q, FixedCol::Vca, FixedCol::Fx];

    /// The param the column routes into.
    // Inlined: bank 2's `ed` calls it too, so no out-of-line copy
    // stays in bank 1 for it (ADR 0289).
    #[inline(always)]
    pub const fn addr(self) -> ParamAddr {
        match self {
            FixedCol::Freq => CUTOFF,
            FixedCol::Q => ParamAddr::new(BlockRef::Filter, FilterParams::RESONANCE),
            FixedCol::Vca => VCA,
            FixedCol::Fx => ParamAddr::new(
                BlockRef::VoiceFx,
                crate::dsp::voice_fx::params::VoiceFxParams::P1,
            ),
        }
    }

    /// The fixed column routing into `a`, if any.
    pub fn of(a: ParamAddr) -> Option<FixedCol> {
        Self::ALL.into_iter().find(|c| c.addr() == a)
    }

    /// The column header.
    // Inlined: bank 2's `ed` calls it too, so no out-of-line copy
    // stays in bank 1 for it (ADR 0289).
    #[inline(always)]
    pub const fn tag(self) -> &'static str {
        match self {
            FixedCol::Freq => "FREQ",
            FixedCol::Q => "Q",
            FixedCol::Vca => "VCA",
            FixedCol::Fx => "FX",
        }
    }

    pub const fn index(self) -> usize {
        self as usize
    }
}

/// The matrix's source rows, in `Voice`'s order (spec § 2). Indices are
/// stored: 0 and 1 keep their old meaning (the envelope and the LFO).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ModSource {
    Env1 = 0,
    Lfo1 = 1,
    Env2 = 2,
    Env3 = 3,
    Lfo2 = 4,
    Lfo3 = 5,
    Vel = 6,
    Note = 7,
    /// The mod wheel (CC 1) on the Part's channel, 0..1, slewed.
    Wheel = 8,
    /// Aftertouch, 0..1, slewed: the channel's pressure or the voice's own
    /// key's, the higher.
    Press = 9,
    /// SLIDE: CC 74, MPE's timbre, 0..1, slewed: the Part's channel's or
    /// the voice's own MPE member channel's, the higher (ADR 0252).
    Timbre = 10,
}

impl ModSource {
    pub const ALL: [ModSource; MAX_MOD_SOURCES] = [
        ModSource::Env1,
        ModSource::Lfo1,
        ModSource::Env2,
        ModSource::Env3,
        ModSource::Lfo2,
        ModSource::Lfo3,
        ModSource::Vel,
        ModSource::Note,
        ModSource::Wheel,
        ModSource::Press,
        ModSource::Timbre,
    ];

    /// The source ENV slot `s` feeds.
    pub const fn of_env(s: crate::dsp::modulator::EnvSlot) -> Self {
        [ModSource::Env1, ModSource::Env2, ModSource::Env3][s.index()]
    }

    /// The source LFO slot `s` feeds.
    pub const fn of_lfo(s: crate::dsp::modulator::LfoSlot) -> Self {
        [ModSource::Lfo1, ModSource::Lfo2, ModSource::Lfo3][s.index()]
    }

    pub const fn index(self) -> usize {
        self as usize
    }

    /// Moves within a note, block to block: the ENVs and LFOs. The others
    /// are latched at the strike or slewed controllers.
    pub const fn is_fast(self) -> bool {
        match self {
            ModSource::Env1
            | ModSource::Env2
            | ModSource::Env3
            | ModSource::Lfo1
            | ModSource::Lfo2
            | ModSource::Lfo3 => true,
            ModSource::Vel
            | ModSource::Note
            | ModSource::Wheel
            | ModSource::Press
            | ModSource::Timbre => false,
        }
    }

    /// The ENV slot this source is, if any.
    pub const fn env_slot(self) -> Option<crate::dsp::modulator::EnvSlot> {
        use crate::dsp::modulator::EnvSlot;
        match self {
            ModSource::Env1 => Some(EnvSlot::Env1),
            ModSource::Env2 => Some(EnvSlot::Env2),
            ModSource::Env3 => Some(EnvSlot::Env3),
            _ => None,
        }
    }

    /// The full name, as the matrix readout spells it.
    pub const fn name(self) -> &'static str {
        match self {
            ModSource::Env1 => "ENV 1",
            ModSource::Lfo1 => "LFO 1",
            ModSource::Env2 => "ENV 2",
            ModSource::Env3 => "ENV 3",
            ModSource::Lfo2 => "LFO 2",
            ModSource::Lfo3 => "LFO 3",
            ModSource::Vel => "VELOCITY",
            ModSource::Note => "NOTE",
            ModSource::Wheel => "MOD WHEEL",
            ModSource::Press => "PRESSURE",
            ModSource::Timbre => "SLIDE",
        }
    }

    /// The matrix row's tag (at most 5 characters).
    pub const fn tag(self) -> &'static str {
        match self {
            ModSource::Env1 => "ENV1",
            ModSource::Lfo1 => "LFO1",
            ModSource::Env2 => "ENV2",
            ModSource::Env3 => "ENV3",
            ModSource::Lfo2 => "LFO2",
            ModSource::Lfo3 => "LFO3",
            ModSource::Vel => "VELO",
            ModSource::Note => "NOTE",
            ModSource::Wheel => "WHEEL",
            ModSource::Press => "PRESS",
            ModSource::Timbre => "SLIDE",
        }
    }

    /// A performance source: the player's hand, per channel (and per key),
    /// never a Jack's (FM3 IN, QM IN take the first eight).
    pub const fn is_perf(self) -> bool {
        matches!(
            self,
            ModSource::Wheel | ModSource::Press | ModSource::Timbre
        )
    }
}

/// The NOTE source: `(note − 60) / 120`, clamped to −1..1, so a route at
/// 127 into CUTOFF tracks one octave per octave (spec § 2, § 3).
pub fn note_source(note: crate::MidiNote) -> f32 {
    clampf((note.get() as f32 - 60.0) / 120.0, -1.0, 1.0)
}

/// `amount / 127` for every amount (index `amount + 127`): the same f32 the
/// divide gives (const float arithmetic is IEEE), read instead of divided.
static AMOUNT_SCALE: [f32; 255] = {
    let mut t = [0.0f32; 255];
    let mut i = 0;
    while i < 255 {
        t[i] = (i as i32 - 127) as f32 / 127.0;
        i += 1;
    }
    t
};

/// `a / 127` (−128 reads as −127).
pub fn amount_scale(a: i8) -> f32 {
    AMOUNT_SCALE[(a.max(-127) as i32 + 127) as usize]
}

/// Fills unused dest slots; never read (only `d < num_dests` is).
const UNUSED: ParamAddr = ParamAddr::new(BlockRef::Algo, AlgoParams::MORPH);

/// Compact modulation state shared between UI and audio thread.
#[derive(Clone, Debug)]
pub struct ModState {
    num_sources: usize,
    num_dests: usize,
    dests: [ParamAddr; MAX_MOD_DESTS],
    /// amounts[source][dest], -127 to +127
    amounts: [[i8; MAX_MOD_DESTS]; MAX_MOD_SOURCES],
    /// Route presence (spec § 2): bit s of present[d] is set when source s
    /// routes to dest d, at any amount. The audio thread's sums ignore it.
    present: [SourceBits; MAX_MOD_DESTS],
    /// The fixed columns' amounts, `[source][FixedCol]`, outside the registry.
    fixed: [[i8; 4]; MAX_MOD_SOURCES],
    /// The fixed columns' presence, as `present`.
    fixed_present: [SourceBits; 4],
}

impl ModState {
    /// No sources, no destinations.
    pub const fn new() -> Self {
        Self {
            num_sources: 0,
            num_dests: 0,
            dests: [UNUSED; MAX_MOD_DESTS],
            amounts: [[0; MAX_MOD_DESTS]; MAX_MOD_SOURCES],
            present: [0; MAX_MOD_DESTS],
            fixed: [[0; 4]; MAX_MOD_SOURCES],
            fixed_present: [0; 4],
        }
    }

    /// `n` sources (at most `MAX_MOD_SOURCES`), no destinations.
    pub fn with_sources(n: usize) -> Self {
        Self {
            num_sources: n.min(MAX_MOD_SOURCES),
            ..Self::new()
        }
    }

    /// Same sources, destinations and routes (amount and present bit) in
    /// the live range; slots past `num_sources` and `num_dests` don't count.
    pub fn bits_eq(&self, o: &Self) -> bool {
        let (ns, nd) = (self.num_sources, self.num_dests);
        let live: SourceBits = (1 << ns) - 1;
        ns == o.num_sources
            && nd == o.num_dests
            && self.dests[..nd] == o.dests[..nd]
            && (0..nd).all(|d| {
                (self.present[d] ^ o.present[d]) & live == 0
                    && (0..ns).all(|s| self.amounts[s][d] == o.amounts[s][d])
            })
            && FixedCol::ALL.into_iter().all(|c| {
                let c = c.index();
                (self.fixed_present[c] ^ o.fixed_present[c]) & live == 0
                    && (0..ns).all(|s| self.fixed[s][c] == o.fixed[s][c])
            })
    }

    /// Amount from `source` into fixed column `c`; 0 out of range.
    pub fn fixed_amount(&self, s: usize, c: FixedCol) -> i8 {
        if s < self.num_sources {
            self.fixed[s][c.index()]
        } else {
            0
        }
    }

    /// The present bits of fixed column `c`.
    pub fn fixed_present(&self, c: FixedCol) -> SourceBits {
        self.fixed_present[c.index()]
    }

    /// Create (or set) the route `s → c` at `a`, 0 included.
    pub fn set_fixed(&mut self, s: usize, c: FixedCol, a: i8) {
        if s < self.num_sources {
            self.fixed[s][c.index()] = a;
            self.fixed_present[c.index()] |= 1 << s;
        }
    }

    /// Delete the route `s → c`.
    pub fn clear_fixed(&mut self, s: usize, c: FixedCol) {
        if s < self.num_sources {
            self.fixed[s][c.index()] = 0;
            self.fixed_present[c.index()] &= !(1 << s);
        }
    }

    /// `sum_for`, for fixed column `c`.
    pub fn fixed_sum(&self, c: FixedCol, v: &[f32; MAX_MOD_SOURCES]) -> f32 {
        let mut total = 0.0f32;
        for (si, row) in self.fixed.iter().enumerate().take(self.num_sources) {
            let amt = row[c.index()];
            if amt != 0 {
                total += v[si] * amount_scale(amt);
            }
        }
        total
    }

    /// Create (or set) the route `s → a`: its fixed column, else its
    /// registry column, appended if there is room. False when refused.
    pub fn set_route_addr(&mut self, s: usize, a: ParamAddr, amount: i8) -> bool {
        if s >= self.num_sources {
            return false;
        }
        if let Some(c) = FixedCol::of(a) {
            self.set_fixed(s, c, amount);
            return true;
        }
        match self.find(a).or_else(|| self.push(a)) {
            Some(d) => {
                self.set_route(s, d, amount);
                true
            }
            None => false,
        }
    }

    pub fn num_sources(&self) -> usize {
        self.num_sources
    }

    pub fn num_dests(&self) -> usize {
        self.num_dests
    }

    /// No registry column and no fixed route: nothing to sum.
    pub fn is_empty(&self) -> bool {
        self.num_dests == 0 && self.fixed_present == [0; 4]
    }

    /// Destination `d` (`d < num_dests()`). Returns the unused sentinel
    /// address when `d` is out of range instead of panicking: this is called
    /// from the audio ISR (`Voice::render`), which must never hard-fault.
    pub fn dest(&self, d: usize) -> ParamAddr {
        self.dests.get(d).copied().unwrap_or(UNUSED)
    }

    /// Amount from `source` to destination `dest`; 0 when out of range.
    // Inlined: bank 2's `ed` calls it too, so no out-of-line copy
    // stays in bank 1 for it (ADR 0289).
    #[inline(always)]
    pub fn amount(&self, source: usize, dest: usize) -> i8 {
        if source < self.num_sources && dest < self.num_dests {
            self.amounts[source][dest]
        } else {
            0
        }
    }

    /// The present bits of destination `d` (0 out of range).
    // Inlined: bank 2's `ed` calls it too, so no out-of-line copy
    // stays in bank 1 for it (ADR 0289).
    #[inline(always)]
    pub fn present(&self, d: usize) -> SourceBits {
        if d < self.num_dests {
            self.present[d]
        } else {
            0
        }
    }

    /// Every source a route names, fixed or registry, at any amount: what
    /// a block's sums may read (ADR 0373). Out of line and rolled: bank 1
    /// keeps one small copy.
    #[inline(never)]
    #[optimize(size)]
    pub fn sources_read(&self) -> SourceBits {
        let fixed = self.fixed_present.iter().fold(0, |b, &p| b | p);
        self.present
            .iter()
            .take(self.num_dests)
            .fold(fixed, |b, &p| b | p)
    }

    /// The column of `addr`, if any.
    pub fn find(&self, addr: ParamAddr) -> Option<usize> {
        (0..self.num_dests).find(|&d| self.dests[d] == addr)
    }

    /// The present bits of the column of `addr`, fixed or registry (0
    /// without a column).
    pub fn routes_into(&self, addr: ParamAddr) -> SourceBits {
        match FixedCol::of(addr) {
            Some(c) => self.fixed_present(c),
            None => self.find(addr).map_or(0, |d| self.present[d]),
        }
    }

    /// A route of nonzero amount into destination `d`: its sum can move it.
    pub fn moves(&self, d: usize) -> bool {
        (0..self.num_sources).any(|s| self.amount(s, d) != 0)
    }

    /// A route of nonzero amount into `addr`, fixed or registry.
    pub fn moves_addr(&self, addr: ParamAddr) -> bool {
        match FixedCol::of(addr) {
            Some(c) => self.fixed_moves(c),
            None => self.find(addr).is_some_and(|d| self.moves(d)),
        }
    }

    /// A route of nonzero amount into fixed column `c`.
    pub fn fixed_moves(&self, c: FixedCol) -> bool {
        (0..self.num_sources).any(|s| self.fixed[s][c.index()] != 0)
    }

    /// A route of nonzero amount into FREQ or Q: `fixed_moves` for both, in one scan.
    #[inline]
    pub fn filter_routed(&self) -> bool {
        self.fixed[..self.num_sources]
            .iter()
            .any(|a| a[FixedCol::Freq.index()] != 0 || a[FixedCol::Q.index()] != 0)
    }

    /// Create (or set) the route `source → dest` at `amount`, 0 included.
    pub fn set_route(&mut self, source: usize, dest: usize, amount: i8) {
        if source < self.num_sources && dest < self.num_dests {
            self.amounts[source][dest] = amount;
            self.present[dest] |= 1 << source;
        }
    }

    /// Append `addr` as a registry column if it is modulatable, not a
    /// fixed column's, and there is room.
    pub fn push(&mut self, addr: ParamAddr) -> Option<usize> {
        self.push_dest(Some(addr)).then(|| self.num_dests - 1)
    }

    /// Operators whose LEVEL has a route with a nonzero amount: a LEVEL of
    /// 0 there may still sound.
    pub fn algo_levels_routed(&self) -> [bool; OPS] {
        self.algo_routed(&[AlgoOpParams::LEVEL])
    }

    /// Operators with a route of nonzero amount into any of `params`.
    #[inline(never)]
    pub fn algo_routed(&self, params: &[crate::block::ParamId]) -> [bool; OPS] {
        let mut routed = [false; OPS];
        for d in 0..self.num_dests.min(MAX_MOD_DESTS) {
            if let BlockRef::AlgoOp(op) = self.dests[d].block
                && params.contains(&self.dests[d].param)
                && (0..self.num_sources).any(|s| self.amounts[s][d] != 0)
            {
                routed[op.index()] = true;
            }
        }
        routed
    }

    /// Sum of `source_value * amount / 127` over all sources for dest `d`.
    /// Same order and arithmetic as the old `compute_offset`. Returns 0.0
    /// when `d` is out of range instead of panicking (see `dest`).
    // Inlined: bank 2's `ui::notes` calls it too (private #149), so no
    // out-of-line copy stays in bank 1 for it (ADR 0289).
    #[inline(always)]
    pub fn sum_for(&self, d: usize, source_values: &[f32; MAX_MOD_SOURCES]) -> f32 {
        if d >= MAX_MOD_DESTS {
            return 0.0;
        }
        let mut total = 0.0f32;
        for si in 0..self.num_sources {
            let amt = self.amounts[si][d];
            if amt != 0 {
                total += source_values[si] * amount_scale(amt);
            }
        }
        total
    }

    /// Offset for `addr`, fixed or registry, or 0.0 if it is not a
    /// destination (UI display).
    pub fn offset_for(&self, addr: ParamAddr, source_values: &[f32; MAX_MOD_SOURCES]) -> f32 {
        match FixedCol::of(addr) {
            Some(c) => self.fixed_sum(c, source_values),
            None => self
                .find(addr)
                .map_or(0.0, |d| self.sum_for(d, source_values)),
        }
    }

    /// Destinations from the registry (in order, at most `MAX_MOD_DESTS`),
    /// all amounts zero. `num_sources` is clamped to `MAX_MOD_SOURCES`.
    pub fn from_registry(registry: &ModDestRegistry, num_sources: usize) -> Self {
        let mut ms = Self::with_sources(num_sources);
        for i in 0..registry.len() {
            let Some(entry) = registry.get(i) else {
                continue;
            };
            ms.push_dest(Some(entry.addr));
        }
        ms
    }

    /// Set one amount; a nonzero amount creates the route. Ignored when
    /// `source` or `dest` is out of range.
    pub fn set_amount(&mut self, source: usize, dest: usize, amount: i8) {
        if source < self.num_sources && dest < self.num_dests {
            self.amounts[source][dest] = amount;
            if amount != 0 {
                self.present[dest] |= 1 << source;
            }
        }
    }

    /// Copy routing from the UI's matrix (`MatrixState::sync_into`):
    /// `sources` rows, the fixed columns' amounts and presence, then each
    /// destination column in order, its address (none if empty), amounts by
    /// source and presence. Keeps only modulatable destinations (at most
    /// `MAX_MOD_DESTS`, amounts moved with their dest) and at most
    /// `MAX_MOD_SOURCES` sources.
    pub fn sync_from_matrix(
        &mut self,
        sources: usize,
        fixed: ([[i8; 4]; MAX_MOD_SOURCES], [SourceBits; 4]),
        columns: impl IntoIterator<Item = (Option<ParamAddr>, [i8; MAX_MOD_SOURCES], SourceBits)>,
    ) {
        *self = Self::new();
        self.num_sources = sources.min(MAX_MOD_SOURCES);
        // The live sources' bits only: a dead one would be routed and
        // billed (private #194).
        let live = ((1u32 << self.num_sources) - 1) as SourceBits;
        self.fixed = fixed.0;
        self.fixed_present = fixed.1.map(|b| b & live);
        for (addr, amounts, present) in columns {
            if self.push_dest(addr) {
                let d = self.num_dests - 1;
                self.amounts[..self.num_sources]
                    .iter_mut()
                    .zip(amounts)
                    .for_each(|(row, a)| row[d] = a);
                self.present[d] = present & live;
            }
        }
    }

    /// Append `addr` if it is modulatable, not fixed, and there is room.
    fn push_dest(&mut self, addr: Option<ParamAddr>) -> bool {
        match addr {
            Some(a)
                if a.modulatable()
                    && FixedCol::of(a).is_none()
                    && self.num_dests < MAX_MOD_DESTS =>
            {
                self.dests[self.num_dests] = a;
                self.num_dests += 1;
                true
            }
            _ => false,
        }
    }
}

impl Default for ModState {
    fn default() -> Self {
        Self::new()
    }
}

/// The modulator pool's cycles per sample (spec § CPU). Each term is
/// measured 2026-09-28 on the bench-t13c run, ROUTING rows, rev V at 480
/// MHz, rounded up, never below 1; the derivations are in the
/// filter-routing plan's `## Measured`.
pub struct ModRouting;

impl ModRouting {
    /// Six per-block modulators, the eight-row matrix sum and `fast_exp2`:
    /// 1 OP less its 436 before the pool.
    pub const BASE: Cost = Cost(47);
    /// An ENV slot of type A filling the VCA's buffer: A VCA less 1 OP and CLAMP.
    pub const ENV_A: Cost = Cost(28);
    /// Type B filling it: the costliest of B VCA, B LFO and B GLIDE (LFO
    /// FREE with a FORM change's glide always running) less 1 OP and CLAMP.
    /// The worst block reads B GLIDE − 1 DEST's bare voice − CLAMP 119
    /// (883b, ADR 0262).
    pub const ENV_B: Cost = Cost(120);
    /// More for B in ENV mode with SHAPE off centre, or with a route into
    /// its SHAPE: B CURVE less B VCA.
    pub const CURVE: Cost = Cost(1);
    /// More for B in BURST mode, on top of `ENV_B`: BURST AD (above BURST
    /// CYC) less 1 OP, CLAMP and the steady B's costliest (B VCA, B LFO:
    /// 90), so BURST keeps B GLIDE's margin.
    pub const BURST: Cost = Cost(76);
    /// Each other VCA route's ramp: 2 VCA less VEL VCA.
    pub const OTHER: Cost = Cost(8);
    /// The VCA's clamp and multiply, with any route: VEL VCA less 1 OP and OTHER.
    pub const CLAMP: Cost = Cost(24);
    /// A route into an ENV slot's TIME, RISE, FALL or SHAPE rebuilds that
    /// slot's coefficients every block: billed once per slot with any such
    /// route, whether or not that slot feeds the VCA. The costlier of A
    /// SLIDE less A VCA and B SLIDE less B CURVE: 37 at the worst block
    /// (883b, ADR 0262).
    pub const SLIDE: Cost = Cost(37);
    /// The first destination other than the VCA with a route of nonzero
    /// amount: its sum every block, and its offset. Measured: bench-t13d's
    /// 1 CUTOFF row (494) less that run's 1 OP (488) = 6; bench-t13c's
    /// 1 DEST row (486) less that run's 1 OP (483) = 3. Billed as the
    /// larger: 6. The worst block reads 1 CUTOFF − 1 OP 8 (883b, ADR
    /// 0262).
    pub const DEST_FIRST: Cost = Cost(8);
    /// Each such destination after the first: what the MODS row leaves over
    /// every other term, over its five further destinations (0.2; the floor).
    /// The worst block reads (VEL 4R − VEL 1R) / 3, 4.3 (883b, ADR 0262): 5.
    /// The 0.4 unit at 12 voices reads (VEL 7R − VEL 1R) / 6, 6.2: 7 (ADR
    /// 0343).
    pub const DEST: Cost = Cost(7);
    /// Each LFO slot of type FUNC, routed or not (every slot runs every
    /// block), over a CLASSIC one: FUNC LFO less 1 DEST.
    pub const FUNC: Cost = Cost(5);
    /// An ENV slot feeding the VCA with a route of nonzero amount into its
    /// LEVEL, whose peak then ramps across each block (`add_ramped`): A
    /// LEVEL less A VCA and `DEST_FIRST`.
    pub const LEVEL: Cost = Cost(10);

    /// ADR 0026's reference heavy routing (formant spec § 1), not the
    /// maximum `cost` can bill: ENV B in BURST on the VCA with its LEVEL
    /// routed, a TIME route, the 16 registry columns and Q after FREQ's
    /// `DEST_FIRST`, three FUNC LFOs. `CURVE` is not in it: BURST replaces it.
    /// More VCA sources or slides bill more; admission bills the real cost.
    pub const HEAVY: Cost = Cost(
        Self::BASE.0
            + Self::CLAMP.0
            + Self::ENV_B.0
            + Self::BURST.0
            + Self::LEVEL.0
            + Self::SLIDE.0
            + Self::DEST_FIRST.0
            + 17 * Self::DEST.0
            + 3 * Self::FUNC.0,
    );

    pub fn cost(p: &ParamSnapshot, mods: &ModState) -> Cost {
        let slide = EnvSlot::ALL
            .iter()
            .filter(|&&slot| Self::slot_slides(mods, slot))
            .fold(Cost::ZERO, |a, _| a + Self::SLIDE);
        let func = p
            .lfos
            .iter()
            .filter(|l| l.lfo_type == LfoType::Func)
            .fold(Cost::ZERO, |a, _| a + Self::FUNC);
        Self::BASE + Self::vca_cost(p, mods) + slide + Self::dest_cost(mods) + func
    }

    /// `DEST_FIRST`, then `DEST` for each further destination other than
    /// the VCA with a route of nonzero amount, fixed or registry. ENV
    /// slots' own count too: their sums run every block; SLIDE and LEVEL
    /// bill what they add.
    fn dest_cost(mods: &ModState) -> Cost {
        let fixed = [FixedCol::Freq, FixedCol::Q, FixedCol::Fx]
            .into_iter()
            .filter(|&c| mods.fixed_moves(c))
            .count();
        let reg = (0..mods.num_dests()).filter(|&d| mods.moves(d)).count();
        (0..fixed + reg).fold(Cost::ZERO, |c, i| {
            c + if i == 0 { Self::DEST_FIRST } else { Self::DEST }
        })
    }

    /// The VCA's own routes: 0 without one, else `CLAMP` plus each source's
    /// per-sample term.
    fn vca_cost(p: &ParamSnapshot, mods: &ModState) -> Cost {
        let bits = mods.routes_into(VCA);
        if bits == 0 {
            return Cost::ZERO;
        }
        ModSource::ALL
            .iter()
            .filter(|s| bits & (1 << s.index()) != 0)
            .map(|s| match s.env_slot() {
                None => Self::OTHER,
                Some(slot) => Self::env_slot_cost(p, mods, slot) + Self::level_cost(mods, slot),
            })
            .fold(Self::CLAMP, |a, b| a + b)
    }

    /// `slot`'s per-sample term, feeding the VCA.
    fn env_slot_cost(p: &ParamSnapshot, mods: &ModState, slot: EnvSlot) -> Cost {
        let e = &p.envelopes[slot.index()];
        // A SHAPE route moves a centred SHAPE off 0.5: the divide runs.
        let shape_routed =
            mods.routes_into(ParamAddr::new(BlockRef::Env(slot), EnvParams::SHAPE)) != 0;
        match e.env_type {
            EnvType::A => Self::ENV_A,
            EnvType::B if e.func.mode == FuncMode::Burst => Self::ENV_B + Self::BURST,
            EnvType::B if e.func.mode == FuncMode::Env && (e.func.shape != 0.5 || shape_routed) => {
                Self::ENV_B + Self::CURVE
            }
            EnvType::B => Self::ENV_B,
        }
    }

    /// `LEVEL` for `slot`, feeding the VCA, with a moving route into its LEVEL.
    fn level_cost(mods: &ModState, slot: EnvSlot) -> Cost {
        if mods.moves_addr(ParamAddr::new(BlockRef::Env(slot), EnvParams::LEVEL)) {
            Self::LEVEL
        } else {
            Cost::ZERO
        }
    }

    /// Whether `slot` has a route into TIME, RISE, FALL or SHAPE: its
    /// coefficients rebuild every block, on top of any VCA term above.
    fn slot_slides(mods: &ModState, slot: EnvSlot) -> bool {
        [
            EnvParams::TIME,
            EnvParams::RISE,
            EnvParams::FALL,
            EnvParams::SHAPE,
        ]
        .into_iter()
        .any(|param| mods.routes_into(ParamAddr::new(BlockRef::Env(slot), param)) != 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bits_eq_ignores_dead_slots() {
        let mut a = ModState::with_sources(2);
        a.push(ParamAddr::new(BlockRef::Filter, FilterParams::LEVEL));
        let mut b = a.clone();
        b.dests[1] = VCA;
        b.amounts[0][1] = 7;
        b.amounts[5][0] = 7;
        b.present[0] |= 1 << 5;
        b.present[1] = 0xFF;
        assert!(a.bits_eq(&b));
        b.set_route(1, 0, 0);
        assert!(!a.bits_eq(&b));
    }

    /// A matrix's present bits past `num_sources` never land (private #194): what
    /// `routes_into` answers and `vca_cost` bills is the live sources'.
    #[test]
    fn a_synced_state_holds_no_dead_present_bit() {
        let level = ParamAddr::new(BlockRef::Filter, FilterParams::LEVEL);
        let mut m = ModState::new();
        let fixed = ([[0; 4]; MAX_MOD_SOURCES], [SourceBits::MAX; 4]);
        m.sync_from_matrix(
            2,
            fixed,
            [(Some(level), [0; MAX_MOD_SOURCES], SourceBits::MAX)],
        );
        assert_eq!(m.routes_into(level), 0b11);
        for c in FixedCol::ALL {
            assert_eq!(m.fixed_present(c), 0b11, "{c:?}");
        }
    }
}
