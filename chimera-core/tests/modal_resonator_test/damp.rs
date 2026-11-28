// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// `x`'s amplitude at `hz`, Hann-windowed: one partial's level, its
/// neighbours a harmonic away leaking under −80 dB.
fn partial(x: &[f32], hz: f32) -> f64 {
    let (n, w) = (
        x.len() as f64,
        std::f64::consts::TAU * hz as f64 / SR as f64,
    );
    let (mut re, mut im) = (0.0, 0.0);
    for (i, &s) in x.iter().enumerate() {
        let h = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n).cos();
        re += s as f64 * h * (w * i as f64).cos();
        im += s as f64 * h * (w * i as f64).sin();
    }
    (re * re + im * im).sqrt() * 4.0 / n
}

/// DAMP's law (`params::t60`), seconds.
fn damp_t60(damp: f32) -> f32 {
    0.05 * 400f32.powf(damp)
}

/// ADR 0056: DAMP sets the fundamental's ring the same way at every
/// pitch. STRING, SYMP's main string and a lifted bow, G1 to C7, at
/// BRIGHT 0 and INIT's: the fundamental's T60 within 10 % of DAMP's law,
/// so DAMP 1 rings 20 s at C6; and nothing grows. The loop's low-pass
/// once took its loss at f0 on top of DAMP's, as f0³: C6 at DAMP 1 rang
/// 2.5 s, G6 0.8.
#[test]
fn damp_sets_the_ring_at_every_pitch() {
    let sr = SR as usize;
    std::thread::scope(|scope| {
        for mode in [
            ResonatorMode::String,
            ResonatorMode::Sympathetic,
            ResonatorMode::Bowed,
        ] {
            scope.spawn(move || {
                let mut bad = Vec::new();
                for note in [31u8, 48, 60, 72, 84, 91, 96] {
                    for bright in [0.0, 0.3] {
                        for damp in [0.5, 0.8, 1.0] {
                            let p = ModalParams {
                                mode,
                                damp,
                                bright,
                                ..Default::default()
                            };
                            let law = damp_t60(damp);
                            // A quarter of the ring: past it a high note, its peak
                            // the pluck's whole band, nears the silence rule.
                            let span = (law / 4.0).min(2.0);
                            // From the lift on a bow; else 0.2 s in.
                            let (on, from) = match mode {
                                ResonatorMode::Bowed => (sr / BLOCK_SIZE, 1.1),
                                _ => (0, 0.2),
                            };
                            let len = ((from + span + 0.2) * SR as f32) as usize;
                            let out = match mode {
                                ResonatorMode::Sympathetic => {
                                    play_modal_bare(&p, note, 100, len / BLOCK_SIZE, 0)
                                }
                                _ if on > 0 => {
                                    play_modal_at(&p, note, 100, on, len / BLOCK_SIZE - on)
                                }
                                _ => play_modal_at(&p, note, 100, len / BLOCK_SIZE, 0),
                            };
                            let f0 = note_to_freq(note);
                            let win = |t: f32| {
                                let i = (t * SR as f32) as usize;
                                &out[i..i + sr / 10]
                            };
                            let (a, b) = (partial(win(from), f0), partial(win(from + span), f0));
                            let fall = 20.0 * (a / b).log10();
                            let t60 = 60.0 * span / fall as f32;
                            let label = format!("{mode:?} {note} BRIGHT {bright} DAMP {damp}");
                            if !(fall > 0.0 && (t60 / law - 1.0).abs() < 0.1) {
                                let heard = out.iter().rposition(|&x| x != 0.0).unwrap_or(0);
                                bad.push(format!(
                                    "{label}: T60 {t60:.2} s, law {law:.2}; heard to {:.2} s",
                                    heard as f32 / SR as f32
                                ));
                            }
                            let (ra, rb) = (common::rms(win(from)), common::rms(win(from + span)));
                            if rb > ra {
                                bad.push(format!("{label}: grew {ra} → {rb}"));
                            }
                        }
                    }
                }
                assert!(bad.is_empty(), "{}", bad.join("\n"));
            });
        }
    });
}

