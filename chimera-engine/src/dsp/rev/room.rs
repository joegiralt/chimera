// ROOM, BLOOM and LOOP start from delay and coefficient values derived from
// thement/midiverb_emulator (GPL-3.0). The parameterizable engine built
// around them is original to Chimera.
// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! ROOM (ADR 0095 § ROOM v2): the send, through TONE, PRE-DLY and five
//! fixed f32 allpasses, enters four loops of two stages at +1. A stage is
//! a delay then an f32 allpass; each loop ends in a one-pole damper and the
//! stage gains carry the decay. The loops re-enter in pairs, (A, B) and
//! (C, D), through a reflection of angle θ (LOOPS): θ 0 is four 2-stage
//! loops, θ 90° two 4-stage ones. Eight taps a side, one a stage line,
//! make the return.
//!
//! SIZE scales the stage delays and the taps by one k, 0.4 → 1, and moves
//! them by pitch-free crossfades, LOOP's scheduler (ADR 0085, ROOM as
//! built): one stage delay a loop a crossfade, at most 5 ms, every loop
//! in the same one, each tap with its line. SMEAR moves one stage allpass
//! a loop. Its own module: HALL's engine runs a third of the accesses, and
//! sharing their tables would size HALL's to ROOM's. Values are in LSBs.
//!
//! GRAIN (ADR 0095, ROOM as built: GRAIN) is the MidiVerb II's arithmetic
//! sizzle: noise on the return at the ring's rate, at a fixed level while
//! the tail stands well above it, fading with the tail as it nears it, and
//! exactly nothing once the tail is gone.

// Indexed loops over a segment read as the graph does, several arrays at
// once.
#![expect(
    clippy::needless_range_loop,
    reason = "one index walks several arrays in step"
)]

use core::f32::consts::LOG2_10;

use crate::dsp::clampf;
use crate::dsp::halfband::HALF;
use crate::dsp::reverb::EngineKnobs;
use crate::dsp::ring::FULL_SCALE;

use super::arena::ReverbArena;
use super::parts::{
    Lines, Scratch, XFADE, XFADE_INV, ap_f32, clip, ease, ease_k, one_pole, pair_in, pow2, wrap,
};

mod grain;
mod inspect;
mod layout;
mod tables;

pub use grain::GRAIN;
use grain::{GRAIN_ENV_A, GRAIN_K, draw, lcg, lcg_back};
use layout::{
    ACCESS, AP_MAX, F_ACCESS, F_OFFSETS, FITS, OFFSETS, R_AP, R_D_FROM, R_D_TO, R_DIF, R_PRE,
    R_TAP_FROM, R_TAP_TO, W_AP, W_D, W_DIF, W_PRE,
};
pub use layout::{FSLOTS, GUARD, SLOTS};
pub use tables::{
    A_AP_MS, A_DELAY_MS, AP, AP_MS, DAMP_OPEN_HZ, DELAY, DELAY_MS, DIFFUSER, DIFFUSER_G,
    DIFFUSER_MS, K_MIN, PER_MS, PRE, PRE_MS, SMEARED, TAP_FIXED, TAP_MS, TAP_W, TONE_OPEN_HZ,
    TONE_RAMP_HZ, coupling, delays_at, reflect, samples, tap_at, taps_at, tone_coef, tone_shown_hz,
};
use tables::{FS, SMEAR_CAP};

/// `$body` once per literal, `$k` that literal as a `const`: `ring.rs`'s.
macro_rules! unroll {
    ($k:ident in [$($n:literal),*] $body:block) => {
        $({
            const $k: usize = $n;
            $body
        })*
    };
}

/// Where each line writes, from the shared heads: line j owns its length,
/// 2 slots more and `GUARD`, so a read d back, 2 ≤ d ≤ len + 1, is what it
/// wrote d samples ago. The i16 lines (PRE, the delays), then the f32 ones
/// (the diffuser, the allpasses).
struct Heads {
    pre: usize,
    delay: [[usize; 2]; 4],
    slots: usize,
    diffuser: [usize; 5],
    ap: [[usize; 2]; 4],
    fslots: usize,
}

/// A level in LSBs of 13 bits at the wet return's full scale (MIX 1): the
/// grid the MidiVerb II's grain is read against.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lsb13(f32);

/// A level in ROOM's ring LSBs: its lines' i16 grid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RingLsb(f32);

/// A time constant, ms.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ms(f32);

/// Where GRAIN's gate opens fully: the tail's envelope as a multiple of
/// the grain's own level. The envelope reads the return before the grain,
/// so one under 1 never opens on the grain itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Knee(f32);

/// GRAIN's tilt: each draw plus this × its side's last draw, a gentle fall
/// to the top (−3.6 dB at 9 kHz against 3 kHz at 0.3).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tilt(f32);

