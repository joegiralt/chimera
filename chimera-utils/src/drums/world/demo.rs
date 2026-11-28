// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{IDS, build, groove, smooth};
use crate::drums::machines::{Id, Knobs, spec};
use crate::drums::parts::*;
use crate::drums::{Out, add_at, knob_map, knobs, run_hit};
use chimera_core::dsp::fast_sin_turns;
use serde_json::json;

/// A setting: its name, knobs (0..127, PITCH a MIDI note), what to hear.
pub type Setting = (&'static str, &'static [u8], &'static str);

pub fn settings(id: Id) -> Vec<Setting> {
    match id {
        Id::BodyBar => vec![
            (
                "marimba",
                &[57, 64, 60, 0, 0, 0, 50, 40],
                "A3 marimba: a yarn mallet, the tuned 1 : 3.9 : 9.2 bar, the tube's warm fundamental, a short woody ring",
            ),
            (
                "vibes",
                &[65, 70, 70, 64, 70, 0, 50, 40],
                "F4 vibraphone: the 1 : 4 : 10 aluminium bar ringing long, the motor's tremolo (~4 Hz) on the tube's fundamental",
            ),
            (
                "kalimba",
                &[69, 60, 50, 127, 0, 50, 50, 40],
                "A4 kalimba: a thumbed tine's clamped-free modes (1 : 6.27 : 17.6), a quick plink, the buzz rattling while it swings wide",
            ),
        ],
        Id::BodyPan => vec![
            (
                "steel",
                &[72, 60, 80, 0, 80, 0, 60, 30],
                "C5 steel pan: a rubber-tipped stick, the note's octave and twelfth, the octave blooming in after the strike",
            ),
            (
                "handpan",
                &[57, 75, 40, 127, 70, 110, 40, 40],
                "A3 handpan: a fingertip (BODY HAND's exciter), softer, long, the Gu's low under it, neighbours humming",
            ),
        ],
        Id::BodyGong => vec![
            (
                "gong",
                &[40, 100, 40, 0, 70, 0, 40, 30],
                "E2 opera gong: a soft beater, the plate's dense modes, the pitch sliding down as it rings, a shimmer swelling in",
            ),
            (
                "bowl",
                &[62, 85, 70, 127, 0, 0, 0, 60],
                "D4 singing bowl, struck: the ring's modes in doublets beating slowly, a very long ring",
            ),
            (
                "bowl-rub",
                &[62, 85, 70, 127, 0, 127, 0, 60],
                "the same bowl rubbed: a stick round the rim swelling the fundamental in, held, then let go",
            ),
        ],
        Id::BodyTabla => vec![
            (
                "dayan",
                &[62, 64, 110, 0, 10, 0, 0, 50],
                "D4 dayan, TUN: a fingertip in the centre, the loaded head's harmonic 1 : 2 : 3 : 4 : 5, a ringing pitched drum",
            ),
            (
                "dayan-na",
                &[62, 64, 110, 0, 64, 0, 0, 50],
                "the dayan's NA: the rim struck, the fundamental damped by a resting finger, the bright harmonics ringing",
            ),
            (
                "bayan-swoop",
                &[43, 70, 110, 64, 10, 0, 90, 60],
                "G2 bayan \"ghe\": the open bass stroke, then the palm's heel pressing the pitch up most of an octave",
            ),
            (
                "talking",
                &[50, 70, 20, 127, 10, 20, 100, 50],
                "D3 talking drum: a curved stick on a bare head (Bessel modes), squeezed up as it rings",
            ),
        ],
        Id::BodySpring => vec![
            (
                "boing",
                &[45, 70, 70, 0, 0, 30, 90, 0],
                "a struck spring: falling chirps repeating as the wave runs the spring and back, each smeared more",
            ),
            (
                "thunder",
                &[24, 100, 100, 110, 80, 50, 60, 127],
                "a thunder tube shaken: two long springs into a drum head, a low rolling rumble of chirps",
            ),
        ],
        Id::LpgBongo => vec![
            (
                "classic",
                &[64, 40, 64, 80, 20, 20, 40, 30],
                "the West Coast bongo: a near-sine pinged through the LPG, bright at the hit and darkening as it closes",
            ),
            (
                "mid",
                &[76, 30, 90, 100, 60, 50, 70, 50],
                "higher, triangle, more FM at ratio 2.76 (a bar's): a woody, metallic knock, a little bend",
            ),
            (
                "extreme",
                &[45, 90, 20, 127, 127, 127, 127, 127],
                "low, folded, full FM at 5.4, a big bend and a long dark gate: a gamelan-ish gong-bongo",
            ),
        ],
        Id::FilterPing => vec![
            (
                "classic",
                &[52, 90, 40, 30, 0, 0, 30, 10],
                "CLEAN's band-pass struck near self-oscillation: an 808-style tom, a short fall",
            ),
            (
                "mid",
                &[64, 60, 20, 60, 40, 64, 20, 20],
                "LADDER pinged with a breath of noise and some drive: a conga-like knock",
            ),
            (
                "extreme",
                &[40, 110, 127, 127, 60, 127, 60, 0],
                "the 2040 driven hard, a two-octave dive: a long zap",
            ),
        ],
        _ => unreachable!(),
    }
}

/// Two bars of sixteenths, one token a step: `.` rest, `X<st>` an accent,
/// `x<st>` at 70 %, `<st>` semitones over the setting's PITCH.
fn pattern(id: Id) -> &'static str {
    match id {
        Id::BodyBar => {
            "X0 . x7 . x12 . x7 x10 . x7 x3 . x5 . x7 . X0 . x7 . x12 . x15 . x14 . x12 x10 . x7 x5 ."
        }
        Id::BodyPan => {
            "X0 . x4 x7 . x12 . x7 X5 . x9 . x12 . x9 x7 X0 . x4 x7 . x12 . x14 X12 . x9 . x7 x5 x4 ."
        }
        Id::BodyGong => "X0 . . . . . . . . . . . . . . . . . . . . . . . x-5 . . . . . . .",
        Id::BodyTabla => {
            "X0 . x0 x0 X0 . x0 . X0 . x0 x0 X0 . x0 x0 X0 . x0 x0 X0 . x0 . X0 x0 x0 x0 X0 x0 X0 x0"
        }
        Id::BodySpring => "X0 . . . . . . . x5 . . . . . . . X0 . . . . . . . x-3 . . . x7 . . .",
        Id::LpgBongo => {
            "X0 . x7 x0 . x7 X0 . x0 . x7 . X12 . x7 x0 X0 . x7 x0 . x7 X0 . x3 x5 x7 . X12 x7 x5 x3"
        }
        Id::FilterPing => {
            "X0 . . x5 . . X7 . . x5 . x0 X-5 . x0 . X0 . . x5 . . X7 . x12 x10 x7 x5 X0 x-2 x-5 ."
        }
        _ => unreachable!(),
    }
}

