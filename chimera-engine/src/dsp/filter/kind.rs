// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::block::DiskCode;
use crate::dsp::modulator::pick;
use crate::hw::Cost;
use crate::params::{EngineType, FilterParams};

use super::k2040::K2040Voice;
use super::{dirty, ladder, sem};

/// The filter modes. The discriminants are the old `mode` byte (private #111), so
/// every Sound keeps its mode (LP24 = 2); new ones append (ADR 0009).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum FilterMode {
    Lp6 = 0,
    Lp12 = 1,
    Lp24 = 2,
    Bp12 = 3,
    Bp24 = 4,
    Hp24 = 5,
    Notch = 6,
    Phaser = 7,
    /// DIRTY's HP2; in no CLEAN list. Code 9, the routing spec's.
    Hp12 = 9,
}

impl DiskCode for FilterMode {
    fn disk_code(self) -> u8 {
        match self {
            FilterMode::Lp6 => 0,
            FilterMode::Lp12 => 1,
            FilterMode::Lp24 => 2,
            FilterMode::Bp12 => 3,
            FilterMode::Bp24 => 4,
            FilterMode::Hp24 => 5,
            FilterMode::Notch => 6,
            FilterMode::Phaser => 7,
            FilterMode::Hp12 => 9,
        }
    }

    fn disk_ident(self) -> &'static str {
        match self {
            FilterMode::Lp6 => "LP6",
            FilterMode::Lp12 => "LP12",
            FilterMode::Lp24 => "LP24",
            FilterMode::Bp12 => "BP12",
            FilterMode::Bp24 => "BP24",
            FilterMode::Hp24 => "HP24",
            FilterMode::Notch => "NOTCH",
            FilterMode::Phaser => "PHASER",
            FilterMode::Hp12 => "HP12",
        }
    }

    fn from_disk_code(c: u8) -> Option<Self> {
        match c {
            0 => Some(FilterMode::Lp6),
            1 => Some(FilterMode::Lp12),
            2 => Some(FilterMode::Lp24),
            3 => Some(FilterMode::Bp12),
            4 => Some(FilterMode::Bp24),
            5 => Some(FilterMode::Hp24),
            6 => Some(FilterMode::Notch),
            7 => Some(FilterMode::Phaser),
            9 => Some(FilterMode::Hp12),
            _ => None,
        }
    }
}

impl FilterMode {
    /// Every mode, in discriminant order.
    pub const ALL: [FilterMode; 9] = [
        FilterMode::Lp6,
        FilterMode::Lp12,
        FilterMode::Lp24,
        FilterMode::Bp12,
        FilterMode::Bp24,
        FilterMode::Hp24,
        FilterMode::Notch,
        FilterMode::Phaser,
        FilterMode::Hp12,
    ];
}

/// CLEAN's modes as its MODE knob steps them (spec § 1). Its index is the
/// discriminant, which CLEAN's `run::<M>` reads back.
pub(crate) const CLEAN_MODES: [FilterMode; 8] = [
    FilterMode::Lp6,
    FilterMode::Lp12,
    FilterMode::Lp24,
    FilterMode::Bp12,
    FilterMode::Bp24,
    FilterMode::Hp24,
    FilterMode::Notch,
    FilterMode::Phaser,
];

/// `CLEAN_MODES`' screen names: what each does, the Cascadia's words. The
/// disk idents stay the old ones.
const CLEAN_LABELS: [&str; 8] = ["LP1", "LP2", "LP4", "BP2", "BP4", "HP4", "NOTCH1", "NOTCH2"];

/// The moving path's bill, once a block, over the steady one (plan
/// § Measured, Task 15, bench ELF at 1879169d, 2026-10-07): CLEAN LP4's
/// moving loop 64 instructions, 2 `vdiv`, with `ramps`' fill (8.5) and
/// the block (3.61, 0.016 `vdiv`) ceil5(76.1 × 1.606 + 12 × 2.02) = 150,
/// less steady LP4's 41 + 3.25 = 75: 75. NOTCH2 moves for 90 − 35 = 55;
/// the one-stage modes run less.
pub const CLEAN_MOVE_COST: Cost = Cost(75);

/// CLEAN LP4's open top (ADR 0338), one loop (`Clean::moved`) under a
/// FREQ or Q tap, FB or a CUTOFF route that sweeps into it, over its
/// moving path: the 0.4 unit at 12 voices reads TAP FREQ 901 against 718
/// and SVF FB 846 against 718 (ADR 0343); the 0.4.1 unit at 10b08f49
/// ENV TOP 798 against 596, 202, and `sound_bill_test`'s model of its
/// terms SITAR DRONE 224 (ADR 0371): the costliest, rounded up. The other
/// kinds have no open top.
pub const CLEAN_OPEN_COST: Cost = Cost(225);
/// The 2040's moving path (ADR 0096's +12 instructions, 2 `vdiv`), with
/// `ramps`' fill by adding (6.25): REV2 80 + 6.25 + 2.31 block
/// instructions, 2.02 `vdiv`, 170 less steady 110 = 60; EXP 100 + 6.25 +
/// 2.34 with its make-up gain a sample (ADR 0191; 94 before), 200 − 135 =
/// 65. Billed the larger: 65 (2026-10-20).
pub const K2040_MOVE_COST: Cost = Cost(65);
/// LEVEL's clipper on CLEAN and DIRTY, billed while it can run: the
/// fading loop 20.0 instructions a sample, 0 `vdiv`, ceil5(20 × 1.606) =
/// 35 (held in, 16.62: 30), over the gate shut's 0 at ½ (1879169d,
/// 2026-10-07). The 2040 takes LEVEL into its stages: its steady count.
pub const FILTER_LEVEL_COST: Cost = Cost(35);

