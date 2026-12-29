// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// The bench: a soft key on Bowed at the defaults bowed nothing. The
/// force follows velocity from half FORCE, so velocity 20 sounds and
/// holds for 2 s. At INIT's POS 0, the bow at the bridge, a light bow may
/// play a surface sound, as a real one does: only its level is held. On a
/// v1 patch's bow it plays its note.
#[test]
fn a_soft_bowed_note_sounds() {
    let p = ModalParams {
        mode: ResonatorMode::Bowed,
        ..Default::default()
    };
    let out = play_modal_at(&p, 48, 20, 2 * SR as usize / BLOCK_SIZE, 0);
    let sr = SR as usize;
    let held = common::rms(&out[sr..2 * sr]);
    assert!(held > 1e-2, "seconds 1–2: rms {held}");
    let last = common::peak(&out[out.len() - BLOCK_SIZE..]);
    assert!(last > 1e-3, "last block: peak {last}");
    // A v1 patch's bow, soft: as loud, and at its note.
    let out = play_modal_at(&v1_bowed(), 48, 20, 2 * SR as usize / BLOCK_SIZE, 0);
    let s = &out[sr..2 * sr];
    let v1 = common::rms(s);
    assert!(v1 > 1e-2, "v1, seconds 1–2: rms {v1}");
    let f0 = note_to_freq(48);
    let c = cents(fundamental_hz(s, f0 as f64), f0);
    assert!(c.abs() < BOW_CENTS, "v1: {c:+.2} cents");
    assert!(octave_clear(s, f0), "v1: an octave low");
}

/// Bowed's DAMP is the ring after the lift: the held bow is the same bit
/// for bit; released, it falls about 30 dB in half DAMP's T60.
#[test]
fn bowed_damp_is_the_ring_after_the_lift() {
    let second = SR as usize / BLOCK_SIZE;
    let at = |damp: f32| {
        let p = ModalParams {
            mode: ResonatorMode::Bowed,
            damp,
            ..Default::default()
        };
        play_modal_at(&p, 48, 100, second, 2 * second)
    };
    let (a, b) = (at(0.3), at(0.6));
    let held = SR as usize;
    assert!(
        a[..held]
            .iter()
            .zip(&b[..held])
            .all(|(x, y)| x.to_bits() == y.to_bits()),
        "DAMP moved the held bow"
    );
    // DAMP's law (`params::t60`): 0.30 s and 1.82 s.
    let t60 = |damp: f32| 0.05 * 400f32.powf(damp);
    for (damp, out) in [(0.3, &a), (0.6, &b)] {
        let fall = db_at(out, 1.05) - db_at(out, 1.05 + t60(damp) / 2.0);
        assert!((fall - 30.0).abs() < 6.0, "DAMP {damp}: {fall} dB");
    }
}

/// FORCE and SPEED are read every block and eased: turned on a held bow,
/// the sound moves within 8 blocks (the loop's delay is about 6 at C3),
/// and without a click: no sample steps further than the bow's own corner
/// does, held from note-on at either setting.
#[test]
fn force_and_speed_move_a_held_bow() {
    use chimera_core::dsp::modal::SymPool;
    let second = SR as usize / BLOCK_SIZE;
    let turn = second / 2;
    let base = ModalParams {
        mode: ResonatorMode::Bowed,
        ..Default::default()
    };
    let play_from = |first: &ModalParams, late: &ModalParams| {
        let mut pool = SymPool::boxed();
        let mut e = Box::new(ModalEngine::new_in(&mut pool, base.mode));
        e.note_on(48, 100, first, SR, &mut pool);
        let mut out = Vec::new();
        let mut block = [0.0; BLOCK_SIZE];
        for b in 0..second {
            e.render(
                &mut block,
                if b < turn { first } else { late },
                SR,
                &mut pool,
            );
            out.extend_from_slice(&block);
        }
        out
    };
    let play = |late: &ModalParams| play_from(&base, late);
    let step = common::step;
    let still = play(&base);
    let (at, few) = (turn * BLOCK_SIZE, (turn + 8) * BLOCK_SIZE);
    for (label, late) in [
        ("FORCE", ModalParams { force: 1.0, ..base }),
        ("SPEED", ModalParams { speed: 1.0, ..base }),
    ] {
        let moved = play(&late);
        assert!(
            still[..at]
                .iter()
                .zip(&moved[..at])
                .all(|(a, b)| a.to_bits() == b.to_bits()),
            "{label}: moved before the turn"
        );
        let d = rms_diff(&still[at..few], &moved[at..few]);
        assert!(d > 1e-3, "{label}: unheard within 8 blocks ({d})");
        let steady = play_from(&late, &late);
        let corner = step(&still[at..]).max(step(&steady[at..]));
        let turned = step(&moved[at - BLOCK_SIZE..]);
        assert!(
            turned <= corner * 1.05,
            "{label}: steps {turned}, the bow's corner {corner}"
        );
    }
}