/// `(step, semitones, velocity)` of a pattern's tokens.
pub(super) fn steps(p: &str) -> Vec<(usize, f32, f32)> {
    p.split_whitespace()
        .enumerate()
        .filter_map(|(i, t)| {
            let (v, st) = match t.as_bytes()[0] {
                b'X' => (1.0, &t[1..]),
                b'x' => (0.7, &t[1..]),
                _ => return None,
            };
            Some((i, st.parse::<f32>().unwrap_or(0.0), v))
        })
        .collect()
}

/// `k` with PITCH moved `st` semitones.
pub(super) fn transposed(id: Id, k: &[u8], st: f32) -> Knobs {
    let mut kn = knobs(id, k);
    kn[0] = (kn[0] + st / 127.0).clamp(0.0, 1.0);
    kn
}

/// How long a hit may ring when rendered alone.
pub(super) fn max_s(id: Id) -> f32 {
    match id {
        Id::BodyGong => 10.0,
        _ => 6.0,
    }
}

/// A pattern's steps at `bpm` with each hit's semitones, into `out`.
fn play(id: Id, k: &[u8], p: &str, bpm: f32, gain: f32, seed: u32, out: &mut Vec<f32>) {
    let step = 60.0 / bpm / 4.0;
    for (i, st, vel) in steps(p) {
        let h = run_hit(
            build(
                id,
                transposed(id, k, st),
                vel,
                seed.wrapping_add(i as u32 * 7919),
                None,
            ),
            max_s(id).min(4.0),
        );
        add_at(out, (i as f32 * step * FS) as usize, &h, gain);
    }
}

