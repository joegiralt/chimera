// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The DRUM machines of the design note's table (2026-11-10), each a law
//! over six knobs (0..1) on one of six kernels: body, fm, membrane, metal,
//! burst, plain. Knob sets from the Machinedrum manual's descriptions only;
//! no firmware, ROM or tables. Host-only prototypes, for listening.

mod burst;
mod fm;
mod membrane;
mod metal;
mod plain;
mod specs;
mod tone;

use super::parts::*;
use super::vox;
use super::world;
use burst::Burst;
use chimera_core::dsp::fast_sin_turns;
use chimera_core::dsp::filter::FilterMode;
use chimera_core::dsp::voice_fx::soft;
use fm::Fm;
use membrane::{BankMembrane, Membrane};
use metal::{Cowbell, Jingle, Metal};
use plain::Plain;
pub use specs::SPECS;
use tone::{ToneKick, ToneRim, ToneSnare, ToneTom};

/// A sounding hit: a block of its output. `fm` (−1..1 a sample) moves
/// its pitch where the kernel has one (COMBINE FM, MCH ← SMP).
pub trait Machine {
    fn block(&mut self, out: &mut Blk, fm: Option<&Blk>);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Id {
    ToneKick,
    ToneSnare,
    ToneTom,
    ToneClap,
    ToneRim,
    ToneCowbell,
    ToneCymbal,
    MetalHat,
    FmKick,
    FmSnare,
    FmHat,
    BodyKick,
    BodySnare,
    BodyTom,
    BodyBell,
    BodyShaker,
    BodyWood,
    BodyHand,
    MetalJingle,
    PlainSine,
    PlainNoise,
    PlainImpulse,
    VoxKick,
    VoxSnare,
    VoxHat,
    VoxClick,
    VoxRoll,
    BodyBar,
    BodyPan,
    BodyGong,
    BodyTabla,
    BodySpring,
    LpgBongo,
    FilterPing,
}

pub struct Spec {
    pub id: Id,
    pub name: &'static str,
    pub family: &'static str,
    pub kernel: &'static str,
    /// A to F, then MORE's two ("-" unused).
    pub knobs: [&'static str; 8],
    /// MORE's two at their defaults (0..127).
    pub more: [u8; 2],
    /// On the 0.4 ship list (by ear, 2026-11-10, and the added
    /// scope); TONE RIM is cut but kept as model work.
    pub ships: bool,
}

pub fn spec(id: Id) -> &'static Spec {
    SPECS
        .iter()
        .find(|s| s.id == id)
        .expect("every Id has a spec")
}

/// Eight knobs (A–F and MORE's two), 0..1.
pub type Knobs = [f32; 8];

/// A hit of `id` at knobs `k` (0..1) and velocity `vel` (0..1).
pub fn build(id: Id, k: Knobs, vel: f32, seed: u32) -> Box<dyn Machine> {
    match id {
        Id::ToneKick => Box::new(ToneKick::new(k, vel, seed)),
        Id::ToneSnare => Box::new(ToneSnare::new(k, vel, seed)),
        Id::ToneTom => Box::new(ToneTom::new(k, vel, seed)),
        Id::ToneClap => Box::new(Burst::clap(k, vel, seed)),
        Id::ToneRim => Box::new(ToneRim::new(k, vel, seed)),
        Id::ToneCowbell => Box::new(Cowbell::new(k, vel)),
        Id::ToneCymbal => Box::new(Metal::cymbal(k, vel, seed)),
        Id::MetalHat => Box::new(Metal::hat(k, vel, seed)),
        Id::FmKick => Box::new(Fm::kick(k, vel, seed)),
        Id::FmSnare => Box::new(Fm::snare(k, vel, seed)),
        Id::FmHat => Box::new(Fm::hat(k, vel, seed)),
        Id::BodyKick => Box::new(Membrane::kick(k, vel, seed)),
        Id::BodySnare => Box::new(Membrane::snare(k, vel, seed)),
        Id::BodyTom => Box::new(Membrane::tom(k, vel, seed)),
        Id::BodyBell => Box::new(Membrane::bell(k, vel, seed)),
        Id::BodyShaker => Box::new(Burst::shaker(k, vel, seed)),
        Id::BodyWood => Box::new(Membrane::wood(k, vel, seed)),
        Id::BodyHand => Box::new(Membrane::hand(k, vel, seed)),
        Id::MetalJingle => Box::new(Jingle::new(k, vel, seed)),
        Id::PlainSine => Box::new(Plain::sine(k, vel)),
        Id::PlainNoise => Box::new(Plain::noise(k, vel, seed)),
        Id::PlainImpulse => Box::new(Plain::impulse(k, vel)),
        Id::VoxKick | Id::VoxSnare | Id::VoxHat | Id::VoxClick | Id::VoxRoll => {
            vox::build(id, k, vel, seed, 0.0)
        }
        Id::BodyBar
        | Id::BodyPan
        | Id::BodyGong
        | Id::BodyTabla
        | Id::BodySpring
        | Id::LpgBongo
        | Id::FilterPing => world::build(id, k, vel, seed, None),
    }
}

/// The prototypes as first heard (2cacaeae), for the
/// fixes' before/after: FM's pitch a block's, BODY on MODAL's bank.
pub fn build_before(id: Id, k: Knobs, vel: f32, seed: u32) -> Box<dyn Machine> {
    match id {
        Id::FmKick => Box::new(Fm::kick(k, vel, seed).held()),
        Id::FmSnare => Box::new(Fm::snare(k, vel, seed).held()),
        Id::FmHat => Box::new(Fm::hat(k, vel, seed).held()),
        Id::BodyKick => Box::new(BankMembrane::kick(k, vel, seed)),
        Id::BodySnare => Box::new(BankMembrane::snare(k, vel, seed)),
        Id::BodyTom => Box::new(BankMembrane::tom(k, vel, seed)),
        Id::BodyBell => Box::new(BankMembrane::bell(k, vel, seed)),
        _ => build(id, k, vel, seed),
    }
}

/// The FX slot's SOFT at `drive`, its TONE ½ and unity LEVEL.
pub(super) fn drive(x: f32, d: f32) -> f32 {
    soft::curve(x, [d, 0.5, soft::UNITY_LEVEL])
}

/// FM MCH ← SMP's reach: ±4 octaves of linear deviation clamp to through
/// zero (the head's ADR 0159 clamp, here as a floor at 0 Hz).
fn fm_at(fm: Option<&Blk>, i: usize) -> f32 {
    fm.map_or(1.0, |b| (1.0 + 4.0 * b[i]).max(0.0))
}

// ---------------------------------------------------------------- body

/// A swept sine: TONE KICK's, TOM's and SNARE's body, PLAIN SINE.
pub(super) struct Swept {
    pub(super) ph: f32,
    pub(super) f0: f32,
    pub(super) oct: f32,
    pub(super) sw: Decay,
}

impl Swept {
    pub(super) fn new(f0: f32, st: f32, tau: f32) -> Self {
        Self {
            ph: 0.0,
            f0,
            oct: st / 12.0,
            sw: Decay::tau(tau),
        }
    }