/// The v1 Bowed patch's macros (`translate_v1`): the bow an eighth of the
/// string from the bridge, a moderately lossy bridge.
fn v1_bowed() -> ModalParams {
    ModalParams {
        mode: ResonatorMode::Bowed,
        force: 0.5,
        speed: 0.5,
        pos: 0.15,
        bright: 0.5,
        damp: damp_for(0.5),
        ..Default::default()
    }
}

/// Seconds 0.5 to 1.5.
fn steady(out: &[f32]) -> &[f32] {
    &out[SR as usize / 2..SR as usize * 3 / 2]
}

/// private #240: G1 to C7 within `BOW_CENTS` of its note, not an octave low; at
/// G1 and C3 partials 2 to 4 on multiples of it.
#[test]
fn bowed_is_in_tune() {
    let blocks = 2 * SR as usize / BLOCK_SIZE;
    std::thread::scope(|scope| {
        for notes in [31..=52, 53..=74, 75..=96] {
            scope.spawn(move || {
                for n in notes {
                    let out = play_modal_at(&v1_bowed(), n, 100, blocks, 0);
                    let s = steady(&out);
                    let f0 = note_to_freq(n);
                    let f1 = fundamental_hz(s, f0 as f64);
                    let c = cents(f1, f0);
                    assert!(c.abs() < BOW_CENTS, "note {n}: {c:+.2} cents");
                    assert!(octave_clear(s, f0), "note {n}: an octave low");
                    if matches!(n, 31 | 48) {
                        for k in 2..=4 {
                            let h = k as f64 * f1;
                            let off = 1200.0 * (fundamental_hz(s, h) / h).log2();
                            assert!(off.abs() < 5.0, "note {n} h{k}: {off:+.2} cents");
                        }
                    }
                }
            });
        }
    });
}

/// POS moves the bow, and the tone, not the pitch. At POS 1 the bow point
/// nulls the 3rd harmonic: 10 dB under POS 0.15's.
#[test]
fn bowed_pos_moves_the_tone_not_the_pitch() {
    let blocks = 3 * SR as usize / BLOCK_SIZE / 2;
    for note in [31, 48, 84] {
        let f0 = note_to_freq(note);
        for bright in [0.0, 1.0] {
            let at = |pos: f32| {
                let p = ModalParams {
                    pos,
                    bright,
                    ..v1_bowed()
                };
                play_modal_at(&p, note, 100, blocks, 0)
            };
            for pos in [0.0, 0.15, 0.5, 1.0] {
                let out = at(pos);
                let s = steady(&out);
                let c = cents(fundamental_hz(s, f0 as f64), f0);
                assert!(
                    c.abs() < BOW_CENTS,
                    "{note} POS {pos} BRIGHT {bright}: {c:+.2} cents"
                );
                assert!(
                    octave_clear(s, f0),
                    "{note} POS {pos} BRIGHT {bright}: an octave low"
                );
            }
            if note == 48 {
                let h3 = |pos| {
                    let out = at(pos);
                    let s = steady(&out);
                    goertzel(s, 3.0 * f0, SR) / goertzel(s, f0, SR)
                };
                let db = 20.0 * (h3(1.0) / h3(0.15)).log10();
                assert!(
                    db <= -10.0,
                    "BRIGHT {bright}: 3rd harmonic {db:+.1} dB at POS 1"
                );
            }
        }
    }
}

