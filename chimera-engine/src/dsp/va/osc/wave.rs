// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::ramps::{at, frac};
use super::{
    Edges, Kind, Lin, Morph, Pair, Pulse, R, SINE_RMS, Saw, Shaped, Sine, TAU, TRI_PEAK, Tri,
    WAVES, Wave, Way, Weight, dpsin, psin,
};
use crate::dsp::{Unit, clampf, sqrt};

impl Morph {
    /// The live pair and the second wave's weight.
    #[inline(always)]
    fn segment(self) -> (Pair, Weight) {
        let p = Pair::at(self.wave);
        (p, p.weight(self.wave))
    }
}

impl Wave {
    /// Its place in WAVE's order (`WAVES`, the peaks' and the zeros' slot).
    #[inline(always)]
    pub(super) const fn index(self) -> usize {
        match self {
            Wave::Sine => 0,
            Wave::Tri => 1,
            Wave::Saw => 2,
            Wave::Pulse => 3,
        }
    }

    /// Its anchor: the WAVE where it plays alone, `k/3`.
    pub(super) const fn anchor(self) -> Unit {
        Unit::new(match self {
            Wave::Sine => 0.0,
            Wave::Tri => 1.0 / 3.0,
            Wave::Saw => 2.0 / 3.0,
            Wave::Pulse => 1.0,
        })
    }

    /// The slot of a wave with edges (the sine has none).
    #[inline(always)]
    pub(super) fn edge_slot(self) -> Option<usize> {
        match self {
            Wave::Sine => None,
            Wave::Tri => Some(0),
            Wave::Saw => Some(1),
            Wave::Pulse => Some(2),
        }
    }

    /// The run constants (`Kind::value`'s `c`), weighted by `x`.
    #[inline(always)]
    pub(super) fn consts(self, sh: &Shaped, x: f32) -> [f32; 3] {
        match self {
            // y = −x·g·((1 − s)·P + s·psin(g'·P)), P = psin(φ − ½) = −sin 2πφ,
            // g' = (1 + 2s)/2π (turns)
            Wave::Sine => [
                -x * sh.sine_g * (1.0 - sh.fold),
                -x * sh.sine_g * sh.fold,
                (1.0 + 2.0 * sh.fold) * (1.0 / TAU),
            ],
            Wave::Tri => {
                let w = sh.tri_w;
                [-x * TRI_PEAK, x * sh.tri_j * (1.0 - w), x * sh.tri_j * w]
            }
            Wave::Saw => {
                let g = x * sh.saw_g;
                [g, -2.0 * g * sh.saw_a, -2.0 * g * sh.saw_b]
            }
            Wave::Pulse => {
                let g = 2.0 * x * sh.pulse_g;
                [-g * sh.pulse_w, g, 0.0]
            }
        }
    }

    /// The edges' places, in 0..=1 (the sine's are unused).
    #[inline(always)]
    pub(super) fn pos(self, sh: &Shaped) -> [f32; 2] {
        match self {
            Wave::Sine => [0.0; 2],
            Wave::Tri => [1.0 - 0.5 * sh.tri_w, 0.5 * sh.tri_w],
            Wave::Saw => [1.0 + sh.saw_e1, sh.saw_e2],
            Wave::Pulse => [0.25 - 0.5 * sh.pulse_w, 0.25 + 0.5 * sh.pulse_w],
        }
    }

    pub(super) fn value_slope(self, c: [f32; 3], p: f32, pos: [f32; 2]) -> (f32, f32) {
        match self {
            Wave::Sine => Sine::value_slope(c, p, pos),
            Wave::Tri => Tri::value_slope(c, p, pos),
            Wave::Saw => Saw::value_slope(c, p, pos),
            Wave::Pulse => Pulse::value_slope(c, p, pos),
        }
    }
}

impl Weight {
    #[inline(always)]
    pub(super) fn get(self) -> f32 {
        self.0
    }

