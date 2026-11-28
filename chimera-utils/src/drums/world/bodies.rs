// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Body, Buzz, Mallet, Motion, Ring, Rub, Swell, glide, hz};
use crate::drums::machines::{Hand, Knobs, Stroke};
use crate::drums::parts::*;
use chimera_core::dsp::filter::FilterMode;

/// Mode `i`'s amplitude: `ratio^−slope` times a weight.
fn law<const N: usize>(ring: &mut Ring<N>, w: [f32; N], slope: f32, t60: f32, tilt: f32) {
    for i in 0..N {
        let r = ring.ratio[i].max(0.05);
        ring.amp[i] = w[i] * r.powf(-slope);
        ring.t60[i] = t60 * r.max(1.0).powf(-tilt);
    }
}

// BAR's three bars: ratios (four bending modes and two weak torsional or
// lateral ones), weights, the fundamental's T60 at C4 (s) and how it
// shortens up the range, the upper modes' tilt, the tube's lift on the
// fundamental, the contact's scale.
const BAR_RATIO: [[f32; 6]; 3] = [
    // Marimba: 1 : 3.9 : 9.2 (F&R ch. 19), the 4th bending mode untuned.
    [1.0, 3.9, 9.2, 15.4, 2.9, 6.4],
    // Vibraphone: 1 : 4 : 10.
    [1.0, 4.0, 10.0, 17.6, 2.7, 6.6],
    // Kalimba tine: clamped-free, 1 : 6.267 : 17.55 : 34.39.
    [1.0, 6.267, 17.55, 34.39, 3.3, 11.0],
];
const BAR_W: [[f32; 6]; 3] = [
    [1.0, 0.6, 0.35, 0.12, 0.05, 0.04],
    [1.0, 0.5, 0.25, 0.1, 0.06, 0.05],
    [1.0, 0.35, 0.12, 0.05, 0.08, 0.04],
];
/// T60 at C4, the fall up the range (exponent), tilt, tube lift, contact.
const BAR_LAW: [[f32; 5]; 3] = [
    [0.9, 0.7, 1.1, 1.5, 1.0],
    [4.5, 0.5, 0.6, 1.3, 1.0],
    [2.2, 0.5, 1.3, 1.1, 1.6],
];

/// BODY BAR: PITCH · DECAY · HARDNESS · BAR (MARIMBA → VIBES → KALIMBA,
/// gliding) · TREMOLO · BUZZ | RATE · POSITION.
pub(super) fn bar(k: Knobs, vel: f32, seed: u32) -> Body<6> {
    let x = 2.0 * k[3];
    let ratio = glide(&BAR_RATIO, x);
    let mut w = glide(&BAR_W, x);
    let [t60c, fall, tilt, lift, cmul] = glide(&BAR_LAW, x);
    let f0 = hz(k[0]);
    // POSITION: at the centre the antisymmetric modes (2nd, 4th) sleep.
    let pos = k[7];
    w[1] *= lin(pos, 0.12, 1.0);
    w[3] *= lin(pos, 0.12, 1.0);
    w[0] *= lift * lin(pos, 1.0, 0.75);
    let mut ring = Ring::new();
    ring.ratio = ratio;
    let t60 = t60c * (f0 / 261.6).powf(-fall) * expo(k[1], 0.25, 4.0);
    law(&mut ring, w, lin(k[2], 1.3, 0.3), t60, tilt);
    ring.t60[0] *= lin(lift, 1.0, 1.25);
    let mut b = Body::new(ring, f0, Motion::default(), vel);
    let contact = expo(1.0 - k[2], 0.000_25, 0.004) * cmul;
    b.mallet = Some((Mallet::new(contact, 0.15 * k[2], seed), 1.0));
    if k[4] > 0.0 {
        let rate = expo(k[6], 1.5, 12.0);
        let ph = Lcg(seed ^ 0x7E40).unit();
        b.trem = Some((0.9 * k[4], ph, rate / FS));
    }
    if k[5] > 0.0 {
        b.buzz = Some(Buzz {
            amount: 4.0 * k[5],
            gap: 0.06,
            f: Flt::clean(FilterMode::Hp24, 1800.0, 0.3),
            rng: Lcg(seed ^ 0xB22),
        });
    }
    b.gain = 0.85;
    b
}

