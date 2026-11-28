// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

const HLENS: chimera_core::dsp::rev::loop_engine::Lens<1, 4> = <H as Layout<1, 4>>::LENS;

/// The plate corner (spec § PLATE is a zone of HALL).
fn plate_corner() -> ReverbParams {
    let mut p = hall(1.0);
    (
        p.size, p.time, p.tone, p.diffuse, p.damping, p.predelay, p.smear, p.rate,
    ) = (0.0, 0.35, 0.0, 1.0, 0.1, 0.0, 0.5, 0.6);
    p
}

/// Σ x², f64.
fn energy_of(x: &[f32]) -> f64 {
    x.iter().map(|&v| v as f64 * v as f64).sum()
}

/// ADR 0095's diffuser table, kept here to check against: program 17's
/// lengths, ms, at SPREAD × 1.
const HALL_DIFFUSER_MS: [f32; 6] = [13.718, 18.419, 28.547, 34.530, 8.718, 6.154];
/// The taps a side by rank, (stage, fraction of its line), ADR 0095 §
/// HALL, as built.
const HALL_TAPS: [[(usize, f32); 8]; 2] = [
    [
        (0, 0.62),
        (1, 0.55),
        (2, 0.30),
        (0, 0.17),
        (1, 0.24),
        (2, 0.48),
        (3, 0.06),
        (3, 0.82),
    ],
    [
        (1, 0.02),
        (2, 0.90),
        (3, 0.93),
        (1, 0.48),
        (2, 0.57),
        (3, 0.26),
        (0, 0.43),
        (0, 0.60),
    ],
];

#[test]
fn hall_layout_matches_adr_0095() {
    let spec_ms: [f32; 8] = [
        113.0, 157.0, 124.0, 146.0, // stage delays S1–S4
        11.0, 17.0, 13.0, 19.0, // stage APs S1–S4
    ];
    let got: Vec<usize> = HLENS
        .delay
        .as_flattened()
        .iter()
        .chain(HLENS.ap.as_flattened())
        .copied()
        .collect();
    let mut taken = Vec::new();
    for (&ms, &n) in spec_ms.iter().zip(&got) {
        assert!(is_prime(n), "{ms} ms → {n}");
        assert_eq!(n, nearest_prime(ms, &taken), "{ms} ms");
        taken.push(n);
    }
    // The diffuser's lines hold SPREAD's top, × 1.10.
    for (j, &ms) in HALL_DIFFUSER_MS.iter().enumerate() {
        assert_eq!(
            HLENS.diffuser[j],
            (ms * 24.0 * 1.10 + 0.5) as usize,
            "AP {j}"
        );
        assert_eq!(le::DIFFUSER_MS[j], ms, "AP {j}");
    }
    assert_eq!(HLENS.pre, 3_000, "PRE-DLY's 125 ms");
    const { assert!(<H as Layout<1, 4>>::SLOTS + 2 * <H as Layout<1, 4>>::FSLOTS <= RING_LEN) };
    // SIZE's ends: the round trip 120 and 600 ms (within a sample a stage),
    // `lin` between: SIZE ½ is 360 ms.
    for (size, ms) in [(0.0, 120.0), (0.5, 360.0), (1.0, 600.0)] {
        let mut p = hall(1.0);
        p.size = size;
        let (e, _) = hall_engine(&p);
        let trip: usize = e.delays()[0].iter().map(|&d| d as usize).sum::<usize>()
            + HLENS.ap[0].iter().sum::<usize>();
        assert!(
            (trip as f32 / 24.0 - ms).abs() <= 1.0,
            "SIZE {size}: {trip}"
        );
    }
    // The taps: their table, their signs, and each one `frac` of its line.
    let taps = <H as Layout<1, 4>>::TAPS;
    for (side, row) in HALL_TAPS.iter().enumerate() {
        for (q, &(stage, frac)) in row.iter().enumerate() {
            let t = taps[side][q];
            assert_eq!((t.lp, t.stage, t.at.get()), (0, stage, frac), "{side} {q}");
            let sign = if stage % 2 == 0 {
                Sign::Plus
            } else {
                Sign::Minus
            };
            assert_eq!(t.sign, sign, "{side} {q}");
        }
    }
    let p = hall(1.0);
    let (e, _) = hall_engine(&p);
    let d = e.delays()[0];
    for (side, row) in HALL_TAPS.iter().enumerate() {
        for (q, &(stage, frac)) in row.iter().enumerate() {
            // `LATENCY` (17) nearer the write: the bus's half-bands.
            let want = ((frac * d[stage] as f32 + 0.5) as usize)
                .saturating_sub(17)
                .max(2);
            assert_eq!(e.tap_offsets()[side][q], want, "{side} {q}");
        }
    }
}

