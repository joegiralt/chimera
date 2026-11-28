// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::dsp::clampf;
use crate::hw::BLOCK_SIZE;
use crate::hw::Cost;
use crate::params::FilterParams;
use crate::taps::TapLane;
use coef::exp2_poly;

pub mod clean;
pub mod coef;
pub mod dirty;
pub mod fed;
pub mod k2040;
pub mod ladder;
pub mod level;
#[cfg(any(test, feature = "probe", feature = "filter-probe"))]
pub mod probe;
pub mod sem;
pub mod stability;

pub use clean::Clean;
pub use dirty::Dirty;
pub use k2040::{K2040, K2040Voice, ResElement};
pub use ladder::Ladder;
pub use level::{
    FilterMods, LevelRamp, LevelStage, clip_amount, clipped, level_from_drive, level_gain,
    translate_drive,
};
pub use sem::Sem;
pub use stability::{FilterStability, Spread};

mod kind;

pub(crate) use kind::CLEAN_MODES;
pub use kind::{
    CLEAN_MOVE_COST, CLEAN_OPEN_COST, FILTER_LEVEL_COST, FilterKind, FilterMode, K2040_MOVE_COST,
    KIND_NAMES, kind_change,
};

/// Octaves a full CUTOFF route moves (spec § 3).
pub const CUTOFF_OCTAVES: f32 = 10.0;

/// The cutoff a route sum `sum` gives from `base` (spec § 3): Σ = 0 is
/// `base` bit for bit; the filter clamps to 0.497·fs as well.
pub fn routed_cutoff(base: f32, sum: f32) -> f32 {
    if sum == 0.0 {
        return base;
    }
    crate::params::FILTER_SPECS[0].offset(base, sum)
}

/// A knob glide's block runs in `STEPS` sub-blocks of `SUB` samples, each
/// on the steady loop at its own `g` and `k`, stepped linearly to the
/// block's end values (ADR 0117): four divides a block, not 128.
pub(crate) const STEPS: usize = 4;
pub(crate) const SUB: usize = BLOCK_SIZE / STEPS;

/// Sub-block `j`'s value on the ramp `r`: at its midpoint, where the
/// per-sample ramp's average over it lies. The block after starts from
/// `r.1`, an eighth of a block on.
#[inline(always)]
pub(crate) fn step_to(r: (f32, f32), j: usize) -> f32 {
    r.0 + (r.1 - r.0) * ((2 * j + 1) as f32 * (0.5 / STEPS as f32))
}

/// Sample `i`'s coefficient on a ramp from `from` by `step` a sample: the
/// block's last sample lands on the new `g` (private #53).
#[inline(always)]
pub fn g_at(from: f32, step: f32, i: usize) -> f32 {
    from + step * (i + 1) as f32
}

/// A moving block's `g` and `k` (DIRTY's `f` and `q`) for each sample,
/// each `(from, step)` ramped by `g_at` (CLEAN) or by adding (the 2040 and
/// DIRTY), as each type always ramped. Out of line: one copy for every
/// mode's loop, which reads the arrays.
#[inline(never)]
pub(crate) fn ramps(
    gs: &mut [f32; BLOCK_SIZE],
    ks: &mut [f32; BLOCK_SIZE],
    g: (f32, f32),
    k: (f32, f32),
    by_adding: bool,
) {
    // `t` counts samples in `f32`, exact to 2^24: `g_at`'s `i + 1` without
    // a conversion a sample.
    let (mut a, mut b, mut t) = (g.0, k.0, 0.0f32);
    for (gi, ki) in gs.iter_mut().zip(ks.iter_mut()) {
        t += 1.0;
        (a, b) = if by_adding {
            (a + g.1, b + k.1)
        } else {
            (g.0 + g.1 * t, k.0 + k.1 * t)
        };
        (*gi, *ki) = (a, b);
    }
}

