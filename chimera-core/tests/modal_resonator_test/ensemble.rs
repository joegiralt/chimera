// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// ENS on (DEPTH 1, MIX 0.5) against off (MIX 0), STRING note 48 at ENS
/// RATE 0.5 (≈ 0.77 Hz), 4 s: energy spreads to ±10 cents of f0, and the
/// level moves at the LFO's rate.
#[test]
fn ensemble_is_audible() {
    let blocks = 4 * SR as usize / BLOCK_SIZE;
    let [on, off] = [0.5, 0.0].map(|ens_mix| {
        let p = ModalParams {
            mode: ResonatorMode::String,
            damp: 1.0,
            bright: 0.7,
            ens_depth: 1.0,
            ens_rate: 0.5,
            ens_mix,
            ..Default::default()
        };
        play_modal(&p, 48, blocks, 0)
    });
    let f0 = note_to_freq(48);
    let sideband = |x: &[f32]| {
        let g = |cents: f32| goertzel(x, f0 * 2f32.powf(cents / 1200.0), SR);
        20.0 * (0.5 * (g(10.0) + g(-10.0)) / g(0.0)).log10()
    };
    let spread = sideband(&on) - sideband(&off);
    assert!(spread > 6.0, "sidebands up {spread:.1} dB");

    // The 10 ms RMS envelope over seconds 1..4, in dB, less its line.
    let wobble = |x: &[f32]| {
        let w = SR as usize / 100;
        let db: Vec<f64> = x[SR as usize..4 * SR as usize]
            .chunks(w)
            .map(|c| 20.0 * (common::rms(c) as f64).max(1e-9).log10())
            .collect();
        let n = db.len() as f64;
        let mx = (n - 1.0) / 2.0;
        let my = db.iter().sum::<f64>() / n;
        let sxy: f64 = db
            .iter()
            .enumerate()
            .map(|(i, y)| (i as f64 - mx) * (y - my))
            .sum();
        let sxx: f64 = (0..db.len()).map(|i| (i as f64 - mx).powi(2)).sum();
        let slope = sxy / sxx;
        let var = db
            .iter()
            .enumerate()
            .map(|(i, y)| (y - my - slope * (i as f64 - mx)).powi(2))
            .sum::<f64>()
            / n;
        var.sqrt()
    };
    let (w_on, w_off) = (wobble(&on), wobble(&off));
    assert!(
        w_on > 3.0 * w_off,
        "level moves {w_on:.3} dB vs {w_off:.3} dB"
    );
}

/// Review Focus 5: DEPTH 1, MIX 1 on G1's longest loop, at STRUCTURE 0 and
/// 1 (the chain takes some of the line), at 0.1 Hz and 6 Hz, 30 s: the
/// heads stay in the line, no clicks, bounded.
#[test]
fn ensemble_at_full_depth_on_g1_stays_in_the_line() {
    let blocks = 30 * SR as usize / BLOCK_SIZE;
    std::thread::scope(|scope| {
        for structure in [0.0, 1.0] {
            for ens_rate in [0.0, 1.0] {
                scope.spawn(move || {
                    let p = ModalParams {
                        mode: ResonatorMode::String,
                        damp: 1.0,
                        structure,
                        ens_depth: 1.0,
                        ens_rate,
                        ens_mix: 1.0,
                        ..Default::default()
                    };
                    let out = play_modal(&p, 31, blocks, 0);
                    let label = format!("STRUCTURE {structure} ENS RATE {ens_rate}");
                    assert!(out.iter().all(|x| x.is_finite()), "{label}: finite");
                    let peak = out.iter().fold(0.0_f32, |m, x| m.max(x.abs()));
                    assert!(peak <= 1.5, "{label}: peak {peak}");
                    let c = clicks(&out);
                    assert!(c.is_empty(), "{label}: clicks {:?}", &c[..c.len().min(5)]);
                });
            }
        }
    });
}

/// The fundamental at MIX 0.5 is the dry note's as DEPTH leaves 0, and
/// stays near it at a moderate DEPTH: the heads read in phase with the
/// dry, not half a period back (an octave-up comb).
#[test]
fn ensemble_keeps_the_fundamental() {
    let blocks = 3 * SR as usize / BLOCK_SIZE;
    for note in [48, 31] {
        let h1 = |ens_depth: f32| {
            let p = ModalParams {
                mode: ResonatorMode::String,
                damp: 1.0,
                bright: 0.7,
                ens_depth,
                ens_rate: 0.5,
                ens_mix: 0.5,
                ..Default::default()
            };
            let out = play_modal(&p, note, blocks, 0);
            let s = &out[SR as usize / 2..5 * SR as usize / 2];
            20.0 * goertzel(s, note_to_freq(note), SR).log10()
        };
        let (zero, nudge, some) = (h1(0.0), h1(0.001), h1(0.35));
        assert!(
            (nudge - zero).abs() < 0.5,
            "{note}: DEPTH 0.001 {nudge:.1} dB vs {zero:.1}"
        );
        assert!(
            (some - zero).abs() < 3.0,
            "{note}: DEPTH 0.35 {some:.1} dB vs {zero:.1}"
        );
    }
}

/// A PITCH route retunes the line under the heads each block: at DEPTH 1,
/// either rate, no click past the attack.
#[test]
fn a_pitch_route_with_the_ensemble_on_does_not_click() {
    let second = SR as usize / BLOCK_SIZE;
    let pitch = ParamAddr::new(BlockRef::Pitch, chimera_core::params::PitchParams::PITCH);
    for (ens_rate, ens_mix) in [(0.0, 0.5), (1.0, 0.5), (0.0, 1.0), (1.0, 1.0)] {
        let mut p = ParamSnapshot::for_engine(EngineType::Modal);
        p.modal_mut().expect("a MODAL Sound").mode = ResonatorMode::String;
        p.modal_mut().expect("a MODAL Sound").damp = 1.0;
        let settings = p.modal_mut().expect("a MODAL Sound");
        (settings.ens_depth, settings.ens_rate, settings.ens_mix) = (1.0, ens_rate, ens_mix);
        p.lfos[0].rate = 5.0;
        for note in [31, 48] {
            let out = play_voice_at(note, &p, &routes(pitch, 32), 2 * second, &[]);
            let n = clicks(&out)
                .into_iter()
                .filter(|&(i, _)| i / BLOCK_SIZE >= ATTACK_BLOCKS)
                .count();
            assert_eq!(
                n, 0,
                "note {note} RATE {ens_rate} MIX {ens_mix}: {n} clicks"
            );
        }
    }
}
