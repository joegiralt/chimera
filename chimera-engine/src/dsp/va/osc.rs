// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The variable-wave oscillator (spec § Oscillator). WAVE morphs sine →
//! triangle → saw → pulse, a linear crossfade of two neighbours; SHAPE
//! varies whichever two are sounding. Every wave, at every SHAPE, is
//! DC-free at one RMS `R`, with its fundamental at `sin 2πφ`, so a
//! crossfade never cancels it. Steps and corners, fixed or moving, are
//! found every sample and corrected by the 2-point kernels (`blep`). The
//! precedent is Ambika's variable-waveform oscillator, architecture only.
//!
//! The live pair's constants (crossfade weight folded in) and edge places
//! are computed at the ends of a run (a block, or the part of one on one
//! WAVE segment) and lerped per sample. Each edge keeps an offset `o` (its
//! place plus a whole number of cycles) with `u = phase − o` in `0..1`: `u`
//! leaving that range is the crossing, and `u` is the eval's phase since
//! the edge, so the eval and the crossings never disagree.
//!
//! A `MOD` instance reads a second phase beside the clock (ADR 0158):
//! `read`, moved each sample by a modulated rate (FM, PM, a reversing
//! sync's turns). The edges and the sine follow `read`; the clock keeps
//! the wraps, the sub's flips and the jitter. A plain instance never
//! touches `read` but to leave it on the clock.

pub mod am;
mod anchor;
pub mod door;
mod ramps;
mod render;
mod run;
pub mod solo;
mod tick;
mod wave;

pub use anchor::OnAnchor;
use ramps::frac;
pub use ramps::wave_reach;
pub use wave::{peak_bound, wave_at};

use crate::dsp::clampf;
use crate::dsp::provenance::{PatentLine, Provenance};

pub const PROVENANCE: &[Provenance] = &[
    Provenance::Textbook {
        cite: "Tierney, Rader & Gold, \"A Digital Frequency Synthesizer\", \
               IEEE Trans. Audio Electroacoustics 19(1), 1971 (phase accumulator)",
    },
    Provenance::Textbook {
        cite: "Esqueda, Valimaki & Bilbao, \"Rounding Corners with BLAMP\", DAFx-16, 2016 \
               (a reversing read's turn as a BLAMP)",
    },
    Provenance::Textbook {
        cite: "Valimaki & Huovilainen, \"Antialiasing oscillators in subtractive synthesis\", \
               IEEE SPM 24(2), 2007 (steps crossed at a modulated rate)",
    },
    Provenance::Textbook {
        cite: "Roth, Keller, Castaneda & Studer, \"Alias-free oscillator synchronization via \
               additive synthesis\", DAFx-26 paper 49, CC-BY 4.0 (mirrored sync, definition only)",
    },
    Provenance::Original {
        author: "AI-assisted, directed and reviewed by the maintainer",
    },
];

pub const PATENT: &[PatentLine] = &[];

pub const GPL_CHECK: &str = "clean room: Ambika manual (architecture) only; MI firmware not read";

/// Every wave's RMS (−14 dBFS).
pub const R: f32 = 0.2;

/// The sine fold's RMS at SHAPE k/16 (lerped), before its gain `R / rms`.
#[expect(
    clippy::approx_constant,
    reason = "0.7071 is the table's 4-digit entry"
)]
pub const SINE_RMS: [f32; 17] = [
    0.7071, 0.7052, 0.7090, 0.7171, 0.7279, 0.7398, 0.7512, 0.7607, 0.7668, 0.7686, 0.7650, 0.7558,
    0.7409, 0.7209, 0.6974, 0.6731, 0.6517,
];

/// Increments clamp here, cycles a sample: the top keeps every pitch
/// finite, the floor keeps `t = d / inc` finite under flush-to-zero.
pub const MAX_INC: f32 = 0.45;
pub const MIN_INC: f32 = 1e-6;