/// A time, seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seconds(f32);

/// GRAIN's level against DECAY: full from `full` up, and under it × (RT60
/// / `full`)^`slope`. The unit's grain is truncation fed round its loops,
/// so a short room carries less of it (the sizzle report's p01–p03 against
/// p05–p14).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GrainDecay {
    full: Seconds,
    slope: f32,
    /// The share at DECAY's shortest RT60: the least the gate sees.
    least: f32,
}

/// GRAIN's gate: full at the tail's envelope (|l| + |r|, `env`'s one-pole)
/// a knee × the grain's level, fading linearly under it, nothing under
/// `floor`. The knee runs geometrically in SIZE's k, from `small` at
/// `K_MIN` to `large` at 1: a small room keeps its grain on as its tail
/// dies into the unit's dead band, a large one fades it sooner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GrainGate {
    env: Ms,
    small: Knee,
    large: Knee,
    floor: RingLsb,
    /// log2(large / small): the knee's rise over SIZE's k.
    rise: f32,
}

/// GRAIN (ADR 0095, ROOM as built: GRAIN): its level per side, gate, tilt
/// and seed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grain {
    level: Lsb13,
    decay: GrainDecay,
    gate: GrainGate,
    tilt: Tilt,
    seed: u32,
}

/// The new engines' stage gain cap (§ Shared machinery).
const MAX_GAIN: f32 = 0.985;
/// The send, ½ (§ Shared machinery), in LSBs.
const IN_GAIN: f32 = 0.5 * FULL_SCALE;
/// The most one crossfade moves PRE-DLY, and a stage delay.
pub const STEP: u16 = 120;

/// ROOM's state beside the arena. Zero bytes are a fresh engine, primed by
/// its first block.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    /// The shared write heads of the i16 and the f32 lines.
    h: u16,
    hf: u16,
    primed: bool,
    retarget: bool,
    /// Ring samples left in the length crossfade; 0 between.
    left: u16,
    /// The stage delays and PRE-DLY, ring samples: landed, crossfading
    /// to, and the knobs' goal. The taps follow `at` and `to`.
    at: [[u16; 2]; 4],
    to: [[u16; 2]; 4],
    goal: [[u16; 2]; 4],
    pre_at: u16,
    pre_to: u16,
    pre_goal: u16,
    tone: f32,
    /// The eased TONE coefficient, the stage allpasses' g, the damper's
    /// coefficient, the reflection's (cos θ, sin θ) and the stage gains,
    /// one step a block (TONE ramps across it).
    ta: f32,
    gs: f32,
    da: f32,
    cs: (f32, f32),
    g: [[f32; 2]; 4],
    /// What the eases head for, worked out again only when RT60, TONE,
    /// DAMP, LOOPS (`key`'s bits) or the lengths (`retarget`) change.
    key: [u32; 5],
    t_ta: f32,
    t_da: f32,
    t_cap: f32,
    t_cs: (f32, f32),
    t_g: [[f32; 2]; 4],
    /// GRAIN's noise scale and its gate's 1/knee, for DECAY and the lengths
    /// crossfading to.
    t_grain: (f32, f32),
    /// GRAIN's scale and 1/knee as eased toward `t_grain`.
    grain_k: (f32, f32),
    /// The dampers, one a loop. Unrounded (ADR 0085, HALL as built).
    lp: [f32; 4],
    /// This block's SMEAR offsets (start, end), ring samples: `D·(1 + x)`.
    smear: [(f32, f32); 4],
    /// GRAIN's envelope (ring LSBs) and its noise source's state.
    env: f32,
    seed: u32,
    /// GRAIN off (tests: the tail alone, and the grain as the difference).
    #[cfg(any(test, feature = "test-support"))]
    no_grain: bool,
    /// A crossfade step other than `STEP`, when not 0 (the slap test's
    /// negative control): never in firmware.
    #[cfg(any(test, feature = "test-support"))]
    coarse: u16,
    /// 1 + the loop the send enters alone, past the diffuser, through
    /// stage allpasses of g 0 (the coupling and tap tests); 0 off: never
    /// in firmware.
    #[cfg(any(test, feature = "test-support"))]
    probe: u8,
}