/// A tapped block's per-sample FREQ and Q (spec § 6): `g·exp2_poly(4·freq)`
/// held to `g`'s range, and `k + dk·q`, RES moved by the lane (every type's
/// `k` is linear in RES), held to RES 0..1's. A FREQ or Q tap makes the
/// block a moving one; an absent lane reads zero amounts. Both lanes read
/// one block's `TapRows`, as the voice builds them.
#[derive(Clone, Copy)]
pub(crate) struct TapShape<'a> {
    rows: &'a [[f32; BLOCK_SIZE]; 2],
    /// Each op's amount, `(from, step)`: FREQ's × 4 (octaves), Q's × `dk`.
    freq: ([f32; 2], [f32; 2]),
    q: ([f32; 2], [f32; 2]),
    g: (f32, f32),
    k: (f32, f32),
}

impl<'a> TapShape<'a> {
    /// `None` without a FREQ or Q tap; `k_of` is the type's RES → `k`.
    /// Out of line: once a block, one copy for every type.
    #[inline(never)]
    pub(crate) fn new(mods: &FilterMods<'a>, g: (f32, f32), k_of: fn(f32) -> f32) -> Option<Self> {
        let rows = mods.freq.or(mods.q)?.rows;
        debug_assert!(
            [mods.freq, mods.q]
                .iter()
                .flatten()
                .all(|l| core::ptr::eq(l.rows, rows))
        );
        let (k0, k1) = (k_of(0.0), k_of(1.0));
        let scaled = |l: Option<TapLane>, by: f32| {
            l.map_or(([0.0; 2], [0.0; 2]), |l| {
                (l.from.map(|a| a * by), l.step().map(|d| d * by))
            })
        };
        Some(Self {
            rows,
            freq: scaled(mods.freq, 4.0),
            q: scaled(mods.q, k1 - k0),
            g,
            k: (k0.min(k1), k0.max(k1)),
        })
    }

    /// A moving block's per-sample `g` and `k`, the ramp's, through the
    /// taps. One copy serves every type and mode: the types' moving loops
    /// read the arrays, so a tap adds no loop of its own to each.
    #[inline(never)]
    pub(crate) fn apply(&self, g: &mut [f32; BLOCK_SIZE], k: &mut [f32; BLOCK_SIZE]) {
        let ((mut fa, df), (mut qa, dq)) = (self.freq, self.q);
        let [r0, r1] = self.rows;
        let (gr, kr) = (self.g, self.k);
        for (n, (g, k)) in g.iter_mut().zip(k.iter_mut()).enumerate() {
            fa = [fa[0] + df[0], fa[1] + df[1]];
            qa = [qa[0] + dq[0], qa[1] + dq[1]];
            let (x0, x1) = (r0[n], r1[n]);
            *g = hold(*g * exp2_poly(fa[0] * x0 + fa[1] * x1), gr);
            *k = hold(*k + qa[0] * x0 + qa[1] * x1, kr);
        }
    }
}

/// FB's bill a sample, on top of the moving path it runs on (ADR 0190):
/// the ramped amount, the clamp, `exp2_poly`, the hold, the one-pole and
/// on the 2040 the guard, in bank 2's loops. Counted on the thumbv7em ORBIT
/// build against each type's moving loop: LADDER 140 → 190 instructions,
/// the 2040 REV2 90 → 145 and EXP 111 → 172 (105 → 166 before the
/// make-up of ADR 0191, which rides both); CLEAN's and DIRTY's one loop
/// for every mode adds its dispatch. Billed the costliest, EXP's 61:
/// ceil5(61 × 1.606) = 100. The unit reads DIRTY FB 112 over DIRTY, whose
/// moving path bills 0 (2026-10-22, ROUTING bench, rev V at 480 MHz): 115.
/// FB at ½ over each type's row, less the moving bill it brings (2026-10-26,
/// ROUTING bench, rev V at 480 MHz, 4eae5d81; ADR 0249), at most the
/// 2040's: 874 − 682 − 65 = 127: 130.
pub const FB_COST: Cost = Cost(130);