/// BRIGHT is the output's low-pass on both taps, the loop's fixed at
/// INIT's: 0 against 1 takes 3 dB or more off harmonics 8 to 24, and
/// moves the fundamental under 2 cents. In the loop it sharpened the
/// stick-slip's corner, and BRIGHT 0 read 4.5 dB brighter.
#[test]
fn bowed_bright_is_heard() {
    let blocks = 3 * SR as usize / BLOCK_SIZE / 2;
    let f0 = note_to_freq(48);
    let at = |bright: f32| {
        let p = ModalParams {
            bright,
            ..v1_bowed()
        };
        play_modal_at(&p, 48, 100, blocks, 0)
    };
    let (dark, bright) = (at(0.0), at(1.0));
    let (dark, bright) = (steady(&dark), steady(&bright));
    let upper = |s: &[f32]| {
        (8..=24)
            .map(|k| goertzel(s, k as f32 * f0, SR).powi(2))
            .sum::<f32>()
    };
    let db = 10.0 * (upper(dark) / upper(bright)).log10();
    eprintln!("BRIGHT 0 against 1: harmonics 8–24 {db:+.2} dB");
    assert!(db <= -3.0, "harmonics 8–24: {db:+.2} dB");
    let (fd, fb) = (
        fundamental_hz(dark, f0 as f64),
        fundamental_hz(bright, f0 as f64),
    );
    let moved = 1200.0 * (fd / fb).log2();
    assert!(moved.abs() < 2.0, "the fundamental moves {moved:+.2} cents");
}

/// A square LFO swings POS end to end: the split glides a whole sample
/// one block in `BOW_SLEW` (8), so no sample steps further than the bow's
/// own corner does held at either end, and the pitch holds (a split that
/// jumps is caught there, +25 cents at G1).
#[test]
fn a_bowed_pos_sweep_does_not_click() {
    let second = SR as usize / BLOCK_SIZE;
    let addr = ParamAddr::new(BlockRef::Modal, ModalParams::POS);
    for note in [31, 96] {
        for force in [0.5, 1.0] {
            let mut p = ParamSnapshot::for_engine(EngineType::Modal);
            *p.modal_mut().expect("a MODAL Sound") = ModalParams {
                force,
                ..v1_bowed()
            };
            p.lfos[0].rate = 2.0;
            p.lfos[0].shape = chimera_core::dsp::lfo::LfoShape::Square as u8;
            let routed = play_voice_at(note, &p, &routes(addr, 127), 2 * second, &[]);
            let held = [0.0, 1.0].map(|pos| {
                let mut h = p.clone();
                h.modal_mut().expect("a MODAL Sound").pos = pos;
                play_voice_at(note, &h, &ModState::new(), 2 * second, &[])
            });
            let label = format!("{note} FORCE {force}");
            let d = rms_diff(&routed, &held[0]);
            assert!(d > 1e-3, "{label}: the route changes nothing ({d})");
            let (k, corner) = (
                common::step(&routed),
                common::step(&held[0]).max(common::step(&held[1])),
            );
            assert!(
                k <= 1.05 * corner,
                "{label}: steps {k}, the bow's corner {corner}"
            );
            let f0 = note_to_freq(note);
            let c = cents(fundamental_hz(steady(&routed), f0 as f64), f0);
            assert!(c.abs() < BOW_CENTS, "{label}: {c:+.2} cents");
        }
    }
}

