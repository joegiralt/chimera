// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Samples a TRON note on a 4 s, 48 kHz sine sounds, held throughout.
fn tron_len(note: u8, tape: f32, size: f32) -> usize {
    let held = sine_src(4 * 48_000);
    let v = SourceView::strict(&held).unwrap();
    let p = P {
        machine: TapeMachine::Walk,
        direction: Direction::Forward,
        tron: Tron::On,
        size,
        tape,
        ..P::default()
    };
    let mut e = fresh();
    e.seed(1);
    e.note_on(note, &p, &v, SR);
    let (out, _) = play(&mut e, &p, &v, 9 * SR as usize / B);
    assert!(!e.is_active());
    sounding(&out)
}

/// TRON's tape is LENGTH's, 0.25 to 8 s, whatever the strip and at every
/// pitch (ADR 0203): the M400's 8 s strip. Within 20 ms of it the note
/// has fallen to nothing.
#[test]
fn tron_runs_out_after_size_at_every_pitch() {
    assert_eq!(tron_len_s(1.0), TRON_LEN_MAX_S);
    assert!((tron_len_s(0.0) - 0.25).abs() < 1e-6);
    assert!((tron_len_s(0.6) - 2.0).abs() < 1e-4);
    assert_eq!(tron_run_samples(2.0, SR), 96_000);
    for size in [0.0, 0.6, 1.0] {
        let run = tron_run_samples(tron_len_s(size), SR) as i64;
        for (note, tape) in [(48u8, 0.0), (60, 0.0), (79, 0.0), (60, 1.0)] {
            let n = tron_len(note, tape, size) as i64;
            assert!(
                (0..=960 + B as i64).contains(&(n - run)),
                "LENGTH {size} note {note} TAPE {tape}: {n}"
            );
        }
    }
}

/// TRON on a strip shorter than its tape goes round the window again,
/// one head, its seam crossfaded, until the tape runs out.
#[test]
fn tron_comes_round_until_its_tape_runs_out() {
    let held = sine_src(48_000);
    let v = SourceView::strict(&held).unwrap();
    let p = P {
        machine: TapeMachine::Walk,
        direction: Direction::Forward,
        tron: Tron::On,
        size: 0.6,
        ..P::default()
    };
    let mut e = fresh();
    e.note_on(60, &p, &v, SR);
    let (out, probes) = play(&mut e, &p, &v, 3 * SR as usize / B);
    let n = sounding(&out);
    assert!(
        (96_000..97_000).contains(&n),
        "2 s of tape over a 1 s strip: {n}"
    );
    let back = probes.windows(2).filter(|w| w[1].head < w[0].head).count();
    assert!(back >= 1, "round again: {back}");
    assert!(
        max_step(&out[B..n]) < 0.0625 * 1.05,
        "the seam: {}",
        max_step(&out[B..n])
    );
    assert!(!e.is_active());
}

#[test]
fn tron_release_fades() {
    // A constant: the output is the release's gain itself.
    let held = held_plain(&vec![0.5; 10 * 48_000], 48_000);
    let v = SourceView::strict(&held).unwrap();
    for fade in [0.3, 0.0, 1.0] {
        let p = P {
            machine: TapeMachine::Walk,
            direction: Direction::Forward,
            tron: Tron::On,
            drag: fade,
            ..P::default()
        };
        let mut e = fresh();
        e.note_on(60, &p, &v, SR);
        let (mut out, _) = play(&mut e, &p, &v, SR as usize / B);
        let at = out.len();
        e.note_off();
        let (rest, _) = play(&mut e, &p, &v, 6 * SR as usize / B);
        out.extend_from_slice(&rest);
        let tau = drag_s(fade) as f64 * SR as f64;
        for k in (0..(5.0 * tau) as usize).step_by(7) {
            let want = 0.5 * (-(k as f64 + 1.0) / tau).exp();
            let got = out[at + k] as f64;
            assert!(
                (got - want).abs() <= 0.01 * want,
                "FADE {fade}: {k}: {got} against {want}"
            );
        }
        assert!(!e.is_active(), "FADE {fade}");
        let n = sounding(&out) - at;
        let floor = tau * 1e4f64.ln();
        // Ended in the block it fell under −80 dB, the gain's product
        // within 0.1 % of the exponential's.
        assert!(
            (n as f64 - floor).abs() <= B as f64 + 1e-3 * floor,
            "{n} against {floor}"
        );
    }
    // A sine: no click at key up.
    let held = sine_src(4 * 48_000);
    let v = SourceView::strict(&held).unwrap();
    let p = P {
        machine: TapeMachine::Walk,
        direction: Direction::Forward,
        tron: Tron::On,
        drag: 0.0,
        ..P::default()
    };
    let mut e = fresh();
    e.note_on(60, &p, &v, SR);
    let (mut out, _) = play(&mut e, &p, &v, 100);
    e.note_off();
    out.extend(play(&mut e, &p, &v, 100).0);
    let steady = max_step(&sine(48_000, 100.7, 4_800));
    assert!(max_step(&out[B..]) <= 4.0 * steady);
}

#[test]
fn tron_refuses_a_zone_set() {
    let d = Descriptor::whole(Shape::ZoneSet, 3, 32_000).expect("a descriptor");
    let mut zs = d.to_bytes().to_vec();
    zs.resize(DESC_LEN + 27 + 3 * 33, 0);
    let zs = SourceView::new(&zs).unwrap();
    let plain = sine_src(4_800);
    let wv = held_transwave(512, 2, |_, h| if h == 1 { 0.5 } else { 0.0 });
    // On every DIRECTION: TRON around a loop is LOOP's or PING's path, and
    // still TRON's (private #760).
    for direction in Direction::ALL {
        let tron = Takes::of(TapeMachine::Walk, direction, Tron::On);
        assert!(!wave::playable(tron, &zs), "{direction:?}");
        for held in [&plain, &wv] {
            assert!(
                wave::playable(tron, &SourceView::new(held).unwrap()),
                "{direction:?}"
            );
        }
        let off = Takes::of(TapeMachine::Walk, direction, Tron::Off);
        assert!(wave::playable(off, &zs), "{direction:?} TRON off");
    }
}