// PAN's eight slots: the note area's fundamental, octave, twelfth and
// double octave, a skirt mode, the Hang's Gu (its ratio set per hit from
// a fixed ~95 Hz), and two neighbouring note areas (a fifth under, a
// fourth over) ringing in sympathy.
const PAN_RATIO: [f32; 8] = [1.0, 2.0, 3.0, 4.0, 2.41, 0.0, 2.0 / 3.0, 4.0 / 3.0];
/// Steel then handpan: weights.
const PAN_W: [[f32; 8]; 2] = [
    [1.0, 0.7, 0.4, 0.15, 0.1, 0.0, 1.0, 1.0],
    [1.0, 0.55, 0.3, 0.06, 0.02, 0.35, 1.0, 1.0],
];
/// T60 at C4, its fall up the range, tilt, contact (s).
const PAN_LAW: [[f32; 4]; 2] = [[1.4, 0.4, 0.5, 0.0007], [3.5, 0.3, 0.6, 0.0016]];

/// BODY PAN: PITCH · DECAY · HARDNESS · SHELL (STEEL → HANDPAN) ·
/// OVERTONES · HAND | BLOOM · SYMPATHY.
pub(super) fn pan(k: Knobs, vel: f32, seed: u32) -> Body<8> {
    let x = k[3];
    let mut w = glide(&PAN_W, x);
    let [t60c, fall, tilt, contact] = glide(&PAN_LAW, x);
    let f0 = hz(k[0]);
    let mut ring = Ring::new();
    ring.ratio = PAN_RATIO;
    ring.ratio[5] = 95.0 / f0;
    let ov = 2.0 * k[4];
    for wi in &mut w[1..4] {
        *wi *= ov;
    }
    w[6] *= 0.12 * k[7];
    w[7] *= 0.08 * k[7];
    let t60 = t60c * (f0 / 261.6).powf(-fall) * expo(k[1], 0.25, 4.0);
    law(&mut ring, w, lin(k[2], 0.8, 0.2), t60, tilt);
    // The Gu, a Helmholtz cavity: damped, its own length.
    ring.t60[5] = 0.5;
    ring.amp[5] = w[5];
    for t in &mut ring.t60[6..8] {
        *t = 0.6 * t60;
    }
    let mut b = Body::new(ring, f0, Motion::default(), vel);
    let hand = k[5];
    b.mallet = Some((
        Mallet::new(contact * expo(1.0 - k[2], 0.4, 2.5), 0.1, seed),
        1.0 - hand,
    ));
    if hand > 0.0 {
        let mut rng = Lcg(seed.wrapping_mul(2_654_435_761) ^ 0x9A4);
        b.hand = Some(Hand::new(Stroke::Open, hand, k[2], vel, &mut rng, seed));
    }
    b.bloom = 0.0025 * k[6];
    b.gain = 0.85;
    b
}

const GONG_N: usize = 12;
// GONG's plate: the free circular plate's first twelve modes (Leissa).
const PLATE: [f32; GONG_N] = [
    1.0, 1.729, 2.328, 3.906, 4.112, 6.294, 6.711, 7.331, 8.833, 10.07, 11.67, 13.31,
];
/// The bowl's six ring modes (Rayleigh), each a doublet; `BEAT` splits
/// the pairs.
const RING_MODES: [f32; 6] = [1.0, 2.83, 5.42, 8.77, 12.87, 17.7];

/// BODY GONG: PITCH · DECAY · HARDNESS · SHAPE (PLATE → BOWL) · GLIDE ·
/// RUB | SWELL · BEAT.
pub(super) fn gong(k: Knobs, vel: f32, seed: u32) -> Body<GONG_N> {
    let f0 = hz(k[0]);
    let x = k[3];
    // The bowl's doublets: beat 0.2 to 3 Hz at the fundamental, wider up.
    let split = lin(k[7], 0.2, 3.0);
    let bowl: [f32; GONG_N] = core::array::from_fn(|i| {
        let r = RING_MODES[i / 2];
        if i % 2 == 0 {
            r
        } else {
            r + split * (1.0 + 0.5 * (i / 2) as f32) / f0
        }
    });
    let plate: [f32; GONG_N] =
        core::array::from_fn(|i| PLATE[i] * (1.0 + 0.0015 * k[7] * (i % 2) as f32));
    let mut ring = Ring::new();
    ring.ratio = glide(&[plate, bowl], x);
    let pw: [f32; GONG_N] = core::array::from_fn(|i| if i == 0 { 1.0 } else { 0.8 });
    let bw: [f32; GONG_N] = core::array::from_fn(|i| if i % 2 == 0 { 1.0 } else { 0.8 });
    let w = glide(&[pw, bw], x);
    let t60 = lin(x, 4.0, 9.0) * expo(k[1], 0.15, 2.0);
    law(&mut ring, w, lin(k[2], 1.5, 0.4), t60, lin(x, 0.45, 0.7));
    let tau = ring.t60[0] / 6.9;
    // GLIDE: up to four semitones over the note at the strike, falling
    // with the ring's amplitude squared (Fletcher 1985).
    let motion = Motion {
        glide: (4.0 * k[4] * vel, tau),
        ..Motion::default()
    };
    let mut b = Body::new(ring, f0, motion, vel);
    let rub = k[5];
    b.mallet = Some((
        Mallet::new(expo(1.0 - k[2], 0.0006, 0.012), 0.2, seed),
        1.0 - rub,
    ));
    if rub > 0.0 {
        b.rub = Some(Rub {
            hiss: Hiss::new(seed ^ 0x2B),
            f: Flt::clean(FilterMode::Bp12, f0, 0.85),
            hz: f0,
            level: 0.006 * rub,
            shape: (0.6 * FS, 1.4 * FS, 1.2 * FS),
        });
    }
    if k[6] > 0.0 {
        let gain = (0..GONG_N)
            .map(|i| 0.003 * b.ring.sin_w(i, f0) * b.ring.amp[i].sqrt())
            .collect();
        b.swell = Some(Swell {
            rng: Lcg(seed ^ 0x5E11),
            amount: k[6] * vel,
            from: 3,
            gain,
            rise: Decay::tau(0.25),
            fall: Decay::tau(0.9),
        });
    }
    b.gain = 0.8;
    b
}

