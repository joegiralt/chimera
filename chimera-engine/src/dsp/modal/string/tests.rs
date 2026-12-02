// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

extern crate std;
use super::*;
use crate::dsp::modal::loop_parts::allpass_phase_delay;
use crate::dsp::note_to_freq;
use crate::hw::SAMPLE_RATE;
use crate::in_place::by_value;
use std::boxed::Box;

fn voice() -> Box<StringVoice> {
    // SAFETY: `init_in_place` writes every field.
    Box::new(unsafe { by_value(StringVoice::init_in_place) })
}

/// A pitch step down, `set_period` from 50.5 to 120.5 samples, grows the
/// ring under the loop as it was: its gap continues the old pass of 51,
/// not the new one, which repeats what lies 121 back, a plateau.
#[test]
fn a_step_down_grows_under_the_old_pass() {
    let mut v = voice();
    let k = &mut v.string;
    let tau = core::f32::consts::TAU;
    k.set_period(50.5, 0.0, tau / 50.5);
    let f = |age: usize| libm::sinf(tau * age as f32 / 51.0);
    let ring = k.ring_len;
    for age in 0..ring {
        let i = (k.write_pos + ring - age) % ring;
        k.buffer[i] = f(age);
    }
    k.set_period(120.5, 0.0, tau / 120.5);
    assert!(k.ring_len > ring);
    for age in ring..k.ring_len {
        let got = k.behind(age);
        assert!(
            (got - f(age)).abs() < 1e-4,
            "age {age}: {got} vs {}",
            f(age)
        );
    }
}

/// A line holding `f(age)` at each age, on a loop of 50.5 samples a
/// pass, inverting each pass or not; then grown by `fit(200)`: the gap
/// holds `f`'s continuation, a pass behind and the loop's sign.
#[test]
fn a_grown_gap_continues_the_loop_with_its_sign() {
    for inverts in [false, true] {
        let mut v = voice();
        let k = &mut v.string;
        let (p, w) = (50.5, core::f32::consts::TAU / 50.5);
        if inverts {
            k.set_period_inverting(p, 0.0, w);
        } else {
            k.set_period(p, 0.0, w);
        }
        // Anti-periodic over a pass of 51 inverting, periodic over 51 not.
        let f = |age: usize| {
            let x = core::f32::consts::PI * age as f32 / 51.0;
            if inverts {
                libm::sinf(x)
            } else {
                libm::sinf(2.0 * x)
            }
        };
        let ring = k.ring_len;
        for age in 0..ring {
            let i = (k.write_pos + ring - age) % ring;
            k.buffer[i] = f(age);
        }
        k.fit(200.0);
        for age in ring..k.ring_len {
            let got = k.behind(age);
            assert!(
                (got - f(age)).abs() < 1e-5,
                "inverts {inverts}, age {age}: {got} vs {}",
                f(age)
            );
        }
    }
}

/// `line`'s harmonic `k` of its length, magnitude.
fn bin(line: &[f32], k: usize) -> f64 {
    let n = line.len() as f64;
    let (mut re, mut im) = (0.0, 0.0);
    for (i, &x) in line.iter().enumerate() {
        let ph = std::f64::consts::TAU * (k * i) as f64 / n;
        re += x as f64 * libm::cos(ph);
        im += x as f64 * libm::sin(ph);
    }
    libm::sqrt(re * re + im * im)
}

/// The pluck's comb is `|cos πkβ/2|` on harmonic k of the line,
/// exactly, from G1's line to C7's. Stepped by POS 1/8, the 2nd
/// harmonic over the 1st, `cos πβ / cos πβ/2`, falls at every step
/// from 1 at the end to nothing at the middle; C7's 18 samples
/// resolve quarters.
#[test]
fn the_pluck_comb_runs_from_the_end_to_the_middle() {
    let mut state = NOISE_SEED;
    for len in [979, 362, 18] {
        let noise: std::vec::Vec<f32> = (0..len).map(|_| xorshift_noise(&mut state)).collect();
        let mut last = f64::INFINITY;
        let by = if len > 18 { 1 } else { 2 };
        for step in (0..=8).step_by(by) {
            let beta = super::super::params::beta(step as f32 / 8.0, 0.0);
            let mut line = noise.clone();
            comb(&mut line, beta);
            let n = libm::floor(beta as f64 * 0.5 * len as f64 + 0.5);
            let at = |k: usize| {
                libm::fabs(libm::cos(
                    core::f64::consts::PI * (k as f64) * n / len as f64,
                ))
            };
            for k in [1, 2, 3] {
                let got = bin(&line, k) / bin(&noise, k);
                assert!(
                    (got - at(k)).abs() < 1e-4,
                    "{len} POS {step}/8 h{k}: {got} {}",
                    at(k)
                );
            }
            let ratio = at(2) / at(1);
            assert!(ratio < last, "{len} POS {step}/8: {ratio} after {last}");
            last = ratio;
        }
        // A whole-sample comb: C7's middle is 5/18, not 1/4.
        let null = if len > 18 { 0.02 } else { 0.3 };
        assert!(last < null, "{len}: the middle's 2nd over 1st {last}");
    }
}