/// FB's octaves at ±1 for a unit of the filter's own output (private #393): the
/// voice's filtered saw runs at about ±0.3, so about ±2.5 octaves play at
/// full FB (the demo's; ±4 barely moved the pluck).
pub const FB_OCTAVES: f32 = 8.0;
/// The FB signal's one-pole at full |FB|, 2.5 kHz at 48 kHz:
/// `1 − e^(−2π·2500/48000)`. Open (1) at FB 0, so the loop's top end
/// closes as FB rises, where its fizz is.
pub const FB_LP_A: f32 = 0.279_397;

/// FB (private #393, ADR 0190): the filter's own output, a sample late, through a
/// one-pole into its `g`: `g·2^(FB_OCTAVES·amt·clamp(y, ±1))`, held to the
/// type's FREQ-tap range. `amt` ramps across the block, `(from, step)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fed {
    amt: (f32, f32),
    /// The FB signal's one-pole, at this block's `|amt|`.
    a: f32,
}

impl Default for Fed {
    fn default() -> Self {
        Fed::OFF
    }
}

impl Fed {
    /// No FB: the type's paths as they were.
    pub const OFF: Fed = Fed {
        amt: (0.0, 0.0),
        a: 1.0,
    };

    /// A block's FB from `from` to `to` (−1..1, held).
    pub fn new(from: f32, to: f32) -> Fed {
        let a = 1.0 - clampf(to, -1.0, 1.0).abs() * (1.0 - FB_LP_A);
        Fed::with_lp(from, to, a)
    }

    /// `new` with the one-pole's coefficient `a` (1: none), for the tests
    /// that hear what it does.
    pub fn with_lp(from: f32, to: f32, a: f32) -> Fed {
        let (from, to) = (clampf(from, -1.0, 1.0), clampf(to, -1.0, 1.0));
        if from == 0.0 && to == 0.0 {
            return Fed::OFF;
        }
        let n = BLOCK_SIZE as f32;
        Fed {
            amt: (FB_OCTAVES * from, FB_OCTAVES * (to - from) / n),
            a,
        }
    }

    /// FB runs this block: the moving path.
    #[inline(always)]
    pub fn on(self) -> bool {
        self != Fed::OFF
    }

    /// Sample `i`'s FB in octaves a unit.
    #[inline(always)]
    fn amt_at(self, i: usize) -> f32 {
        self.amt.0 + self.amt.1 * (i + 1) as f32
    }

    /// Sample `i`'s |FB|, 0..1 (the 2040's headroom guard).
    #[inline(always)]
    pub(crate) fn depth(self, i: usize) -> f32 {
        self.amt_at(i).abs() * (1.0 / FB_OCTAVES)
    }

    /// Sample `i`'s `g` from `g`, the FB signal `y` a sample late, held to
    /// `r`.
    #[inline(always)]
    pub(crate) fn g(self, g: f32, i: usize, y: f32, r: (f32, f32)) -> f32 {
        hold(g * exp2_poly(self.amt_at(i) * clampf(y, -1.0, 1.0)), r)
    }

    /// The FB signal after sample `out`.
    #[inline(always)]
    pub(crate) fn feed(self, y: &mut f32, out: f32) {
        *y += self.a * (out - *y);
    }
}

/// `x` held to `r` (a NaN to `r.0`, as `clampf`), by compare and select:
/// `max`/`min` against bounds read from memory cost twice the instructions.
#[inline(always)]
fn hold(x: f32, r: (f32, f32)) -> f32 {
    let x = if x >= r.0 { x } else { r.0 };
    if x <= r.1 { x } else { r.1 }
}

/// A FREQ tap's `g` range: FREQ's floor (20 Hz) to 0.45·fs, short of
/// `g_of`'s 0.497 so the tap's top octave stays clear of Nyquist.
#[inline(always)]
pub(crate) fn tap_g_range(fs: u32) -> (f32, f32) {
    (coef::g_of(20.0, fs as f32), coef::tan_accurate(0.45))
}