/// ADR 0056: POS runs the pluck or strike from the end (β 0, where POS
/// 0 always was) to the middle (0.5). A pluck at β and at 1 − β is the
/// same, so POS 0 and 1 once rendered bit for bit alike. The 2nd partial
/// over the 1st falls from POS 0 to 0.5 to 1, to a null at the middle:
/// `cos πβ / cos πβ/2` on a pluck (`string::comb`), `cos² πβ` on a
/// strike (Rings' weights). A strike's weights are exact, so it falls at
/// every 1/8; a pluck's partials carry its noise's, a dB or two each
/// (the loop's period is not the line's), so its every step is
/// `string::comb`'s test.
#[test]
fn pos_runs_from_the_end_to_the_middle() {
    let sr = SR as usize;
    for mode in [
        ResonatorMode::String,
        ResonatorMode::Sympathetic,
        ResonatorMode::Modal,
    ] {
        let bank = mode == ResonatorMode::Modal;
        for note in [48u8, 60] {
            let f0 = note_to_freq(note);
            // The 2nd partial over the 1st, dB.
            let at = |pos: f32| {
                let p = ModalParams {
                    mode,
                    pos,
                    damp: 0.8,
                    // The bank's tanh linear; its modes harmonic, STRUCTURE's plateau.
                    bright: if bank { 0.3 } else { 1.0 },
                    structure: if bank { 0.27 } else { 0.0 },
                    body: 0.0,
                    ..Default::default()
                };
                let (vel, blocks) = (if bank { 30 } else { 100 }, sr / 2 / BLOCK_SIZE);
                let out = match mode {
                    ResonatorMode::Sympathetic => play_modal_bare(&p, note, vel, blocks, 0),
                    _ => play_modal_at(&p, note, vel, blocks, 0),
                };
                let s = &out[sr / 20..sr / 20 + sr / 5];
                20.0 * (partial(s, 2.0 * f0) / partial(s, f0)).log10()
            };
            let steps: Vec<f64> = (0..=8).map(|k| at(k as f32 / 8.0)).collect();
            let label = format!("{mode:?} {note}: {steps:.1?}");
            let (lo, mid, hi) = (steps[0], steps[4], steps[8]);
            assert!(lo > mid && mid > hi, "end, quarter, middle: {label}");
            assert!(hi < lo - 6.0, "the middle nulls the 2nd: {label}");
            if bank {
                for w in steps.windows(2) {
                    assert!(w[1] < w[0], "every step: {label}");
                }
            }
        }
    }
}

/// `out`'s mean over the whole periods of `hz` in the 0.1 s from `t` s,
/// the fractional ends weighted: a wave's own mean, no window edge's.
fn period_mean(out: &[f32], hz: f32, t: f64) -> f64 {
    let per = SR as f64 / hz as f64;
    let len = (0.1 * SR as f64 / per).ceil() * per;
    let a = t * SR as f64;
    let b = a + len;
    let (ia, ib) = (a as usize, b as usize);
    let sum: f64 = (ia..=ib)
        .map(|i| {
            let w = if i == ia {
                1.0 - (a - ia as f64)
            } else if i == ib {
                b - ib as f64
            } else {
                1.0
            };
            out[i] as f64 * w
        })
        .sum();
    sum / len
}