/// FORCE, SPEED, BRIGHT and POS at their ends, G1 to the top note, 12 s:
/// bounded, no growth, no DC; with FORCE and SPEED at 1, released at
/// DAMP's ends, bounded; each sounding corner at G1 and C7 at its note.
#[test]
fn bowed_is_stable_and_in_tune_at_every_corner() {
    let sr = SR as usize;
    let blocks = 12 * sr / BLOCK_SIZE;
    std::thread::scope(|scope| {
        for note in [31, 96, 127] {
            scope.spawn(move || {
                for corner in 0..16 {
                    let end = |bit: usize| ((corner >> bit) & 1) as f32;
                    let p = ModalParams {
                        force: end(0),
                        speed: end(1),
                        bright: end(2),
                        pos: end(3),
                        ..v1_bowed()
                    };
                    let label =
                        format!("{note} F{} S{} B{} P{}", p.force, p.speed, p.bright, p.pos);
                    let out = play_modal(&p, note, blocks, 0);
                    assert_stable_at(&out, note_to_freq(note), 4.0, BOW_MARGIN, &label);
                    if p.force > 0.0 && p.speed > 0.0 && note != 127 {
                        let last = &out[out.len() - sr..];
                        assert!(common::rms(last) > 1e-3, "{label}: silent");
                        assert!(
                            octave_clear(last, note_to_freq(note)),
                            "{label}: an octave low"
                        );
                    }
                    if p.force == 1.0 && p.speed == 1.0 {
                        for damp in [0.0, 1.0] {
                            let q = ModalParams { damp, ..p };
                            let out = play_modal(&q, note, sr / BLOCK_SIZE, sr / BLOCK_SIZE);
                            assert!(
                                out.iter().all(|x| x.is_finite() && x.abs() <= 4.0),
                                "{label} DAMP {damp}: released, bounded"
                            );
                        }
                    }
                }
            });
        }
    });
}

/// No sub-harmonic at −20 dB: not f0/2 (`octave_clear`), nor f0/3 or 2f0/3
/// (period-tripling); in tune within `BOW_CENTS`, and sounding.
fn bows_clean(s: &[f32], note: u8) -> bool {
    let f0 = note_to_freq(note);
    let g = goertzel(s, f0, SR);
    let thirds = goertzel(s, f0 / 3.0, SR).max(goertzel(s, 2.0 * f0 / 3.0, SR));
    let c = cents(fundamental_hz(s, f0 as f64), f0);
    octave_clear(s, f0) && thirds < 0.1 * g && c.abs() < BOW_CENTS && common::rms(s) > 1e-3
}

/// C7's slow, heavy bow, SPEED 0.1 at FORCE 1 or velocity 127: it runs 6
/// to 37 cents sharp, the stick-slip's own, beyond `unlocked`'s reach
/// (ADR 0064).
fn slow_heavy_top(note: u8, vel: u8, force: f32, speed: f32) -> bool {
    note == 96 && speed == 0.1 && (force >= 1.0 || vel == 127)
}

