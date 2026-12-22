// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// A second of `p` at `note`, 0.25 s in: the fundamental's cents from
/// the note, and the measured f0. Below G1 the loop clamps near G1's
/// length, so it is measured, and in cents, from G1.
fn f0_cents(p: &ModalParams, note: u8) -> (f64, f64) {
    let out = play_modal(p, note, 3 * SR as usize / BLOCK_SIZE / 2, 0);
    let f0 = note_to_freq(note.max(31)) as f64;
    let f1 = fundamental_hz(&out[SR as usize / 4..SR as usize * 5 / 4], f0);
    (1200.0 * (f1 / f0).log2(), f1)
}

/// STRUCTURE 0 to 1 on STRING, A0 to C6: the fundamental holds within
/// 2 cents, the dispersion's delay at f0 taken off the line. G1 at 1 is
/// the line's longest chain; below it, the clamped loop holds too.
#[test]
fn dispersion_keeps_pitch() {
    for note in [21, 24, 30, 31, 36, 60, 84] {
        let at = |structure: f32| ModalParams {
            structure,
            bright: 0.0,
            damp: 1.0,
            ..Default::default()
        };
        let (c0, _) = f0_cents(&at(0.0), note);
        let (c1, _) = f0_cents(&at(1.0), note);
        assert!(
            (c1 - c0).abs() < 2.0,
            "note {note}: {c0:+.2} → {c1:+.2} cents"
        );
        if note >= 31 {
            assert!(c1.abs() < 2.0, "note {note}: {c1:+.2} cents at STRUCTURE 1");
        }
    }
}

/// BODY colours on the output: C2 and C3, at the INIT's 0.3 and at 1,
/// sound the note, not its octave (private #10).
#[test]
fn body_does_not_transpose() {
    for note in [36, 48] {
        for body in [0.0, 0.3, 1.0] {
            let p = ModalParams {
                body,
                ..Default::default()
            };
            let (c, _) = f0_cents(&p, note);
            assert!(c.abs() < 2.0, "note {note} BODY {body}: {c:+.2} cents");
            // What repeats, not only the strongest line near the note.
            let out = play_modal(&p, note, 3 * SR as usize / BLOCK_SIZE, 0);
            let f = common::period_hz(&out[SR as usize / 4..]);
            let off = 1200.0 * (f / note_to_freq(note) as f64).log2();
            assert!(
                off.abs() < 2.0,
                "note {note} BODY {body}: repeats at {f} Hz"
            );
        }
    }
}

/// STRUCTURE stiffens STRING: at 1 its 8th partial sits more than 5
/// cents sharp of 8·f0, at 0 within 1 cent of it.
#[test]
fn dispersion_stretches_the_partials() {
    let cents = |structure: f32| {
        let p = ModalParams {
            structure,
            bright: 1.0,
            damp: 1.0,
            body: 0.0,
            ..Default::default()
        };
        let (_, f1) = f0_cents(&p, 48);
        let out = play_modal(&p, 48, 3 * SR as usize / BLOCK_SIZE / 2, 0);
        let s = &out[SR as usize / 4..SR as usize * 5 / 4];
        let h = 8.0 * f1;
        1200.0 * (fundamental_hz(s, h) / h).log2()
    };
    let (off, on) = (cents(0.0), cents(1.0));
    assert!(off.abs() < 1.0, "STRUCTURE 0: 8th partial {off:+.2} cents");
    assert!(on > 5.0, "STRUCTURE 1: 8th partial {on:+.2} cents");
}

/// A square LFO swings STRUCTURE end to end on G1, the longest chain.
/// Each step glides the chain's delay 2 samples a block (`DISP_SLEW`), so
/// at BRIGHT 1 nothing clicks past the strike; at BRIGHT 0, where a step
/// would show, the glided kinks stay within 3× a held STRUCTURE's (1.81×;
/// a step left unglided read 4.2×). LP4 at 15 kHz, under its open top:
/// fully open it passes the string's top octave (private #695, ADR 0327), whose
/// kinks are not the chain's.
#[test]
fn a_structure_step_at_g1_does_not_click() {
    let second = SR as usize / BLOCK_SIZE;
    let addr = ParamAddr::new(BlockRef::Modal, ModalParams::STRUCTURE);
    for bright in [1.0, 0.0] {
        let mut p = ParamSnapshot::for_engine(EngineType::Modal);
        p.modal_mut().expect("a MODAL Sound").mode = ResonatorMode::String;
        p.modal_mut().expect("a MODAL Sound").structure = 0.5;
        p.modal_mut().expect("a MODAL Sound").bright = bright;
        p.modal_mut().expect("a MODAL Sound").damp = 1.0;
        p.filter.cutoff = 15_000.0;
        p.lfos[0].rate = 2.0;
        p.lfos[0].shape = chimera_core::dsp::lfo::LfoShape::Square as u8;
        let routed = play_voice_at(31, &p, &routes(addr, 127), 2 * second, &[]);
        let held = [0.0, 1.0].map(|s| {
            let mut h = p.clone();
            h.modal_mut().expect("a MODAL Sound").structure = s;
            play_voice_at(31, &h, &ModState::new(), 2 * second, &[])
        });
        assert!(
            rms_diff(&routed, &held[0]) > 1e-3,
            "the route changes nothing"
        );
        let n = clicks(&routed)
            .into_iter()
            .filter(|&(i, _)| i / BLOCK_SIZE >= ATTACK_BLOCKS)
            .count();
        assert_eq!(n, 0, "BRIGHT {bright}: {n} clicks");
        let (k, base) = (kink(&routed), kink(&held[0]).max(kink(&held[1])));
        assert!(k <= 3.0 * base, "BRIGHT {bright}: kink {k}, held {base}");
    }
}