/// private #248: a held bow does not drift below 10 Hz. Its attack settles the
/// string's static deflection at the loop's rate (12 periods); once
/// settled, from 1 s, every 0.1 s of the engine's output, over whole
/// periods, holds a mean at least 45 dB under its RMS (the one-loop bow's
/// worst, −49.2 dB at C6, ADR 0064), G1 to C7, at
/// SPEED and BRIGHT's corners. Measured over a window that cuts a
/// period, a bow's pulse wave reads as a −30 dB drift that isn't there.
#[test]
fn a_settled_bow_does_not_drift() {
    let sr = SR as usize;
    let mut worst = (f64::NEG_INFINITY, String::new());
    for note in [31u8, 36, 48, 60, 72, 84, 96] {
        for (speed, bright) in [(0.5, 0.3), (0.1, 0.0), (1.0, 0.0), (1.0, 1.0)] {
            let p = ModalParams {
                mode: ResonatorMode::Bowed,
                speed,
                bright,
                ..Default::default()
            };
            let out = play_modal_at(&p, note, 100, 3 * sr / BLOCK_SIZE, 0);
            let f0 = note_to_freq(note);
            let rms = common::rms(&out[sr..2 * sr]) as f64;
            for k in 0..15 {
                let m = period_mean(&out, f0, 1.0 + 0.1 * k as f64).abs();
                let db = 20.0 * (m / rms).log10();
                if db > worst.0 {
                    worst = (db, format!("{note} SPEED {speed} BRIGHT {bright}"));
                }
            }
        }
    }
    println!("worst: {:.1} dB at {}", worst.0, worst.1);
    assert!(worst.0 < -45.0, "{:.1} dB at {}", worst.0, worst.1);
}

/// UAT (2026-09-30): a released string rings on, as Rings'
/// does. STRING and SYMP at C3, released 0.3 s in: the fundamental's T60
/// from 0.1 s after the note-off is the held note's over the same span
/// within 10 %, and the 100 ms after the note-off are within 1 dB of the
/// held note's.
#[test]
fn a_released_string_rings_on_damp() {
    let sr = SR as usize;
    let (on, off) = (sr * 3 / 10 / BLOCK_SIZE, 3 * sr / BLOCK_SIZE);
    let cut = on * BLOCK_SIZE;
    let f0 = note_to_freq(48);
    for mode in [ResonatorMode::String, ResonatorMode::Sympathetic] {
        for damp in [0.5, ModalParams::default().damp] {
            let p = ModalParams {
                mode,
                damp,
                ..Default::default()
            };
            let held = play_modal(&p, 48, on + off, 0);
            let released = play_modal(&p, 48, on, off);
            // A quarter of the ring, at most a second.
            let span = (damp_t60(damp) / 4.0).min(1.0);
            let t60 = |out: &[f32]| {
                let at = |t: usize| partial(&out[t..t + sr / 10], f0);
                let a = cut + sr / 10;
                let b = a + (span * SR as f32) as usize;
                60.0 * span as f64 / (20.0 * (at(a) / at(b)).log10())
            };
            let (h, r) = (t60(&held), t60(&released));
            assert!(
                (r / h - 1.0).abs() < 0.1,
                "{mode:?} DAMP {damp}: released T60 {r:.2} s, held {h:.2} s"
            );
            let after = |out: &[f32]| common::rms(&out[cut..cut + sr / 10]);
            let drop = 20.0 * (after(&held) / after(&released)).log10();
            assert!(drop < 1.0, "{mode:?} DAMP {damp}: {drop:.2} dB down");
        }
    }
}

/// A note is freed only once it is 60 dB under its own peak: STRING C5 at
/// DAMP 1, released at once, still sounds 5 s on, and when it frees its
/// last blocks are under a thousandth of its peak.
#[test]
fn an_undamped_c5_frees_60_db_under_its_peak() {
    let p = ModalParams {
        mode: ResonatorMode::String,
        damp: 1.0,
        ..Default::default()
    };
    let mut pool = chimera_core::dsp::modal::SymPool::boxed();
    let mut e = Box::new(ModalEngine::new_in(&mut pool, p.mode));
    e.note_on(72, 100, &p, SR, &mut pool);
    e.note_off(&mut pool);
    let mut out = Vec::new();
    let mut block = [0.0; BLOCK_SIZE];
    while e.is_active() && out.len() < 120 * SR as usize {
        e.render(&mut block, &p, SR, &mut pool);
        out.extend_from_slice(&block);
    }
    let len = out.len() as f32 / SR as f32;
    assert!(len > 5.0, "freed at {len:.2} s");
    let peak = common::peak(&out);
    let last = common::peak(&out[out.len() - 11 * BLOCK_SIZE..]);
    assert!(last <= peak * 1e-3, "freed at {last} of a {peak} peak");
}