/// What a block runs: TYPE, MODE and, on the 2040, VOICE. What a type
/// ignores is normalised away (the 2040's MODE, the others' VOICE), so
/// changing it changes nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Setting {
    kind: FilterKind,
    mode: FilterMode,
    voice: K2040Voice,
}

impl Setting {
    fn of(p: &FilterParams) -> Self {
        match p.kind() {
            FilterKind::K2040 => Setting {
                kind: FilterKind::K2040,
                mode: FilterKind::K2040.default_mode(),
                voice: p.voice,
            },
            kind => Setting {
                kind,
                mode: p.mode(),
                voice: K2040Voice::default(),
            },
        }
    }

    /// `p` running this setting; FREQ, RES and LEVEL its own.
    fn on(self, p: &FilterParams) -> FilterParams {
        let mut q = *p;
        q.set_kind_raw(self.kind);
        q.set_mode(self.mode);
        q.voice = self.voice;
        q
    }
}

/// What a crossfade runs the old setting on (spec § 1).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Change {
    /// TYPE: the old type on its own state, zeroed when the fade ends.
    Kind,
    /// TYPE between the 2040 and LADDER, which share one slot (`Poles`):
    /// the old type on a stack copy, its stages carried.
    Poles,
    /// CLEAN's MODE: the old mode on a stack copy of `Clean`; between two
    /// cascades the copy's stage 2 is carried, since each runs it on its
    /// own input.
    CleanMode { stage2: bool },
    /// DIRTY's MODE: its states run alike in every mode, so a stack copy
    /// is exact.
    DirtyMode,
    /// LADDER's MODE: one state, five mixes; a stack copy, as DIRTY's.
    LadderMode,
    /// SEM's MODE and BANDPASS: one circuit, two outputs; a stack copy.
    SemMode,
    /// The 2040's VOICE: the old voice on a stack copy, its states carried.
    Voice,
}

impl Change {
    fn of(from: Setting, to: Setting) -> Self {
        match to.kind {
            _ if from.kind != to.kind && from.kind.four_pole() && to.kind.four_pole() => {
                Change::Poles
            }
            _ if from.kind != to.kind => Change::Kind,
            FilterKind::Svf => Change::CleanMode {
                stage2: clean::cascade(from.mode) && clean::cascade(to.mode),
            },
            FilterKind::Dirty => Change::DirtyMode,
            FilterKind::Ladder => Change::LadderMode,
            FilterKind::Sem => Change::SemMode,
            FilterKind::K2040 => Change::Voice,
        }
    }
}

/// A crossfade under way: the setting it leaves, which of its two blocks
/// is next, and the old side's states a stack copy can't keep
/// (`Change::CleanMode`'s stage 2, `Change::Voice`'s and `Change::Poles`'
/// stages).
#[derive(Clone, Copy, Debug)]
struct Fade {
    from: Setting,
    half: Half,
    carry: [f32; 4],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Half {
    First,
    Second,
}

/// The crossfade's length, in samples: two blocks (spec § 1).
pub const FADE_SAMPLES: usize = 2 * crate::hw::BLOCK_SIZE;

/// The 2040's and LADDER's one slot: whichever of the two the filter last
/// ran, its states in its own units. One slot, not two: 36 B with its
/// tag, the voice chain 1,952 B of ADR 0101's 2,112. The only way between
/// them is
/// `hand_to`, which warm-starts the other type; a fade between them runs the
/// old type on a stack copy, its stages carried, as a VOICE flip does.
#[derive(Clone, Debug)]
enum Poles {
    K2040(K2040),
    Ladder(Ladder),
}

impl Default for Poles {
    fn default() -> Self {
        Poles::K2040(K2040::new())
    }
}

impl Poles {
    /// One block of the type that holds the slot.
    fn process(
        &mut self,
        buf: &mut [f32; crate::hw::BLOCK_SIZE],
        q: &FilterParams,
        fs: u32,
        mods: &FilterMods,
    ) -> crate::meter::Clip {
        match self {
            Poles::K2040(k) => k.process(buf, q, fs, mods),
            Poles::Ladder(l) => l.process(buf, q, fs, mods),
        }
    }

