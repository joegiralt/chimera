// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Six more sounds in the manner of late-80s linear-arithmetic and
//! early-90s layered synths: an attack tone over a loop tone, detuned
//! layers, breath. Original patches; only the style is borrowed.

use super::patch::{Patch, Phrase};
use super::recipe::{
    CHIFF, GLASS, TINE, VOWEL_AH, WOOD, render_attack, render_breath, render_harmonics,
    render_vowel,
};
use super::sounds::{adsr, chord, note_hz, per_note, tone};
use super::tone::{Env, FilterMode, Lfo, ONE_SHOT_ROOT, ToneParams, Wave};

const SINE: usize = 0;
const TRI: usize = 8;
const SAW: usize = 9;
const P25: usize = 11;
const SSAW: usize = 15;

fn strike(recipe: &super::recipe::AttackRecipe, level: f32) -> ToneParams {
    tone(
        Wave::OneShot(render_attack(recipe, note_hz(ONE_SHOT_ROOT))),
        level,
    )
}

/// Full at once, then down to nothing over `decay_s`.
fn fading(decay_s: f32) -> Env {
    Env {
        times_s: [0.003, decay_s, 0.0, 0.2],
        levels: [1.0, 0.0, 0.0, 0.0],
    }
}

/// Tine strike over a soft two-harmonic loop that dies like a piano.
fn digi_piano() -> Patch {
    let mut body = tone(
        per_note(|hz| render_harmonics(&[(1, 1.0), (2, 0.25), (3, 0.06)], hz)),
        0.10,
    );
    body.amp_env = Env {
        times_s: [0.004, 2.5, 0.0, 0.35],
        levels: [1.0, 0.15, 0.15, 0.0],
    };
    body.vel_to_amp = 0.8;
    Patch {
        name: "digi-piano",
        tones: vec![strike(&TINE, 0.18), body],
        chorus: 0.8,
        reverb: 0.25,
    }
}

/// Chiff and breath over a triangle that scoops up and grows vibrato.
fn pan_flute() -> Patch {
    let mut pipe = tone(Wave::Table(TRI), 0.20);
    pipe.filter = FilterMode::Lp;
    pipe.cutoff_hz = 2_200.0;
    pipe.amp_env = adsr(0.06, 0.0, 1.0, 0.25);
    pipe.pitch_env = Env {
        times_s: [0.08, 0.0, 0.0, 0.0],
        levels: [0.0, 0.0, 0.0, -1.0],
    };
    pipe.pitch_env_cents = 25.0;
    pipe.lfos[0] = Lfo {
        rate_hz: 5.5,
        delay_s: 0.3,
        fade_s: 0.5,
        to_pitch_cents: 14.0,
        to_amp: 0.08,
        ..Lfo::OFF
    };
    let mut air = tone(Wave::OneShot(render_breath(7)), 0.035);
    air.filter = FilterMode::Bp;
    air.cutoff_hz = 3_000.0;
    air.amp_env = adsr(0.05, 0.0, 1.0, 0.25);
    Patch {
        name: "pan-flute",
        tones: vec![strike(&CHIFF, 0.35), pipe, air],
        chorus: 0.2,
        reverb: 0.55,
    }
}

/// Short sung "ah"s with a glass tick, played in a rhythm.
fn voice_staccato() -> Patch {
    let mut voice = tone(per_note(|hz| render_vowel(&VOWEL_AH, hz)), 0.10);
    voice.amp_env = adsr(0.01, 0.15, 0.6, 0.12);
    voice.vel_to_amp = 0.7;
    Patch {
        name: "voice-staccato",
        tones: vec![strike(&GLASS, 0.08), voice],
        chorus: 0.5,
        reverb: 0.4,
    }
}

/// A slow, moving pad: two saw layers whose filters breathe out of step,
/// a high glass ring on each new chord, and air on top.
fn soundtrack() -> Patch {
    let layer = |table: usize, cents: f32, pan: f32, lfo_hz: f32| {
        let mut saw = tone(Wave::Table(table), 0.06);
        saw.fine_cents = cents;
        saw.pan = pan;
        saw.amp_env = adsr(2.0, 0.0, 1.0, 2.5);
        saw.filter = FilterMode::Lp;
        saw.cutoff_hz = 500.0;
        saw.reso = 0.35;
        saw.lfos[0] = Lfo {
            rate_hz: lfo_hz,
            to_cutoff_oct: 1.3,
            ..Lfo::OFF
        };
        saw
    };
    let mut ring = tone(
        per_note(|hz| render_harmonics(&[(1, 1.0), (3, 0.3)], hz)),
        0.03,
    );
    ring.coarse_st = 24.0;
    ring.amp_env = fading(2.5);
    let mut air = tone(Wave::OneShot(render_breath(11)), 0.02);
    air.filter = FilterMode::Hp;
    air.cutoff_hz = 5_000.0;
    air.amp_env = adsr(2.5, 0.0, 1.0, 2.5);
    Patch {
        name: "soundtrack",
        tones: vec![
            layer(SAW, 8.0, -0.6, 0.11),
            layer(SSAW, -8.0, 0.6, 0.07),
            ring,
            air,
        ],
        chorus: 0.6,
        reverb: 0.6,
    }
}

/// A wooden strike over a sine that dies within half a second.
fn mallet() -> Patch {
    let mut bar = tone(Wave::Table(SINE), 0.16);
    bar.amp_env = fading(0.45);
    bar.vel_to_amp = 0.8;
    Patch {
        name: "mallet",
        tones: vec![strike(&WOOD, 0.20), bar],
        chorus: 0.0,
        reverb: 0.35,
    }
}