impl Default for Room {
    fn default() -> Self {
        Self {
            h: 0,
            hf: 0,
            primed: false,
            retarget: false,
            left: 0,
            at: [[0; 2]; 4],
            to: [[0; 2]; 4],
            goal: [[0; 2]; 4],
            pre_at: 0,
            pre_to: 0,
            pre_goal: 0,
            tone: 0.0,
            ta: 0.0,
            gs: 0.0,
            da: 0.0,
            cs: (0.0, 0.0),
            g: [[0.0; 2]; 4],
            key: [0; 5],
            t_ta: 0.0,
            t_da: 0.0,
            t_cap: 0.0,
            t_cs: (0.0, 0.0),
            t_g: [[0.0; 2]; 4],
            t_grain: (0.0, 0.0),
            grain_k: (0.0, 0.0),
            lp: [0.0; 4],
            smear: [(0.0, 0.0); 4],
            env: 0.0,
            seed: GRAIN.seed(),
            #[cfg(any(test, feature = "test-support"))]
            no_grain: false,
            #[cfg(any(test, feature = "test-support"))]
            coarse: 0,
            #[cfg(any(test, feature = "test-support"))]
            probe: 0,
        }
    }
}

/// A stage allpass's share of the decay's trip, in its own lengths: its
/// slow modes (group delay up to (1 + g)/(1 − g) of its length) hold the
/// tail, more so the more of the trip it is (small k). Fitted to the 1 kHz
/// octave's RT60 over DECAY ¼–1, SIZE 0–1, g 0.45–0.70 (`g4` = g⁴): 1.19 at
/// g 0.45, 2.2 at 0.70, × 1.22 at k 0.4.
#[inline(always)]
fn slow(g4: f32, k: f32) -> f32 {
    (1.0 + 4.8 * g4) * (1.37 - 0.37 * k)
}

/// How much sooner the loops' reflection (LOOPS, sin θ) lets the tail go,
/// as a share of the trip. Fitted to the 1 kHz RT60 at DECAY 1 over θ
/// 0–90°, DIFFUSE 0–1 and SIZE 0–1, DAMP open: without it the tail read
/// 6–26 % short at high LOOPS and DIFFUSE (ADR 0397).
struct Coupled {
    /// Per sin θ, whatever the stage allpass.
    flat: f32,
    /// Per sin θ and stage allpass g⁴, at SIZE 1.
    per_g4: f32,
    /// More per sin θ and g⁴ at the smallest SIZE (k 0.4), where the
    /// allpass is more of the trip.
    per_g4_small: f32,
}

/// The RT60 `COUPLED` is fitted at (DECAY 1), s.
const COUPLED_RT60_S: f32 = 2.0;

const COUPLED: Coupled = Coupled {
    flat: 0.015,
    per_g4: 0.525,
    per_g4_small: 0.15,
};

/// The share of `COUPLED` in force at RT60 `rt60_s`: the coupling takes a
/// fixed rate of level (dB a second) from the tail, so it is the share of
/// the trip that `COUPLED` fits at DECAY 1 (2 s) times `rt60_s` / 2 s: a
/// third of it at DECAY ½, where the law already reads 5–10 % long.
#[inline(always)]
fn coupled_share(rt60_s: f32) -> f32 {
    (rt60_s * (1.0 / COUPLED_RT60_S)).min(1.0)
}

/// The trip's scale at reflection `sin_theta`, stage allpass `g4` and
/// delay scale `size_k` (0.4 → 1).
#[inline(always)]
fn coupled(sin_theta: f32, g4: f32, size_k: f32) -> f32 {
    let small = (1.0 - size_k) * (1.0 / (1.0 - K_MIN));
    1.0 - sin_theta * (COUPLED.flat + g4 * (COUPLED.per_g4 + COUPLED.per_g4_small * small))
}

/// Line `w`'s write slot at head `h` (mod `m`), at offset `off`, and
/// its `reads`' (index, depth behind the write) slots, into `base`; `len`
/// shortened to the samples that run before any of them wraps. A read
/// wraps only while its line straddles the ring's end (`w` under `deep`,
/// the line's deepest read): one line at a time. Else each read is the
/// write's slot less its depth.
#[inline(always)]
fn line<const R: usize, const N: usize>(
    (h, m): (usize, usize),
    (w, off, deep): (usize, usize, usize),
    reads: [(usize, usize); R],
    base: &mut Scratch<usize, N>,
    len: &mut usize,
) {
    let b = wrap(h + off, m);
    *len = (*len).min(m - b);
    base.set(w, b);
    if b >= deep {
        for (r, d) in reads {
            base.set(r, b - d);
        }
    } else {
        for (r, d) in reads {
            let x = if b >= d {
                b - d
            } else {
                let x = b + m - d;
                *len = (*len).min(m - x);
                x
            };
            base.set(r, x);
        }
    }
}

impl Room {
    /// The knobs' goals: the stage delays at SIZE's k (from loop A's round
    /// trip, `length_ms`), and PRE-DLY, in ring samples.
    fn goals(k: &EngineKnobs) -> ([[u16; 2]; 4], u16) {
        let kk = clampf((k.length_ms - A_AP_MS) * (1.0 / A_DELAY_MS), K_MIN, 1.0);
        let pre = clampf(k.predelay_ms * PER_MS + 0.5, 2.0, PRE as f32) as u16;
        (delays_at(kk), pre)
    }