/// private #233: a re-pluck on a just-plucked line leaves the line, its ring
/// and its noise as one clear and pluck at the new period would, up or
/// down from the first.
#[test]
fn a_refill_is_a_clear_and_a_pluck() {
    // and after a glide's `fit` grew the ring first (ORBIT's re-snap,
    // `ModalEngine::glide_to`, before the note's first block)
    let cases = [(60u8, 72u8), (60, 36), (31, 96), (96, 31)];
    for ((first, second), fit) in cases
        .into_iter()
        .flat_map(|c| [(c, None), (c, Some(2000.0))])
    {
        let ens = Ensemble::new(0.0, 3.0, SAMPLE_RATE);
        let pluck = |v: &mut StringVoice, note: u8| {
            let f = (note_to_freq(note), SAMPLE_RATE);
            v.pluck(f, None, 0.7, (0.0, ens), 0.3);
        };
        let mut a = voice();
        pluck(&mut a, first);
        if let Some(p) = fit {
            a.string.fit(p);
        }
        a.repluck(note_to_freq(second), SAMPLE_RATE);
        let mut b = voice();
        pluck(&mut b, second);
        let (la, lb) = (a.string.line(), b.string.line());
        assert_eq!(la.1, lb.1, "{first} → {second} {fit:?}: the dirty extent");
        assert!(la.0[..] == lb.0[..], "{first} → {second} {fit:?}: the line");
        assert_eq!(a.string.noise_state, b.string.noise_state);
        assert_eq!(
            (a.string.delay, a.string.ring_len, a.string.write_pos),
            (b.string.delay, b.string.ring_len, b.string.write_pos)
        );
    }
}

/// A pluck leaves no mean on the line: nothing for the loop's 0 Hz mode
/// to ring, nor a halo's comb to gain.
#[test]
fn a_pluck_is_zero_mean() {
    for (note, color) in [(24, 0.0), (60, 0.8), (108, 1.0)] {
        let mut v = voice();
        let ens = Ensemble::new(0.0, 3.0, SAMPLE_RATE);
        v.pluck(
            (note_to_freq(note), SAMPLE_RATE),
            None,
            1.0,
            (0.0, ens),
            color,
        );
        v.shape(0.2);
        let (line, len) = (v.string.line().0, v.string.delay);
        let mean = line[..len].iter().sum::<f32>() / len as f32;
        assert!(mean.abs() < 1e-6, "note {note}: {mean}");
    }
}

/// A re-strike's streamed pluck is `excite` and `shape`'s, on a silent
/// line, to float rounding, at every POS and COLOR; and it leaves the
/// noise where `excite` does.
#[test]
fn a_streamed_pluck_is_the_shaped_pluck() {
    for note in [31, 48, 96] {
        let l = loop_at(note_to_freq(note), SAMPLE_RATE);
        for beta in [0.0, 0.13, 0.5] {
            for passes in [0, 1, 7] {
                let (mut a, mut b) = (voice(), voice());
                a.string.excite(l, 0.7);
                a.string.shape(beta, passes);
                b.string.excite(l, 0.0);
                b.string.buffer.fill(0.0);
                b.string.noise_state = NOISE_SEED;
                b.string.add_pluck(beta, passes, 0.7, b.string.delay);
                let len = a.string.delay;
                for i in 0..len {
                    let (x, y) = (a.string.buffer[i], b.string.buffer[i]);
                    assert!(
                        (x - y).abs() < 1e-5,
                        "{note} {beta} {passes} [{i}]: {x} {y}"
                    );
                }
                assert_eq!(a.string.noise_state, b.string.noise_state);
            }
        }
    }
}

/// `render`'s spans are `tick` bit for bit: every chain and ensemble
/// case, from the shortest line to the longest.
#[test]
fn render_is_tick_bit_for_bit() {
    let p = KsRenderParams {
        lp: lp_coeff(0.4),
        gain: LoopGain::new(0.998),
    };
    for note in [20, 31, 60, 96, 127] {
        let freq = note_to_freq(note);
        for (structure, ens_mix) in [(None, 0.0), (Some(0.7), 0.0), (None, 0.5), (Some(1.0), 1.0)] {
            let (mut fast, mut slow) = (voice(), voice());
            for v in [&mut fast, &mut slow] {
                let ens = Ensemble::new(1.0, 3.0, SAMPLE_RATE);
                v.pluck((freq, SAMPLE_RATE), structure, 1.0, (ens_mix, ens), 0.8);
                v.shape(0.2);
            }
            for block in 0..200 {
                fast.set_ensemble();
                slow.set_ensemble();
                let mut a = [0.0; 64];
                fast.render(&p, &mut a);
                let b: [f32; 64] = core::array::from_fn(|_| slow.tick(&p));
                let bits = |x: [f32; 64]| x.map(f32::to_bits);
                assert_eq!(
                    bits(a),
                    bits(b),
                    "{note} {structure:?} {ens_mix}: block {block}"
                );
            }
        }
    }
}