/// The 2040's one mode.
const K2040_MODES: [FilterMode; 1] = [FilterMode::Lp24];
const K2040_LABELS: [&str; 1] = ["LP4"];

/// DIRTY's NOTCH1 notches at FREQ, Chamberlin's own (CLEAN's at 2 × FREQ).
const DIRTY_LABELS: [&str; 4] = ["LP2", "BP2", "HP2", "NOTCH1"];

/// Which filter model, its TYPE (spec § 1). The discriminants are the disk
/// codes: append-only, gaps kept for the kinds that never landed. Code 7 was
/// kept for LPG, which became the VCA's gate (ADR 0195): it stays unused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum FilterKind {
    /// CLEAN, the Cascadia-style SVF; its disk ident stays "SVF".
    #[default]
    Svf = 0,
    /// 2040, the SSM2040 four-pole (spec § 3).
    K2040 = 4,
    /// DIRTY, the Chamberlin SVF at ×2 (spec § 4).
    Dirty = 6,
    /// LADDER, the Moog transistor ladder (ADR 0104): code 1, the slot the
    /// routing spec kept for the Moog kind.
    Ladder = 1,
    /// SEM, the Oberheim SEM-1A VCF from its circuit (ADR 0192): code 8,
    /// past the routing spec's kept 2, 3 and 5 and LPG's 7.
    Sem = 8,
}

impl DiskCode for FilterKind {
    fn disk_code(self) -> u8 {
        match self {
            FilterKind::Svf => 0,
            FilterKind::K2040 => 4,
            FilterKind::Dirty => 6,
            FilterKind::Ladder => 1,
            FilterKind::Sem => 8,
        }
    }

    fn disk_ident(self) -> &'static str {
        match self {
            FilterKind::Svf => "SVF",
            FilterKind::K2040 => "2040",
            FilterKind::Dirty => "DIRTY",
            FilterKind::Ladder => "LADDER",
            FilterKind::Sem => "SEM",
        }
    }

    fn from_disk_code(c: u8) -> Option<Self> {
        match c {
            0 => Some(FilterKind::Svf),
            4 => Some(FilterKind::K2040),
            6 => Some(FilterKind::Dirty),
            1 => Some(FilterKind::Ladder),
            8 => Some(FilterKind::Sem),
            _ => None,
        }
    }
}

/// TYPE's names, as it steps the built kinds.
pub static KIND_NAMES: [&str; 5] = ["CLEAN", "2040", "DIRTY", "LADDER", "SEM"];

const _: () = assert!(KIND_NAMES.len() == FilterKind::BUILT.len());

impl FilterKind {
    /// The kinds built, as TYPE steps them.
    pub const BUILT: [FilterKind; 5] = [
        FilterKind::Svf,
        FilterKind::K2040,
        FilterKind::Dirty,
        FilterKind::Ladder,
        FilterKind::Sem,
    ];

    /// The 2040 and LADDER: four stages and ramp ends, one slot between
    /// them (`Poles`); the kinds STABILITY acts on (ADR 0168).
    pub const fn four_pole(self) -> bool {
        matches!(self, FilterKind::K2040 | FilterKind::Ladder)
    }

    /// The kinds that are a chip a voice, so STABILITY spreads them: the
    /// four-pole kinds (ADR 0168) and SEM (ADR 0192).
    pub const fn has_chip(self) -> bool {
        self.four_pole() || matches!(self, FilterKind::Sem)
    }

    /// The kinds whose code is bank 2's (ADR 0192): SEM, whose block plays
    /// dry while the door is closed.
    pub const fn in_bank2(self) -> bool {
        matches!(self, FilterKind::Sem)
    }