    /// Held to 0..1: the pair's own segment.
    #[inline(always)]
    pub(super) fn clamped(self) -> Weight {
        Weight(clampf(self.0, 0.0, 1.0))
    }
}

impl Way {
    /// The way a ramp with step `step` runs.
    #[inline(always)]
    pub(super) fn of(step: f32) -> Way {
        if step > 0.0 { Way::Up } else { Way::Down }
    }
}

/// `3·WAVE`: WAVE in segments, each pair's a unit.
#[inline(always)]
fn thirds(wave: Unit) -> f32 {
    3.0 * wave.get()
}

impl Pair {
    /// The pair whose first wave is `a` (the pulse's is saw–pulse).
    #[inline(always)]
    pub(super) fn led_by(a: Wave) -> Pair {
        match a {
            Wave::Sine => Pair::SineTri,
            Wave::Tri => Pair::TriSaw,
            Wave::Saw | Wave::Pulse => Pair::SawPulse,
        }
    }

    /// `3·WAVE` at the pair's first anchor.
    #[inline(always)]
    fn base(self) -> f32 {
        match self {
            Pair::SineTri => 0.0,
            Pair::TriSaw => 1.0,
            Pair::SawPulse => 2.0,
        }
    }

    /// The second wave's weight at `wave`.
    #[inline(always)]
    pub(super) fn weight(self, wave: Unit) -> Weight {
        Weight(thirds(wave) - self.base())
    }

    /// The pair WAVE `wave` plays: its segment (the anchors 1 and the
    /// pulse's own end, 2, in the pair above).
    #[inline(always)]
    pub(super) fn at(wave: Unit) -> Pair {
        match thirds(wave) as usize {
            0 => Pair::SineTri,
            1 => Pair::TriSaw,
            _ => Pair::SawPulse,
        }
    }

    /// The neighbouring pair `way` along WAVE, the end pairs their own.
    #[inline(always)]
    pub(super) fn next(self, way: Way) -> Pair {
        match (self, way) {
            (Pair::SineTri, Way::Up) | (Pair::SawPulse, Way::Down) => Pair::TriSaw,
            (Pair::TriSaw, Way::Up) | (Pair::SawPulse, Way::Up) => Pair::SawPulse,
            (Pair::TriSaw, Way::Down) | (Pair::SineTri, Way::Down) => Pair::SineTri,
        }
    }

    pub(super) fn waves(self) -> (Wave, Wave) {
        match self {
            Pair::SineTri => (Wave::Sine, Wave::Tri),
            Pair::TriSaw => (Wave::Tri, Wave::Saw),
            Pair::SawPulse => (Wave::Saw, Wave::Pulse),
        }
    }

    /// Both waves' constants and edge places at `m`, the second weighted
    /// by `3·WAVE − self` (outside 0..1 when `m` is past the segment: a
    /// run starting on it extrapolates its lines from the sample before).
    fn consts(self, m: Morph, inc: f32) -> ([f32; 6], [f32; 4]) {
        let (a, b) = self.waves();
        let mut sh = Shaped::ZERO;
        sh.fill(a, m.shape.get(), inc);
        sh.fill(b, m.shape.get(), inc);
        at(a, b, &sh, self.weight(m.wave))
    }
}

impl Edges {
    /// Whether there are edges to track.
    pub(super) const fn tracked(self) -> bool {
        !matches!(self, Edges::None)
    }
}

impl Kind for Sine {
    const WAVE: Wave = Wave::Sine;
    const EDGES: Edges = Edges::None;
    const FLIPS: bool = false;
    const BIAS: bool = false;

    #[inline(always)]
    fn value(c: [f32; 3], p: f32, _: [f32; 2], _: f32) -> f32 {
        let q = psin(p - 0.5);
        c[0] * q + c[1] * psin(c[2] * q)
    }

    fn jump(_: [Lin; 3], _: f32, _: usize, _: bool, _: f32) -> f32 {
        0.0
    }