/// `VarOsc::inc_for` with no oscillator: cycles a sample for `hz` at
/// `inv_sr` (`prepare`'s 1 / rate).
pub const fn inc_at(hz: f32, inv_sr: f32) -> f32 {
    clampf(hz * inv_sr, MIN_INC, MAX_INC)
}

/// The triangle's peak, `R√3`.
const TRI_PEAK: f32 = R * 1.732_050_8;
const TAU: f32 = core::f32::consts::TAU;

/// `sin x` for |x| ≤ π within 6.4·10⁻⁶ (f32): an odd degree-9 polynomial,
/// least-squares weighted toward minimax. One argument reduction serves
/// both the phase (`φ − ½`, in turns: `ST`) and the fold (|g·sin| ≤ 3
/// radians, under ½ turn).
const S: [f32; 5] = [
    0.999_979_4,
    -0.166_624_38,
    0.008_308_984,
    -0.000_192_649_82,
    2.147_865_6e-6,
];

/// `S` with 2π folded in (each `S[k]·(2π)^(2k+1)`, rounded once): the
/// polynomial in turns, so the phase needs no multiply by 2π.
const ST: [f32; 5] = {
    let t = core::f64::consts::TAU;
    let (mut c, mut tp, mut k) = ([0.0f32; 5], t, 0);
    while k < 5 {
        c[k] = (S[k] as f64 * tp) as f32;
        tp *= t * t;
        k += 1;
    }
    c
};

/// `sin 2πx` for |x| ≤ ½ turn (`S`'s polynomial in turns).
#[inline(always)]
pub(super) fn psin(x: f32) -> f32 {
    // Estrin's split of the Horner chain: one multiply-add fewer
    let (x2, x4) = (x * x, (x * x) * (x * x));
    let lo = ST[0] + x2 * ST[1];
    let hi = ST[2] + x2 * ST[3] + x4 * ST[4];
    x * (lo + x4 * hi)
}

/// `psin`'s derivative, a turn.
#[inline(always)]
fn dpsin(x: f32) -> f32 {
    // Estrin's split, `psin`'s powers shared where both run
    let (x2, x4) = (x * x, (x * x) * (x * x));
    let lo = ST[0] + x2 * (3.0 * ST[1]);
    let hi = 5.0 * ST[2] + x2 * (7.0 * ST[3]) + x4 * (9.0 * ST[4]);
    lo + x4 * hi
}

pub use crate::dsp::Unit;

/// One oscillator's WAVE and SHAPE.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Morph {
    pub wave: Unit,
    pub shape: Unit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wave {
    Sine,
    Tri,
    Saw,
    Pulse,
}

/// The second wave's weight in its pair: `3·WAVE` less the pair's base
/// (`Pair::weight`). Off its pair's segment it runs past 0..1; `clamped`
/// holds it there, the form a bound over a stretch of WAVE reads. Whether
/// WAVE sits on an anchor is never read from a weight: it is WAVE itself
/// against `Wave::anchor` (`OnAnchor`).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Weight(f32);

/// The pair whose constants and edge places (at its last sample) a
/// `VarOsc` holds, and the WAVE they were taken at.
#[derive(Clone, Copy, Debug, PartialEq)]
struct HeldPair {
    pair: Pair,
    wave: Unit,
}

/// The two live waves: WAVE's segment, in WAVE's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Pair {
    SineTri,
    TriSaw,
    SawPulse,
}

/// Which way WAVE's ramp runs: up for a rising step, else down (a held
/// ramp, which crosses nothing, too).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    Up,
    Down,
}

/// A wave's edges and how a crossing is corrected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Edges {
    /// None to track (the sine, a wave off its pair).
    None,
    /// Steps, corrected by a BLEP (the saw, the pulse).
    Steps,
    /// Corners, corrected by a BLAMP (the triangle).
    Corners,
    /// Tracked, crossed and flipped but never corrected: a wave at weight 0
    /// (`quiet_kind!`), whose steps are ±0.
    Silent,
}

