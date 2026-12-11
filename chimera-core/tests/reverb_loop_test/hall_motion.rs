// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use chimera_hal::SAMPLE_RATE;

/// A 300 Hz tone held through HALL at START (SMEAR 0) while `id` moves
/// `from` → `to`, at once or swept over `sweep_s`: the move's largest
/// second difference against the larger of the steady tail's before and
/// the settled tail's after (2 s each, both sides), and the same ratio of
/// the peaks, the tone's own level as it moves.
fn held_tone_move_ratio(id: ParamId, from: f32, to: f32, sweep_s: f32) -> (f32, f32) {
    let mut p = hall(1.0);
    p.smear = 0.0;
    p.write(id, from);
    let (rv, pc) = (fresh(&p), RefCell::new(p));
    let held = tone(300.0, 0.25);
    let (pre, sweep, post) = (blocks(3.0), blocks(sweep_s).max(1), blocks(8.0));
    let (mut l, mut r) = (Vec::new(), Vec::new());
    let drive = |b: usize| -> Blk { core::array::from_fn(|i| held(b * BLOCK_SIZE + i)) };
    for b in 0..pre + sweep + post {
        if b >= pre && b < pre + sweep {
            let x = (b - pre + 1) as f32 / sweep as f32;
            pc.borrow_mut().write(id, from + (to - from) * x);
        }
        let (ol, or) = bus(&rv, &pc)(&drive(b));
        l.extend(ol);
        r.extend(or);
    }
    let at = |blk: usize| blk * BLOCK_SIZE;
    let d2 = |a: usize, b: usize| max_d2(&l[a..b]).max(max_d2(&r[a..b]));
    // Judged over as long a stretch as the move's own, so a rare peak
    // weighs alike: the 2 s before the move, and the last 2 s, after the
    // diffuser has landed.
    let span = 2 * SR as usize;
    let steady = d2(at(pre) - span, at(pre));
    let settled = d2(l.len() - span, l.len());
    let moving = d2(at(pre), l.len() - span);
    let pk = |a: usize, b: usize| {
        l[a..b]
            .iter()
            .chain(&r[a..b])
            .fold(0.0f32, |m, v| m.max(v.abs()))
    };
    let base = pk(at(pre) - span, at(pre)).max(pk(l.len() - span, l.len()));
    (
        moving / steady.max(settled),
        pk(at(pre), l.len() - span) / base,
    )
}

/// SPREAD and DENSITY move under a held tone with no click (F2): the
/// move's d2 within 1.2× the tail's own, once the tone's level is
/// counted. Either move changes the tone's phase into a 3.5 s loop (SPREAD
/// through the diffuser, DENSITY through which taps sum it), so the old
/// and new phases beat and the tail's level swings, up to 1.7× for SPREAD
/// as for PRE-DLY (1.4×); d2 follows the level. DENSITY's weights ramp each
/// sample while they move, SPREAD's allpasses move 16 samples a crossfade.
#[test]
fn spread_and_density_move_smoothly_under_a_held_tone() {
    for (id, name) in [(ParamId(14), "DENSITY"), (ParamId(10), "SPREAD")] {
        for (from, to, sweep) in [
            (0.0, 1.0, 0.0),
            (1.0, 0.0, 0.0),
            (0.0, 1.0, 0.3),
            (0.45, 0.55, 0.0),
        ] {
            let (d2, level) = held_tone_move_ratio(id, from, to, sweep);
            println!("{name} {from} → {to} over {sweep} s: d2 ratio {d2:.2}, level {level:.2}");
            assert!(
                d2 <= 1.2 * level.max(1.0),
                "{name} {from} → {to} over {sweep} s: {d2} at level {level}"
            );
        }
    }
}