    /// Never empty, in knob order (spec § 1).
    pub const fn modes(self) -> &'static [FilterMode] {
        match self {
            FilterKind::Svf => &CLEAN_MODES,
            FilterKind::K2040 => &K2040_MODES,
            FilterKind::Dirty => &dirty::DIRTY_MODES,
            FilterKind::Ladder => &ladder::LADDER_MODES,
            FilterKind::Sem => &sem::SEM_MODES,
        }
    }

    /// The TYPE a new Sound on `e` starts with. VA starts on the 2040 (ADR
    /// 0096).
    pub const fn default_for(e: EngineType) -> FilterKind {
        match e {
            EngineType::Algo
            | EngineType::Modal
            | EngineType::Tape
            | EngineType::Drum
            | EngineType::Prism => FilterKind::Svf,
            EngineType::Va => FilterKind::K2040,
        }
    }

    /// Where a new Sound, a KIND change that loses MODE and an unknown code
    /// land; always in `modes()`.
    pub const fn default_mode(self) -> FilterMode {
        match self {
            FilterKind::Svf | FilterKind::K2040 | FilterKind::Ladder => FilterMode::Lp24,
            FilterKind::Dirty | FilterKind::Sem => FilterMode::Lp12,
        }
    }

    /// `modes()`' screen names, in their order.
    pub const fn mode_labels(self) -> &'static [&'static str] {
        match self {
            FilterKind::Svf => &CLEAN_LABELS,
            FilterKind::K2040 => &K2040_LABELS,
            FilterKind::Dirty => &DIRTY_LABELS,
            FilterKind::Ladder => &ladder::LADDER_LABELS,
            FilterKind::Sem => &sem::SEM_LABELS,
        }
    }

    /// `m`'s screen name on this kind; its disk ident if the kind lacks it.
    pub fn mode_label(self, m: FilterMode) -> &'static str {
        self.modes()
            .iter()
            .position(|&x| x == m)
            .map_or(m.disk_ident(), |i| self.mode_labels()[i])
    }

    pub fn from_index(v: f32) -> Self {
        pick(&Self::BUILT, v)
    }

    /// The steady bill, cycles a sample over `OLD_LP24` (95), never below
    /// 0: the engine terms carry LP24 (plan § Measured, Task 15, counted
    /// with the block at 1879169d). CLEAN: LP4, BP4 and HP4 41 + 3.25
    /// instructions, 75 (80 with LEVEL's gain); NOTCH2 18 + 3.06, 35; the
    /// one-stage modes less: 0. The 2040 and LADDER as the unit reads them
    /// (private #642): the 2040 by VOICE (`K2040Voice::cost`) REV2 78, EXP 136;
    /// LADDER 176, its costliest mode (`LADDER_COST`), so the mode isn't
    /// asked. DIRTY 30.25 + `ramps`' 6.25 + 4.08, 70, every block and
    /// mode: 0.
    pub const fn cost(self, voice: K2040Voice) -> Cost {
        match self {
            FilterKind::Svf => Cost::ZERO,
            FilterKind::K2040 => voice.cost(),
            FilterKind::Dirty => dirty::DIRTY_COST,
            FilterKind::Ladder => ladder::LADDER_COST,
            FilterKind::Sem => sem::SEM_COST,
        }
    }

    /// What a moving block adds, once: a CUTOFF or RES route, or a FREQ or
    /// Q tap, or FB. DIRTY's one loop already reads the arrays on every block.
    pub const fn move_cost(self) -> Cost {
        match self {
            FilterKind::Svf => CLEAN_MOVE_COST,
            FilterKind::K2040 => K2040_MOVE_COST,
            FilterKind::Dirty => Cost::ZERO,
            FilterKind::Ladder => ladder::LADDER_MOVE_COST,
            FilterKind::Sem => sem::SEM_MOVE_COST,
        }
    }

    /// What a knob glide adds, per sample, over the steady bill (ADR 0117):
    /// the block's four coefficient sets, not one, for the three loops with
    /// a divide; DIRTY's one loop already reads the arrays. Counted on the
    /// `filter-probes` ELF: ~49 instructions and 2 `vdiv` an extra set,
    /// three extra, 3 × (49 × 1.606 + 24) / 64 = 4.8: 5.
    pub const fn glide_cost(self) -> Cost {
        match self {
            FilterKind::Dirty => Cost::ZERO,
            _ => Cost(5),
        }
    }

    /// CLEAN's open top under taps, FB or a sweep (`CLEAN_OPEN_COST`):
    /// nothing on the other kinds.
    pub const fn open_cost(self) -> Cost {
        match self {
            FilterKind::Svf => CLEAN_OPEN_COST,
            _ => Cost::ZERO,
        }
    }

    /// LEVEL's clipper, while it can run; the 2040, LADDER and SEM have
    /// none: LEVEL drives their circuits.
    pub const fn level_cost(self) -> Cost {
        match self {
            FilterKind::Svf | FilterKind::Dirty => FILTER_LEVEL_COST,
            FilterKind::K2040 | FilterKind::Ladder | FilterKind::Sem => Cost::ZERO,
        }
    }
}

/// `p` with KIND `new`: MODE stays if `new` has it, else becomes `new`'s
/// default; nothing else moves (spec § 7).
pub fn kind_change(p: FilterParams, new: FilterKind) -> FilterParams {
    let mut q = p;
    q.set_kind_raw(new);
    if !new.modes().contains(&p.mode()) {
        q.set_mode(new.default_mode());
    }
    q
}
