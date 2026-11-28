// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::build;
use crate::drums::machines::{Id, spec};
use crate::drums::parts::*;

// ------------------------------------------------------------ renders

use crate::drums::vox_formant;
use crate::drums::{Out, add_at, knob_map, knobs, run_hit, settings};
use serde_json::{Value, json};

pub fn run(out: &mut Out) -> Result<(), String> {
    before(out)?;
    groove(out)?;
    demo(out)
}

/// The first cut's classic hits, as rendered before, for the A/B.
fn before(out: &mut Out) -> Result<(), String> {
    for id in [Id::VoxKick, Id::VoxSnare, Id::VoxHat, Id::VoxClick] {
        let (name, k, listen) = vox_formant::settings(id)[0];
        let x = run_hit(
            vox_formant::build_vox(id, knobs(id, k), 1.0, 1, vox_formant::VowelMod::default()),
            6.0,
        );
        let m = spec(id)
            .name
            .trim_start_matches("VOX ")
            .to_ascii_lowercase();
        out.write(
            &format!("vox-before_{m}.wav"),
            &x,
            json!({
                "kind": "before", "machine": spec(id).name, "family": "VOX", "kernel": "vox (formant first cut)",
                "setting": name, "knobs_first_cut": k, "velocity": 127,
                "listen_for": format!("the first cut's classic {listen} (ALGO FRMT/NOIS, vowel first) against vox-{m}_classic.wav"),
            }),
        )?;
    }
    Ok(())
}

/// One VOX hit, TRACT moved by `tract`.
fn hit_t(id: Id, set: usize, vel: f32, seed: u32, tract: f32) -> Vec<f32> {
    let k = knobs(id, settings(id)[set].1);
    run_hit(build(id, k, vel, seed, tract), 3.0)
}

/// A lane of the groove: pad, machine, setting, 64 steps, level.
type Lane = (&'static str, Id, usize, &'static str, f32);

const GROOVE: [Lane; 7] = [
    (
        "KICK",
        Id::VoxKick,
        0,
        "X.....x...X.....X.....x.X..x....X.....x...X.....X.....x.X.x.x...",
        0.68,
    ),
    (
        "SNARE",
        Id::VoxSnare,
        0,
        "....X.......X.......X...............X.......X.......X.......X...",
        0.56,
    ),
    (
        "INWARD",
        Id::VoxSnare,
        2,
        "............................X..x............................x.xx",
        0.56,
    ),
    (
        "CLOSED",
        Id::VoxHat,
        0,
        "x.X.x.X.x.X.x...x.X.x.X.x.X.x...x.X.x.X.x.X.x...x.X.x.X.x.X.x...",
        0.4,
    ),
    (
        "OPEN",
        Id::VoxHat,
        2,
        "..............x...............x...............x.................",
        0.36,
    ),
    (
        "CLICK",
        Id::VoxClick,
        0,
        "..x.......x.......x.......x.x.....x.......x.......x.....x.x.....",
        0.44,
    ),
    (
        "ROLL",
        Id::VoxRoll,
        0,
        "..........................................................X.....",
        0.48,
    ),
];

const GROOVE_BPM: f32 = 96.0;
/// The swing: every second sixteenth at 60 % of the pair.
const SWING: f32 = 0.6;
/// Accent's route to TRACT and the random route's depth, knob units.
const ACCENT_TRACT: f32 = 0.12;
const RANDOM_TRACT: f32 = 0.12;

fn swung(i: usize, bpm: f32) -> usize {
    let step = 15.0 / bpm;
    let t = (i / 2) as f32 * 2.0 * step + if i % 2 == 1 { 2.0 * SWING * step } else { 0.0 };
    (t * FS) as usize
}

