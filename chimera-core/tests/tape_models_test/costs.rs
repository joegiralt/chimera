// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Host time a sample of `blocks` blocks of `p(block)` on `v`, at `note`
/// and `pitch`: the best of seven.
fn host_time(
    p: &dyn Fn(usize) -> TapeEngineParams,
    v: &SourceView<'_>,
    (note, pitch): (u8, f32),
    blocks: usize,
) -> f64 {
    use std::time::Instant;
    let mut best = f64::MAX;
    for _ in 0..7 {
        let mut e = fresh();
        e.set_pitch(pitch);
        e.note_on(note, &p(0), v, SR);
        let mut b = [0.0; BLOCK_SIZE];
        let t = Instant::now();
        for n in 0..blocks {
            e.render(&mut b, &p(n), v, SR);
            std::hint::black_box(&b);
        }
        best = best.min(t.elapsed().as_secs_f64());
    }
    best
}

/// The worst cases for events and per-call work (H2, N2), the `TAPE TINY`
/// bench rows, in host time against LOOP's fade path (a long loop at
/// neutral XFADE ½, where every pass fades):
/// - each model at SIZE 0 and `inc` 16 on the shortest source (64 frames);
/// - each model in its shortest legal loop at `inc` 16 (SIZE 0 on 8 kHz
///   sources: 256 frames, `MIN_PASS_SAMPLES · inc`), XFADE ½; PING-PONG
///   clamping there under a POSITION square wave.
///
/// Each is held under its model's bill: host time over LOOP's fade path,
/// times that path's 217 instructions, is an M7 estimate, billed at
/// × 1.46 × 1.1 + 12 a head; 5 % is left for the host's noise (in release;
/// `cargo test --release` measured the bills). The bench rows replace
/// these.
///
/// Host timing is load-sensitive, so it doesn't run by default: run it
/// alone on a quiet machine with `cargo test --release -p chimera-core
/// --test tape_models_test tiny_loops -- --ignored`.
#[test]
#[ignore = "load-sensitive host timing; the bench rows replace it"]
fn tiny_loops_cost_within_their_bills() {
    let tiny = held_plain(
        &[0.9, -0.7, 0.4, -0.2, 0.6, -0.1, 0.3, -0.8].repeat(8),
        48_000,
    );
    let tv = SourceView::strict(&tiny).unwrap();
    // At 8 kHz, SIZE 0's 2 ms is 16 frames: the loop is MIN_LOOP_FRAMES.
    let slow = held_plain(&sine(8_000, 100.7, 80_000), 8_000);
    let sv = SourceView::strict(&slow).unwrap();
    let long = held_plain(&sine(48_000, 100.7, 480_000), 48_000);
    let lv = SourceView::strict(&long).unwrap();
    let blocks = 20_000;
    let fade = host_time(
        &|_| TapeEngineParams {
            xfade: 0.5,
            ..TapeEngineParams::default()
        },
        &lv,
        (60, 0.0),
        blocks,
    );
    let at_clamp = (127, 4_800.0);
    let bill = |m: (TapeModel, Direction)| match m {
        (TapeModel::Walk, Direction::Ping) => PING_PONG_BILL,
        (TapeModel::Walk, _) => LOOP_BILL,
        _ => SCRUB_BILL,
    };
    let mut rows: Vec<(String, (TapeModel, Direction), f64)> = Vec::new();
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
            motion: 1.0,
            ..TapeEngineParams::default()
        };
        let p = m.params(p);
        let t = host_time(&|_| p, &tv, at_clamp, blocks);
        rows.push((format!("{m:?}, 64 frames"), (model, m.mode), t));
    }
    for m in [Mach::fwd(TapeModel::Walk), Mach::rev(TapeModel::Walk)] {
        let model = m.model;
        let p = TapeEngineParams {
            machine: TapeMachine::of(model),
            size: 0.0,
            xfade: 0.5,
            ..TapeEngineParams::default()
        };
        let p = m.params(p);
        let t = host_time(&|_| p, &sv, at_clamp, blocks);
        rows.push((format!("{m:?}, shortest loop"), (model, m.mode), t));
    }
    let square = |n: usize| TapeEngineParams {
        machine: TapeMachine::Walk,
        direction: Direction::Ping,
        size: 0.0,
        position: if (n / 8).is_multiple_of(2) { 0.0 } else { 1.0 },
        ..TapeEngineParams::default()
    };
    let t = host_time(&square, &sv, at_clamp, blocks);
    rows.push((
        "PingPong, shortest loop, clamping".into(),
        (TapeModel::Walk, Direction::Ping),
        t,
    ));
    let scrub = TapeEngineParams {
        machine: TapeMachine::Scrub,
        size: 0.0,
        xfade: 0.5,
        motion: 1.0,
        ..TapeEngineParams::default()
    };
    let t = host_time(&|_| scrub, &sv, at_clamp, blocks);
    rows.push((
        "Scrub, shortest loop".into(),
        (TapeModel::Scrub, Direction::Loop),
        t,
    ));
    for (name, model, t) in rows {
        let ratio = t / fade;
        let cycles = ratio * 217.0 * 1.46 * 1.1 + 24.0;
        eprintln!("{name}: {ratio:.2} × LOOP's fade, about {cycles:.0} cycles");
        // A debug build's code is not the firmware's: there, only a gross
        // regression (an event costing a block's work) is caught.
        let slack = if cfg!(debug_assertions) { 1.5 } else { 1.05 };
        assert!(
            cycles <= slack * bill(model),
            "{name}: about {cycles:.0} cycles, billed {}",
            bill(model)
        );
    }
}