/// UAT (2026-09-30): a re-strike adds to what rings, as a
/// re-plucked string does, and clears nothing. C3 struck at v127, rung
/// 0.3 s (released on the strings, held on the bow), then struck again:
/// softly (v1) on the plucked and struck models, at v100 on a held bow.
/// The 0.1 s after the re-strike are within 1 dB of the note left alone.
#[test]
fn a_restrike_adds_to_the_ring() {
    let sr = SR as usize;
    let at = sr * 3 / 10 / BLOCK_SIZE;
    for mode in MODES {
        let p = ModalParams {
            mode,
            ..Default::default()
        };
        let bowed = mode == ResonatorMode::Bowed;
        let run = |restrike: bool| {
            let mut pool = chimera_core::dsp::modal::SymPool::boxed();
            let mut e = Box::new(ModalEngine::new_in(&mut pool, mode));
            e.note_on(48, if bowed { 100 } else { 127 }, &p, SR, &mut pool);
            if !bowed {
                e.note_off(&mut pool);
            }
            let mut out = Vec::new();
            let mut block = [0.0; BLOCK_SIZE];
            for b in 0..at + sr / 10 / BLOCK_SIZE {
                if b == at && restrike {
                    e.note_on(48, if bowed { 100 } else { 1 }, &p, SR, &mut pool);
                }
                e.render(&mut block, &p, SR, &mut pool);
                out.extend_from_slice(&block);
            }
            common::rms(&out[at * BLOCK_SIZE..])
        };
        let db = 20.0 * (run(true) / run(false)).log10();
        assert!(db.abs() < 1.0, "{mode:?}: {db:.2} dB");
    }
}

/// A resting halo follows a small pitch change where it is: after a chord
/// glide took a string round the fold to the octave above, a 0.1 %
/// PITCH move moves every string 0.1 %, not an octave down; a fifth down
/// takes every string whose line fits down a fifth.
#[test]
fn a_resting_halo_keeps_its_octave_under_a_pitch_move() {
    use chimera_core::dsp::modal::{CHORD_COUNT, SymPool};
    let at = |k: usize| (k as f32 + 0.5) / CHORD_COUNT as f32;
    for note in [24u8, 31] {
        for (from, to) in [(0, 1), (4, 5), (5, 6)] {
            let mut p = ModalParams {
                mode: ResonatorMode::Sympathetic,
                structure: at(from),
                ..Default::default()
            };
            let mut pool = SymPool::boxed();
            let mut e = Box::new(ModalEngine::new_in(&mut pool, p.mode));
            e.note_on(note, 100, &p, SR, &mut pool);
            let mut block = [0.0; BLOCK_SIZE];
            e.render(&mut block, &p, SR, &mut pool);
            p.structure = at(to);
            for _ in 0..2 * SR as usize / BLOCK_SIZE {
                e.render(&mut block, &p, SR, &mut pool);
            }
            // Then a fifth down, where every line still fits: it follows.
            for pitch in [1.001, 1.001 / 1.5] {
                let before = e.halo_periods(&pool).unwrap();
                let was = if pitch > 1.0 { 1.0 } else { 1.001 };
                e.set_pitch(pitch);
                e.render(&mut block, &p, SR, &mut pool);
                let after = e.halo_periods(&pool).unwrap();
                for s in 0..7 {
                    let r = after[s] / before[s] * pitch / was;
                    let fits = before[s] * was / pitch < 980.0;
                    assert!(
                        !fits || (r - 1.0).abs() < 1e-3,
                        "note {note}, chord {from} to {to}, string {s}, pitch {pitch}: × {r}"
                    );
                }
            }
        }
    }
}