/// One wave's per-sample work: the hot loop's eval and crossing, and the
/// value with its slope for the reference and the sync reset. `c` holds
/// `Wave::consts`.
trait Kind {
    const WAVE: Wave;
    /// Its edges and how they're corrected.
    const EDGES: Edges;
    /// The pulse: its level `h` (0 or 1) flips at every crossing.
    const FLIPS: bool;
    /// `c[0]` is a constant term (all but the sine): a pair of two keeps
    /// one, their sum.
    const BIAS: bool;

    /// The value at phase `p`, `u` the phases since the edges.
    fn value(c: [f32; 3], p: f32, u: [f32; 2], h: f32) -> f32;

    /// Edge `e` crossed (`fwd`, else backward) `t` samples ago: the step,
    /// or the corner's slope jump a cycle, from the constants lerped back to
    /// the crossing.
    fn jump(c: [Lin; 3], t: f32, e: usize, fwd: bool, h: f32) -> f32;

    /// The slope a cycle at `p`, `u` as `value`'s (a sync reset's).
    fn slope(c: [f32; 3], p: f32, u: [f32; 2]) -> f32;

    /// The value at `p` and its slope a cycle, edges at `pos` (mod 1).
    fn value_slope(c: [f32; 3], p: f32, pos: [f32; 2]) -> (f32, f32);
}

struct Sine;
struct Tri;
struct Saw;
struct Pulse;

