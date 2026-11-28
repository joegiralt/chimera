// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::hz;
use crate::drums::machines::{Knobs, Machine};
use crate::drums::parts::*;
use chimera_core::dsp::lpg::{Drive, Level, Lpg, Onset};
use chimera_core::dsp::va::osc::Unit;
use chimera_core::dsp::voice_fx::fold;
use chimera_core::dsp::{fast_sin_turns, lpg};
use chimera_core::{MidiNote, Velocity};

// ------------------------------------------------------------ LPG BONGO

/// FM's ratios, stepped.
const BONGO_RATIOS: [f32; 8] = [0.5, 1.0, 1.5, 2.0, 2.76, 3.0, 3.5, 5.4];

/// LPG BONGO: PITCH · DECAY · COLOR · STRIKE · FM · TONE | RATIO · BEND.
/// The West Coast bongo: an oscillator (sine, through triangle, into
/// FOLD) phase-modulated by a second at RATIO, its index falling with the
/// hit, pinged through the Plaits-port LPG (DECAY its decay, COLOR its
/// colour, STRIKE the ping's height with a thump of the ping heard).
pub(super) struct Bongo {
    ph: f32,
    mph: f32,
    f0: f32,
    ratio: f32,
    index: f32,
    index_env: Decay,
    bend: f32,
    bend_env: Decay,
    tone: f32,
    thump: (u32, f32),
    n: u32,
    lpg: Lpg,
    knobs: lpg::Knobs,
    hit: Velocity,
    note: MidiNote,
    gain: f32,
}

pub(super) fn bongo(k: Knobs, vel: f32) -> Bongo {
    let strike = lin(k[3], 0.3, 1.0);
    let colour = k[2];
    let mut lpg = Lpg::NEW;
    lpg.strike(Onset::Fresh);
    let (short, tail) = lpg::fall(
        Unit::new(k[1]),
        lpg::Colour::of(Unit::new(1.0 - colour)),
        FS,
    );
    let _ = tail;
    Bongo {
        ph: 0.0,
        mph: 0.0,
        f0: hz(k[0]),
        ratio: BONGO_RATIOS[((k[6] * 8.0) as usize).min(7)],
        index: 3.0 * k[4] * k[4] * vel,
        index_env: Decay::tau((short * 30.0).clamp(0.01, 0.4)),
        bend: 7.0 * k[7] * vel,
        bend_env: Decay::tau(0.025),
        tone: k[5],
        thump: ((0.0015 * FS) as u32, 0.6 * k[3] * vel),
        n: 0,
        lpg,
        // COLOR is Plaits': the gate's LPG knob is 1 − COLOR; STRIKE 1 so
        // the ping alone drives it (no route holds a drum).
        knobs: lpg::Knobs::of([1.0 - colour, k[1], 1.0]),
        hit: Velocity::new((vel * strike * 127.0).round().clamp(1.0, 127.0) as u8).unwrap(),
        note: MidiNote::clamped((k[0] * 127.0) as u8),
        gain: 0.9,
    }
}

impl Machine for Bongo {
    fn block(&mut self, out: &mut Blk, fm: Option<&Blk>) {
        let fold_amt = ((self.tone - 0.5) * 2.0).max(0.0);
        let tri_amt = (self.tone * 2.0).min(1.0);
        for (i, o) in out.iter_mut().enumerate() {
            let m = fm.map_or(1.0, |b| (1.0 + 4.0 * b[i]).max(0.0));
            let f = self.f0 * (self.bend * self.bend_env.next() / 12.0).exp2() * m;
            self.mph += f * self.ratio / FS;
            self.mph -= self.mph.floor();
            self.ph += f / FS;
            self.ph -= self.ph.floor();
            let pm = self.index * self.index_env.next() * fast_sin_turns(self.mph) * 0.16;
            let p = (self.ph + pm).rem_euclid(1.0);
            let sine = fast_sin_turns(p);
            let tri = 1.0 - 4.0 * ((p + 0.25).fract() - 0.5).abs();
            let mut y = sine + tri_amt * (tri - sine);
            if fold_amt > 0.0 {
                y = fold::curve(y, [fold_amt, 0.5, fold::UNITY_LEVEL]);
            }
            let (len, g) = self.thump;
            if self.n < len {
                y += g * fast_sin_turns(0.5 * (self.n as f32 + 0.5) / len as f32);
            }
            self.n += 1;
            *o = 0.8 * y;
        }
        self.lpg.block(
            out,
            &Drive {
                level: Level::Open,
                knobs: self.knobs,
                hit: Unit::new(self.hit.unit()),
                note: self.note,
                fs: FS,
            },
        );
        for o in out.iter_mut() {
            *o *= self.gain;
        }
    }
}