    /// Land on `k` at once: a fresh engine's first block, which no one
    /// hears move.
    #[inline(never)]
    pub fn prime(&mut self, k: &EngineKnobs) {
        let (d, pre) = Self::goals(k);
        (self.at, self.to, self.goal) = (d, d, d);
        (self.pre_at, self.pre_to, self.pre_goal) = (pre, pre, pre);
        (self.left, self.primed, self.retarget) = (0, true, true);
        self.ease_to(k, 0.0, 0.0);
    }

    /// Each eased value one block toward `k`. The stage allpasses take
    /// DIFFUSE's g held to the longest one's stage gain, so their own ring
    /// never outlasts the RT60 (ADR 0085, ROOM as built). The targets'
    /// `exp2`s run only when what they read changes.
    fn ease_to(&mut self, k: &EngineKnobs, k20: f32, k50: f32) {
        let key = [
            k.rt60_s.to_bits(),
            k.tone_hz.to_bits(),
            k.damp_hz.to_bits(),
            k.shape_db.to_bits(),
            k.diffuse_g.to_bits(),
        ];
        if key != self.key || self.retarget {
            (self.key, self.retarget) = (key, false);
            // TONE's top opens the input filter, as DAMP's the dampers:
            // the unit has none, and 10 kHz cost the bright programs'
            // 4–11.7 kHz 1–1.5 dB (ADR 0095, GRAIN's refit).
            self.t_ta = tone_coef(k.tone_hz);
            // DAMP's top end opens the damper (ADR 0095's first near
            // miss): a bypass, not 10 kHz.
            self.t_da = if k.damp_hz >= DAMP_OPEN_HZ {
                1.0
            } else {
                one_pole(k.damp_hz, FS)
            };
            self.t_cs = coupling(k.shape_db);
            let per = -3.0 * LOG2_10 / (k.rt60_s.max(1e-3) * FS);
            self.t_cap = pow2(per * AP_MAX);
            let g = k.diffuse_g.min(self.t_cap);
            let g4 = g * g * g * g;
            let sin_theta = self.t_cs.1 * coupled_share(k.rt60_s);
            for l in 0..4 {
                for s in 0..2 {
                    let d = self.to[l][s] as f32;
                    let kk = d * (1.0 / (DELAY_MS[l][s] * PER_MS));
                    let len = (d + AP[l][s] as f32 * slow(g4, kk)) * coupled(sin_theta, g4, kk);
                    self.t_g[l][s] = pow2(per * len).min(MAX_GAIN);
                }
            }
            let lv = GRAIN.decay.share(k.rt60_s);
            let kk = self.to[0][0] as f32 * (1.0 / (DELAY_MS[0][0] * PER_MS));
            self.t_grain = (
                GRAIN_K * lv,
                1.0 / (GRAIN.level.ring().0 * lv * GRAIN.gate.knee(kk)),
            );
        }
        ease(&mut self.ta, self.t_ta, k20);
        ease(&mut self.da, self.t_da, k20);
        ease(&mut self.gs, k.diffuse_g.min(self.t_cap), k20);
        ease(&mut self.cs.0, self.t_cs.0, k20);
        ease(&mut self.cs.1, self.t_cs.1, k20);
        ease(&mut self.grain_k.0, self.t_grain.0, k20);
        ease(&mut self.grain_k.1, self.t_grain.1, k20);
        for l in 0..4 {
            for s in 0..2 {
                ease(&mut self.g[l][s], self.t_g[l][s], k50);
            }
        }
    }

    /// The next crossfade toward the goals: in each loop the stage delay
    /// farthest from its goal moves `STEP` (or what is left), every loop
    /// in the same crossfade; PRE-DLY likewise (ADR 0085, ROOM as built).
    #[inline(never)]
    fn schedule(&mut self) {
        #[cfg(any(test, feature = "test-support"))]
        let step = if self.coarse > 0 { self.coarse } else { STEP };
        #[cfg(not(any(test, feature = "test-support")))]
        let step = STEP;
        let toward = |at: u16, goal: u16| {
            let d = goal.abs_diff(at).min(step);
            if goal > at { at + d } else { at - d }
        };
        self.to = self.at;
        for l in 0..4 {
            let far = (self.goal[l][1].abs_diff(self.at[l][1])
                > self.goal[l][0].abs_diff(self.at[l][0])) as usize;
            self.to[l][far] = toward(self.at[l][far], self.goal[l][far]);
        }
        self.pre_to = toward(self.pre_at, self.pre_goal);
        if self.to != self.at || self.pre_to != self.pre_at {
            (self.left, self.retarget) = (XFADE, true);
        }
    }

