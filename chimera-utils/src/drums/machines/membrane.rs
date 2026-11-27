// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_core::dsp::fast_sin_turns;
use chimera_core::dsp::filter::FilterMode;

use super::{Hand, Knobs, Machine, NoiseLayer, Stroke};
use crate::drums::parts::*;

// ------------------------------------------------------------- membrane

/// Modes a BODY hit rings (the design note's membrane state: 8 modes).
const MODES: usize = 8;

/// MODAL's STRUCTURE law (Rings' stiffness, `modal::rings`) as mode
/// ratios, so BODY keeps the tuning approved by ear.
fn stretched(structure: f32) -> [f32; MODES] {
    let mut stiff = if structure < 0.24 {
        -0.0625 * (1.0 - structure / 0.24)
    } else if structure < 0.3 {
        0.0
    } else {
        let t = (structure - 0.3) / 0.7;
        t * t * 0.5
    };
    let mut stretch = 1.0f32;
    core::array::from_fn(|i| {
        let r = (i + 1) as f32 * stretch;
        stretch = (stretch + stiff).max(0.1);
        if stiff < 0.0 {
            stiff *= 0.93;
        }
        r
    })
}

/// WOOD's materials, rim to woodblock; MATERIAL glides between
/// neighbours. Clave is the free-free bar (Euler–Bernoulli: 1, 2.756,
/// 5.404, 8.933, ...); the others are our own shell-and-rim sets.
const WOOD: [[f32; MODES]; 4] = [
    [1.0, 1.72, 2.31, 3.05, 3.9, 4.6, 5.8, 7.1],
    [1.0, 2.12, 2.98, 4.2, 5.1, 6.6, 7.9, 9.3],
    [1.0, 2.756, 5.404, 8.933, 13.34, 18.64, 24.81, 31.87],
    [1.0, 1.55, 2.42, 3.7, 4.95, 6.2, 7.6, 9.1],
];

/// The fundamental's T60 for MODAL's DAMP (0..1), its Q law at a mode
/// (`1 + f·q`, `q = 500·10^(3·DAMP)`): 91 ms at 0.2, 0.72 s at ½.
fn damp_t60(d: f32) -> f32 {
    0.022_88 * 10f32.powf(3.0 * d.clamp(0.0, 1.0))
}

/// A BODY hit's laws: how loud and how long each mode is.
#[derive(Clone, Copy)]
struct Law {
    f0: f32,
    ratio: [f32; MODES],
    /// The fundamental's T60, s; mode n's is `t60 · ratio^−tilt`.
    t60: f32,
    tilt: f32,
    /// Mode n's amplitude is `ratio^−slope` (a struck membrane's modes
    /// fall with frequency), times the strike position's weight.
    slope: f32,
    /// 0 centre (the upper modes 0.4 down) to 1 edge.
    pos: f32,
    /// The mallet's contact, s: a half-sine force pulse this long.
    contact: f32,
    /// MODAL's noise burst in the strike, for texture, 0..1.
    grit: f32,
}

impl Law {
    fn modes(&self) -> Modes<MODES> {
        let mut m = Modes::new();
        m.ratio = self.ratio;
        for i in 0..MODES {
            let r = self.ratio[i];
            let w = if i == 0 {
                1.0 - 0.4 * self.pos
            } else {
                lin(self.pos, 0.4, 1.0) * (0.75 + 0.25 * fast_sin_turns(i as f32 * self.pos + 0.25))
            };
            m.amp[i] = w * r.powf(-self.slope);
            m.t60[i] = self.t60 * r.powf(-self.tilt);
        }
        m
    }
}

/// BODY: a mode bank whose fundamental leads (each mode impulse-normalised,
/// its amplitude and decay set by the law), struck by a mallet's force
/// pulse with a little of MODAL's burst noise; TENSION a falling pitch.
/// The snare's wires, WOOD's click and second strike ride on it.
pub(super) struct Membrane {
    modes: Modes<MODES>,
    f0: f32,
    bend: f32,
    bend_k: f32,
    /// The strike: pulse samples left and its length; burst left, its
    /// level, its one-pole state; a second strike's onset (DUAL).
    n: u32,
    pulse: u32,
    burst: u32,
    grit: f32,
    lp: f32,
    rng: Lcg,
    dual: Option<(u32, f32)>,
    vel: f32,
    wires: Option<NoiseLayer>,
    click: Option<NoiseLayer>,
    follow: f32,
    gain: f32,
    /// The mallet's share of the strike (1 but under HAND).
    mallet: f32,
    hand: Option<Hand>,
}