    #[inline]
    pub(super) fn tick(&mut self, fm: f32) -> f32 {
        let f = self.f0 * libm::exp2f(self.oct * self.sw.next()) * fm;
        self.ph += f / FS;
        if self.ph >= 1.0 {
            self.ph -= self.ph.floor();
        }
        fast_sin_turns(self.ph)
    }
}

/// Noise through a filter under an envelope: clicks, snaps, wires.
pub(super) struct NoiseLayer {
    hiss: Hiss,
    env: Decay,
    f: Flt,
    hz: f32,
    level: f32,
}

impl NoiseLayer {
    pub(super) fn new(
        seed: u32,
        t60: f32,
        mode: FilterMode,
        hz: f32,
        res: f32,
        level: f32,
    ) -> Self {
        Self {
            hiss: Hiss::new(seed),
            env: Decay::t60(t60),
            f: Flt::clean(mode, hz, res),
            hz,
            level,
        }
    }

    pub(super) fn block(&mut self) -> Blk {
        let mut b = self.hiss.block();
        for s in b.iter_mut() {
            *s *= self.env.next() * self.level;
        }
        self.f.run(&mut b, self.hz);
        b
    }
}

/// The hand's strike, all from our parts: a palm's raised-cosine contact
/// pulse (area 1, into the modes), the skin-on-skin noise (band-passed
/// 1–5 kHz, 2–6 ms, a little into the modes and the rest heard), SLAP's
/// crack (high-passed noise, 1–2 ms) and a 1–3 ms finger flam on some
/// slaps; then the hand on the head: SLAP's fingers damp the upper modes,
/// MUTE's palm stays and damps them all, OPEN's lifts. Each hit draws its
/// contact time, noise colour and flam afresh.
pub(super) struct Hand {
    n: u32,
    /// Palm pulses: onset, length, weight.
    palms: [(u32, u32, f32); 2],
    skin_len: u32,
    skin: Flt,
    skin_hz: f32,
    skin_in: f32,
    skin_out: f32,
    cracks: [(u32, u32, f32); 2],
    crack: Flt,
    hiss: Hiss,
    /// Sample, upper modes' T60 scale (from mode 2), all modes' scale.
    pub(super) damp: Option<(u32, f32, f32)>,
    amount: f32,
}

impl Hand {
    pub(super) fn new(
        st: Stroke,
        amount: f32,
        bright: f32,
        vel: f32,
        rng: &mut Lcg,
        seed: u32,
    ) -> Self {
        let mut jit = |lo: f32, hi: f32| lin(rng.unit(), lo, hi);
        let ms = |t: f32| (t * 0.001 * FS) as u32;
        // Contact (ms), skin band centre (Hz), skin length (ms).
        let (contact, hz, skin) = match st {
            Stroke::Open => (jit(3.0, 4.5), jit(1400.0, 2600.0), jit(3.0, 5.0)),
            Stroke::Mute => (jit(4.5, 6.5), jit(1000.0, 1800.0), jit(4.0, 6.0)),
            Stroke::Slap => (jit(0.6, 1.0), jit(2600.0, 4500.0), jit(2.0, 3.0)),
        };
        let contact = contact * expo(1.0 - bright, 0.7, 1.4);
        let hz = hz * expo(bright, 0.8, 1.25);
        let flam = matches!(st, Stroke::Slap) && jit(0.0, 1.0) < 0.4;
        let at = ms(jit(1.0, 3.0));
        let crack = if matches!(st, Stroke::Slap) {
            0.5 + 0.7 * bright
        } else {
            0.0
        };
        let palm = ms(contact).max(1);
        Self {
            n: 0,
            palms: [(0, palm, 1.0), (at, palm, if flam { 0.35 } else { 0.0 })],
            skin_len: ms(skin),
            skin: Flt::clean(FilterMode::Bp12, hz, 0.25),
            skin_hz: hz,
            skin_in: 0.02,
            skin_out: if matches!(st, Stroke::Slap) { 0.8 } else { 0.5 } * amount * vel.sqrt(),
            cracks: [
                (0, ms(jit(1.0, 2.0)), crack),
                (at, ms(1.0), if flam { 0.5 * crack } else { 0.0 }),
            ],
            crack: Flt::clean(FilterMode::Hp24, 4500.0, 0.0),
            hiss: Hiss::new(seed ^ 0x5A1),
            damp: match st {
                Stroke::Open => None,
                Stroke::Slap => Some((palm + ms(jit(6.0, 10.0)), 0.25, 1.0)),
                Stroke::Mute => Some((palm, 0.4, 0.45)),
            },
            amount,
        }
    }

