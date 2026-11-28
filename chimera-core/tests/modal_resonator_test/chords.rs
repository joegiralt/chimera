// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Note 48's period, samples.
fn period_of(note: u8) -> f32 {
    SR as f32 / note_to_freq(note)
}

/// UAT (2026-09-30): the halo glides as a Prophet's glide
/// does. SYMP note 48 held on chord 1; at block 100 STRUCTURE crosses to
/// chord 3, string 4 from 9.99 to 13.99 semitones. Its pitch moves one
/// way only, reaches 90 % of the interval 150 to 250 ms on, lands, and
/// nothing clicks.
#[test]
fn chord_change_glides() {
    use chimera_core::dsp::modal::{CHORDS, SymPool, fold};
    let mut p = ModalParams {
        mode: ResonatorMode::Sympathetic,
        structure: 0.1,
        damp: 1.0,
        ..Default::default()
    };
    let mut pool = SymPool::boxed();
    let mut e = Box::new(ModalEngine::new_in(&mut pool, p.mode));
    e.note_on(48, 100, &p, SR, &mut pool);
    let to = CHORDS[3].map(|st| fold(period_of(48) * 2f32.powf(-st / 12.0)));
    let from = fold(period_of(48) * 2f32.powf(-9.99 / 12.0));
    let mut out = Vec::new();
    let mut block = [0.0; BLOCK_SIZE];
    let mut path = Vec::new();
    for i in 0..900 {
        if i == 100 {
            p.structure = 0.3;
        }
        e.render(&mut block, &p, SR, &mut pool);
        out.extend_from_slice(&block);
        if i >= 100 {
            path.push(e.halo_periods(&pool).expect("a halo")[4]);
        }
    }
    assert!(path.windows(2).all(|w| w[1] <= w[0]), "one way");
    let share = |x: f32| (x / from).log2() / (to[4] / from).log2();
    let at90 = path.iter().position(|&x| share(x) >= 0.9).expect("90 %");
    let ms = (at90 * BLOCK_SIZE) as f32 * 1000.0 / SR as f32;
    assert!((150.0..=250.0).contains(&ms), "90 % at {ms} ms");
    let got = e.halo_periods(&pool).expect("a halo");
    for (g, t) in got.iter().zip(&to) {
        assert!((g - t).abs() < 1e-3, "{got:?} vs {to:?}");
    }
    let c = clicks(&out);
    assert!(c.is_empty(), "clicks {:?}", &c[..c.len().min(5)]);
}

/// Low, a halo string's interval folds up an octave in one chord and not
/// the next. Every step from chord to chord, on C1 and G1, moves each
/// string by the table's interval where that fits the line, else the other
/// way round the octave: never the long way round the fold.
#[test]
fn a_chord_glide_never_crosses_an_octave() {
    use chimera_core::dsp::modal::{CHORD_COUNT, CHORDS, SymPool, fold};
    for note in [24u8, 31] {
        for k in 0..CHORD_COUNT - 1 {
            let at = |k: usize| (k as f32 + 0.5) / CHORD_COUNT as f32;
            let mut p = ModalParams {
                mode: ResonatorMode::Sympathetic,
                structure: at(k),
                ..Default::default()
            };
            let mut pool = SymPool::boxed();
            let mut e = Box::new(ModalEngine::new_in(&mut pool, p.mode));
            e.note_on(note, 100, &p, SR, &mut pool);
            let mut block = [0.0; BLOCK_SIZE];
            e.render(&mut block, &p, SR, &mut pool);
            let before = e.halo_periods(&pool).unwrap();
            p.structure = at(k + 1);
            for _ in 0..2 * SR as usize / BLOCK_SIZE {
                e.render(&mut block, &p, SR, &mut pool);
            }
            let after = e.halo_periods(&pool).unwrap();
            for s in 0..7 {
                let moved = 12.0 * (before[s] / after[s]).log2();
                let want = CHORDS[k + 1][s] - CHORDS[k][s];
                let direct = before[s] * 2f32.powf(-want / 12.0);
                let want = if fold(direct) == direct {
                    want
                } else {
                    want - 12.0 * want.signum()
                };
                assert!(
                    (moved - want).abs() < 0.01,
                    "note {note}, chord {k} to {}, string {s}: moved {moved}, table {want}",
                    k + 1
                );
            }
        }
    }
}