    /// One ring block of the decimated send `u` (1.0 full scale); `l` and
    /// `r` get the return in LSBs, GRAIN on it.
    #[inline(never)]
    pub fn run(
        &mut self,
        arena: &mut ReverbArena,
        u: &[f32; HALF],
        k: &EngineKnobs,
        l: &mut [f32; HALF],
        r: &mut [f32; HALF],
    ) {
        let (lines, f, _) = arena.split(SLOTS, FSLOTS);
        self.block::<[i16], true>(lines, f, u, k, l, r);
        #[cfg(any(test, feature = "test-support"))]
        if self.no_grain {
            return;
        }
        self.grain(l, r);
    }

    /// GRAIN on the return `l`, `r`: per side, uniform noise from the
    /// LCG's top 16 bits, tilted, at `GRAIN`'s level for DECAY, times the
    /// gate, read off the envelope before this sample. Branch-free: the
    /// same work at every level. Its scale and knee are cached with the
    /// other targets (DECAY, and SIZE by the length crossfades' steps) and
    /// eased on the 20 ms ease, once a block: never snapped.
    #[inline(always)]
    fn grain(&mut self, l: &mut [f32; HALF], r: &mut [f32; HALF]) {
        let (kn, inv_t) = self.grain_k;
        let (mut env, mut x) = (self.env, self.seed);
        // Each side's last draw: the seed is R's, one step back L's.
        let (mut pl, mut pr) = (draw(lcg_back(x)), draw(x));
        for i in 0..HALF {
            let (yl, yr) = (l[i], r[i]);
            let s = kn * clampf((env - GRAIN.gate.floor.0) * inv_t, 0.0, 1.0);
            env += GRAIN_ENV_A * (yl.abs() + yr.abs() - env);
            x = lcg(x);
            let nl = draw(x);
            l[i] = yl + (nl + GRAIN.tilt.0 * pl) * s;
            x = lcg(x);
            let nr = draw(x);
            r[i] = yr + (nr + GRAIN.tilt.0 * pr) * s;
            (pl, pr) = (nl, nr);
        }
        (self.env, self.seed) = (env, x);
    }

    /// Each i16 read's depth behind its line's write this block: PRE-DLY's,
    /// the stage delays', the taps' (the writes' entries unused).
    fn depths(&self) -> [usize; ACCESS] {
        let mut o = [0; ACCESS];
        o[R_PRE] = self.pre_to as usize;
        o[R_PRE + 1] = self.pre_at as usize;
        let (from, to) = self.taps();
        for j in 0..8 {
            let (l, s) = (j / 2, j % 2);
            o[R_D_TO + j] = self.to[l][s] as usize;
            o[R_D_FROM + j] = self.at[l][s] as usize;
            for side in 0..2 {
                o[R_TAP_TO + 8 * side + j] = to[side][j] as usize;
                o[R_TAP_FROM + 8 * side + j] = from[side][j] as usize;
            }
        }
        o
    }