    /// A block: the force into the modes and what is heard directly.
    pub(super) fn block(&mut self) -> (Blk, Blk) {
        let raised = |n: u32, (at, len, g): (u32, u32, f32)| {
            if g == 0.0 || n < at || n >= at + len {
                0.0
            } else {
                let u = (n - at) as f32 / len as f32;
                g * (1.0 - fast_sin_turns(u + 0.25)) / len as f32
            }
        };
        let noise = self.hiss.block();
        let (mut skin, mut crack) = ([0.0; B], [0.0; B]);
        let mut force = [0.0; B];
        for i in 0..B {
            let n = self.n + i as u32;
            force[i] = self.amount * (raised(n, self.palms[0]) + raised(n, self.palms[1]));
            if n < self.skin_len {
                let u = n as f32 / self.skin_len as f32;
                skin[i] = noise[i] * 0.5 * (1.0 - fast_sin_turns(u + 0.25));
            }
            let c: f32 = self
                .cracks
                .iter()
                .map(|&(at, len, g)| raised(n, (at, len, g)) * len as f32)
                .sum();
            crack[i] = noise[i] * c;
        }
        self.n += B as u32;
        self.skin.run(&mut skin, self.skin_hz);
        self.crack.run(&mut crack, 4500.0);
        let mut heard = [0.0; B];
        for i in 0..B {
            force[i] += self.skin_in * self.amount * skin[i];
            heard[i] = self.skin_out * skin[i] + 0.8 * self.amount * crack[i];
        }
        (force, heard)
    }
}

#[derive(Clone, Copy)]
pub(super) enum Stroke {
    Open,
    Slap,
    Mute,
}