impl Membrane {
    fn new(law: Law, vel: f32, seed: u32) -> Self {
        let mut modes = law.modes();
        modes.set(law.f0);
        Self {
            modes,
            f0: law.f0,
            bend: 0.0,
            bend_k: 1.0,
            n: 0,
            pulse: ((law.contact * FS) as u32).max(1),
            burst: ((law.contact.max(0.002) * 1.5) * FS) as u32,
            grit: law.grit,
            lp: 0.0,
            rng: Lcg(seed ^ 0xB0D1),
            dual: None,
            vel,
            wires: None,
            click: None,
            follow: 0.0,
            gain: 0.9,
            mallet: 1.0,
            hand: None,
        }
    }

    /// TENSION: `st` semitones above, falling to 1/e in `tau`.
    fn tension(mut self, st: f32, tau: f32) -> Self {
        self.bend = st / 12.0;
        self.bend_k = (-(B as f32) / (tau * FS)).exp();
        self.modes.set(self.f0 * self.bend.exp2());
        self
    }

    /// The strike's force at sample `n` from its start: the pulse (area 1)
    /// and the burst's noise.
    fn force(&mut self, n: u32) -> f32 {
        let mut x = 0.0;
        if n < self.pulse {
            let l = self.pulse as f32;
            x += core::f32::consts::FRAC_PI_2 / l * fast_sin_turns(0.5 * (n as f32 + 0.5) / l);
        }
        if n < self.burst && self.grit > 0.0 {
            self.lp += 0.4 * (self.rng.next() - self.lp);
            x += 0.08 * self.grit * self.lp;
        }
        x
    }

    pub(super) fn kick(k: Knobs, vel: f32, seed: u32) -> Self {
        let law = Law {
            f0: expo(k[0], 35.0, 120.0),
            ratio: stretched(0.12),
            t60: damp_t60(lin(k[1], 0.2, 0.75) - 0.2 * k[5]),
            tilt: lin(k[5], 0.7, 1.5),
            slope: lin(k[2], 1.6, 0.7),
            pos: k[6],
            // MALLET: a softer mallet the higher (as PI-BD's HAMR).
            contact: expo(k[3], 0.0004, 0.006),
            grit: 0.3 * k[2],
        };
        let mut m = Self::new(law, vel, seed).tension(12.0 * k[4], 0.04);
        m.gain = 1.0;
        m
    }

    pub(super) fn snare(k: Knobs, vel: f32, seed: u32) -> Self {
        let law = Law {
            f0: expo(k[0], 120.0, 400.0),
            ratio: stretched(0.15),
            t60: damp_t60(lin(k[1], 0.15, 0.6) - 0.3 * k[7]),
            // RING (MORE, PI-SD's metallic ringing): the upper modes ring
            // nearer the fundamental's length.
            tilt: 0.8 - 0.5 * k[6],
            slope: lin(k[2], 1.2, 0.5),
            pos: 0.2,
            contact: expo(1.0 - k[2], 0.0003, 0.002),
            grit: 0.5,
        };
        let mut m = Self::new(law, vel, seed).tension(7.0 * k[3], 0.03);
        m.wires = Some(NoiseLayer::new(
            seed,
            expo(k[5], 0.05, 0.6),
            FilterMode::Hp24,
            3000.0,
            0.0,
            0.2 * k[4] * vel,
        ));
        m.gain = 0.8;
        m
    }

    pub(super) fn tom(k: Knobs, vel: f32, seed: u32) -> Self {
        let law = Law {
            f0: expo(k[0], 60.0, 400.0),
            // SIZE (MORE): the shell's stretch and the ring's length.
            ratio: stretched(lin(k[7], 0.04, 0.16)),
            t60: damp_t60(lin(k[1], 0.25, 0.75) - 0.25 * k[4]) * lin(k[7], 0.7, 1.3),
            tilt: lin(k[4], 0.7, 1.5),
            slope: lin(k[2], 1.6, 0.7),
            pos: k[5] * 0.5,
            contact: expo(k[6], 0.0004, 0.006),
            grit: 0.3 * k[2],
        };
        let mut m = Self::new(law, vel, seed).tension(12.0 * k[3], 0.08);
        m.gain = 0.8;
        m
    }