/// Review Focus 2: on G1 every chord's halo fits the line. Each string
/// plays its interval folded up by the least octaves that fit (−12 is
/// unison), on a ring sized for its longest chord, and 2 s ring finite
/// and bounded. A clamped line would miss its period.
#[test]
fn every_chord_fits_the_line_at_g1() {
    use chimera_core::dsp::modal::{CHORDS, MAX_STRING_DELAY, SymPool};
    let note_period = period_of(31) as f64;
    for (k, chord) in CHORDS.iter().enumerate() {
        let p = ModalParams {
            mode: ResonatorMode::Sympathetic,
            structure: (k as f32 + 0.5) / 11.0,
            damp: 1.0,
            ..Default::default()
        };
        let mut pool = SymPool::boxed();
        let mut e = Box::new(ModalEngine::new_in(&mut pool, p.mode));
        e.note_on(31, 127, &p, SR, &mut pool);
        let mut block = [0.0; BLOCK_SIZE];
        let mut peak = 0.0_f32;
        for i in 0..2 * SR as usize / BLOCK_SIZE {
            e.render(&mut block, &p, SR, &mut pool);
            assert!(block.iter().all(|x| x.is_finite()), "chord {k}: finite");
            peak = block.iter().fold(peak, |m, x| m.max(x.abs()));
            if i > 0 {
                continue;
            }
            let lines = e.halo_lines(&pool).expect("a halo");
            let periods = e.halo_periods(&pool).expect("a halo");
            let folded = |st: f32| {
                let mut p = note_period * 2f64.powf(-st as f64 / 12.0);
                while (p - 0.5).floor() > (MAX_STRING_DELAY - 2) as f64 {
                    p /= 2.0;
                }
                p
            };
            for (s, (&(_, ring), &st)) in lines.iter().zip(chord).enumerate() {
                // The ring is sized at note-on for the longest line any chord
                // gives this string: no glide grows it.
                let longest = CHORDS
                    .iter()
                    .map(|c| (folded(c[s]) - 0.5).floor() as usize + 2)
                    .max()
                    .unwrap();
                assert_eq!(ring, longest, "chord {k} string {s}");
                let want = folded(st);
                let got = periods[s] as f64;
                assert!(
                    (got - want).abs() < 1e-3,
                    "chord {k} string {s}: {got} vs {want}"
                );
            }
            assert!(
                (periods[0] as f64 - note_period).abs() < 1e-3,
                "−12 is unison"
            );
        }
        assert!(peak <= 2.0, "chord {k}: peak {peak}");
    }
}

/// A chord step on a low note, halo loud: the glide's sharpest kink stays
/// within 2× the held chords' either side. The 20 ms linear glide's
/// re-split each block gave 2.9× here, and ticked in the demo's click
/// check; the 80 ms one-pole's steps, a quarter of its largest, do not.
#[test]
fn a_chord_glide_on_a_low_note_does_not_tick() {
    use chimera_core::dsp::modal::SymPool;
    let at = |k: usize| (k as f32 + 0.5) / 11.0;
    let mut p = ModalParams {
        mode: ResonatorMode::Sympathetic,
        structure: at(0),
        damp: 0.97,
        bright: 0.5,
        couple: 0.5,
        halo: 0.5,
        ..Default::default()
    };
    let mut pool = SymPool::boxed();
    let mut e = Box::new(ModalEngine::new_in(&mut pool, p.mode));
    e.note_on(38, 100, &p, SR, &mut pool);
    let mut out = Vec::new();
    let mut block = [0.0; BLOCK_SIZE];
    for i in 0..210 {
        if i == 150 {
            p.structure = at(5);
        }
        e.render(&mut block, &p, SR, &mut pool);
        out.extend_from_slice(&block);
    }
    let kink = |b: std::ops::Range<usize>| {
        out[b.start * BLOCK_SIZE..b.end * BLOCK_SIZE]
            .windows(3)
            .map(|w| (w[2] - 2.0 * w[1] + w[0]).abs())
            .fold(0.0, f32::max)
    };
    let (glide, held) = (kink(150..166), kink(110..150).max(kink(166..206)));
    assert!(glide <= 2.0 * held, "glide kink {glide}, held {held}");
    assert!(clicks(&out[8 * BLOCK_SIZE..]).is_empty());
}