/// TRANSWAVE's bills (spec § 5), in host time against LOOP's fade path as
/// `tiny_loops_cost_within_their_bills` measures, the block's own work
/// included: a 32-frame table at top 1 024 scanned at MOTION 1, SIZE 1,
/// two heads; and a pitch route stepping up 12 st a block through six
/// levels (a drop each block) and back at once (held a block, then a rise
/// of six), so seven blocks in eight change level and read four heads, the
/// eighth taken out at the steady path's time.
///
/// Host timing is load-sensitive: run it alone, `cargo test --release -p
/// chimera-core --test tape_models_test transwave_costs -- --ignored`.
#[test]
#[ignore = "load-sensitive host timing; the bench rows replace it"]
fn transwave_costs_within_its_bills() {
    let long = held_plain(&sine(48_000, 100.7, 480_000), 48_000);
    let lv = SourceView::strict(&long).unwrap();
    let held = held_transwave(1_024, 32, |f, h| (f + 1) as f32 * 0.01 / h as f32);
    let wv = SourceView::strict(&held).unwrap();
    let blocks = 24_000;
    let fade = host_time(
        &|_| TapeEngineParams {
            xfade: 0.5,
            ..TapeEngineParams::default()
        },
        &lv,
        (60, 0.0),
        blocks,
    );
    let scan = |_| TapeEngineParams {
        machine: TapeMachine::Wave,
        position: 0.5,
        motion: 1.0,
        size: 1.0,
        ..TapeEngineParams::default()
    };
    let steady = host_time(&scan, &wv, (24, 0.0), blocks) / fade;
    // Seven changes in eight blocks; `host_time` only sets the pitch at the
    // note-on, so the pattern runs here, best of seven.
    let mut best = f64::MAX;
    for _ in 0..7 {
        let mut e = fresh();
        e.note_on(24, &scan(0), &wv, SR);
        let mut b = [0.0; BLOCK_SIZE];
        let t = std::time::Instant::now();
        for n in 0..blocks {
            let k = n % 8;
            e.set_pitch(if k < 7 { 1_200.0 * k as f32 } else { 0.0 });
            e.render(&mut b, &scan(n), &wv, SR);
            std::hint::black_box(&b);
        }
        best = best.min(t.elapsed().as_secs_f64());
    }
    let mixed = best / fade;
    let change = (8.0 * mixed - steady) / 7.0;
    let slack = if cfg!(debug_assertions) { 1.5 } else { 1.05 };
    for (name, ratio, heads, bill) in [
        ("steady", steady, 2.0, WAVE_BILL),
        ("level change", change, 4.0, WAVE_CHANGE_BILL),
    ] {
        let cycles = ratio * 217.0 * 1.46 * 1.1 + 12.0 * heads;
        eprintln!("TRANSWAVE {name}: {ratio:.2} × LOOP's fade, about {cycles:.0} cycles");
        assert!(
            cycles <= slack * bill,
            "{name}: about {cycles:.0}, billed {bill}"
        );
    }
}