/// The bow is robust across the instrument, not only at the tested
/// points. Seven notes, G1 to C7 × velocity 20 and 127 × FORCE 0.1, 0.5,
/// 1 × SPEED 0.1, 0.5, 1 × POS 0 to 1 by quarters, 3 s held, clean over
/// 0.5–1.5 s and 2–3 s in every case but `slow_heavy_top`; and at INIT's
/// POS, FORCE and SPEED, velocity 20, 64 and 127, in every case.
#[test]
fn bowed_plays_clean_across_the_instrument() {
    let sr = SR as usize;
    let blocks = 3 * sr / BLOCK_SIZE;
    let notes = [31, 36, 48, 60, 72, 84, 96];
    let clean = |p: &ModalParams, note: u8, vel: u8| {
        let out = play_modal_at(p, note, vel, blocks, 0);
        bows_clean(&out[sr / 2..sr * 3 / 2], note) && bows_clean(&out[2 * sr..3 * sr], note)
    };
    let (grid, defaults) = std::thread::scope(|scope| {
        let grid: Vec<_> = notes
            .iter()
            .map(|&note| {
                scope.spawn(move || {
                    let mut fails = Vec::new();
                    let mut n = 0;
                    for vel in [20, 127] {
                        for force in [0.1, 0.5, 1.0] {
                            for speed in [0.1, 0.5, 1.0] {
                                if slow_heavy_top(note, vel, force, speed) {
                                    continue;
                                }
                                for pos in [0.0, 0.25, 0.5, 0.75, 1.0] {
                                    let p = ModalParams {
                                        force,
                                        speed,
                                        pos,
                                        ..v1_bowed()
                                    };
                                    n += 1;
                                    if !clean(&p, note, vel) {
                                        fails.push(format!(
                                            "{note} v{vel} F{force} S{speed} P{pos}"
                                        ));
                                    }
                                }
                            }
                        }
                    }
                    (n, fails)
                })
            })
            .collect();
        let defaults: Vec<_> = notes
            .iter()
            .map(|&note| {
                scope.spawn(move || {
                    let p = ModalParams {
                        mode: ResonatorMode::Bowed,
                        ..Default::default()
                    };
                    [20, 64, 127]
                        .into_iter()
                        .filter(|&vel| !clean(&p, note, vel))
                        .map(|vel| format!("INIT {note} v{vel}"))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        (
            grid.into_iter()
                .map(|h| h.join().unwrap())
                .collect::<Vec<_>>(),
            defaults
                .into_iter()
                .flat_map(|h| h.join().unwrap())
                .collect::<Vec<_>>(),
        )
    });
    let n: usize = grid.iter().map(|g| g.0).sum();
    let fails: Vec<_> = grid.into_iter().flat_map(|g| g.1).collect();
    assert!(fails.is_empty(), "{} of {n}: {fails:?}", fails.len());
    assert!(defaults.is_empty(), "the defaults: {defaults:?}");
}

/// FORCE and SPEED move the bow's tone, not only its level, at the v1
/// bow and INIT's POS, G1, C3 and C6, each at 0.25 against 1: the
/// harmonics' shares of the spectrum (summed |Δ| over 1 to 24) move
/// `FORCE_SHAPE` and `SPEED_SHAPE` or more, and FORCE, which sets the
/// friction's slope, moves harmonics 8 to 24 against the fundamental
/// `FORCE_DB` or more. Measured: FORCE's shares 0.030 at G1 to 0.25 at C3,
/// its harmonics 0.8 dB at G1, 2.3 at C3, 4.4 at C6; SPEED's shares 0.014
/// at G1 to 0.36 at C3.
#[test]
fn force_and_speed_move_the_bows_tone() {
    let sr = SR as usize;
    let mut worst = [(f32::MAX, String::new()), (f32::MAX, String::new())];
    let mut brighter = (f32::MAX, String::new());
    for note in [31, 48, 84] {
        let f0 = note_to_freq(note);
        for pos in [0.15, 0.0] {
            for (i, knob) in ["FORCE", "SPEED"].into_iter().enumerate() {
                let h = |v: f32| {
                    let mut p = ModalParams { pos, ..v1_bowed() };
                    match knob {
                        "FORCE" => p.force = v,
                        _ => p.speed = v,
                    }
                    let out = play_modal_at(&p, note, 100, 2 * sr / BLOCK_SIZE, 0);
                    (1..=24)
                        .map(|k| goertzel(&out[sr..2 * sr], k as f32 * f0, SR))
                        .collect::<Vec<_>>()
                };
                let (a, b) = (h(0.25), h(1.0));
                let share = |h: &[f32]| {
                    let sum: f32 = h.iter().sum();
                    h.iter().map(|x| x / sum).collect::<Vec<_>>()
                };
                let d: f32 = share(&a)
                    .iter()
                    .zip(share(&b))
                    .map(|(x, y)| (x - y).abs())
                    .sum();
                let label = format!("{knob} at {note} POS {pos}");
                if d < worst[i].0 {
                    worst[i] = (d, label.clone());
                }
                if knob == "FORCE" {
                    let upper =
                        |h: &[f32]| h[7..].iter().map(|x| x * x).sum::<f32>() / (h[0] * h[0]);
                    let db = (10.0 * (upper(&b) / upper(&a)).log10()).abs();
                    if db < brighter.0 {
                        brighter = (db, label);
                    }
                }
            }
        }
    }
    println!(
        "least: FORCE {:.4} ({}), SPEED {:.4} ({}); FORCE's harmonics {:.1} dB ({})",
        worst[0].0, worst[0].1, worst[1].0, worst[1].1, brighter.0, brighter.1
    );
    for ((d, label), floor) in worst.iter().zip([FORCE_SHAPE, SPEED_SHAPE]) {
        assert!(*d >= floor, "{label}: the shape moves {d:.4}");
    }
    assert!(
        brighter.0 >= FORCE_DB,
        "{}: FORCE moves harmonics 8–24 {:.1} dB",
        brighter.1,
        brighter.0
    );
}

/// `force_and_speed_move_the_bows_tone`'s floors, under its least.
const FORCE_SHAPE: f32 = 0.025;
const SPEED_SHAPE: f32 = 0.012;
const FORCE_DB: f32 = 0.6;

/// DAMP is the ring after the lift at every note: at C4 and C6 DAMP 1's
/// tail, 0.3–0.6 s after note-off, is 10 dB or more above DAMP 0.5's. The
/// lifted bow's gain rises to DAMP's past the bowed loss.
#[test]
fn bowed_damp_rings_at_every_note() {
    let (sr, second) = (SR as usize, SR as usize / BLOCK_SIZE);
    for note in [60, 84] {
        let tail = |damp: f32| {
            let p = ModalParams { damp, ..v1_bowed() };
            let out = play_modal_at(&p, note, 100, second, second);
            common::rms(&out[sr + sr * 3 / 10..sr + sr * 6 / 10])
        };
        let db = 20.0 * (tail(1.0) / tail(0.5)).log10();
        assert!(db >= 10.0, "{note}: DAMP 1 over 0.5, {db:+.1} dB");
    }
}

/// A note-off before the first block, or after exactly one, lifts the bow
/// for good: the note goes silent and frees its voice within the ring
/// (DAMP 0.5 s). A second note-off, at once or mid-ring, changes nothing,
/// and a retrigger, freed or mid-ring, bows again. A pending first-block
/// settle once re-armed a lifted bow, which played on forever.
#[test]
fn a_bow_lifted_before_it_plays_stays_lifted() {
    use chimera_core::dsp::modal::SymPool;
    let second = SR as usize / BLOCK_SIZE;
    let p = v1_bowed();
    let mut block = [0.0; BLOCK_SIZE];
    // `held` blocks, note-off, then 3 s, a second note-off at `again`.
    let lifted = |note: u8, held: usize, again: Option<usize>| {
        let mut pool = SymPool::boxed();
        let mut e = Box::new(ModalEngine::new_in(&mut pool, p.mode));
        let mut block = [0.0; BLOCK_SIZE];
        e.note_on(note, 100, &p, SR, &mut pool);
        for _ in 0..held {
            e.render(&mut block, &p, SR, &mut pool);
        }
        e.note_off(&mut pool);
        let mut out = Vec::new();
        for b in 0..3 * second {
            if again == Some(b) {
                e.note_off(&mut pool);
            }
            e.render(&mut block, &p, SR, &mut pool);
            out.extend_from_slice(&block);
        }
        let last = common::rms(&out[out.len() - SR as usize..]);
        assert!(
            last < 1e-4,
            "{note} held {held}, again {again:?}: rms {last} at 2–3 s"
        );
        assert!(
            !e.is_active(),
            "{note} held {held}, again {again:?}: never freed"
        );
        (e, pool)
    };
    for held in [0, 1] {
        for note in [48, 84] {
            lifted(note, held, None);
            lifted(note, held, Some(0));
            let (mut e, mut pool) = lifted(note, held, Some(second / 5));
            // A retrigger bows again: after the voice is freed, and mid-ring.
            e.note_on(note, 100, &p, SR, &mut pool);
            e.render(&mut block, &p, SR, &mut pool);
            e.note_off(&mut pool);
            for _ in 0..second / 5 {
                e.render(&mut block, &p, SR, &mut pool);
            }
            e.note_on(note, 100, &p, SR, &mut pool);
            let mut ring = Vec::new();
            for _ in 0..second {
                e.render(&mut block, &p, SR, &mut pool);
                ring.extend_from_slice(&block);
            }
            let r = common::rms(&ring[SR as usize / 2..]);
            assert!(r > 1e-2, "{note} held {held}: a retrigger is silent ({r})");
        }
    }
}
