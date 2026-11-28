// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// A kit (Part 1, FRONT) playing `kit` (of the time in seconds) over the
/// sine bass at AMOUNT `amount`: each block's kick dip on the bass.
fn kit_over_bass(kit: impl Fn(f32) -> f32 + 'static, secs: f32, amount: u8) -> Vec<f32> {
    let gens: [Gen; MAX_PARTS] = [
        Box::new(move |n| Some(kit(n as f32 / FS as f32))),
        Box::new(|n| Some(0.3 * (2.0 * PI * 55.0 * n as f32 / FS as f32).sin())),
        Box::new(|_| None),
        Box::new(|_| None),
        Box::new(|_| None),
        Box::new(|_| None),
    ];
    let mut st = PartEqs::REST.smart;
    let r = roles(&[0], &[]);
    (0..seconds(secs))
        .map(|k| {
            block_kinds(&mut st, k * BLOCK_SIZE, &gens, &r, &DRUM_FIRST, on(amount));
            st.kick(PAD).get()
        })
        .collect()
}

/// A short kick `t` seconds in (a 120 to 50 Hz sweep, its body 60 ms),
/// as `kicks_at`'s.
fn short_kick(t: f32) -> f32 {
    if t < 0.0 {
        return 0.0;
    }
    let ph = 2.0 * PI * (50.0 * t + 70.0 * 0.03 * (1.0 - (-t / 0.03).exp()));
    (-t / 0.06).exp() * ph.sin()
}

/// The dip's wobble (most less least, dB) once settled, at `amount`, under
/// kicks `gap_ms` apart whose levels vary by ±`vary_db` from hit to hit.
fn wobble(gap_ms: f32, vary_db: f32, amount: u8) -> f32 {
    let gap = gap_ms / 1000.0;
    let kit = move |t: f32| {
        // Each kick and the one before it (its tail), each at its level.
        let n = (t / gap) as u32;
        let level = |n: u32| {
            let u = (n.wrapping_mul(2_654_435_761) >> 8) as f32 / 8_388_608.0 - 1.0;
            0.6 * 10f32.powf(vary_db * u / 20.0)
        };
        let now = level(n) * short_kick(t - n as f32 * gap);
        let last = if n == 0 {
            0.0
        } else {
            level(n - 1) * short_kick(t - (n - 1) as f32 * gap)
        };
        now + last
    };
    let dip = kit_over_bass(kit, 8.0, amount);
    let (lo, hi) = span(&dip[seconds(3.0)..]);
    hi - lo
}

#[test]
fn dense_kicks_wobble_the_dip_as_a_plain_follower_does() {
    // No hold (decided 2026-11-20): kicks closer than the release wobble
    // the dip at their own rate. At DEEP (a 10 dB dip), measured: 16ths
    // at 170 BPM (88 ms) and 32nds at 120 BPM (62.5 ms).
    let (sixteenths, thirty_seconds) = (wobble(88.2, 0.0, 95), wobble(62.5, 0.0, 95));
    println!("16ths at 170: {sixteenths:.2} dB; 32nds at 120: {thirty_seconds:.2} dB");
    let polite = (wobble(88.2, 0.0, 64), wobble(62.5, 0.0, 64));
    println!("at AMOUNT 64: {polite:?}");
    assert!(
        polite.0 < WOBBLE_POLITE && polite.1 < WOBBLE_POLITE,
        "{polite:?}"
    );
    assert!(
        sixteenths < WOBBLE_16THS,
        "{sixteenths} dB under 16ths at 170 BPM"
    );
    assert!(
        thirty_seconds < WOBBLE_32NDS,
        "{thirty_seconds} dB under 32nds at 120 BPM"
    );
    // A drummer's hand: the wobble grows smoothly with how much the hits
    // vary, no cliff.
    for gap in [88.2, 62.5] {
        let by: Vec<f32> = [0.0, 1.0, 2.0, 3.0]
            .iter()
            .map(|&v| wobble(gap, v, 95))
            .collect();
        println!("{gap} ms, ±0 1 2 3 dB: {by:?}");
        for w in by.windows(2) {
            assert!(w[1] - w[0] < WOBBLE_STEP, "{gap} ms: {by:?}");
            assert!(w[1] > w[0] - 0.5, "{gap} ms: {by:?}");
        }
    }
    // Quarter notes at 120 BPM: each kick dips and is let go before the
    // next.
    let dip = kit_over_bass(|t| 0.6 * short_kick(t % 0.5), 6.0, 95);
    for kick in 6..11 {
        let bar = &dip[ms(500.0 * kick as f32)..ms(500.0 * (kick + 1) as f32)];
        let (_, peak) = span(bar);
        assert!(peak > 3.0, "{peak} dB");
        let before_next = bar[bar.len() - 2];
        assert!(before_next < 0.05 * peak, "{before_next} dB left of {peak}");
    }
}