    #[inline(always)]
    fn slope(c: [f32; 3], p: f32, _: [f32; 2]) -> f32 {
        let th = p - 0.5;
        dpsin(th) * (c[0] + c[1] * c[2] * dpsin(c[2] * psin(th)))
    }

    fn value_slope(c: [f32; 3], p: f32, u: [f32; 2]) -> (f32, f32) {
        (Self::value(c, p, u, 0.0), Self::slope(c, p, u))
    }
}

impl Kind for Tri {
    const WAVE: Wave = Wave::Tri;
    const EDGES: Edges = Edges::Corners;
    const FLIPS: bool = false;
    const BIAS: bool = true;

    /// The two sides from the trough (`u[0]`), the lower one: continuous
    /// whatever the lerp does to `up` and `down`.
    #[inline(always)]
    fn value(c: [f32; 3], _: f32, u: [f32; 2], _: f32) -> f32 {
        c[0] + (c[1] * u[0]).min(c[2] * (1.0 - u[0]))
    }

    #[inline(always)]
    fn jump(c: [Lin; 3], t: f32, e: usize, _: bool, _: f32) -> f32 {
        // a trough bends up, a peak down, whichever way it is crossed
        // (the slopes' sum lerped back: its step is the run's)
        let j = (c[1].v + c[2].v) - (c[1].d + c[2].d) * t;
        if e == 0 { j } else { -j }
    }

    #[inline(always)]
    fn slope(c: [f32; 3], _: f32, u: [f32; 2]) -> f32 {
        if c[1] * u[0] < c[2] * (1.0 - u[0]) {
            c[1]
        } else {
            -c[2]
        }
    }

    fn value_slope(c: [f32; 3], p: f32, pos: [f32; 2]) -> (f32, f32) {
        let u = frac(p - pos[0]);
        let (up, down) = (c[1] * u, c[2] * (1.0 - u));
        if up < down {
            (c[0] + up, c[1])
        } else {
            (c[0] + down, -c[2])
        }
    }
}

impl Kind for Saw {
    const WAVE: Wave = Wave::Saw;
    const EDGES: Edges = Edges::Steps;
    const FLIPS: bool = false;
    const BIAS: bool = true;

    #[inline(always)]
    fn value(c: [f32; 3], _: f32, u: [f32; 2], _: f32) -> f32 {
        c[0] + c[1] * u[0] + c[2] * u[1]
    }

    #[inline(always)]
    fn jump(c: [Lin; 3], t: f32, e: usize, fwd: bool, _: f32) -> f32 {
        let s = if e == 0 { -c[1].back(t) } else { -c[2].back(t) };
        if fwd { s } else { -s }
    }

    #[inline(always)]
    fn slope(c: [f32; 3], _: f32, _: [f32; 2]) -> f32 {
        c[1] + c[2]
    }

    fn value_slope(c: [f32; 3], p: f32, pos: [f32; 2]) -> (f32, f32) {
        let (u1, u2) = (frac(p - pos[0]), frac(p - pos[1]));
        (c[0] + c[1] * u1 + c[2] * u2, c[1] + c[2])
    }
}

impl Kind for Pulse {
    const WAVE: Wave = Wave::Pulse;
    const EDGES: Edges = Edges::Steps;
    const FLIPS: bool = true;
    const BIAS: bool = true;

    #[inline(always)]
    fn value(c: [f32; 3], _: f32, _: [f32; 2], h: f32) -> f32 {
        c[0] + c[1] * h
    }

    #[inline(always)]
    fn jump(c: [Lin; 3], t: f32, _: usize, _: bool, h: f32) -> f32 {
        c[1].back(t) * (1.0 - 2.0 * h)
    }

    #[inline(always)]
    fn slope(_: [f32; 3], _: f32, _: [f32; 2]) -> f32 {
        0.0
    }

    fn value_slope(c: [f32; 3], p: f32, pos: [f32; 2]) -> (f32, f32) {
        (c[0] + c[1] * high(p, pos), 0.0)
    }
}

