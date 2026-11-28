// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Host time a sample of `blocks` blocks of `p` on `v` at `(note, pitch)`:
/// the best of seven.
fn host_time(p: TapeEngineParams, v: &SourceView<'_>, (n, c): (u8, f32), blocks: usize) -> f64 {
    let mut best = f64::MAX;
    for _ in 0..7 {
        let mut e = fresh();
        e.set_pitch(c);
        e.note_on(n, &p, v, SR);
        let mut b = [0.0; B];
        let t = std::time::Instant::now();
        for _ in 0..blocks {
            e.render(&mut b, &p, v, SR);
            std::hint::black_box(&b);
        }
        best = best.min(t.elapsed().as_secs_f64());
    }
    best
}

/// STRETCH's per-call work (spec § 5) in host time: MONO at the shortest
/// D-TIME and `inc` 16 on the shortest window (a splice in 240 samples, a
/// grain wrapping once in `WRAP_SAMPLES`) against the same on a window it
/// never wraps in. The bill's basis is the M7 count: the same loop as
/// LOOP's fade path (217) and these events amortised; the host's ratio to
/// LOOP's fade path is printed beside it, for the record.
///
/// Host timing is load-sensitive: run it alone, `cargo test --release -p
/// chimera-core --test tape_stretch_test stretch_costs -- --ignored`.
#[test]
#[ignore = "load-sensitive host timing; the bench rows replace it"]
fn stretch_costs_within_its_bill() {
    let long = held_plain(&sine(48_000, 100.7, 480_000), 48_000);
    let lv = SourceView::strict(&long).unwrap();
    let blocks = 20_000;
    let at_clamp = (127, 4_800.0);
    let fade = host_time(
        TapeEngineParams {
            xfade: 0.5,
            ..TapeEngineParams::default()
        },
        &lv,
        at_clamp,
        blocks,
    );
    let [short, long] = [0.0, 1.0].map(|end| {
        let p = TapeEngineParams {
            end,
            size: 0.0,
            motion: 1.0,
            ..stretch(StretchType::Mono, 100.7)
        };
        host_time(p, &lv, at_clamp, blocks)
    });
    eprintln!(
        "STRETCH at inc 16: {:.2} × LOOP's fade path on the shortest window, {:.2} on a long one",
        short / fade,
        long / fade
    );
    // Sources under the floor: waveform loops, wrapped inline.
    for frames in [64u32, 400] {
        let held = held_plain(&sine(48_000, frames as f32 / 2.0, frames), 48_000);
        let tv = SourceView::strict(&held).unwrap();
        let p = TapeEngineParams {
            size: 0.0,
            motion: 1.0,
            ..stretch(StretchType::Mono, frames as f32 / 2.0)
        };
        let ratio = host_time(p, &tv, at_clamp, blocks) / fade;
        eprintln!(
            "STRETCH on {frames} frames at inc 16: {ratio:.2} × LOOP's fade path, {:.2} × its long run",
            ratio * fade / long
        );
        let slack = if cfg!(debug_assertions) { 1.5 } else { 1.0 };
        assert!(ratio * fade / long <= slack * 1.15, "{frames} frames");
    }
    let events = short / long;
    eprintln!(
        "its events: {:.3} × the plain run (the M7 count amortises 7 %)",
        events
    );
    let slack = if cfg!(debug_assertions) { 1.5 } else { 1.0 };
    assert!(events <= slack * 1.10, "events cost {events:.3} × the run");
}
