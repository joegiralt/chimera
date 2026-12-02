// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! RANDOMIZE on a DRUM Part (ADR 0372): a pad, or every pad, rolled from
//! the kit as it was when the rolls began. Each window is centred on the
//! machine's voiced default and widens with the amount: PURE ±16 steps,
//! RICH ±40, WILD the knob's whole travel. Kept on every roll: MACHINE and
//! tuning, LEVEL, PAN, CHOKE, RETRIG, VARIETY, AMP MODE and VEL, and what
//! would change a hit's bill (COWBELL's BUMP, IMPULSE's SWEEP and WIDTH).

use super::{Amount, Randomize, Rng};
use crate::block::{Block, ParamId};
use crate::dsp::drum::params::{
    PadAmpParams, PadEnvParams, PadLfoParams, PadParams, PadRouteParams,
};
use crate::dsp::drum::sound::{RouteDest, RouteId};
use crate::dsp::drum::types::{Kit, Knob, KnobSet, Machine, Pad, PadId, PadMachine};
use crate::params::FilterParams;

/// Which amount rolls a machine knob.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Dim {
    /// OSC: the structure knobs.
    Osc,
    /// ENV: the machine's times.
    Env,
    /// TONE: brightness, drive, noise and the machine's filters.
    Tone,
}

use Dim::{Env, Osc, Tone};

/// Each machine's knobs A–H by the amount that rolls them; `None` never
/// rolls (pitch, tuning, counts, what bills).
static DIMS: [[Option<Dim>; 8]; 12] = [
    // KICK: PITCH, DECAY, SWEEP, SWEEP TIME, CLICK, DRIVE, START, HARMONICS
    [
        None,
        Some(Env),
        Some(Osc),
        Some(Env),
        Some(Tone),
        Some(Tone),
        Some(Osc),
        Some(Osc),
    ],
    // SNARE: PITCH, DECAY, BUMP, SNAP, SNAP DECAY, TONE, INTERVAL, DRIVE
    [
        None,
        Some(Env),
        None,
        Some(Tone),
        Some(Env),
        Some(Tone),
        None,
        Some(Tone),
    ],
    // TOM: PITCH, DECAY, SWEEP, SWEEP TIME, NOISE, DAMP, DRIVE, DRIVE TYPE
    [
        None,
        Some(Env),
        Some(Osc),
        Some(Env),
        Some(Tone),
        Some(Tone),
        Some(Tone),
        None,
    ],
    // CLAP: TONE, DECAY, CLAPS, SPREAD, TAIL, RING, HARDNESS, ROOM TONE
    [
        Some(Tone),
        Some(Env),
        None,
        Some(Osc),
        None,
        Some(Osc),
        Some(Tone),
        Some(Tone),
    ],
    // COWBELL: PITCH, DECAY, INTERVAL, TONE, RING, DRIVE, DAMP, BUMP
    [
        None,
        Some(Env),
        None,
        Some(Tone),
        Some(Osc),
        Some(Tone),
        Some(Tone),
        None,
    ],
    // CYMBAL: PITCH, DECAY, TONE, SPREAD, RING, SHIMMER, TOP, TOP TUNE
    [
        None,
        Some(Env),
        Some(Tone),
        Some(Osc),
        Some(Osc),
        Some(Osc),
        Some(Osc),
        None,
    ],
    // HAT: PITCH, DECAY, TONE, SPREAD, RING, NOISE, HIGH PASS, LOW PASS
    [
        None,
        Some(Env),
        Some(Tone),
        Some(Osc),
        Some(Osc),
        Some(Tone),
        Some(Tone),
        Some(Tone),
    ],
    // JINGLE: PITCH, DECAY, JINGLES, SHAKE, TONE, RING, HEAD, SPREAD
    [
        None,
        Some(Env),
        Some(Osc),
        Some(Osc),
        Some(Tone),
        Some(Osc),
        Some(Osc),
        Some(Osc),
    ],
    // SHAKER: GRAINS, DECAY, GRAIN LENGTH, TONE, SHAKE, RING, HARDNESS
    [
        Some(Osc),
        Some(Env),
        Some(Env),
        Some(Tone),
        Some(Osc),
        Some(Osc),
        Some(Tone),
        None,
    ],
    // SINE: PITCH, DECAY, SWEEP, SWEEP TIME
    [
        None,
        Some(Env),
        Some(Osc),
        Some(Env),
        None,
        None,
        None,
        None,
    ],
    // NOISE: DECAY, TONE
    [Some(Env), Some(Tone), None, None, None, None, None, None],
    // IMPULSE: PITCH, DECAY; never SWEEP, SWEEP TIME or WIDTH (they bill)
    [None, Some(Env), None, None, None, None, None, None],
];

/// A window's half-width in steps of a 0..=127 cell; `None` the whole
/// travel (WILD).
fn half(amount: Amount) -> Option<f32> {
    match amount.get() {
        1 => Some(16.0),
        2 => Some(40.0),
        _ => None,
    }
}