/// Four bars of beatbox, VOX only: swung, accents at full velocity (and
/// TRACT nudged), every hit a random TRACT nudge; the open hat choked by
/// the next closed one.
fn groove(out: &mut Out) -> Result<(), String> {
    let mut rng = Lcg(0x5eed_b0c5);
    let closed: Vec<usize> = GROOVE[3]
        .3
        .char_indices()
        .filter(|(_, c)| *c != '.')
        .map(|(i, _)| i)
        .collect();
    let mut x = Vec::new();
    let mut pads = Vec::new();
    for (lane, id, set, steps, gain) in GROOVE {
        for (i, c) in steps.chars().enumerate() {
            let (vel, acc) = match c {
                'X' => (1.0, ACCENT_TRACT),
                'x' => (0.7, 0.0),
                _ => continue,
            };
            let tract = acc + RANDOM_TRACT * rng.next();
            let mut h = hit_t(id, set, vel, 700 + i as u32, tract);
            if lane == "OPEN"
                && let Some(&j) = closed.iter().find(|&&j| j > i)
            {
                let cut = swung(j, GROOVE_BPM) - swung(i, GROOVE_BPM);
                let fade = (0.005 * FS) as usize;
                for (n, v) in h.iter_mut().enumerate().skip(cut) {
                    *v *= 1.0 - ((n - cut) as f32 / fade as f32).min(1.0);
                }
            }
            add_at(&mut x, swung(i, GROOVE_BPM), &h, gain);
        }
        let k = settings(id)[set].1;
        pads.push(json!({"pad": lane, "machine": spec(id).name, "setting": settings(id)[set].0, "knobs": knob_map(id, k), "level": gain, "steps": steps}));
    }
    x.resize(x.len().max(swung(64, GROOVE_BPM)), 0.0);
    out.write(
        "vox-groove_beatbox.wav",
        &x,
        json!({
            "kind": "vox-demo", "machine": "VOX KIT", "family": "VOX", "setting": "beatbox groove",
            "knobs": {}, "pads": pads, "bpm": GROOVE_BPM, "swing": SWING,
            "tract_routes": {"accent_to_tract": ACCENT_TRACT, "random_to_tract": RANDOM_TRACT},
            "listen_for": "four bars of beatbox from the VOX machines alone, swung 60 %: does it read as a mouth? \"B\" kicks, \"Pf\" snares with inward K snares in the fills, \"ts\" hats and an open \"tsss\" choked by the next closed one, tongue clicks, a lip roll at the end; accents louder, every hit's TRACT nudged at random so repeats don't sound looped",
        }),
    )
}

/// TRACT as a mod destination: bar 1 dry, bar 2 a random value per hit,
/// bars 3-4 an LFO's value latched at each hit.
fn demo(out: &mut Out) -> Result<(), String> {
    const BPM: f32 = 120.0;
    const DEPTH: f32 = 0.4;
    const LFO_HZ: f32 = 0.5;
    let lanes: [(Id, usize, &str, f32); 2] = [
        (
            Id::VoxHat,
            0,
            "x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.",
            0.7,
        ),
        (
            Id::VoxClick,
            1,
            "...X...X...X...X...X...X...X...X...X...X...X...X...X...X...X...X",
            0.7,
        ),
    ];
    let mut rng = Lcg(0xb0ca1);
    let mut x = Vec::new();
    for (id, set, steps, gain) in lanes {
        for (i, c) in steps.chars().enumerate() {
            let vel = match c {
                'X' => 1.0,
                'x' => 0.75,
                _ => continue,
            };
            let t = i as f32 * 15.0 / BPM;
            let tract = match i / 16 {
                0 => 0.0,
                1 => DEPTH * rng.next(),
                _ => DEPTH * chimera_core::dsp::fast_sin_turns((LFO_HZ * t).fract()),
            };
            let h = hit_t(id, set, vel, 300 + i as u32, tract);
            add_at(&mut x, (t * FS) as usize, &h, gain);
        }
    }
    x.resize(x.len().max((4.0 * 4.0 * 60.0 / BPM * FS) as usize), 0.0);
    let pads: Vec<Value> = lanes
        .iter()
        .map(|(id, set, steps, gain)| json!({"machine": spec(*id).name, "setting": settings(*id)[*set].0, "knobs": knob_map(*id, settings(*id)[*set].1), "level": gain, "steps": steps}))
        .collect();
    out.write(
        "vox-demo_vowel-per-hit.wav",
        &x,
        json!({
            "kind": "vox-demo", "machine": "VOX HAT + VOX CLICK", "family": "VOX", "setting": "TRACT modulated",
            "knobs": {}, "pads": pads, "bpm": BPM,
            "tract_mod": {"bar 1": "none", "bar 2": format!("RANDOM per hit, latched, ±{DEPTH} TRACT"), "bars 3-4": format!("LFO {LFO_HZ} Hz sine, ±{DEPTH} TRACT, latched at each hit")},
            "listen_for": "the same two pads said differently: bar 1 every hit alike; bar 2 each hit a random place (hat between \"ts\" and \"sh\", the K between back \"ko\" and front \"ki\"); bars 3-4 the place sweeping slowly across the hits",
        }),
    )
}