/// A pitch change mid-note retunes the halo to where a note-on at that
/// pitch puts it.
#[test]
fn a_pitch_change_retunes_the_halo() {
    use chimera_core::dsp::modal::SymPool;
    let p = ModalParams {
        mode: ResonatorMode::Sympathetic,
        ..Default::default()
    };
    let r = 2f32.powf(7.0 / 12.0);
    let halo = |before: bool| {
        let mut pool = SymPool::boxed();
        let mut e = Box::new(ModalEngine::new_in(&mut pool, p.mode));
        if before {
            e.set_pitch(r);
        }
        e.note_on(36, 100, &p, SR, &mut pool);
        e.set_pitch(r);
        let mut block = [0.0; BLOCK_SIZE];
        e.render(&mut block, &p, SR, &mut pool);
        e.halo_periods(&pool).expect("a halo")
    };
    let (at_note_on, moved) = (halo(true), halo(false));
    for (a, b) in at_note_on.iter().zip(&moved) {
        assert!((a - b).abs() < 1e-3, "{at_note_on:?} vs {moved:?}");
    }
}

/// A note's first block takes its modulated STRUCTURE whole: a route
/// (here the stored chord 0, rendered on chord 5) puts the halo on the
/// routed chord at once, not glided.
#[test]
fn a_routed_chord_snaps_on_the_first_block() {
    use chimera_core::dsp::modal::{CHORDS, SymPool, fold};
    let stored = ModalParams {
        mode: ResonatorMode::Sympathetic,
        structure: 0.5 / 11.0,
        ..Default::default()
    };
    let routed = ModalParams {
        structure: 5.5 / 11.0,
        ..stored
    };
    let mut pool = SymPool::boxed();
    let mut e = Box::new(ModalEngine::new_in(&mut pool, stored.mode));
    e.note_on(48, 100, &stored, SR, &mut pool);
    let mut block = [0.0; BLOCK_SIZE];
    e.render(&mut block, &routed, SR, &mut pool);
    let want = CHORDS[5].map(|st| fold(period_of(48) * 2f32.powf(-st / 12.0)));
    let got = e.halo_periods(&pool).expect("a halo");
    for (g, w) in got.iter().zip(&want) {
        assert!((g - w).abs() < 1e-3, "{got:?} vs {want:?}");
    }
}

/// A note's first block takes its routed STRUCTURE whole on STRING too:
/// the chain and line are where a note-on at the routed value puts them,
/// not 65 ms on. A VEL route arrives as the block's modulated params.
#[test]
fn a_routed_stiffness_snaps_on_the_first_block() {
    use chimera_core::dsp::modal::SymPool;
    let stored = ModalParams {
        mode: ResonatorMode::String,
        structure: 0.0,
        ..Default::default()
    };
    let routed = ModalParams {
        structure: 1.0,
        ..stored
    };
    let line = |at_on: &ModalParams| {
        let mut pool = SymPool::boxed();
        let mut e = Box::new(ModalEngine::new_in(&mut pool, stored.mode));
        e.note_on(31, 100, at_on, SR, &mut pool);
        let mut block = [0.0; BLOCK_SIZE];
        e.render(&mut block, &routed, SR, &mut pool);
        e.string_line().expect("a string")
    };
    let (want, got) = (line(&routed), line(&stored));
    assert_eq!(want.0, 1.0);
    assert_eq!(got, want);
}

/// A pitch change mid-glide moves the glide's end, not where the strings
/// are: the periods run on continuously from the step before.
#[test]
fn a_pitch_change_mid_glide_does_not_jump() {
    use chimera_core::dsp::modal::SymPool;
    let mut p = ModalParams {
        mode: ResonatorMode::Sympathetic,
        structure: 0.5 / 11.0,
        ..Default::default()
    };
    let mut pool = SymPool::boxed();
    let mut e = Box::new(ModalEngine::new_in(&mut pool, p.mode));
    e.note_on(48, 100, &p, SR, &mut pool);
    let mut block = [0.0; BLOCK_SIZE];
    e.render(&mut block, &p, SR, &mut pool);
    p.structure = 5.5 / 11.0;
    for _ in 0..7 {
        e.render(&mut block, &p, SR, &mut pool);
    }
    // Halfway through the glide: the step each block is about 1/15 of it.
    let (a, b) = (e.halo_periods(&pool).unwrap(), {
        e.render(&mut block, &p, SR, &mut pool);
        e.halo_periods(&pool).unwrap()
    });
    let step = |x: &[f32; 7], y: &[f32; 7]| {
        x.iter()
            .zip(y)
            .map(|(x, y)| (x - y).abs())
            .fold(0.0, f32::max)
    };
    let held = step(&a, &b);
    // A semitone up: the glide's end moves 6 %, the strings one step.
    e.set_pitch(2f32.powf(1.0 / 12.0));
    e.render(&mut block, &p, SR, &mut pool);
    let c = e.halo_periods(&pool).unwrap();
    assert!(step(&b, &c) <= 1.5 * held, "{} vs {held}", step(&b, &c));
}