/// At MIX 1, a held pad's peak through HALL stays within 1 dB of QUAD's at
/// DENSITY 0 and 1, and DENSITY moves the loudness under 1 dB (F8).
#[test]
fn hall_peak_and_level_hold_across_density() {
    let quad = ReverbParams {
        mix: 1.0,
        ..ReverbParams::default()
    };
    let (qv, qc) = (fresh(&quad), RefCell::new(quad));
    let (_, qp) = common::rev::sustained_db(&mut bus(&qv, &qc));
    let mut level = Vec::new();
    for density in [0.0, 1.0] {
        let p = ReverbParams {
            density,
            ..hall(1.0)
        };
        let (rv, pc) = (fresh(&p), RefCell::new(p));
        let (a, ap) = common::rev::sustained_db(&mut bus(&rv, &pc));
        println!("DENSITY {density}: {a:.2} dB, peak {ap:.2} dBFS; QUAD peak {qp:.2}");
        assert!(
            ap <= qp + 1.0,
            "DENSITY {density}: peak {ap} over QUAD's {qp}"
        );
        level.push(a);
    }
    assert!((level[1] - level[0]).abs() <= 1.0, "{level:?}");
}

#[test]
fn hall_noise_and_loudness() {
    let (p, q) = (
        hall(0.5),
        ReverbParams {
            mix: 0.5,
            ..ReverbParams::default()
        },
    );
    let (rv, pc) = (fresh(&p), RefCell::new(p));
    let (qv, qc) = (fresh(&q), RefCell::new(q));
    check_sustained_loudness(&mut bus(&rv, &pc), &mut bus(&qv, &qc));
    // Each floor from a fresh engine: HALL's 2.5 s would still ring with
    // the pad. With the four shortest diffuser allpasses on f32 states it
    // sits 3.9 and 5.5 dB over QUAD's at START and DIFFUSE 1 (WET_HALL
    // 14.0): within ADR 0085's 4 and 6 dB again. QUAD's own floor fell 1 dB
    // when its allpass writes began to round (ADR 0396): 5.5 and 7.5.
    for (diffuse, extra) in [(p.diffuse, 5.5), (1.0, 7.5)] {
        let h = ReverbParams { diffuse, ..p };
        let (rv, pc) = (fresh(&h), RefCell::new(h));
        let (qv, qc) = (fresh(&q), RefCell::new(q));
        check_noise_floor(&mut bus(&rv, &pc), &mut bus(&qv, &qc), extra);
    }
}

/// The cached targets follow every move: DECAY, TONE, DAMP, then SIZE
/// turned mid-run; once the lengths land they equal a fresh engine's
/// primed at the final knobs.
#[test]
fn hall_targets_follow_decay_tone_damp_and_size() {
    let mut p = hall(1.0);
    let (mut e, mut arena) = hall_engine(&p);
    let (u, mut l, mut r) = ([0.0f32; HALF], [0.0; HALF], [0.0; HALF]);
    for b in 0..4_000 {
        match b {
            10 => p.time = 1.0,
            20 => p.tone = 0.9,
            25 => p.damping = 1.0,
            30 => p.size = 1.0,
            _ => {}
        }
        e.run(&mut arena, &u, &knobs_120(&p), &mut l, &mut r);
    }
    assert!(!e.moving(), "the move lands");
    let (fresh, _) = hall_engine(&p);
    assert_eq!(e.delays(), fresh.delays());
    let ((ta, da, g), (fta, fda, fg)) = (e.targets(), fresh.targets());
    assert_eq!((ta, da), (fta, fda));
    assert_eq!(g, fg, "stage-gain targets stale");
}