/// A wave at weight 0 in its pair (WAVE on an anchor): its constants are
/// ±0, so its value is its bias and its steps and slopes ±0. No edges: the
/// pair's run plays its live wave alone, bit for bit, while its partner's
/// edges are never read again (DRUM's pulses).
macro_rules! off_kind {
    ($(#[$doc:meta])* $name:ident, $w:expr) => {
        $(#[$doc])*
        struct $name;

        impl Kind for $name {
            const WAVE: Wave = $w;
            const EDGES: Edges = Edges::None;
            const FLIPS: bool = false;
            const BIAS: bool = true;

            #[inline(always)]
            fn value(c: [f32; 3], _: f32, _: [f32; 2], _: f32) -> f32 {
                c[0]
            }

            #[inline(always)]
            fn jump(_: [Lin; 3], _: f32, _: usize, _: bool, _: f32) -> f32 {
                0.0
            }

            #[inline(always)]
            fn slope(_: [f32; 3], _: f32, _: [f32; 2]) -> f32 {
                0.0
            }

            fn value_slope(c: [f32; 3], _: f32, _: [f32; 2]) -> (f32, f32) {
                (c[0], 0.0)
            }
        }
    };
}

off_kind!(
    /// The saw at WAVE's pulse end (DRUM's pulses).
    SawOff,
    Wave::Saw
);

/// `$base` at weight 0 in a VA pair (`OnAnchor`): `off_kind!`'s value,
/// steps and slopes, but its edges tracked, crossed and flipped as
/// `$base`'s (`Edges::Silent`: never corrected), so the pair leaving the
/// anchor finds them where its own run would have, bit for bit.
macro_rules! quiet_kind {
    ($(#[$doc:meta])* $name:ident, $base:ty) => {
        $(#[$doc])*
        struct $name;

        impl Kind for $name {
            const WAVE: Wave = <$base>::WAVE;
            const EDGES: Edges = Edges::Silent;
            const FLIPS: bool = <$base>::FLIPS;
            const BIAS: bool = true;

            #[inline(always)]
            fn value(c: [f32; 3], _: f32, _: [f32; 2], _: f32) -> f32 {
                c[0]
            }

            #[inline(always)]
            fn jump(_: [Lin; 3], _: f32, _: usize, _: bool, _: f32) -> f32 {
                0.0
            }

            #[inline(always)]
            fn slope(_: [f32; 3], _: f32, _: [f32; 2]) -> f32 {
                0.0
            }

            fn value_slope(c: [f32; 3], _: f32, _: [f32; 2]) -> (f32, f32) {
                (c[0], 0.0)
            }
        }
    };
}

quiet_kind!(
    /// The pulse beside a solo saw.
    PulseQuiet,
    Pulse
);

/// Each wave's constants at one SHAPE (only the live waves' are current).
#[derive(Clone, Copy, Debug)]
struct Shaped {
    fold: f32,
    sine_g: f32,
    tri_w: f32,
    /// The corners' slope jump per cycle, `2R√3 / (w(1 − w))`.
    tri_j: f32,
    saw_a: f32,
    saw_b: f32,
    saw_e1: f32,
    saw_e2: f32,
    saw_g: f32,
    pulse_w: f32,
    pulse_g: f32,
}

/// Whether edges are corrected; `Off` is the alias gate's baseline.
#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Correction {
    On,
    Off,
}

/// One sample: the output, one sample late; `t`, the samples since the
/// phase wrapped, if it wrapped this sample; and `t` since it passed the
/// sub's flip place, if it did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tick {
    pub out: f32,
    pub wrap: Option<f32>,
    pub flip: Option<f32>,
}

/// An oscillator's settings over a block, each a ramp `(from, step)`:
/// sample `i` plays `from + step·(i + 1)` (`ease::at`).
#[derive(Clone, Copy, Debug, Default)]
pub struct Ramps {
    pub inc: (f32, f32),
    pub wave: (f32, f32),
    pub shape: (f32, f32),
}

/// The edge the sub flips with (ADR 0118 point 13).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SubEdge {
    /// The shaped saw's main edge (`flip_place`): the wrap at SHAPE 0.
    #[default]
    Saw,
    /// The wrap: SYNC's slave resets there, and where AMOUNT has the slave
    /// louder than the master (½ or more) the sub flips with it.
    Wrap,
}

/// WAVE's anchor that plays the sine alone.
pub const SINE_ANCHOR: Unit = Wave::Sine.anchor();
/// WAVE's anchor that plays the triangle alone.
pub const TRI_ANCHOR: Unit = Wave::Tri.anchor();
/// WAVE's anchor that plays the saw alone (`OnAnchor`).
pub const SAW_ANCHOR: Unit = Wave::Saw.anchor();
/// WAVE's anchor that plays the pulse alone.
pub const PULSE_ANCHOR: Unit = Wave::Pulse.anchor();
/// WAVE's anchors in its order.
pub const ANCHORS: [Unit; 4] = [SINE_ANCHOR, TRI_ANCHOR, SAW_ANCHOR, PULSE_ANCHOR];

/// 1/n for n in 0..=64 (0 unused): a run's per-sample steps, undivided.
static RECIP: [f32; 65] = {
    let mut t = [0.0f32; 65];
    let mut n = 1;
    while n < 65 {
        t[n] = 1.0 / n as f32;
        n += 1;
    }
    t
};

/// The waves in WAVE's order.
const WAVES: [Wave; 4] = [Wave::Sine, Wave::Tri, Wave::Saw, Wave::Pulse];

/// One block's edge rates (`VarOsc::block`); its SHAPE ends are
/// `VarOsc::sh`.
#[derive(Clone, Copy)]
struct Blk {
    /// Tri, saw, pulse: each edge's `1/r` and `|r|/6`.
    rate: [[(f32, f32); 2]; 3],
    rinc: f32,
    /// Each wave's value and slope at phase 0, unit weight (SYNC).
    zero: [(f32, f32); 4],
    /// The sub's flip place (`flip_place`) mid-block: held a block, so the
    /// loop pays no lerp; a SHAPE moving a whole unit in one block puts it
    /// at most 1/16 of a cycle off the saw's edge, a SHAPE LFO a hair.
    flip: f32,
}

/// The triangle's anchor on WAVE: above it the wave holds a saw or a
/// pulse, which step.
pub const TRI: f32 = Wave::Tri.anchor().get();

/// "No wrap" in a wrap buffer (a wrap's `t` is in 0..=1).
pub const NO_WRAP: f32 = -1.0;

/// A jump's mark lies under this (`JUMP − 1 − t`, `t` in 0..=1): never a
/// wrap's, so a mark left from the last block is never one.
pub const JUMP: f32 = -2.0;

/// PHASE's jumps a block (`render_steps`): each costs a jump's way in OSC
/// 1 (`door::jump`), so the bill takes this many; past them OSC 2's steps
/// are corrected as ever and OSC 1 reads them as motion (ADR 0160).
pub const PM_JUMPS: u8 = 6;

/// A block (64 samples, the engine's) of no modulation: a plain
/// instance's `m`, never read.
pub static ZEROS: [f32; 64] = [0.0; 64];

/// A run constant: its value this sample and its step a sample.
#[derive(Clone, Copy, Debug, Default)]
struct Lin {
    v: f32,
    d: f32,
}

/// One run's lerps: the pair's six constants; each edge's phase since it
/// (`u`, in 0..1 between crossings) and its place's step a sample (`od`);
/// each edge's `1/r` and `|r|/6` (`r` the phase's speed past it, cycles a
/// sample; a corner's BLAMP takes `/6`) and the increment. Built in
/// registers at a run's start (`setup`, inlined): never in memory.
#[derive(Clone, Copy)]
struct Run {
    c: [Lin; 6],
    u: [f32; 4],
    od: [f32; 4],
    rcp: [f32; 4],
    ar: [f32; 4],
    /// `1/inc` mid-run: a wrap's `t` (jitter and the ramp move it by
    /// under 10⁻³ of itself).
    rinc: f32,
    inc: f32,
    dinc: f32,
    /// The value at phase 0 and its slope a cycle, at the run's end: a
    /// sync reset's landing.
    y0: f32,
    d0: f32,
}

#[cfg(any(test, feature = "test-support"))]
const EDGE_LOG: usize = 8;

/// The loop's state a jump moves (`door::jump`): the edges' phases since
/// them, the pulse's level, the read and the corrector.
struct Leg {
    u: [f32; 4],
    h: f32,
    rd: f32,
    held: f32,
    acc: f32,
}

/// OSC 2's step as OSC 1's read takes it (`door::jump`), `ago` samples ago:
/// PHASE's `jump` of the read in cycles, or FM's of its rate, cycles a
/// sample before and after it (`rates`).
#[derive(Clone, Copy)]
struct Turn {
    ago: f32,
    jump: f32,
    rates: [f32; 2],
}

#[derive(Clone, Copy, Debug)]
pub struct VarOsc {
    /// The clock: the wraps, the sub's flips, the jitter's draws.
    phase: f32,
    /// The read phase (0..=1) the edges and the sine follow: the clock's
    /// own after a plain run, its modulated twin after a `MOD` one.
    read: f32,
    /// The read's direction, ±1 (a reversing sync's turns flip it).
    dir: f32,
    /// A jump's scale, cycles a unit step, at the block's samples:
    /// `(from, step)` as a `Ramps` lane (`set_pm_scale`).
    pm_scale: (f32, f32),
    /// The jumps OSC 2 may still report this block (`PM_JUMPS`).
    pm_jumps: u8,
    /// The marks' slots it reported, in order (`pm_marks`).
    pm_at: [u8; PM_JUMPS as usize],
    inv_sr: f32,
    #[cfg(any(test, feature = "test-support"))]
    correction: Correction,
    /// The corrector's held sample: the output, one sample late.
    held: f32,
    /// The pair whose constants and edge places (at the last sample) are
    /// held, if they are current.
    held_pair: Option<HeldPair>,
    c: [f32; 6],
    pos: [f32; 4],
    /// Each edged wave's phase since its edges (tri, saw, pulse), where
    /// `live` has it.
    since: [[f32; 2]; 3],
    live: u8,
    /// The pulse's level, 0 or 1.
    h: f32,
    /// The phase has passed the sub's flip place this cycle.
    flipped: bool,
    /// The edge the sub flips with (the engine sets it a block).
    sub_at: SubEdge,
    /// Every wave's constants at the block's start and end (`begin` moves
    /// the end to the start, then fills the end); the end is current if
    /// `sh_ok`, this block's if `next_ok`.
    sh: [Shaped; 2],
    sh_ok: bool,
    next_ok: bool,
    /// Each listed step's mark, `[JUMP − 1 − t, Σ s]` (`listed_steps`):
    /// AM's product corrects them (private #660). Last, so the fields before keep
    /// their places (bank 1's offsets).
    pm_val: [[f32; 2]; PM_JUMPS as usize],
    #[cfg(any(test, feature = "test-support"))]
    log: [(f32, f32, f32); EDGE_LOG],
    #[cfg(any(test, feature = "test-support"))]
    logged: usize,
    #[cfg(any(test, feature = "test-support"))]
    skip: Option<usize>,
    /// Runs the last `render` started (two at most).
    #[cfg(any(test, feature = "test-support"))]
    runs: u8,
}

impl VarOsc {
    pub const NEW: Self = Self {
        phase: 0.0,
        read: 0.0,
        dir: 1.0,
        pm_scale: (0.0, 0.0),
        pm_jumps: 0,
        pm_at: [0; PM_JUMPS as usize],
        inv_sr: 1.0 / 48_000.0,
        #[cfg(any(test, feature = "test-support"))]
        correction: Correction::On,
        held: 0.0,
        held_pair: None,
        c: [0.0; 6],
        pos: [0.0; 4],
        since: [[0.0; 2]; 3],
        live: 0,
        h: 0.0,
        flipped: false,
        sub_at: SubEdge::Saw,
        sh: [Shaped::ZERO; 2],
        sh_ok: false,
        next_ok: false,
        pm_val: [[0.0; 2]; PM_JUMPS as usize],
        #[cfg(any(test, feature = "test-support"))]
        log: [(0.0, 0.0, 0.0); EDGE_LOG],
        #[cfg(any(test, feature = "test-support"))]
        logged: 0,
        #[cfg(any(test, feature = "test-support"))]
        skip: None,
        #[cfg(any(test, feature = "test-support"))]
        runs: 0,
    };

    pub fn prepare(&mut self, sample_rate: f32) {
        self.inv_sr = 1.0 / sample_rate;
    }

    /// Cycles a sample for `hz`, clamped to `[MIN_INC, MAX_INC]` (NaN is
    /// `MIN_INC`).
    pub fn inc_for(&self, hz: f32) -> f32 {
        inc_at(hz, self.inv_sr)
    }

    /// Phase 0, the corrector cleared, the edges re-anchored and the
    /// constants recomputed at the next sample.
    pub fn reset(&mut self) {
        self.phase = 0.0;
        (self.read, self.dir) = (0.0, 1.0);
        self.held = 0.0;
        self.live = 0;
        self.flipped = false;
        self.held_pair = None;
        self.sh_ok = false;
    }

    /// The next block's constants start on its settings, not where the
    /// last block left them (a fresh note's ramps start on their values).
    pub fn hold(&mut self) {
        self.held_pair = None;
        self.sh_ok = false;
    }

    pub fn phase(&self) -> f32 {
        self.phase
    }

    /// Whether the phase has passed the sub's flip place this cycle (the
    /// carry keeps it with the phase).
    pub fn flipped(&self) -> bool {
        self.flipped
    }

    pub fn set_flipped(&mut self, f: bool) {
        self.flipped = f;
    }

    /// The edge the sub flips with from the next block on.
    pub fn set_sub_edge(&mut self, e: SubEdge) {
        self.sub_at = e;
    }

    /// Jumps the phase (wrapped into 0..1; NaN is 0). The jump itself is
    /// not an edge: the edges re-anchor.
    pub fn set_phase(&mut self, p: f32) {
        let f = p - libm::floorf(p);
        self.phase = if (0.0..1.0).contains(&f) { f } else { 0.0 };
        (self.read, self.dir) = (self.phase, 1.0);
        self.live = 0;
    }

    /// The clock jumps to the read phase, forward: leaving a `MOD` render
    /// for a plain one (the MODE duck's swap). The edges' phases since
    /// them are the read's already, so they stay; no edge is made.
    pub fn settle(&mut self) {
        (self.phase, self.dir) = (self.read, 1.0);
    }

    /// The slots of the marks PHASE's OSC 2 reported this block
    /// (`door::osc2_steps`), in order.
    pub fn pm_marks(&self) -> &[u8] {
        &self.pm_at[..usize::from(PM_JUMPS - self.pm_jumps)]
    }

    /// The steps a listing render (`am::osc1_steps`, `door::osc2_steps`)
    /// left naive this block, in time order (slot 0: the next block's
    /// first sample).
    pub fn listed_steps(&self) -> impl Iterator<Item = super::combine::Step> + '_ {
        let n = usize::from(PM_JUMPS - self.pm_jumps);
        self.pm_at[..n]
            .iter()
            .zip(&self.pm_val[..n])
            .map(|(&k, v)| super::combine::Step {
                slot: usize::from(k),
                t: JUMP - 1.0 - v[0],
                d: v[1],
            })
    }

    /// A jump's scale this block (PHASE's OSC 1, `door::osc1_phase`): `x`
    /// at sample `i` is `from + step·(i + 1)`.
    pub fn set_pm_scale(&mut self, x: (f32, f32)) {
        self.pm_scale = x;
    }

    /// The read phase (`phase` after a plain render).
    #[cfg(any(test, feature = "test-support"))]
    pub fn read_phase(&self) -> f32 {
        self.read
    }

    /// The read's direction, ±1.
    #[cfg(any(test, feature = "test-support"))]
    pub fn read_dir(&self) -> f32 {
        self.dir
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn with_correction(mut self, c: Correction) -> Self {
        self.correction = c;
        self
    }

    /// The runs the last `render` started.
    #[cfg(any(test, feature = "test-support"))]
    pub fn runs(&self) -> u8 {
        self.runs
    }

    /// The `(t, step, slope)` corrected in the last `tick`, up to 8.
    #[cfg(any(test, feature = "test-support"))]
    pub fn last_edges(&self) -> &[(f32, f32, f32)] {
        &self.log[..self.logged]
    }

    /// The `n`-th edge from now (0 is the next) goes uncorrected: a
    /// planted defect for the click reference.
    #[cfg(any(test, feature = "test-support"))]
    pub fn skip_edge(&mut self, n: usize) {
        self.skip = Some(n);
    }
}

/// The sub: a square of ±R one octave under OSC 1, flipped where OSC 1's
/// phase passes its flip place each cycle (the shaped saw's main edge,
/// `flip_place`; the wrap at SHAPE 0) and BLEP-corrected, one sample late
/// like the oscillators.
#[derive(Clone, Copy, Debug)]
pub struct Sub {
    /// The level, R or −R.
    level: f32,
    held: f32,
}

impl Sub {
    pub const NEW: Self = Self {
        level: R,
        held: 0.0,
    };

    /// +R, the corrector cleared.
    pub fn reset(&mut self) {
        *self = Self::NEW;
    }

    /// One sample; `flip` is OSC 1's flip `t` samples ago (`Tick::flip`;
    /// `None` for none).
    #[inline(always)]
    pub fn tick(&mut self, flip: Option<f32>) -> f32 {
        self.step(flip.map_or(NO_WRAP, |t| clampf(t, 0.0, 1.0)))
    }

    /// `tick` on a flip buffer's entry.
    #[inline(always)]
    pub fn step(&mut self, flip: f32) -> f32 {
        let mut out = self.held;
        if flip >= 0.0 {
            // `blep_into` of the step 2·level: its half is the level
            self.level = -self.level;
            let (h, u) = (self.level, 1.0 - flip);
            out += h * (flip * flip);
            self.held = self.level - h * (u * u);
        } else {
            self.held = self.level;
        }
        out
    }

    pub fn high(&self) -> bool {
        self.level > 0.0
    }

    /// Restores the level (the carry); not an edge.
    pub fn set_high(&mut self, h: bool) {
        self.level = if h { R } else { -R };
    }
}
