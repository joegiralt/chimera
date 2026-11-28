// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// A loop is at least `MIN_PASS_SAMPLES · inc` frames, so at `inc` 16 on a
/// 64-frame window (which END widens to the floor) a pass, or a turn, comes
/// at most once in 16 output samples: one event a pass at XFADE 0. Folded
/// at XFADE ½ a pass is half the loop: a fade's start and its wrap in 8.
#[test]
fn pass_rate_is_bounded() {
    let held = held_plain(&sine(48_000, 100.7, 48_000), 48_000);
    let v = SourceView::strict(&held).unwrap();
    for m in [
        Mach::fwd(TapeModel::Walk),
        Mach::rev(TapeModel::Walk),
        Mach::ping(),
        Mach::fwd(TapeModel::Scrub),
    ] {
        let model = m.model;
        for xfade in [0.0, 0.5] {
            let p = TapeEngineParams {
                machine: TapeMachine::of(model),
                start: 0.5,
                end: 0.5 + 64.0 / 48_000.0,
                size: 0.0,
                xfade,
                motion: 1.0,
                ..TapeEngineParams::default()
            };
            let p = m.params(p);
            let mut e = fresh();
            e.set_pitch(4_800.0);
            e.note_on(127, &p, &v, SR);
            play(&mut e, &p, &v, 4);
            let before = e.events();
            let blocks = 200;
            play(&mut e, &p, &v, blocks);
            let per = (e.events() - before) as f32 / blocks as f32;
            let most = if xfade == 0.0 {
                B / MIN_PASS_SAMPLES as usize + 1
            } else {
                2 * B / (MIN_PASS_SAMPLES as usize / 2) + 1
            };
            assert!(
                per <= most as f32,
                "{m:?} XFADE {xfade}: {per} events a block, at most {most}"
            );
        }
    }
}

/// `inc` swept from 1 to 16 and back on SIZE 0: the floor rises from 96
/// to 256 frames and falls, each change latched at a wrap or a turn under
/// the crossfades, or followed while the head runs up to its first. A loop
/// this short at this speed has its own seams, so the sweep is held against
/// the same loop played at fixed speeds across the range: the floor's moves
/// add no step of their own. Swept over 60 and 300 blocks the head is still
/// running up from START to POSITION 0.3's loop as `inc` climbs (F1); over
/// 3,000 it is long in the loop.
#[test]
fn inc_sweep_across_the_floor_is_click_free() {
    let held = held_plain(&sine(48_000, 2_000.0, 48_000), 48_000);
    let v = SourceView::strict(&held).unwrap();
    let cents = |t: f32| 4_800.0 * (1.0 - (2.0 * t - 1.0).abs());
    for m in [
        Mach::fwd(TapeModel::Walk),
        Mach::rev(TapeModel::Walk),
        Mach::ping(),
        Mach::fwd(TapeModel::Scrub),
    ] {
        let model = m.model;
        let p = TapeEngineParams {
            machine: TapeMachine::of(model),
            size: 0.0,
            xfade: 0.5,
            position: 0.3,
            motion: 0.5,
            ..TapeEngineParams::default()
        };
        let p = m.params(p);
        let run = |blocks: usize, pitch: &dyn Fn(usize) -> f32| {
            let mut e = fresh();
            e.set_pitch(pitch(0));
            e.note_on(60, &p, &v, SR);
            let mut out = Vec::new();
            let mut b = [0.0; BLOCK_SIZE];
            for n in 0..blocks {
                e.set_pitch(pitch(n));
                e.render(&mut b, &p, &v, SR);
                out.extend_from_slice(&b);
            }
            max_step(&out[4 * B..])
        };
        // Every 200 cents: a loop's seams vary with its length.
        let fixed = (0..=24)
            .map(|k| {
                let c = 200.0 * k as f32;
                run(3_000, &|_| c)
            })
            .fold(0.0f32, f32::max);
        for blocks in [60, 300, 3_000] {
            let swept = run(blocks, &|n| cents(n as f32 / blocks as f32));
            assert!(
                swept <= 1.25 * fixed,
                "{m:?} over {blocks} blocks: swept {swept} against fixed {fixed}"
            );
        }
    }
}

/// The pitch dropping four octaves at once, again and again: the floor
/// falls from 256 frames to 96, but the pass in play still ends where it
/// was latched, under its fade. Applied at once, the shorter loop's end can
/// fall behind the head mid-pass, which splices. A ramp source shows any
/// jump; each block at the low pitch is held against that pitch's own run.
#[test]
fn pitch_drops_latch_the_floor_at_a_wrap() {
    let ramp: Vec<f32> = (0..48_000).map(|i| i as f32 / 24_000.0 - 1.0).collect();
    let held = held_plain(&ramp, 48_000);
    let v = SourceView::strict(&held).unwrap();
    let square = |n: usize| {
        if (n / 13).is_multiple_of(2) {
            4_800.0
        } else {
            0.0
        }
    };
    for m in [
        Mach::fwd(TapeModel::Walk),
        Mach::rev(TapeModel::Walk),
        Mach::ping(),
        Mach::fwd(TapeModel::Scrub),
    ] {
        let model = m.model;
        let p = TapeEngineParams {
            machine: TapeMachine::of(model),
            size: 0.0,
            xfade: 0.1,
            position: 0.3,
            motion: if model == TapeModel::Scrub { 0.5 } else { 0.0 },
            ..TapeEngineParams::default()
        };
        let p = m.params(p);
        let run = |pitch: &dyn Fn(usize) -> f32| {
            let mut e = fresh();
            e.set_pitch(pitch(0));
            e.note_on(60, &p, &v, SR);
            let mut out = Vec::new();
            let mut b = [0.0; BLOCK_SIZE];
            for n in 0..1_200 {
                e.set_pitch(pitch(n));
                e.render(&mut b, &p, &v, SR);
                out.extend_from_slice(&b);
            }
            out
        };
        let low = max_step(&run(&|_| 0.0)[4 * B..]);
        let out = run(&square);
        // Blocks wholly at the low pitch: the drop's own block ramps.
        let worst = (4..1_200)
            .filter(|&n| square(n) == 0.0 && square(n - 1) == 0.0)
            .map(|n| max_step(&out[n * B - 1..(n + 1) * B]))
            .fold(0.0f32, f32::max);
        assert!(
            worst <= 1.5 * low,
            "{m:?}: {worst} after a drop, against {low}"
        );
    }
}