/// SPREAD scales the diffuser whole, × 0.05 → 1.10, and the diffuser
/// lands there by crossfades of one allpass and at most 16 samples each.
#[test]
fn spread_scales_the_six_allpass_diffuser() {
    let at = |spread: f32| {
        let mut p = hall(1.0);
        p.shape = spread;
        hall_engine(&p).0.diffuser()
    };
    let want = |s: f32| HALL_DIFFUSER_MS.map(|ms| ((ms * 24.0 * s + 0.5) as u16).max(2));
    assert_eq!(at(0.0), want(0.05));
    assert_eq!(at(1.0), want(1.10));
    let mut p = hall(1.0);
    p.shape = 0.0;
    let (mut e, mut arena) = hall_engine(&p);
    p.shape = 1.0;
    let k = knobs_120(&p);
    let (u, mut l, mut r) = ([0.0f32; HALF], [0.0; HALF], [0.0; HALF]);
    let mut last = e.diffuser();
    for _ in 0..20_000 {
        e.run(&mut arena, &u, &k, &mut l, &mut r);
        let now = e.diffuser();
        let moved: Vec<usize> = (0..6).filter(|&j| now[j] != last[j]).collect();
        assert!(moved.len() <= 1, "{last:?} → {now:?}");
        for j in moved {
            assert!(now[j].abs_diff(last[j]) <= 16, "{last:?} → {now:?}");
        }
        last = now;
        if !e.moving() {
            assert_eq!(e.diffuser(), want(1.10));
            return;
        }
    }
    panic!("never landed");
}