const TABLA_N: usize = 8;
/// Dayan (Raman's loaded head, degenerate pairs a hair apart), bayan
/// (half loaded), talking drum (the unloaded membrane's Bessel ratios).
const TABLA_RATIO: [[f32; TABLA_N]; 3] = [
    [1.0, 2.0, 3.0, 3.012, 4.0, 4.018, 5.0, 5.03],
    [1.0, 1.8, 2.57, 2.66, 3.33, 3.46, 4.08, 4.27],
    [1.0, 1.594, 2.136, 2.296, 2.653, 2.918, 3.156, 3.501],
];
const TABLA_W: [f32; TABLA_N] = [1.0, 0.8, 0.6, 0.4, 0.4, 0.3, 0.25, 0.2];

/// BODY TABLA: PITCH · DECAY · HAND · DRUM (DAYAN → BAYAN → TALKING) ·
/// STROKE (TUN, NA, TE) · PRESS | SWOOP · SWOOP TIME. PRESS is the palm's
/// static pressure and a mod destination (`lane`, semitones a sample).
pub(super) fn tabla(k: Knobs, vel: f32, seed: u32, lane: Option<Vec<f32>>) -> Body<TABLA_N> {
    let x = 2.0 * k[3];
    let f0 = hz(k[0]);
    let mut ring = Ring::new();
    ring.ratio = glide(&TABLA_RATIO, x);
    let mut w = TABLA_W;
    // STROKE: TUN (centre, open), NA (the rim with a finger resting on
    // the syahi's edge: the fundamental damped, the harmonics ring), TE
    // (closed, the fingers stay).
    let (st, keep0, bright) = match (k[4] * 3.0) as u32 {
        0 => (Stroke::Open, 1.0, 0.4),
        1 => (Stroke::Open, 0.15, 1.0),
        _ => (Stroke::Mute, 1.0, 0.5),
    };
    w[0] *= keep0;
    // Harmonic heads ring long in their overtones; the bare head less.
    let t60 = lin(x / 2.0, 1.1, 0.6) * expo(k[1], 0.25, 4.0);
    law(
        &mut ring,
        w,
        lin(bright, 1.0, 0.5),
        t60,
        lin(x / 2.0, 0.35, 1.0),
    );
    if keep0 < 1.0 {
        ring.t60[0] *= 0.2;
    }
    let mut rng = Lcg(seed.wrapping_mul(2_654_435_761) ^ 0x7AB1);
    let hand = k[2];
    let motion = Motion {
        press: 7.0 * k[5],
        bend: (0.6 * hand * vel * lin(rng.unit(), 0.5, 1.0), 0.03),
        swoop: (12.0 * k[6], expo(k[7], 0.03, 1.0)),
        ..Motion::default()
    };
    let mut b = Body::new(ring, f0, motion, vel);
    b.lane = lane;
    // The talking drum's curved stick under HAND 0.
    b.mallet = Some((Mallet::new(0.0012, 0.2, seed), 1.0 - hand));
    if hand > 0.0 {
        b.hand = Some(Hand::new(st, hand, bright, vel, &mut rng, seed));
    }
    b.gain = 0.9;
    b
}