    /// The holder's `lp` for another type's warm start (spec § 1); `voice`
    /// is the 2040's.
    fn y4(&self, voice: K2040Voice, res: f32) -> f32 {
        match self {
            Poles::K2040(k) => k.y4(voice, res),
            Poles::Ladder(l) => l.y4(res),
        }
    }

    /// The holder's stages and ramp ends.
    fn parts(&self) -> ([f32; 4], Option<k2040::Ends>) {
        match self {
            Poles::K2040(k) => k.parts(),
            Poles::Ladder(l) => l.parts(),
        }
    }

    /// The slot as `to`'s type on `stages`, with this slot's ramp ends: a
    /// warm start's base, or a fade's old side on its carried stages.
    fn as_type(&self, to: Setting, stages: [f32; 4]) -> Poles {
        let last = self.parts().1;
        match to.kind {
            FilterKind::Ladder => Poles::Ladder(Ladder::from_parts(stages, last)),
            _ => Poles::K2040(K2040::from_parts(stages, last)),
        }
    }

    /// The slot handed to `to`'s type, warm-started from `lp`; the ramp ends
    /// stay. Returns the old holder's stages, a fade's carry.
    fn hand_to(&mut self, to: Setting, lp: f32, res: f32) -> [f32; 4] {
        let old = self.parts().0;
        *self = self.as_type(to, [0.0; 4]);
        match self {
            Poles::K2040(k) => k.seed(lp, to.voice, res),
            Poles::Ladder(l) => l.seed(lp, res),
        }
        old
    }

    /// The slot held by `s`'s type: a fresh voice's (the default holds the
    /// 2040) or a first block's, from rest. A held type is kept; every
    /// change with a past goes through `hand_to`.
    fn hold_for(&mut self, s: Setting) {
        let held = match self {
            Poles::K2040(_) => FilterKind::K2040,
            Poles::Ladder(_) => FilterKind::Ladder,
        };
        if held != s.kind {
            *self = self.as_type(s, [0.0; 4]);
        }
    }

    /// Still ringing; `voice` is the 2040's.
    fn rings(&self, voice: K2040Voice) -> bool {
        match self {
            Poles::K2040(k) => k.rings(voice),
            Poles::Ladder(l) => l.rings(),
        }
    }

    fn hold(&mut self) {
        match self {
            Poles::K2040(k) => k.hold(),
            Poles::Ladder(l) => l.hold(),
        }
    }
}

/// A voice's filter: every built TYPE's state, the one its params name run
/// each block. A change of TYPE, MODE or VOICE warm-starts the incoming
/// setting and crossfades from the old one over two blocks, never snapped
/// (spec § 1); one arriving mid-fade waits for its end.
#[derive(Clone, Debug, Default)]
pub struct Filter {
    clean: Clean,
    poles: Poles,
    dirty: Dirty,
    sem: Sem,
    /// The setting the last block ran (a fade's destination); `None` before
    /// the first.
    last: Option<Setting>,
    /// No `pending`: the params hold the latest setting, so a change made
    /// mid-fade is read again when the fade ends, and the last one wins.
    fade: Option<Fade>,
}

impl Filter {
    pub fn new() -> Self {
        Self::default()
    }