    pub(super) fn bell(k: Knobs, vel: f32, seed: u32) -> Self {
        let law = Law {
            f0: expo(k[0], 150.0, 1500.0),
            ratio: stretched(lin(k[3], 0.3, 0.8)),
            t60: damp_t60(lin(k[1], 0.4, 0.95) - 0.3 * k[5]),
            tilt: lin(k[4], 1.0, 0.4) + 0.5 * k[5],
            slope: lin(k[4], 1.3, 0.0),
            pos: 0.6,
            contact: expo(1.0 - k[2], 0.0002, 0.003),
            grit: 0.2,
        };
        // TENSION (MORE): a hard hit's pitch rise, as PI-ML's TENS.
        let mut m = Self::new(law, vel, seed).tension(3.0 * k[6] * vel, 0.15);
        m.gain = 0.9;
        m
    }

    /// WOOD: rim, sidestick, clave, woodblock (MATERIAL), short and
    /// bright-damped; RING lets the second mode sing (a rim's ring), CLICK
    /// a stick's tick, DUAL a second strike (TRX-CL's), TUNE the second
    /// mode's pitch.
    pub(super) fn wood(k: Knobs, vel: f32, seed: u32) -> Self {
        let x = k[3].clamp(0.0, 1.0) * 3.0;
        let (i, t) = ((x as usize).min(2), x - (x as usize).min(2) as f32);
        let mut ratio: [f32; MODES] =
            core::array::from_fn(|n| WOOD[i][n] + t * (WOOD[i + 1][n] - WOOD[i][n]));
        ratio[1] *= expo(k[7], 0.85, 1.18);
        let law = Law {
            f0: expo(k[0], 200.0, 3000.0),
            ratio,
            t60: expo(k[1], 0.015, 0.5),
            tilt: 1.4,
            slope: lin(k[2], 1.4, 0.6),
            pos: 0.5,
            contact: expo(1.0 - k[2], 0.0001, 0.0012),
            grit: 0.3,
        };
        let mut modes = law.modes();
        modes.t60[1] *= 1.0 + 6.0 * k[4];
        modes.amp[1] *= 1.0 + 0.6 * k[4];
        let mut m = Self::new(law, vel, seed);
        m.modes = modes;
        m.modes.set(m.f0);
        m.click = Some(NoiseLayer::new(
            seed ^ 7,
            0.004,
            FilterMode::Hp24,
            3000.0,
            0.0,
            0.25 * k[5],
        ));
        m.dual = (k[6] > 0.0).then(|| ((expo(k[6], 0.002, 0.03) * FS) as u32, 0.7));
        m.gain = 0.9;
        m
    }