pub fn run(out: &mut Out) -> Result<(), String> {
    for id in IDS {
        let s = spec(id);
        let slug = s.name.to_ascii_lowercase().replace(' ', "-");
        let sets = settings(id);
        for (si, (name, k, listen)) in sets.iter().enumerate() {
            let x = run_hit(build(id, knobs(id, k), 1.0, 1 + si as u32, None), max_s(id));
            let row = json!({
                "kind": "hit", "machine": s.name, "family": s.family, "kernel": s.kernel,
                "setting": name, "knobs": knob_map(id, k), "velocity": 127, "listen_for": listen,
            });
            out.write(&format!("{slug}_{name}.wav"), &x, row)?;
        }
        let (name, k, _) = sets[0];
        let p = pattern(id);
        let mut x = Vec::new();
        play(id, k, p, 120.0, 0.8, 11, &mut x);
        x.resize(x.len().max((4.0 * FS) as usize), 0.0);
        let row = json!({
            "kind": "pattern", "machine": s.name, "family": s.family, "kernel": s.kernel,
            "setting": name, "knobs": knob_map(id, k), "steps": p, "bpm": 120,
            "listen_for": "the first setting in a two-bar groove, each step's number the semitones over its PITCH (the pad played chromatically from C1 up); accents (X) at full velocity, others at 70 %",
        });
        out.write(&format!("{slug}_pattern.wav"), &x, row)?;
    }
    press_demo(out)?;
    groove(out)
}

/// A route's value, semitones, at a time since the hit.
type Route = fn(f32) -> f32;

/// TABLA's PRESS as a mod destination: four bayan strokes, the palm's
/// pressure from a route (an envelope's rise, an LFO's wobble, a pressure
/// gesture down and up), a sample at a time.
fn press_demo(out: &mut Out) -> Result<(), String> {
    let id = Id::BodyTabla;
    let k: &[u8] = &[43, 70, 110, 64, 10, 0, 0, 50];
    let n = (1.0 * FS) as usize;
    let lanes: [(&str, Route); 4] = [
        ("none", |_| 0.0),
        ("envelope", |t| 9.0 * smooth(t / 0.15)),
        ("lfo", |t| 2.5 * (1.0 - fast_sin_turns(6.0 * t + 0.25))),
        ("gesture", |t| {
            7.0 * smooth(t / 0.08) * (1.0 - smooth((t - 0.3) / 0.25))
        }),
    ];
    let mut x = Vec::new();
    let mut names = Vec::new();
    for (j, (name, f)) in lanes.iter().enumerate() {
        let lane: Vec<f32> = (0..n).map(|i| f(i as f32 / FS)).collect();
        let h = run_hit(build(id, knobs(id, k), 1.0, 40 + j as u32, Some(lane)), 1.0);
        add_at(&mut x, j * n, &h, 1.0);
        names.push(*name);
    }
    out.write(
        "body-tabla_press-mod.wav",
        &x,
        json!({
            "kind": "demo", "machine": "BODY TABLA", "family": "BODY", "kernel": "modes",
            "setting": "bayan, PRESS routed", "knobs": knob_map(id, k), "routes": names,
            "listen_for": "four bayan strokes a second apart, PRESS moved by a route a sample at a time: none, an envelope pressing up 9 semitones in 150 ms, a 6 Hz LFO wobble, a press-and-release gesture; never a step",
        }),
    )
}