    /// One block through `p`'s setting, or a crossfade block into it: the
    /// incoming setting's clip for the LED. The crossfade's blocks are
    /// not billed (spec § 1).
    pub fn process(
        &mut self,
        buf: &mut [f32; crate::hw::BLOCK_SIZE],
        p: &FilterParams,
        fs: u32,
        mods: &FilterMods,
    ) -> crate::meter::Clip {
        let want = Setting::of(p);
        let to = match (self.fade, self.last) {
            (Some(_), Some(to)) => to,
            (_, Some(from)) if from != want => {
                self.start(from, want, p.resonance);
                want
            }
            _ => want,
        };
        self.last = Some(to);
        let q = to.on(p);
        match self.fade {
            None => self.run(to, buf, &q, fs, mods),
            Some(f) => self.crossfade(f, to, buf, p, fs, mods),
        }
    }

    fn run(
        &mut self,
        s: Setting,
        buf: &mut [f32; crate::hw::BLOCK_SIZE],
        q: &FilterParams,
        fs: u32,
        mods: &FilterMods,
    ) -> crate::meter::Clip {
        match s.kind {
            FilterKind::Svf => self.clean.process(buf, q, fs, mods),
            FilterKind::K2040 | FilterKind::Ladder => {
                self.poles.hold_for(s);
                self.poles.process(buf, q, fs, mods)
            }
            FilterKind::Dirty => self.dirty.process(buf, q, fs, mods),
            FilterKind::Sem => self.sem.process(buf, q, fs, mods),
        }
    }

    /// A fade's start: the incoming setting warm-started from the outgoing
    /// one's outputs (spec § 1), and what the old side carries.
    fn start(&mut self, from: Setting, to: Setting, res: f32) {
        let mut carry = [0.0; 4];
        match Change::of(from, to) {
            Change::Kind => {
                let (lp, bp) = match from.kind {
                    FilterKind::Svf => self.clean.outputs(from.mode),
                    FilterKind::K2040 | FilterKind::Ladder => (self.poles.y4(from.voice, res), 0.0),
                    FilterKind::Dirty => self.dirty.outputs(),
                    FilterKind::Sem => self.sem.outputs(),
                };
                match to.kind {
                    FilterKind::Svf => {
                        self.clean.seed(lp, bp);
                        self.clean.enter(to.mode);
                    }
                    FilterKind::K2040 | FilterKind::Ladder => {
                        self.poles.hand_to(to, lp, res);
                    }
                    FilterKind::Dirty => self.dirty.seed(lp, bp),
                    FilterKind::Sem => self.sem.seed(lp, bp),
                }
            }
            Change::Poles => {
                let lp = self.poles.y4(from.voice, res);
                carry = self.poles.hand_to(to, lp, res);
            }
            Change::CleanMode { stage2 } => {
                if stage2 {
                    let [a, b] = self.clean.stage2();
                    carry = [a, b, 0.0, 0.0];
                }
                self.clean.shift(from.mode, to.mode);
            }
            Change::DirtyMode | Change::LadderMode | Change::SemMode => {}
            Change::Voice => {
                carry = self.poles.parts().0;
                if let Poles::K2040(k) = &mut self.poles {
                    k.rescale(from.voice, to.voice);
                }
            }
        }
        self.fade = Some(Fade {
            from,
            half: Half::First,
            carry,
        });
    }