/// A drifted LFO, never renormalised, clamps its heads: the spans read
/// in range and match `tick` bit for bit.
#[test]
fn a_drifted_ensemble_never_reads_past_its_reach() {
    let p = KsRenderParams {
        lp: lp_coeff(0.4),
        gain: LoopGain::new(0.998),
    };
    for note in [31, 60, 96] {
        let (mut fast, mut slow) = (voice(), voice());
        for v in [&mut fast, &mut slow] {
            let ens = Ensemble::new(1.0, 6.0, SAMPLE_RATE);
            v.pluck(
                (note_to_freq(note), SAMPLE_RATE),
                Some(0.5),
                1.0,
                (1.0, ens),
                0.8,
            );
            v.set_ensemble();
            v.ens.drift(1e6);
        }
        for block in 0..100 {
            let mut a = [0.0; 64];
            fast.render(&p, &mut a);
            let b: [f32; 64] = core::array::from_fn(|_| slow.tick(&p));
            assert_eq!(
                a.map(f32::to_bits),
                b.map(f32::to_bits),
                "{note}: block {block}"
            );
        }
    }
}

/// `run_coupled` is `tick_coupled` bit for bit, in runs of any length,
/// the period gliding between runs as a chord change does.
#[test]
fn run_coupled_is_tick_coupled_bit_for_bit() {
    let p = KsRenderParams {
        lp: lp_coeff(0.8),
        gain: LoopGain::new(0.999),
    };
    let input: [f32; 64] = core::array::from_fn(|i| libm::sinf(i as f32 * 0.37));
    for period in [3.2, 4.5, 23.7, 979.6] {
        let (mut fast, mut slow) = (voice(), voice());
        // The ring sized for the longest, as a halo note-on does.
        let tune = |s: &mut KsString, p: f32| s.set_period(p, 0.0, core::f32::consts::TAU / p);
        for s in [&mut fast.string, &mut slow.string] {
            s.clear();
            tune(s, period);
        }
        let (mut pf, mut ps) = (0.0, 0.0);
        for (block, len) in [64, 16, 1, 7, 64, 3]
            .into_iter()
            .cycle()
            .take(300)
            .enumerate()
        {
            // Down a fifth and back, a step a run.
            let glide = period * (1.0 - 0.33 * (block % 20) as f32 / 20.0);
            tune(&mut fast.string, glide);
            tune(&mut slow.string, glide);
            let mut a = [0.0; 64];
            fast.string
                .run_coupled(&p, &input[..len], &mut pf, &mut a[..len]);
            let b: [f32; 64] = core::array::from_fn(|i| {
                if i < len {
                    slow.string.tick_coupled(&p, input[i], &mut ps)
                } else {
                    0.0
                }
            });
            assert_eq!(
                a.map(f32::to_bits),
                b.map(f32::to_bits),
                "{period}: block {block}"
            );
        }
    }
}

/// COLOR's passes are the old `ks_color` law: 0.8 the old one pass,
/// 0 seven, 1 none, never more as COLOR rises.
#[test]
fn color_passes_are_the_old_law() {
    assert_eq!(color_passes(0.8), 1);
    assert_eq!(color_passes(0.0), 7);
    assert_eq!(color_passes(1.0), 0);
    let mut last = usize::MAX;
    for i in 0..=128 {
        let n = color_passes(i as f32 / 128.0);
        assert!(n <= last && n <= 7, "{i}/128: {n}");
        last = n;
    }
}

/// G1 to C8, STRUCTURE 0 to 1: the line stays in `[MIN_LINE, MAX_LINE]`,
/// and the line, the allpass and the dispersion add to the period at
/// f0. G1 at 1 gives the chain its most.
#[test]
fn dispersion_stays_in_tune_and_in_bounds() {
    // SAFETY: `init_in_place` writes every field.
    let mut v = unsafe { by_value(StringVoice::init_in_place) };
    for note in [31, 48, 84, 108] {
        let freq = note_to_freq(note);
        for s in [0.0, 0.5, 1.0] {
            v.pluck(
                (freq, SAMPLE_RATE),
                Some(s),
                1.0,
                (0.0, Ensemble::default()),
                0.8,
            );
            let (period, _, w) = loop_at(freq, SAMPLE_RATE);
            let d = v.string.delay();
            assert!((MIN_LINE..=MAX_LINE).contains(&d), "{note} {s}: {d}");
            let a = Dispersion::coeff(s, period);
            let total = d as f32
                + allpass_phase_delay(v.string.frac.eta(), w)
                + Dispersion::phase_delay(a, w);
            assert!(
                (total - period).abs() < 1e-2,
                "{note} {s}: {total} vs {period}"
            );
        }
    }
}