/// The return reaches exact zero within 1.5 × RT60 (plus the taps), from
/// a noise burst at the defaults, at SMEAR 1, and at DAMP 1, where the
/// dampers' coefficient sits under ½ (fc 1.5 kHz) and a rounding one-pole
/// would hold ±1 LSB of DC; and from a held 1 kHz tone at the plate.
#[test]
fn hall_falls_silent() {
    for (smear, damp, size, noise) in [
        (0.0, 0.3, 0.65, true),
        (1.0, 0.3, 0.65, true),
        (0.0, 1.0, 0.65, true),
        (0.0, 1.0, 0.0, false),
    ] {
        let mut p = hall(1.0);
        (p.time, p.smear, p.damping, p.size) = (0.0, smear, damp, size);
        let seconds = 0.5 + 1.5 * knobs_120(&p).rt60_s + 1.0;
        let (l, r) = if noise {
            noise_burst(&p, seconds)
        } else {
            let (rv, pc) = (fresh(&p), RefCell::new(p));
            let sine = tone(1_000.0, 0.25);
            run(
                &mut bus(&rv, &pc),
                &mut |i| if i < SR as usize / 2 { sine(i) } else { 0.0 },
                seconds,
            )
        };
        let last = 50 * MS;
        assert!(
            l[l.len() - last..]
                .iter()
                .chain(&r[r.len() - last..])
                .all(|&s| s == 0.0),
            "SMEAR {smear} DAMP {damp} SIZE {size}: still ringing"
        );
    }
}

/// H1's own case: the plate's 120 ms loop at DECAY 1 (10 s, a round trip
/// of 0.927), where R2's rounded i16 allpass states held a cycle 45 dB
/// down. HALL alone at 24 kHz, a 0.5 s noise burst, its SMEAR offsets
/// moving at SMEAR 1: the return is exactly 0 by 2 × RT60 + 1 s. (ROOM's
/// 1.5 × is 90 dB at the nominal rate; this burst stands 81 dB over the
/// LSB and HALL measures 11.9 s here, so its last LSBs go near 19 s.)
#[test]
fn hall_plate_at_10_s_falls_silent() {
    for (smear, damp) in [(0.0, 0.0), (1.0, 1.0)] {
        let mut p = hall(1.0);
        (p.smear, p.damping, p.size, p.time) = (smear, damp, 0.0, 1.0);
        let k = knobs_120(&p);
        let (mut e, mut arena) = hall_engine(&p);
        let full = k.smear_ms * PER_MS;
        let mut n = Noise(0x5eed);
        let ring = (SAMPLE_RATE / 2) as f32;
        let blocks = ((0.5 + 2.0 * k.rt60_s + 1.0) * ring) as usize / HALF;
        let (mut l, mut r) = ([0.0f32; HALF], [0.0; HALF]);
        let mut last = Vec::new();
        for b in 0..blocks {
            let u: [f32; HALF] = core::array::from_fn(|i| {
                if b * HALF + i < 12_000 {
                    0.5 * n.next()
                } else {
                    0.0
                }
            });
            // A slow sweep of both offsets over 0..2D: SMEAR moving.
            let x = |b: usize| (b as f32 * 0.003).sin();
            e.set_smear([0, 1].map(|m| {
                let ph = m as f32 * 1.7;
                (
                    full * (1.0 + x(b) * ph.cos()),
                    full * (1.0 + x(b + 1) * ph.cos()),
                )
            }));
            e.run(&mut arena, &u, &k, &mut l, &mut r);
            if b + 25 >= blocks {
                last.extend(l.iter().chain(&r).copied());
            }
        }
        let loud = last.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert_eq!(
            loud, 0.0,
            "SMEAR {smear} DAMP {damp}: still ringing at {loud} LSB"
        );
    }
}

/// HALL's TAIL draws its pre-delay gap; in the plate zone the gap closes,
/// as PRE-DLY plays (spec § PLATE is a zone of HALL: TAIL draws the
/// effective values).
#[test]
fn hall_tail_draws_the_effective_predelay() {
    use chimera_core::ui::glyph::tail_shape;
    let mut p = hall(0.5);
    p.predelay = 1.0;
    let gap = tail_shape(ReverbType::Hall, &knobs_120(&p));
    // 10 s over 60 columns: 125 ms is under the first.
    assert_eq!(gap[0], 0, "{gap:?}");
    p.size = 0.0;
    let plate = tail_shape(ReverbType::Hall, &knobs_120(&p));
    assert!(plate[0] > 0, "{plate:?}");
}