/// `centre`'s window at `amount` inside `lo..=hi`, a stored cell of
/// `hi − lo` over 127 steps: drawn, whole steps where the cell's are.
fn draw(rng: &mut Rng, amount: Amount, centre: f32, (lo, hi): (f32, f32), whole: bool) -> f32 {
    let (from, to) = match half(amount) {
        Some(steps) => {
            let reach = steps * (hi - lo) / 127.0;
            ((centre - reach).max(lo), (centre + reach).min(hi))
        }
        None => (lo, hi),
    };
    let value = rng.range((from, to));
    if whole { libm::roundf(value) } else { value }
}

/// `id` of `block` rolled at `amount` about its spec's default, inside
/// `lo..=hi` of its range.
fn cell(block: &mut dyn Block, id: ParamId, rng: &mut Rng, amount: Amount, floor: Option<f32>) {
    let Some(spec) = block.spec(id) else {
        return;
    };
    let lo = floor.map_or(spec.min, |least| least.max(spec.min));
    let value = draw(rng, amount, spec.default.max(lo), (lo, spec.max), true);
    block.write(id, value);
}

/// The pad's filter CUTOFF, by octaves down from open (a pad's default):
/// PURE one, RICH two, WILD four. Never further: a click or a hat under a
/// low CUTOFF is silence.
fn cutoff(pad: &mut Pad, rng: &mut Rng, amount: Amount) {
    let filter = pad.sound_mut().filter_mut();
    let Some(spec) = filter.spec(FilterParams::CUTOFF) else {
        return;
    };
    let octaves = match amount.get() {
        1 => 1.0,
        2 => 2.0,
        _ => 4.0,
    };
    let down = rng.range((0.0, octaves));
    filter.write(FilterParams::CUTOFF, spec.max * libm::exp2f(-down));
}

/// Pad `id` of `kit` rolled from `base`'s, as `rolls` says; a NONE pad
/// stays.
/// Its streams are (seed, dimension, pad): a pad rolls the same alone or
/// with its kit.
fn roll_pad(kit: &mut Kit, base: &Kit, id: PadId, rolls: &Randomize) {
    let from = *base.pad(id);
    let PadMachine::Machine(machine) = from.machine() else {
        return;
    };
    let mut pad = from;
    let stream = |dim: u32| Rng::new(rolls.seed.get(), 16 + 4 * id.index() as u32 + dim);
    let dims = &DIMS[machine as usize];
    let defaults = KnobSet::defaults(machine);
    let knobs = |dim: Dim, amount: Amount, rng: &mut Rng, pad: &mut Pad| {
        for (kn, _) in Knob::ALL
            .into_iter()
            .zip(dims)
            .filter(|(_, d)| **d == Some(dim))
        {
            let centre = f32::from(defaults.get(kn).get().get());
            let value = draw(rng, amount, centre, (0.0, 127.0), true);
            pad.write(PadParams::knob(kn), value);
        }
    };
    if rolls.osc != Amount::OFF {
        knobs(Osc, rolls.osc, &mut stream(0), &mut pad);
    }
    if rolls.env != Amount::OFF {
        let rng = &mut stream(1);
        knobs(Env, rolls.env, rng, &mut pad);
        // A shaped AMP only: an OPEN one would start billing an envelope.
        let amp = pad.sound_mut().amp_mut();
        if !amp.env().is_open() {
            for cell_id in [
                PadAmpParams::ATTACK,
                PadAmpParams::HOLD,
                PadAmpParams::DECAY,
            ] {
                cell(amp, cell_id, rng, rolls.env, None);
            }
        }
    }
    if rolls.tone != Amount::OFF {
        let rng = &mut stream(2);
        knobs(Tone, rolls.tone, rng, &mut pad);
        cutoff(&mut pad, rng, rolls.tone);
        let filter = pad.sound_mut().filter_mut();
        cell(filter, FilterParams::RESONANCE, rng, rolls.tone, None);
    }
    if rolls.mods != Amount::OFF {
        let rng = &mut stream(3);
        let sound = pad.sound_mut();
        for cell_id in [
            PadEnvParams::ATTACK,
            PadEnvParams::HOLD,
            PadEnvParams::DECAY,
        ] {
            cell(sound.env_mut(), cell_id, rng, rolls.mods, None);
        }
        for cell_id in [PadLfoParams::SPEED, PadLfoParams::DEPTH] {
            cell(sound.lfo_mut(), cell_id, rng, rolls.mods, None);
        }
        for route_id in RouteId::ALL {
            let route = sound.routes_mut().route_mut(route_id);
            // CUTOFF only opens; VOLUME never ducks past half.
            let floor = match route.dest() {
                RouteDest::Cutoff => Some(0.0),
                RouteDest::Volume => Some(-64.0),
                _ => None,
            };
            cell(route, PadRouteParams::AMOUNT, rng, rolls.mods, floor);
        }
    }
    *kit.pad_mut(id) = pad;
}

/// `kit` rolled from `base` (ADR 0372): pad `selected` alone, or with
/// `rolls.target` KIT every pad but NONE. Same seed, amounts and base, same
/// kit.
#[inline(never)]
#[optimize(size)]
pub fn roll_kit(kit: &mut Kit, base: &Kit, selected: PadId, rolls: &Randomize) {
    match rolls.target {
        super::super::Target::Pad => roll_pad(kit, base, selected, rolls),
        super::super::Target::Kit => {
            for id in PadId::ALL {
                roll_pad(kit, base, id, rolls);
            }
        }
    }
}

const _: () = assert!(DIMS.len() == Machine::ALL.len());
