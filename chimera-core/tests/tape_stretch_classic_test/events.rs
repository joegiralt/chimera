// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Splices come once a D-TIME/2 at most, and a grain wraps at most once in
/// `WRAP_SAMPLES` samples (a block): at `inc` 16 on the shortest window, at
/// the shortest D-TIME, a block holds at most one splice and the two
/// grains' wraps.
#[test]
fn event_rate_is_bounded() {
    let held = held_plain(&sine(48_000, P, 48_000), 48_000);
    tiny_events(&held, P, true);
    // Sources under the floor: grains wrap in the loop; those of a
    // waveform loop more than once in 16 samples, bare.
    for frames in [64, 100] {
        let held = held_plain(&sine(48_000, frames as f32 / 2.0, frames), 48_000);
        tiny_events(&held, frames as f32 / 2.0, false);
    }
}

/// `event_rate_is_bounded` on `held` (period `period`), at the shortest
/// window and D-TIME at `inc` 16.
fn tiny_events(held: &[u8], period: f32, counted: bool) {
    let v = SourceView::strict(held).unwrap();
    for kind in [StretchType::Mono, StretchType::Poly] {
        let p = TapeEngineParams {
            start: 0.5,
            end: 0.5,
            size: 0.0,
            motion: 1.0,
            ..stretch(kind, period)
        };
        let mut e = fresh();
        e.set_pitch(4_800.0);
        e.note_on(127, &p, &v, SR);
        run(&mut e, &|_| p, &v, 4);
        let before = e.events();
        let blocks = 300;
        let (out, probes, _) = run(&mut e, &|_| p, &v, blocks);
        // A waveform loop's grains stay within a stride of their window.
        let reach = v.frames() + INC_MAX as u32;
        for pr in &probes {
            assert!(pr.head <= reach && pr.other.unwrap() <= reach, "{pr:?}");
        }
        let per = (e.events() - before) as f32 / blocks as f32;
        let most = 1 + 2 * B / WRAP_SAMPLES as usize;
        assert!(
            !counted || per <= most as f32,
            "{kind:?}, {} frames: {per} a block, at most {most}",
            v.frames()
        );
        assert!(out.iter().all(|y| y.is_finite()));
    }
}

/// SIZE 1 at +12 st, MOTION 0.5: every grain starts where time is, the
/// window's end included (no frozen time there): within a frame of `T`.
#[test]
fn time_moves_at_high_pitch() {
    let held = held_plain(&sine(48_000, P, 96_000), 48_000);
    let v = SourceView::strict(&held).unwrap();
    let p = TapeEngineParams {
        size: 1.0,
        motion: 0.5,
        ..stretch(StretchType::Poly, 0.0)
    };
    let mut e = fresh();
    e.set_pitch(1_200.0);
    e.note_on(60, &p, &v, SR);
    let (_, probes, clocks) = run(&mut e, &|_| p, &v, 1_600);
    // The grains' window: frames 1 to 95 998.
    let w = 96_000 - 3;
    let mut latest = 0;
    for (b, (c, pr)) in clocks.windows(2).zip(&probes[1..]).enumerate() {
        if c[1].pos < c[0].pos {
            // The new grain's start: its head less what it read since, at
            // `inc` 2, unwrapped.
            let at = (b + 2) * B - c[1].pos as usize;
            let start = (pr.other.unwrap() as usize - 1 + w - 2 * c[1].pos as usize) % w;
            assert!(start.abs_diff(at % w) <= 1, "splice at {at}: {start}");
            latest = latest.max(start);
        }
    }
    let fade = 2 * (d_time_s(1.0) * 24_000.0) as usize;
    assert!(latest + fade >= w, "grains start no later than {latest}");
}