    /// One of the fade's two blocks: the old setting on a copy of the
    /// input, the new one on `buf`, crossfaded linearly.
    fn crossfade(
        &mut self,
        mut f: Fade,
        to: Setting,
        buf: &mut [f32; crate::hw::BLOCK_SIZE],
        p: &FilterParams,
        fs: u32,
        mods: &FilterMods,
    ) -> crate::meter::Clip {
        let (po, q) = (f.from.on(p), to.on(p));
        let mut old = *buf;
        let change = Change::of(f.from, to);
        let mut copy = None;
        match change {
            Change::Kind => {
                self.run(f.from, &mut old, &po, fs, mods);
            }
            Change::CleanMode { stage2 } => {
                let mut c = self.clean.clone();
                if stage2 {
                    c.set_stage2([f.carry[0], f.carry[1]]);
                }
                c.process(&mut old, &po, fs, mods);
                copy = Some(c);
            }
            Change::DirtyMode => {
                self.dirty.clone().process(&mut old, &po, fs, mods);
            }
            Change::LadderMode => {
                self.poles.clone().process(&mut old, &po, fs, mods);
            }
            Change::SemMode => {
                self.sem.clone().process(&mut old, &po, fs, mods);
            }
            // The old side's stages carried; its ramp ends are the slot's.
            Change::Voice | Change::Poles => {
                let mut c = self.poles.as_type(f.from, f.carry);
                c.process(&mut old, &po, fs, mods);
                f.carry = c.parts().0;
            }
        }
        let clip = self.run(to, buf, &q, fs, mods);
        if let Some(c) = copy {
            self.clean.adopt(&c, to.mode);
            let [a, b] = c.stage2();
            f.carry = [a, b, 0.0, 0.0];
        }
        let base = match f.half {
            Half::First => 0,
            Half::Second => crate::hw::BLOCK_SIZE,
        };
        for (i, (y, o)) in buf.iter_mut().zip(&old).enumerate() {
            let w = (base + i + 1) as f32 * (1.0 / FADE_SAMPLES as f32);
            *y = o + (*y - o) * w;
        }
        self.fade = match f.half {
            Half::First => Some(Fade {
                half: Half::Second,
                ..f
            }),
            Half::Second => {
                self.finish(change, f.from, to);
                None
            }
        };
        clip
    }

    /// The fade's end: the state left behind zeroed, clean the next time it
    /// is entered (spec § 1).
    fn finish(&mut self, change: Change, from: Setting, to: Setting) {
        if change == Change::Kind {
            match from.kind {
                FilterKind::Svf => self.clean.reset(),
                FilterKind::K2040 | FilterKind::Ladder => self.poles = Poles::default(),
                FilterKind::Dirty => self.dirty.reset(),
                FilterKind::Sem => self.sem.reset(),
            }
        }
        if to.kind == FilterKind::Svf {
            self.clean.zero_unused(to.mode);
        }
    }

    /// Forget the ramps: the next block starts unramped.
    pub fn hold(&mut self) {
        self.clean.hold();
        self.poles.hold();
        self.dirty.hold();
        self.sem.hold();
    }

    /// A fresh voice's filter: every type at rest and unramped.
    pub fn reset(&mut self) {
        self.clean.reset();
        self.poles = Poles::default();
        self.dirty.reset();
        self.sem.reset();
        (self.last, self.fade) = (None, None);
    }

    /// The running type still rings (the voice-end fade, private #374).
    pub fn rings(&self) -> bool {
        match self.last {
            Some(s) => match s.kind {
                FilterKind::Svf => self.clean.rings(),
                FilterKind::K2040 | FilterKind::Ladder => self.poles.rings(s.voice),
                FilterKind::Dirty => self.dirty.rings(),
                FilterKind::Sem => self.sem.rings(),
            },
            None => false,
        }
    }

    /// LEVEL's clipper runs next block: CLEAN's or DIRTY's; the 2040 and
    /// LADDER have none.
    pub fn level_running(&self) -> bool {
        match self.last.map(|s| s.kind) {
            Some(FilterKind::Svf) => self.clean.level_running(),
            Some(FilterKind::Dirty) => self.dirty.level_running(),
            _ => false,
        }
    }

    /// The running type's last `g` (`None`: no ramp next block).
    #[cfg(test)]
    pub(crate) fn last_g(&self) -> Option<f32> {
        match self.last.map(|s| s.kind) {
            Some(FilterKind::K2040 | FilterKind::Ladder) => self.poles.parts().1.map(|e| e.g),
            Some(FilterKind::Dirty) => self.dirty.last_f(),
            Some(FilterKind::Sem) => self.sem.last_g(),
            _ => self.clean.last_g(),
        }
    }
}

#[cfg(test)]
mod tests;