    /// Hand drums: BODY TOM's membrane with SHELL (bongo, conga, timbale's
    /// metal shell) and STROKE: OPEN, SLAP or MUTE. HAND crossfades the
    /// mallet's strike into a hand's (`Hand`); at 0 it is the mallet as
    /// first rendered. BRIGHT is the mallet's hardness and the hand's slap.
    pub(super) fn hand(k: Knobs, vel: f32, seed: u32) -> Self {
        let (shell, hand, bright, place) = (k[3], k[2], k[6], k[7]);
        let st = stroke(k[4]);
        let (pos, contact, slope, grit, ring, keep) = match st {
            Stroke::Open => (0.25 + 0.5 * place, 0.0018, 1.3, 0.15, 1.0, 1.0),
            Stroke::Slap => (0.9, 0.0004, 0.5, 0.9, 0.35, 0.8),
            Stroke::Mute => (0.3 + 0.5 * place, 0.003, 1.5, 0.1, 0.15, 0.6),
        };
        let mut ratio = stretched(lin(shell, 0.05, 0.13));
        // Timbale: the steel shell's two ringing modes in the top slots.
        let metal = ((shell - 0.66) * 3.0).clamp(0.0, 1.0);
        if metal > 0.0 {
            ratio[6] = 4.73;
            ratio[7] = 6.91;
        }
        let law = Law {
            f0: expo(k[0], 80.0, 600.0),
            ratio,
            t60: expo(k[1], 0.08, 1.5) * ring,
            tilt: lin(shell, 1.3, 0.9),
            slope: slope * lin(bright, 1.2, 0.8),
            pos,
            contact: contact * expo(1.0 - bright, 0.5, 2.0),
            grit: grit * (1.0 - hand),
        };
        let mut modes = law.modes();
        modes.amp[0] *= keep;
        if metal > 0.0 {
            for i in 6..8 {
                modes.amp[i] = 0.35 * metal;
                modes.t60[i] = 0.6 * law.t60 / ring.max(0.35);
            }
        }
        let mut rng = Lcg(seed.wrapping_mul(2_654_435_761) ^ 0x4A4D);
        // The hand's strike bend: the skin pulled tight at contact, settling
        // in 20 to 40 ms; TENSION's own on top.
        let lift = hand * vel * lin(rng.unit(), 0.4, 0.9);
        let tau = lin(hand, 0.05, lin(rng.unit(), 0.02, 0.04));
        let mut m = Self::new(law, vel, seed).tension(5.0 * k[5] * vel + lift, tau);
        m.modes = modes;
        m.modes.set(m.f0 * m.bend.exp2());
        if matches!(st, Stroke::Slap) {
            m.click = Some(NoiseLayer::new(
                seed ^ 11,
                0.03,
                FilterMode::Bp12,
                2500.0,
                0.2,
                0.6,
            ));
        }
        if hand > 0.0 {
            m.mallet = 1.0 - hand;
            m.hand = Some(Hand::new(st, hand, bright, vel, &mut rng, seed));
        }
        m.gain = 0.95;
        m
    }
}

/// STROKE's three zones.
fn stroke(k: f32) -> Stroke {
    if k < 1.0 / 3.0 {
        Stroke::Open
    } else if k < 2.0 / 3.0 {
        Stroke::Slap
    } else {
        Stroke::Mute
    }
}

impl Machine for Membrane {
    fn block(&mut self, out: &mut Blk, fm: Option<&Blk>) {
        self.bend *= self.bend_k;
        let m = fm.map_or(1.0, |b| {
            (1.0 + 4.0 * b.iter().sum::<f32>() / B as f32).max(0.01)
        });
        if self.bend != 0.0 || fm.is_some() {
            self.modes.set(self.f0 * self.bend.exp2() * m);
        }
        let ends = self.pulse.max(self.burst);
        let (hf, heard) = self
            .hand
            .as_mut()
            .map_or(([0.0; B], [0.0; B]), |h| h.block());
        // The hand on the head after the strike: its damping, at once.
        if let Some(h) = &mut self.hand
            && let Some((at, upper, all)) = h.damp
            && at < self.n + B as u32
        {
            h.damp = None;
            for (i, t) in self.modes.t60.iter_mut().enumerate() {
                *t *= all * if i >= 2 { upper } else { 1.0 };
            }
            self.modes.set(self.f0 * self.bend.exp2() * m);
        }
        for (i, o) in out.iter_mut().enumerate() {
            let n = self.n;
            let mut x = hf[i]
                + if n < ends {
                    self.mallet * self.force(n)
                } else {
                    0.0
                };
            if let Some((at, g)) = self.dual
                && n >= at
                && n < at + ends
            {
                x += g * self.force(n - at);
            }
            self.n += 1;
            *o = self.vel * (self.modes.tick(x) + heard[i]);
        }
        if let Some(c) = &mut self.click {
            let b = c.block();
            for (o, v) in out.iter_mut().zip(&b) {
                *o += self.vel * v;
            }
        }
        if let Some(w) = &mut self.wires {
            let n = w.block();
            for (o, v) in out.iter_mut().zip(&n) {
                // The wires ride the head's own level a little.
                self.follow += 0.002 * (o.abs() - self.follow);
                *o += v * (1.0 + 4.0 * self.follow);
            }
        }
        for o in out.iter_mut() {
            *o = self.gain * (*o).tanh();
        }
    }
}

// ------------------------------------------------- membrane (first prototypes)