/// A plucked digital bass: pulse with a snapping filter, a sine sub and a
/// wooden thump.
fn pluck_bass() -> Patch {
    let mut pulse = tone(Wave::Table(P25), 0.16);
    pulse.amp_env = adsr(0.002, 0.4, 0.5, 0.08);
    pulse.filter = FilterMode::Lp;
    pulse.cutoff_hz = 180.0;
    pulse.reso = 0.45;
    pulse.filter_env = Env {
        times_s: [0.002, 0.18, 0.0, 0.08],
        levels: [1.0, 0.1, 0.1, 0.0],
    };
    pulse.filter_env_oct = 4.0;
    pulse.vel_to_cutoff_oct = 1.5;
    let mut sub = tone(Wave::Table(SINE), 0.18);
    sub.coarse_st = -12.0;
    sub.amp_env = adsr(0.002, 0.0, 1.0, 0.08);
    Patch {
        name: "pluck-bass",
        tones: vec![strike(&WOOD, 0.2), pulse, sub],
        chorus: 0.0,
        reverb: 0.1,
    }
}

/// (start beat, note, velocity, length in beats) at `bpm`, as a phrase.
fn line(name: &'static str, bpm: f64, beats: f64, steps: &[(f64, u8, f32, f64)]) -> Phrase {
    let beat = 60.0 / bpm;
    let notes = steps
        .iter()
        .map(|&(at, note, vel, len)| (at * beat, note, vel, len * beat))
        .collect();
    Phrase {
        name,
        notes,
        len_s: beats * beat,
    }
}

/// Every chord's notes as steps, starting on `at` beats.
fn chord_steps(at: f64, notes: &[u8], vel: f32, len: f64) -> Vec<(f64, u8, f32, f64)> {
    notes.iter().map(|&note| (at, note, vel, len)).collect()
}

pub fn phrases() -> Vec<(Patch, Phrase)> {
    // Em9 → Cmaj7(#11) → Am9 → B7sus, comped.
    let comp: Vec<_> = [
        (0.0, [52u8, 55, 59, 62, 66]),
        (2.0, [48, 55, 59, 64, 66]),
        (4.0, [45, 55, 60, 64, 71]),
        (6.0, [47, 54, 57, 64, 69]),
    ]
    .iter()
    .flat_map(|(at, notes)| {
        [
            chord_steps(*at, notes, 0.75, 1.4),
            chord_steps(at + 1.5, notes, 0.5, 0.4),
        ]
        .concat()
    })
    .collect();
    // A pentatonic line in D minor.
    let flute = [
        (0.0, 69, 1.5),
        (1.5, 72, 0.5),
        (2.0, 74, 1.0),
        (3.0, 72, 0.5),
        (3.5, 69, 0.5),
        (4.0, 67, 2.0),
        (6.0, 62, 0.5),
        (6.5, 65, 0.5),
        (7.0, 67, 1.0),
        (8.0, 69, 3.0),
    ]
    .map(|(at, note, len)| (at, note, 0.75, len));
    // Off-beat sixteenths on a two-chord vamp.
    let pattern = [0.0, 0.75, 1.5, 2.0, 2.75, 3.5];
    let stabs: Vec<_> = (0..4)
        .flat_map(|bar| {
            let notes: &[u8] = if bar % 2 == 0 {
                &[57, 60, 64, 67]
            } else {
                &[55, 59, 62, 65]
            };
            pattern.iter().flat_map(move |offset| {
                chord_steps(
                    bar as f64 * 4.0 + offset,
                    notes,
                    if *offset == 0.0 { 0.95 } else { 0.7 },
                    0.3,
                )
            })
        })
        .collect();
    let pads = [
        chord(0.0, &[38, 50, 57, 64, 69], 0.7, 4.5),
        chord(5.0, &[41, 53, 60, 67, 72], 0.7, 4.5),
    ]
    .concat();
    // A kalimba-ish figure over C, Am, F, G.
    let figure: Vec<_> = [
        [60u8, 64, 67, 72],
        [57, 60, 64, 69],
        [53, 57, 60, 65],
        [55, 59, 62, 67],
    ]
    .iter()
    .enumerate()
    .flat_map(|(bar, notes)| {
        [0usize, 1, 2, 3, 2, 1, 3, 2]
            .iter()
            .enumerate()
            .map(move |(step, &idx)| {
                (
                    bar as f64 * 2.0 + step as f64 * 0.25,
                    notes[idx],
                    if step % 4 == 0 { 0.9 } else { 0.6 },
                    0.2,
                )
            })
    })
    .collect();
    let bass = [
        (0.0, 33, 1.0, 0.4),
        (0.75, 45, 0.6, 0.2),
        (1.5, 33, 0.8, 0.3),
        (2.0, 36, 0.9, 0.4),
        (2.75, 38, 0.6, 0.2),
        (3.0, 40, 1.0, 0.5),
        (3.5, 43, 0.7, 0.3),
    ];
    let bass_line: Vec<_> = (0..2)
        .flat_map(|bar| {
            bass.iter()
                .map(move |&(at, note, vel, len)| (bar as f64 * 4.0 + at, note, vel, len))
        })
        .collect();
    vec![
        (digi_piano(), line("digi-piano", 84.0, 8.0, &comp)),
        (pan_flute(), line("pan-flute", 76.0, 11.0, &flute)),
        (
            voice_staccato(),
            line("voice-staccato", 112.0, 16.0, &stabs),
        ),
        (
            soundtrack(),
            Phrase {
                name: "soundtrack",
                notes: pads,
                len_s: 9.5,
            },
        ),
        (mallet(), line("mallet", 100.0, 8.0, &figure)),
        (pluck_bass(), line("pluck-bass", 104.0, 8.0, &bass_line)),
    ]
}