/// Each splice starts its grain at `T` as it stands at that sample: POLY
/// at 0.5× time, the new grain's head at a splice block's end is
/// `T(splice) + pos` within a frame.
#[test]
fn splices_start_at_the_time_pointer() {
    let held = held_plain(&sine(48_000, P, 96_000), 48_000);
    let v = SourceView::strict(&held).unwrap();
    let p = TapeEngineParams {
        size: 0.13,
        motion: HALF_SPEED,
        ..stretch(StretchType::Poly, 0.0)
    };
    let mut e = fresh();
    e.note_on(60, &p, &v, SR);
    let (_, probes, clocks) = run(&mut e, &|_| p, &v, 600);
    let mut n = 0;
    for (b, (c, pr)) in clocks.windows(2).zip(&probes[1..]).enumerate() {
        if c[1].pos < c[0].pos {
            let at = (b + 2) * B - c[1].pos as usize;
            let want = at as f64 * 0.5 + c[1].pos as f64;
            let got = pr.other.unwrap() as f64;
            assert!(
                (got - want).abs() <= 1.0,
                "splice at {at}: {got} against {want}"
            );
            n += 1;
        }
    }
    assert!(n > 20);
}

/// END lowered past the first grain while it runs up: it wraps back in the
/// window from where it read, so the output carries on without a step.
#[test]
fn end_moved_in_the_run_up_is_click_free() {
    let held = held_plain(&sine(48_000, P, 48_000), 48_000);
    let v = SourceView::strict(&held).unwrap();
    let own = own(&v);
    let p = |n: usize| TapeEngineParams {
        position: 0.5,
        size: 1.0,
        motion: 0.5,
        end: if n < 5 { 1.0 } else { 0.1 },
        ..stretch(StretchType::Poly, 0.0)
    };
    let mut e = fresh();
    e.note_on(60, &p(0), &v, SR);
    let (out, probes, _) = run(&mut e, &p, &v, 40);
    assert!(probes[6].head < 4_800, "it wrapped: {:?}", probes[6]);
    let step = max_step(&out[B..]);
    assert!(step <= 1.1 * own.0, "{step} against {own:?}");
}

/// SIZE grown from 0 to 1 while the first fade runs up: its gain is
/// re-aimed each block, so it climbs to exactly 1 as the fade ends and
/// never past it.
#[test]
fn run_up_gain_lands_on_one() {
    let held = held_plain(&sine(48_000, P, 48_000), 48_000);
    let v = SourceView::strict(&held).unwrap();
    let p = |n: usize| TapeEngineParams {
        size: if n == 0 { 0.0 } else { 1.0 },
        motion: 0.5,
        ..stretch(StretchType::Poly, 0.0)
    };
    let mut e = fresh();
    e.note_on(60, &p(0), &v, SR);
    let (_, probes, clocks) = run(&mut e, &p, &v, 200);
    let first = clocks
        .iter()
        .position(|c| c.pos < B as u32 && c.len > 1_000);
    let n = first.unwrap_or(clocks.len()).max(2);
    for (k, pr) in probes[..n - 1].iter().enumerate() {
        assert!(pr.gain <= 1.0 + 1e-5, "block {k}: gain {}", pr.gain);
    }
    let before = &probes[n - 2];
    let c = clocks[n - 2];
    let want = c.gain();
    assert!(
        (before.gain - want).abs() < 0.05,
        "{} against {want}",
        before.gain
    );
}

/// A note-on on a sounding STRETCH ramps from where the output was; `hold`
/// before a fresh note starts it from 0.
#[test]
fn retrigger_ramps_from_last() {
    let held = held_plain(&sine(48_000, P, 48_000), 48_000);
    let v = SourceView::strict(&held).unwrap();
    let p = TapeEngineParams {
        motion: 0.5,
        size: 0.2,
        ..stretch(StretchType::Mono, P)
    };
    let mut e = fresh();
    e.note_on(60, &p, &v, SR);
    let (mut out, _, _) = run(&mut e, &|_| p, &v, 20);
    let steady = max_step(&out[B..]);
    for position in [0.0, 50.0 / 48_000.0, 0.3] {
        let q = TapeEngineParams { position, ..p };
        e.note_on(60, &q, &v, SR);
        out.extend(run(&mut e, &|_| q, &v, 4).0);
    }
    let worst = max_step(&out[B..]);
    assert!(worst <= 2.0 * steady, "{worst} against {steady}");

    assert!(out[out.len() - 1].abs() > 0.05, "ends off zero");
    e.hold();
    e.note_on(60, &TapeEngineParams { position: 0.3, ..p }, &v, SR);
    assert_eq!(run(&mut e, &|_| p, &v, 1).0[0], 0.0);
}