/// The first prototypes' BODY (2cacaeae): MODAL's BANK struck by its
/// burst, TENSION a falling pitch, plus a wire noise for the snare. Its
/// modes' gain rises with their pitch (unnormalised band-passes, Q ∝ f),
/// so the upper modes lead: kept for the before/after and as model work.
pub(super) struct BankMembrane {
    bank: Bank,
    f0: f32,
    bend: f32,
    bend_k: f32,
    wires: Option<NoiseLayer>,
    follow: f32,
    gain: f32,
}

impl BankMembrane {
    fn new(
        f0: f32,
        structure: f32,
        damp: f32,
        bright: f32,
        burst: f32,
        pos: f32,
        vel: f32,
    ) -> Self {
        let mut bank = Bank::new();
        bank.p.structure = structure;
        bank.p.damp = damp.clamp(0.0, 1.0);
        bank.p.bright = bright.clamp(0.0, 1.0);
        bank.p.burst = burst.clamp(0.0, 1.0);
        bank.p.pos = pos;
        bank.p.excite = 1.0;
        Self {
            bank,
            f0,
            bend: 0.0,
            bend_k: 1.0,
            wires: None,
            follow: 0.0,
            gain: 1.6,
        }
        .struck(vel)
    }

    fn struck(mut self, vel: f32) -> Self {
        self.bank.strike(self.f0, vel);
        self
    }

    /// TENSION: `st` semitones above, falling to 1/e in `tau`.
    fn tension(mut self, st: f32, tau: f32) -> Self {
        self.bend = st / 12.0;
        self.bend_k = (-(B as f32) / (tau * FS)).exp();
        self.bank.retune(self.f0 * self.bend.exp2());
        self
    }

    pub(super) fn kick(k: Knobs, vel: f32, _seed: u32) -> Self {
        // POSITION (MORE) at its default.
        let damp = lin(k[1], 0.2, 0.75) - 0.2 * k[5];
        Self::new(
            expo(k[0], 35.0, 120.0),
            0.12,
            damp,
            lin(k[2], 0.05, 0.5) - 0.2 * k[5],
            k[3],
            0.15,
            vel,
        )
        .tension(12.0 * k[4], 0.04)
    }

    pub(super) fn snare(k: Knobs, vel: f32, seed: u32) -> Self {
        let mut m = Self::new(
            expo(k[0], 120.0, 400.0),
            0.15,
            lin(k[1], 0.15, 0.6),
            lin(k[2], 0.15, 0.7),
            0.3,
            0.2,
            vel,
        )
        .tension(7.0 * k[3], 0.03);
        m.wires = Some(NoiseLayer::new(
            seed,
            expo(k[5], 0.05, 0.6),
            FilterMode::Hp24,
            3000.0,
            0.0,
            0.2 * k[4] * vel,
        ));
        m.gain = 1.1;
        m
    }

    pub(super) fn tom(k: Knobs, vel: f32, _seed: u32) -> Self {
        let damp = lin(k[1], 0.25, 0.75) - 0.25 * k[4];
        Self::new(
            expo(k[0], 60.0, 400.0),
            0.1,
            damp,
            lin(k[2], 0.1, 0.6),
            0.4,
            k[5] * 0.5,
            vel,
        )
        .tension(12.0 * k[3], 0.08)
    }

    pub(super) fn bell(k: Knobs, vel: f32, _seed: u32) -> Self {
        let damp = lin(k[1], 0.4, 0.95) - 0.3 * k[5];
        Self::new(
            expo(k[0], 150.0, 1500.0),
            lin(k[3], 0.3, 0.8),
            damp,
            0.35 * k[4],
            1.0 - k[2],
            0.3,
            vel,
        )
    }
}

impl Machine for BankMembrane {
    fn block(&mut self, out: &mut Blk, fm: Option<&Blk>) {
        self.bend *= self.bend_k;
        let m = fm.map_or(1.0, |b| {
            (1.0 + 4.0 * b.iter().sum::<f32>() / B as f32).max(0.01)
        });
        self.bank.retune(self.f0 * self.bend.exp2() * m);
        self.bank.block(out);
        if let Some(w) = &mut self.wires {
            let n = w.block();
            for (o, v) in out.iter_mut().zip(&n) {
                // The wires ride the head's own level a little.
                self.follow += 0.002 * (o.abs() - self.follow);
                *o += v * (1.0 + 4.0 * self.follow);
            }
        }
        for o in out.iter_mut() {
            *o *= self.gain;
        }
    }
}