/// Measured at DEEP (3.80 and 2.35 dB of a 10 dB dip), with a little
/// room; and at AMOUNT 64 (1.52 and 0.94 dB of a 4 dB dip), both.
const WOBBLE_16THS: f32 = 4.2;
const WOBBLE_32NDS: f32 = 2.7;
const WOBBLE_POLITE: f32 = 1.8;
/// The most a dB more of variation adds to the wobble (measured 1.1).
const WOBBLE_STEP: f32 = 1.4;

#[test]
fn no_gap_between_kicks_is_a_cliff() {
    // From 60 to 420 ms apart by 10: no step moves the wobble by 1 dB.
    let by: Vec<f32> = (0..=36)
        .map(|i| wobble(60.0 + 10.0 * i as f32, 0.0, 95))
        .collect();
    println!("{by:?}");
    for (i, w) in by.windows(2).enumerate() {
        let at = 60 + 10 * i;
        assert!(
            (w[1] - w[0]).abs() < 1.0,
            "{at} ms: {} to {} dB",
            w[0],
            w[1]
        );
    }
}

#[test]
fn a_long_tail_holds_the_dip_and_a_snare_presses_by_its_low_end() {
    // An 808 two seconds long (50 Hz, falling 6 dB over its length) on
    // the FRONT kit: the bass's LOW stays dipped for its length (by ear
    // 2026-11-20: the tail counts), then lets go.
    let long = |t: f32| {
        let u = t % 4.0;
        if u < 2.0 {
            0.6 * 0.5f32.powf(u / 2.0) * (2.0 * PI * 50.0 * u).sin()
        } else {
            0.0
        }
    };
    let dip = kit_over_bass(long, 8.0, 95);
    let held = &dip[ms(4_100.0)..ms(5_900.0)];
    let (least, most) = span(held);
    println!(
        "the long tail: {least:.2} to {most:.2} dB; 400 ms after: {:.2}",
        dip[ms(6_400.0)]
    );
    assert!(least > 5.0, "held through the tail: {least} dB at least");
    assert!(
        dip[ms(6_400.0)] < 0.5,
        "let go after it: {} dB",
        dip[ms(6_400.0)]
    );
    // A kick every 500 ms and a snare 125 ms after each on the same
    // Part: how much more the bass is dipped while the snare sounds, by
    // the snare's level. A quiet one barely presses; louder presses more.
    let noise = |t: f32| {
        let n = (t * FS as f32 + 0.5) as u32;
        ((n.wrapping_mul(2_654_435_761) >> 8) as f32 / 8_388_608.0) - 1.0
    };
    let kick = |t: f32| {
        let ph = 2.0 * PI * (50.0 * t + 70.0 * 0.03 * (1.0 - (-t / 0.03).exp()));
        0.8 * (-t / 0.15).exp() * ph.sin()
    };
    let with = move |level: f32| {
        let kit = move |t: f32| {
            let u = t % 0.5 - 0.125;
            let tone = (2.0 * PI * 180.0 * u).sin() + (2.0 * PI * 330.0 * u).sin();
            let snare = if u < 0.0 {
                0.0
            } else {
                level * (-u / 0.08).exp() * (0.5 * tone + noise(t))
            };
            kick(t % 0.5) + snare
        };
        kit_over_bass(kit, 6.0, 95)
    };
    let plain = with(0.0);
    let more: Vec<f32> = [0.2, 0.4, 0.8, 1.2, 1.6]
        .iter()
        .map(|&level| {
            let dip = with(level);
            (ms(4_130.0)..ms(4_480.0))
                .map(|k| dip[k] - plain[k])
                .fold(0.0f32, f32::max)
        })
        .collect();
    println!("a snare at 0.2 0.4 0.8 1.2 1.6 presses {more:?} dB more");
    assert!(
        more[0] < 0.5 && more[1] < 1.0,
        "a quiet snare barely presses: {more:?}"
    );
    // (To where the snare's own LOW is the kit's peak: there it holds.)
    for w in more.windows(2) {
        assert!(w[1] >= w[0] - 0.15, "louder presses no less: {more:?}");
    }
    assert!(
        more[4] > more[1] + 1.0,
        "a loud low snare presses: {more:?}"
    );
}