/// The diffuser is allpasses: what goes in comes out, energy for energy.
/// With DECAY at its floor the loop barely recirculates, so the return's
/// energy (a click's, over its 2 s) is close at either end of SPREAD and
/// of DIFFUSE.
#[test]
fn hall_diffuser_keeps_the_energy() {
    let energy = |spread: f32, diffuse: f32| {
        let mut p = hall(1.0);
        (p.time, p.shape, p.diffuse, p.smear, p.size) = (0.0, spread, diffuse, 0.0, 0.5);
        let (rv, pc) = (fresh(&p), RefCell::new(p));
        let (l, r) = run(&mut bus(&rv, &pc), &mut |i| (i == 0) as u8 as f32, 2.0);
        energy_of(&l) + energy_of(&r)
    };
    let e0 = energy(0.0, 0.0);
    for (s, d) in [(1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
        let e = energy(s, d);
        let db = 10.0 * (e / e0).log10();
        println!("SPREAD {s} DIFFUSE {d}: {db:+.2} dB");
        assert!(db.abs() <= 1.5, "SPREAD {s} DIFFUSE {d}: {db} dB");
    }
}

/// DENSITY fades taps 4–8 a side in, a fifth of the knob each: 3 taps at
/// 0, 8 at 1. The 1 kHz RT60 doesn't move, and the early return grows.
#[test]
fn density_fades_in_taps_four_to_eight() {
    assert_eq!(TapCount::from_unit(0.0), TapCount::MIN);
    assert_eq!(TapCount::from_unit(1.0), TapCount::MAX);
    let c = TapCount::from_unit(0.5);
    assert_eq!(c.get(), 5.5);
    assert_eq!(
        (0..8).map(|q| c.weight(q)).collect::<Vec<_>>(),
        [1.0, 1.0, 1.0, 1.0, 1.0, 0.5, 0.0, 0.0]
    );
    let mut p = hall(1.0);
    p.density = 0.0;
    assert_eq!(knobs_120(&p).density, TapCount::MIN);
    let (e, _) = hall_engine(&p);
    assert_eq!(e.taps(), 3.0);
    // Every tap plays at its weight: sign by its line, ¾, DENSITY's
    // fade, × √(3/Σw²) so the level holds.
    for (density, count) in [(0.0, 3.0), (0.5, 5.5), (1.0, 8.0)] {
        let (e, _) = hall_engine(&ReverbParams { density, ..p });
        let c = TapCount::from_unit(density);
        assert_eq!(c.get(), count);
        let norm = (3.0 / (0..8).map(|q| c.weight(q).powi(2)).sum::<f32>()).sqrt();
        for (side, row) in HALL_TAPS.iter().enumerate() {
            for (q, &(stage, _)) in row.iter().enumerate() {
                let sign = if stage % 2 == 0 { 1.0 } else { -1.0 };
                let want = sign * 0.75 * norm * c.weight(q);
                let got = e.tap_weights()[side][q];
                assert!(
                    (got - want).abs() <= 1e-6,
                    "DENSITY {density}: {side} {q}: {got}"
                );
            }
        }
    }
    let early = |density: f32| {
        let mut q = hall(1.0);
        (q.density, q.smear) = (density, 0.0);
        let (l, r) = noise_burst(&q, 0.8);
        let w = SR as usize / 10..SR as usize / 2;
        energy_of(&l[w.clone()]) + energy_of(&r[w])
    };
    // The level holds across the knob (F8: the taps are normalised).
    let (sparse, dense) = (early(0.0), early(1.0));
    let db = 10.0 * (dense / sparse).log10();
    println!("DENSITY 0 → 1: {db:+.1} dB");
    assert!(db.abs() <= 1.0, "{sparse} → {dense}");
    let rt = |density: f32| {
        band_rt60(
            &ReverbParams {
                density,
                ..hall(1.0)
            },
            1_000.0,
        )
    };
    let (a, b) = (rt(0.0), rt(1.0));
    assert!((b / a - 1.0).abs() <= 0.05, "1 kHz RT60 {a} → {b}");
}

/// One damper ends the loop: DAMP darkens the 4 kHz octave's decay and
/// leaves the 500 Hz one. TONE 0 is OFF (an open one-pole), its top 2 kHz.
#[test]
fn hall_damp_darkens_the_loop_and_tone_opens_at_0() {
    let mut p = hall(1.0);
    (p.size, p.time, p.smear, p.tone, p.damping) = (0.5, 0.5, 0.0, 0.0, 0.0);
    let k = knobs_120(&p);
    assert!(k.tone_hz.is_infinite(), "TONE 0: {}", k.tone_hz);
    assert_eq!(
        hall_engine(&p).0.targets().0,
        1.0,
        "TONE OFF passes the send"
    );
    assert!((knobs_120(&ReverbParams { tone: 1.0, ..p }).tone_hz - 2_000.0).abs() < 0.01);
    assert_eq!(k.damp_hz, 14_000.0);
    assert!((knobs_120(&ReverbParams { damping: 1.0, ..p }).damp_hz - 1_300.0).abs() < 1.0);
    let dark = ReverbParams { damping: 1.0, ..p };
    let (o4, d4) = (band_rt60(&p, 4_000.0), band_rt60(&dark, 4_000.0));
    let (o5, d5) = (band_rt60(&p, 500.0), band_rt60(&dark, 500.0));
    println!("DAMP 14 → 1.3 kHz: 4 kHz {o4:.3} → {d4:.3} s, 500 Hz {o5:.3} → {d5:.3} s");
    assert!(d4 <= 0.7 * o4, "4 kHz: {o4} → {d4}");
    assert!(d5 >= 0.85 * o5, "500 Hz: {o5} → {d5}");
}

/// DECAY's top is 16 s (#29 Xlarge Warm 15.0 fits there): at SIZE 1 the
/// stage gains carry it under the 0.985 cap.
#[test]
fn hall_reaches_16_s() {
    let mut p = hall(1.0);
    (p.size, p.time, p.damping, p.smear) = (1.0, 1.0, 0.0, 0.0);
    assert_eq!(knobs_120(&p).rt60_s, 16.0);
    let (e, _) = hall_engine(&p);
    let g = e.targets().2[0];
    assert!(g.iter().all(|&g| g <= 0.985), "{g:?}");
    let rt = band_rt60(&p, 1_000.0);
    println!("SIZE 1 DECAY 1: 1 kHz RT60 {rt:.2} s");
    assert!((rt / 16.0 - 1.0).abs() <= 0.2, "RT60 {rt}");
}

/// HALL's 1 kHz RT60 tracks DECAY across the knob, at its default SIZE
/// with DAMP open.
#[test]
fn hall_rt60_tracks_decay() {
    for decay in [0.0, 0.25, 0.45, 0.5, 0.75, 1.0] {
        let mut p = hall(1.0);
        (p.time, p.damping) = (decay, 0.0);
        let want = knobs_120(&p).rt60_s;
        let rt = band_rt60(&p, 1_000.0);
        println!("DECAY {decay}: 1 kHz RT60 {rt:.2} s, target {want:.2} s");
        assert!(
            (rt / want - 1.0).abs() <= 0.2,
            "DECAY {decay}: {rt} vs {want}"
        );
    }
}

#[test]
fn plate_corner_onset_is_short() {
    let p = plate_corner();
    let k = knobs_120(&p);
    assert_eq!(
        (k.diffuse_g, k.tone_hz, k.predelay_ms, k.spread.scale()),
        (0.8, f32::INFINITY, 0.0, 0.05)
    );
    let (l, r) = noise_burst(&p, 1.0);
    let onset = onset_ms(&l).min(onset_ms(&r));
    println!("plate corner: onset {onset} ms");
    assert!(onset <= 8.0, "onset {onset} ms");
}

/// PRE-DLY at 0.5 and SIZE 0.05 → 0: the plate zone pulls PRE-DLY's
/// 62.5 ms to 0, and the read only moves at a crossfade's start, by at
/// most 120 samples (5 ms) a crossfade, in the same crossfades as SIZE.
#[test]
fn plate_zone_moves_predelay_by_crossfade() {
    let mut p = hall(1.0);
    (p.predelay, p.size) = (0.5, 0.05);
    let (mut e, mut arena) = hall_engine(&p);
    assert_eq!(e.predelay(), 1_500);
    p.size = 0.0;
    let k = knobs_120(&p);
    let (u, mut l, mut r) = ([0.0f32; HALF], [0.0; HALF], [0.0; HALF]);
    let (mut crossfades, mut last) = (0, None);
    for b in 0..20_000 {
        let before = e.predelay();
        e.run(&mut arena, &u, &k, &mut l, &mut r);
        match e.crossfade() {
            // A crossfade of the other lengths (SPREAD's pull) holds PRE-DLY.
            Some((_, _, pre)) if pre.0 == pre.1 => {
                assert_eq!(pre.0, before, "block {b}: PRE-DLY held");
            }
            Some((_, _, pre)) if last != Some(pre) => {
                crossfades += 1;
                assert_eq!(pre.0, before, "block {b}: from where it landed");
                assert!(pre.0.abs_diff(pre.1) <= 120, "block {b}: {pre:?}");
                last = Some(pre);
            }
            Some((_, _, pre)) => assert_eq!(Some(pre), last, "block {b}: moved mid-crossfade"),
            None => {
                // Between crossfades the read sits where the last landed.
                assert_eq!(e.predelay(), last.map_or(1_500, |p| p.1), "block {b}");
                if !e.moving() {
                    println!("{crossfades} crossfades");
                    assert_eq!(e.predelay(), 2, "PRE-DLY 0 is 2 behind");
                    assert_eq!(crossfades, 13);
                    return;
                }
            }
        }
    }
    panic!("never landed");
}

#[test]
fn hall_decorrelates() {
    let (l, r) = noise_burst(&hall(1.0), 2.5);
    let c = corr(&l, &r);
    println!("defaults: corr(L, R) {c:.3}");
    assert!(c.abs() <= 0.2, "corr {c}");
}

/// SIZE 0 → 1, then PRE-DLY 0 → 1 once it lands, after a 1 kHz tone has
/// rung into HALL's 120 ms loop: no read resamples the loop, so nothing
/// accumulates. Once landed, the tail's peak holds still: three 2.4 s
/// windows within 1/L (L 0.6 s) of each other. And it sits within the
/// SIZE-0 loop's mode spacing (8.3 Hz) of 1 kHz: the 121 crossfades'
/// combs can hand the peak to a neighbouring line once, mid-sweep (here
/// 999.7 → 1002.7 Hz, 5 cents), but never walk it.
#[test]
fn hall_settles_on_its_input_pitch() {
    let mut p = hall(1.0);
    (p.time, p.smear, p.size, p.predelay) = (1.0, 0.0, 0.0, 0.0);
    let sine = tone(1_000.0, 0.5);
    let send = |b: usize| -> Blk {
        core::array::from_fn(|i| {
            let n = b * BLOCK_SIZE + i;
            if n < SR as usize / 2 { sine(n) } else { 0.0 }
        })
    };
    let (window, trip) = (blocks(1.2), blocks(0.6));
    let (rv, pc) = (fresh(&p), RefCell::new(p));
    let (mut l, mut done) = (Vec::new(), None);
    for b in 0..blocks(30.0) {
        if b == blocks(0.6) {
            pc.borrow_mut().size = 1.0;
        } else if b > blocks(0.6) && done.is_none() && !rv.borrow().hall().unwrap().moving() {
            let mut q = pc.borrow_mut();
            if q.predelay == 0.0 {
                q.predelay = 1.0;
            } else {
                done = Some(b);
            }
        }
        l.push(bus(&rv, &pc)(&send(b)).0);
        if done.is_some_and(|d| b >= d + trip + 8 * window) {
            break;
        }
    }
    // The power-weighted mean of 1 kHz ± 25 Hz (one Hann frame of 2^16):
    // the tail's modes trade the peak as they decay at their own rates,
    // but an accumulated shift moves the whole band.
    let centroid_hz = |x: &[f32]| {
        let n = 1 << 16;
        let mut pad = x.to_vec();
        pad.resize(n, 0.0);
        let p = common::sweep::power(&pad, n);
        let hz = SR as f64 / n as f64;
        let (lo, hi) = ((975.0 / hz) as usize, (1_025.0 / hz) as usize);
        let (w, m) = (lo..=hi).fold((0.0, 0.0), |(w, m), k| (w + p[k], m + p[k] * k as f64 * hz));
        (m / w) as f32
    };
    let d = done.expect("the moves land");
    // Judged only 20 dB or more over the storage's LSB at the return.
    let lsb = wet_gain(ReverbType::Hall) / FULL_SCALE;
    let f: Vec<(f32, f32)> = (0..8)
        .map(|w| {
            let x = l[d + trip + w * window..][..window].as_flattened();
            (centroid_hz(x), common::rev::rms_db(x) - 20.0 * lsb.log10())
        })
        .take_while(|&(_, over)| over >= 20.0)
        .collect();
    println!(
        "landed at {:.2} s; settled peaks (Hz, dB over the LSB) {f:?}",
        d as f32 * BLOCK_SIZE as f32 / SR as f32
    );
    assert!(f.len() >= 3, "{f:?}");
    // Nothing walks: the windows 30 dB or more over the LSB within 0.25
    // Hz of each other. Where the modes weight the band sits within 1 Hz
    // of the input, under the SIZE-1 loop's 1.67 Hz spacing (one damper
    // and eight taps put it 0.8 Hz over; ADR 0095 § HALL, as built).
    let loud: Vec<f32> = f.iter().filter(|w| w.1 >= 30.0).map(|w| w.0).collect();
    let (lo, hi) = loud
        .iter()
        .fold((f32::MAX, f32::MIN), |(a, b), &x| (a.min(x), b.max(x)));
    assert!(hi - lo <= 0.25, "{f:?}");
    for &(x, _) in &f {
        assert!((x - 1_000.0).abs() <= 1.0, "{f:?}");
    }
}

/// SMEAR at 1 and RATE 1 (2 Hz) at SIZE 0, its 120 ms loop: D is capped
/// at 0.11 % of the loop (ADR 0121), and the engine holds both smeared
/// reads to it however deep they are asked, so E ≤ 0.44 % of the round
/// trip, under ADR 0085's 1.45 %. Zero
/// crossings judge a still HALL (0–2 cents pass to pass), but the
/// smeared tail's per-pass reading wanders among the 8 Hz-spaced loop
/// modes beside its frozen reference; the spectral peak is judged instead.
#[test]
fn hall_smear_is_bounded_without_drift_or_vibrato() {
    let mut p = hall(1.0);
    (p.size, p.time, p.smear, p.rate) = (0.0, 1.0, 1.0, 1.0);
    let k = knobs_120(&p);
    assert!(k.smear_ms <= 0.0011 * k.length_ms * (1.0 + 1e-6));
    assert!(k.smear_ms > 0.1, "capped, not off: {}", k.smear_ms);
    for size in [0.0, 0.5, 1.0] {
        p.size = size;
        let k = knobs_120(&p);
        let (mut e, mut arena) = hall_engine(&p);
        let (u, mut l, mut r) = ([0.0f32; HALF], [0.0; HALF], [0.0; HALF]);
        e.set_smear([(1e9, -1e9), (-5.0, 1e9)]);
        e.run(&mut arena, &u, &k, &mut l, &mut r);
        let trip: usize = e.delays()[0].iter().map(|&d| d as usize).sum::<usize>()
            + HLENS.ap[0].iter().sum::<usize>();
        let held = e.smear();
        for (m, &(_, st)) in <H as Layout<1, 4>>::SMEARED.iter().enumerate() {
            for x in [held[m].0, held[m].1] {
                assert!(
                    (0.0..=2.0 * 0.0011 * trip as f32 + 1e-3).contains(&x),
                    "{x}"
                );
                assert!(HLENS.ap[0][st] as f32 - x >= 2.0);
            }
        }
        let e_sum: f32 = held.iter().map(|h| h.0.max(h.1)).sum();
        assert!(
            e_sum / trip as f32 <= 0.0145,
            "SIZE {size}: E {e_sum} of {trip}"
        );
    }
    // A held 1 kHz tone's tail at SIZE 0, its peak in two 2 s windows:
    // SMEAR 1 hops it no more than 25 cents beyond SMEAR 0's own hop.
    let hop = |smear: f32| {
        // DECAY 0.7 (8 s): the tail still rings in the second window.
        let mut p = hall(1.0);
        (p.smear, p.rate, p.size, p.time) = (smear, 1.0, 0.0, 0.7);
        let sine = tone(1_000.0, 0.25);
        let (l, _) = run(
            &mut smeared::<Hall>(p),
            &mut |i| if i < SR as usize / 2 { sine(i) } else { 0.0 },
            9.5,
        );
        let at = |a: f32, b: f32| {
            settled_peak_hz(&l[(a * SR as f32) as usize..(b * SR as f32) as usize])
        };
        // Two 2 s windows while the tail stands well over the LSB: the
        // stage delays truncate under 3 LSB, so SIZE 0's tail is gone by 8 s.
        let (f1, f2) = (at(1.0, 3.0), at(3.0, 5.0));
        println!("SMEAR {smear}: {f1:.2} → {f2:.2} Hz");
        (1200.0 * (f2 / f1).log2()).abs()
    };
    let (still, moving) = (hop(0.0), hop(1.0));
    assert!(
        moving <= still + 25.0,
        "SMEAR 1 hops {moving} cents, SMEAR 0 {still}"
    );
}

#[test]
fn level_plan_holds_for_hall() {
    let mut p = hall(1.0);
    (p.size, p.diffuse) = (0.0, 1.0);
    // A 0 dBFS tone held on a loop mode at DECAY's top drives the clip far
    // past its knee (G 12.5 against ROOM's 2.7): soft saturation, not 3 %
    // THD. One damper a loop (ADR 0095 § HALL, as built) leaves 5 kHz's
    // mode G 4.5 against two dampers' 2.4, so a held 5 kHz clips too and
    // aliases: −30 dB as built (−21 before the f32 diffuser), held to −20
    // for sign-off (ADR 0095 § HALL, as built).
    check_loop_level_plan::<Hall>(p, 0.2, -20.0);
}

#[test]
fn hall_knobs_ease() {
    let p = hall(1.0);
    let (rv, pc) = (fresh(&p), RefCell::new(p));
    let ids = [1, 2, 3, 7, 8, 9, 10, 11, 12, 14].map(ParamId);
    check_knobs_ease(&mut bus(&rv, &pc), &ids, &mut |id, v| {
        pc.borrow_mut().write(id, v)
    });
}