/// The lock correction follows a live FORCE or SPEED: at INIT, v100, a
/// knob moved half a second in plays, a second later, within 1 cent of
/// the same note started at the new value.
#[test]
fn a_live_force_or_speed_keeps_the_bow_in_tune() {
    use chimera_core::dsp::modal::SymPool;
    let base = ModalParams {
        mode: ResonatorMode::Bowed,
        ..Default::default()
    };
    let sr = SR as usize;
    let cases = [
        (96u8, "SPEED", 0.5, 0.1),
        (96, "FORCE", 0.5, 0.25),
        (92, "SPEED", 0.5, 0.1),
        (84, "FORCE", 1.0, 0.5),
    ];
    let with = |knob: &str, v: f32| {
        let mut p = base;
        match knob {
            "FORCE" => p.force = v,
            _ => p.speed = v,
        }
        p
    };
    let pitch = |note: u8, first: ModalParams, then: ModalParams| {
        let mut pool = SymPool::boxed();
        let mut e = Box::new(ModalEngine::new_in(&mut pool, base.mode));
        e.note_on(note, 100, &first, SR, &mut pool);
        let mut out = Vec::new();
        let mut block = [0.0; BLOCK_SIZE];
        for b in 0..5 * sr / 2 / BLOCK_SIZE {
            let p = if b < sr / 2 / BLOCK_SIZE {
                &first
            } else {
                &then
            };
            e.render(&mut block, p, SR, &mut pool);
            out.extend_from_slice(&block);
        }
        let f0 = note_to_freq(note);
        cents(fundamental_hz(&out[3 * sr / 2..5 * sr / 2], f0 as f64), f0)
    };
    for (note, knob, from, to) in cases {
        let (a, b) = (with(knob, from), with(knob, to));
        let (live, fresh) = (pitch(note, a, b), pitch(note, b, b));
        assert!(
            (live - fresh).abs() < 1.0,
            "{note} {knob} {from} to {to}: live {live:+.1} c, from note-on {fresh:+.1} c"
        );
    }
}

/// ADR 0064's tuning scope: G1 to C7 (every third note, every note from
/// C6) within `BOW_CENTS` at velocity 20, 100 and 127 for FORCE 0.1 at
/// SPEED 0.1, 0.5 and 1, and FORCE 0.5 at SPEED 0.5 and 1. Outside it a
/// heavy or slow bow runs off: FORCE 1 up to 35 cents from F3 up, SPEED
/// 0.1 at FORCE 0.5 up to 21 cents from G4 up.
#[test]
fn the_bow_is_in_tune_within_its_scope() {
    let sr = SR as usize;
    let notes: Vec<u8> = (31..84).step_by(3).chain(84..=96).collect();
    std::thread::scope(|scope| {
        let runs: Vec<_> = [20u8, 100, 127]
            .into_iter()
            .map(|vel| {
                let notes = &notes;
                scope.spawn(move || {
                    let mut bad = Vec::new();
                    for (force, speed) in
                        [(0.1, 0.1), (0.1, 0.5), (0.1, 1.0), (0.5, 0.5), (0.5, 1.0)]
                    {
                        let p = ModalParams {
                            mode: ResonatorMode::Bowed,
                            force,
                            speed,
                            ..Default::default()
                        };
                        for &n in notes {
                            let out = play_modal_at(&p, n, vel, 3 * sr / 2 / BLOCK_SIZE, 0);
                            let f0 = note_to_freq(n);
                            let c = cents(fundamental_hz(&out[sr / 2..3 * sr / 2], f0 as f64), f0);
                            if c.abs() >= BOW_CENTS {
                                bad.push(format!("{n} v{vel} F{force} S{speed}: {c:+.1}"));
                            }
                        }
                    }
                    bad
                })
            })
            .collect();
        let bad: Vec<_> = runs.into_iter().flat_map(|h| h.join().unwrap()).collect();
        assert!(bad.is_empty(), "{bad:?}");
    });
}