/// 1 where the pulse is high at `p` (edges at `pos`), else 0: high is
/// `[rise, fall)`, so the phase since the rise is the shorter.
#[inline(always)]
fn high(p: f32, pos: [f32; 2]) -> f32 {
    if frac(p - pos[0]) < frac(p - pos[1]) {
        1.0
    } else {
        0.0
    }
}

impl Shaped {
    pub(super) const ZERO: Self = Self {
        fold: 0.0,
        sine_g: 0.0,
        tri_w: 0.5,
        tri_j: 0.0,
        saw_a: 1.0,
        saw_b: 0.0,
        saw_e1: 0.0,
        saw_e2: 0.0,
        saw_g: 0.0,
        pulse_w: 0.5,
        pulse_g: 0.0,
    };

    pub(super) fn fill(&mut self, wave: Wave, s: f32, inc: f32) {
        match wave {
            Wave::Sine => {
                let x = s * 16.0;
                let i = (x as usize).min(15);
                let f = x - i as f32;
                self.fold = s;
                self.sine_g = R / (SINE_RMS[i] + (SINE_RMS[i + 1] - SINE_RMS[i]) * f);
            }
            Wave::Tri => {
                let w = 0.5 + 0.45 * s;
                self.tri_w = w;
                self.tri_j = 2.0 * TRI_PEAK / (w * (1.0 - w));
            }
            Wave::Saw => {
                let (a, b, q) = (1.0 - 0.5 * s, 0.5 * s, 0.25 * s);
                let ms = (a * a + b * b) / 3.0 + 2.0 * a * b * (1.0 / 3.0 - 2.0 * q + 2.0 * q * q);
                (self.saw_a, self.saw_b) = (a, b);
                (self.saw_e1, self.saw_e2) = (-q * b, q * a);
                self.saw_g = R / sqrt(ms);
            }
            Wave::Pulse => {
                let w = (0.5 - 0.45 * s).max(inc);
                self.pulse_w = w;
                self.pulse_g = R / (2.0 * sqrt(w * (1.0 - w)));
            }
        }
    }

    /// Every wave's constants at SHAPE `s`, the pulse floored at `inc`.
    pub(super) fn all(s: f32, inc: f32) -> Self {
        let mut sh = Self::ZERO;
        for w in WAVES {
            sh.fill(w, s, inc);
        }
        sh
    }

    fn peak(&self, wave: Wave) -> f32 {
        match wave {
            Wave::Sine => self.sine_g,
            Wave::Tri => TRI_PEAK,
            Wave::Saw => self.saw_g,
            Wave::Pulse => 2.0 * (1.0 - self.pulse_w) * self.pulse_g,
        }
    }

    /// Every wave's `peak`, in WAVE's order.
    #[inline(always)]
    pub(super) fn peaks(&self) -> [f32; 4] {
        WAVES.map(|w| self.peak(w))
    }
}

/// The naive value at `phase` (0..1) and its slope per cycle: the morph's
/// two waves, weighted, the pulse never narrower than `inc`. The reference
/// for tests.
pub fn wave_at(phase: f32, m: Morph, inc: f32) -> (f32, f32) {
    let (pair, _) = m.segment();
    let (a, b) = pair.waves();
    let (c, pos) = pair.consts(m, inc);
    let (ya, da) = a.value_slope([c[0], c[1], c[2]], phase, [pos[0], pos[1]]);
    let (yb, db) = b.value_slope([c[3], c[4], c[5]], phase, [pos[2], pos[3]]);
    (ya + yb, da + db)
}

/// A bound on |`wave_at`|: each live wave's peak, weighted.
pub fn peak_bound(m: Morph, inc: f32) -> f32 {
    let (pair, f) = m.segment();
    let (a, b) = pair.waves();
    let mut sh = Shaped::ZERO;
    sh.fill(a, m.shape.get(), inc);
    sh.fill(b, m.shape.get(), inc);
    let f = f.get();
    (1.0 - f) * sh.peak(a) + f * sh.peak(b)
}