    #[expect(
        clippy::too_many_lines,
        reason = "the room's block, its stages in signal order over shared locals (ADR 0108's hot path); splitting it is chimera#30"
    )]
    fn block<Ln: Lines + ?Sized, const CLIP: bool>(
        &mut self,
        lines: &mut Ln,
        f: &mut [f32],
        u: &[f32; HALF],
        k: &EngineKnobs,
        l: &mut [f32; HALF],
        r: &mut [f32; HALF],
    ) {
        let () = FITS;
        // Every unchecked access below leans on these two.
        assert!(lines.len() >= SLOTS && f.len() >= FSLOTS);
        if !self.primed {
            self.prime(k);
        }
        (self.goal, self.pre_goal) = Self::goals(k);
        if self.left == 0 && self.moving() {
            self.schedule();
        }
        // TONE and SMEAR ramp from the block's start to its end; the stage
        // gains, the stage allpasses' g, the dampers and the reflection step
        // once a block on their eases (ADR 0085, BURST as built: its
        // weights; ADR 0095, ROOM v2 as built). The eases: τ 50 ms for the
        // gains, as QUAD's TIME; 20 ms the rest.
        let ta0 = self.ta;
        const K20: f32 = ease_k(0.02);
        const K50: f32 = ease_k(0.05);
        self.ease_to(k, K20, K50);
        #[cfg(any(test, feature = "test-support"))]
        let (probe, only) = (self.probe > 0, usize::from(self.probe).wrapping_sub(1));
        #[cfg(not(any(test, feature = "test-support")))]
        let (probe, only) = (false, 0);
        if probe {
            (self.gs, self.cs) = (0.0, self.t_cs);
        }
        let n = 1.0 / HALF as f32;
        let (mut ta, dta) = (ta0, (self.ta - ta0) * n);
        let (gs, da, (c, s)) = (self.gs, self.da, self.cs);
        let gb = self.g;
        // The crossfade's blend: the new read's share.
        let (mut w, dw) = if self.left > 0 {
            ((XFADE - self.left) as f32 * XFADE_INV, XFADE_INV)
        } else {
            (1.0, 0.0)
        };
        // SMEAR, held to twice each loop's cap at the shorter of its
        // lengths this block.
        let off: [(f32, f32); 4] = core::array::from_fn(|lp| {
            let trip = (0..2)
                .map(|s| (self.at[lp][s].min(self.to[lp][s]) as usize + AP[lp][s]) as f32)
                .sum::<f32>();
            let top = 2.0 * SMEAR_CAP * trip;
            let (a, b) = self.smear[lp];
            (clampf(a, 0.0, top), clampf(b, 0.0, top))
        });
        self.smear = off;
        let mut sm = off.map(|o| o.0);
        let dsm = off.map(|o| (o.1 - o.0) * n);
        let nom: [f32; 4] = core::array::from_fn(|l| AP[l][SMEARED[l]] as f32);
        let depth = self.depths();
        let (mut tone, mut lp) = (self.tone, self.lp);
        let (mut h, mut hf) = (self.h as usize % SLOTS, self.hf as usize % FSLOTS);
        // Stage by stage over each segment: every feedback read sits 319 or
        // more samples back (a stage delay or allpass at k 0.4), so no
        // stage reads what this block writes, and the taps, read last, see
        // every write before them. Each stage's loop keeps its few bases in
        // registers; one loop over every access spilled them. The
        // arithmetic is the sample loop's, in its order.
        // Scratch, each slot written before it is read: the bases every
        // segment (`line` sets every access), the blend, send and A's or
        // C's output for t < len.
        let (mut wv, mut dv, mut ov) = (
            Scratch::<f32, HALF>::new(),
            Scratch::<f32, HALF>::new(),
            Scratch::<f32, HALF>::new(),
        );
        let (mut b, mut fb) = (
            Scratch::<usize, ACCESS>::new(),
            Scratch::<usize, F_ACCESS>::new(),
        );
        let mut i = 0;
        while i < HALF {
            let mut len = HALF - i;
            line(
                (h, SLOTS),
                (W_PRE, OFFSETS[W_PRE], PRE + 1),
                [(R_PRE, depth[R_PRE]), (R_PRE + 1, depth[R_PRE + 1])],
                &mut b,
                &mut len,
            );
            unroll!(J in [0, 1, 2, 3, 4, 5, 6, 7] {
                let deep = DELAY[J / 2][J % 2] + 1;
                let reads = [R_D_TO + J, R_D_FROM + J, R_TAP_TO + J, R_TAP_FROM + J, R_TAP_TO + 8 + J, R_TAP_FROM + 8 + J]
                    .map(|r| (r, depth[r]));
                line((h, SLOTS), (W_D + J, OFFSETS[W_D + J], deep), reads, &mut b, &mut len);
            });
            unroll!(J in [0, 1, 2, 3, 4] {
                line((hf, FSLOTS), (W_DIF + J, F_OFFSETS[W_DIF + J], DIFFUSER[J]), [(R_DIF + J, DIFFUSER[J])], &mut fb, &mut len);
            });
            unroll!(J in [0, 1, 2, 3, 4, 5, 6, 7] {
                let d = AP[J / 2][J % 2];
                line((hf, FSLOTS), (W_AP + J, F_OFFSETS[W_AP + J], d), [(R_AP + J, d)], &mut fb, &mut len);
            });
            let len = len;
            // Each `t` < `len` of the blend, the send and A's or C's output
            // is set before its loop reads it.
            macro_rules! bi {
                ($k:expr) => {
                    // SAFETY: `line` above set every base, and `k` < `len`.
                    unsafe { b.get($k) }
                };
            }
            macro_rules! fbi {
                ($k:expr) => {
                    // SAFETY: `line` above set every base, and `k` < `len`.
                    unsafe { fb.get($k) }
                };
            }
            macro_rules! wvi {
                ($t:expr) => {
                    // SAFETY: `line` above set every base, and `t` < `len`.
                    unsafe { wv.get($t) }
                };
            }
            macro_rules! dvi {
                ($t:expr) => {
                    // SAFETY: `line` above set every base, and `t` < `len`.
                    unsafe { dv.get($t) }
                };
            }
            macro_rules! ovi {
                ($t:expr) => {
                    // SAFETY: `line` above set every base, and `t` < `len`.
                    unsafe { ov.get($t) }
                };
            }
            // This segment's send and return: `t` < `len` bounds all three.
            let (us, ls, rs) = (&u[i..i + len], &mut l[i..i + len], &mut r[i..i + len]);
            macro_rules! rd {
                ($base:expr, $t:expr) => {
                    // SAFETY: `segment` put each base below its region's
                    // length m (≤ the slice's, asserted above) and `len` at
                    // most m − base, and every `t` here is < `len`. The
                    // writes and the f32 accesses likewise.
                    unsafe { lines.rd($base + $t) }
                };
            }
            // The crossfade's blend, sample by sample.
            for t in 0..len {
                wv.set(t, w);
                w = (w + dw).min(1.0);
            }
            // TONE, then PRE-DLY.
            {
                let (wp, to, from) = (bi!(W_PRE), bi!(R_PRE), bi!(R_PRE + 1));
                macro_rules! pre {
                    ($mv:expr) => {
                        for t in 0..len {
                            tone += ta * (us[t] * IN_GAIN - tone);
                            // SAFETY: as `rd`'s.
                            unsafe { lines.round(wp + t, tone) };
                            let x = if $mv {
                                let o = rd!(from, t);
                                o + wvi!(t) * (rd!(to, t) - o)
                            } else {
                                rd!(from, t)
                            };
                            dv.set(t, x);
                            ta += dta;
                        }
                    };
                }
                if to != from { pre!(true) } else { pre!(false) }
            }
            if !probe {
                let (w, r): ([usize; 5], [usize; 5]) = (
                    core::array::from_fn(|j| fbi!(W_DIF + j)),
                    core::array::from_fn(|j| fbi!(R_DIF + j)),
                );
                for t in 0..len {
                    let mut y = dvi!(t);
                    unroll!(J in [0, 1, 2, 3, 4] {
                        // SAFETY: as `rd`'s, on the f32 region.
                        let (o, v) = ap_f32(y, unsafe { *f.get_unchecked(r[J] + t) }, DIFFUSER_G);
                        // SAFETY: as `rd`'s, on the f32 region.
                        unsafe { *f.get_unchecked_mut(w[J] + t) = v };
                        y = o;
                    });
                    dv.set(t, y);
                }
            }
            // Each loop's stages, unrolled: `LO` and `ST` are literals. A
            // read whose length holds this crossfade reads once. Each
            // pair's reflection, send and re-entries run in its second
            // loop's last stage, beside A's or C's output.
            unroll!(LO in [0, 1, 2, 3] {
                let sm_at = sm[LO];
                unroll!(ST in [0, 1] {
                    let j = LO * 2 + ST;
                    let (to, from) = (bi!(R_D_TO + j), bi!(R_D_FROM + j));
                    let moving = to != from;
                    let (wa, ra) = (fbi!(W_AP + j), fbi!(R_AP + j));
                    let wd = bi!(W_D + (j | 1));
                    // The pair's re-entries: its first loop's and its own.
                    let (wr0, wr1) = (bi!(W_D + 4 * (LO / 2)), bi!(W_D + 4 * (LO / 2) + 2));
                    let (mut sm_, g_) = (sm_at, gb[LO][ST]);
                    let mut lp_ = lp[LO];
                    macro_rules! stage { ($mv:expr, $fast:expr) => {
                    for t in 0..len {
                        let x = if $mv {
                            let o = rd!(from, t);
                            o + wvi!(t) * (rd!(to, t) - o)
                        } else {
                            rd!(from, t)
                        };
                        let z = if ST == SMEARED[LO] {
                            // `pair_in`'s contract: the write slot is below
                            // `FSLOTS` (as `rd`'s); `sm` is clamped to [0,
                            // 2·cap·trip] above, and `FITS` keeps `nom − sm`
                            // in 2..`FSLOTS`.
                            if $fast {
                                let d = nom[LO] - sm_;
                                let di = d as usize;
                                let fr = d - di as f32;
                                // SAFETY: `wa` > the deepest read (`fast`),
                                // so both slots sit in `wa − di − 1..wa + t`.
                                let (x0, x1) = unsafe {
                                    (*f.get_unchecked(wa + t - di), *f.get_unchecked(wa + t - di - 1))
                                };
                                x0 + fr * (x1 - x0)
                            } else {
                                // SAFETY: `pair_in`'s contract holds, as above.
                                unsafe { pair_in(&*f, FSLOTS, wa + t, nom[LO] - sm_) }
                            }
                        } else {
                            // SAFETY: as `rd`'s, on the f32 region.
                            unsafe { *f.get_unchecked(ra + t) }
                        };
                        let (mut y, v) = ap_f32(x, z, gs);
                        // SAFETY: as `rd`'s, on the f32 region.
                        unsafe { *f.get_unchecked_mut(wa + t) = v };
                        if ST == 1 {
                            lp_ += da * (y - lp_);
                            y = lp_;
                        }
                        y *= g_;
                        if ST == 0 {
                            // SAFETY: as `rd`'s.
                            unsafe { lines.round(wd + t, y) };
                        } else if LO.is_multiple_of(2) {
                            ov.set(t, y);
                        } else {
                            let (a, bb) = reflect(c, s, ovi!(t), y);
                            // Under a probe, only its loop hears the send.
                            let a_send = if probe && only + 1 != LO { 0.0 } else { dvi!(t) };
                            let send = if probe && only != LO { 0.0 } else { dvi!(t) };
                            // SAFETY: as `rd`'s.
                            unsafe {
                                let (ea, eb) = (a + a_send, bb + send);
                                // Both under the knee, as nearly always: as
                                // they are, past one compare.
                                if CLIP && ea.abs().max(eb.abs()) > FULL_SCALE {
                                    lines.settle(wr0 + t, clip::<CLIP>(ea));
                                    lines.settle(wr1 + t, clip::<CLIP>(eb));
                                } else {
                                    lines.settle(wr0 + t, ea);
                                    lines.settle(wr1 + t, eb);
                                }
                            }
                        }
                        if ST == SMEARED[LO] {
                            sm_ += dsm[LO];
                        }
                    }
                    }}
                    let fast = ST == SMEARED[LO] && wa > AP[LO][ST];
                    match (moving, fast) {
                        (true, true) => stage!(true, true),
                        (true, false) => stage!(true, false),
                        (false, true) => stage!(false, true),
                        (false, false) => stage!(false, false),
                    }
                    lp[LO] = lp_;
                    if ST == SMEARED[LO] {
                        sm[LO] = sm_;
                    }
                });
            });
            // The taps, after every write they may read. At most one line a
            // loop moves; a loop with none stands in its first line, to ==
            // from, whose difference is 0. Each side: the four still lines'
            // and the four movers' reads summed exactly, then in a crossfade
            // w × Σ(to − from) over the movers, from 12 reads.
            let moving: [bool; 8] = core::array::from_fn(|j| bi!(R_D_TO + j) != bi!(R_D_FROM + j));
            let any = moving.iter().any(|&m| m);
            let mv: [usize; 4] = core::array::from_fn(|lo| 2 * lo + moving[2 * lo + 1] as usize);
            unroll!(SD in [0, 1] {
                let out: &mut [f32] = if SD == 0 { &mut *ls } else { &mut *rs };
                let st: [usize; 4] = core::array::from_fn(|k| bi!(R_TAP_FROM + 8 * SD + (mv[k] ^ 1)));
                let fr: [usize; 4] = core::array::from_fn(|k| bi!(R_TAP_FROM + 8 * SD + mv[k]));
                if any {
                    let tt: [usize; 4] = core::array::from_fn(|k| bi!(R_TAP_TO + 8 * SD + mv[k]));
                    for t in 0..len {
                        // SAFETY: as `rd`'s.
                        let (s0, f0, t0) = unsafe {
                            (
                                lines.rd_sum(st[0] + t) + lines.rd_sum(st[1] + t)
                                    + lines.rd_sum(st[2] + t) + lines.rd_sum(st[3] + t),
                                lines.rd_sum(fr[0] + t) + lines.rd_sum(fr[1] + t)
                                    + lines.rd_sum(fr[2] + t) + lines.rd_sum(fr[3] + t),
                                lines.rd_sum(tt[0] + t) + lines.rd_sum(tt[1] + t)
                                    + lines.rd_sum(tt[2] + t) + lines.rd_sum(tt[3] + t),
                            )
                        };
                        out[t] = TAP_W * (Ln::sum_f32(s0 + f0) + wvi!(t) * Ln::sum_f32(t0 - f0));
                    }
                } else {
                    for t in 0..len {
                        // SAFETY: as `rd`'s.
                        let s0 = unsafe {
                            lines.rd_sum(st[0] + t) + lines.rd_sum(st[1] + t)
                                + lines.rd_sum(st[2] + t) + lines.rd_sum(st[3] + t)
                                + lines.rd_sum(fr[0] + t) + lines.rd_sum(fr[1] + t)
                                + lines.rd_sum(fr[2] + t) + lines.rd_sum(fr[3] + t)
                        };
                        out[t] = TAP_W * Ln::sum_f32(s0);
                    }
                }
            });
            i += len;
            h = wrap(h + len, SLOTS);
            hf = wrap(hf + len, FSLOTS);
        }
        (self.tone, self.lp, self.h, self.hf) = (tone, lp, h as u16, hf as u16);
        if self.left > 0 {
            self.left = self.left.saturating_sub(HALF as u16);
            if self.left == 0 {
                (self.at, self.pre_at) = (self.to, self.pre_to);
            }
        }
    }
}
