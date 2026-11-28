// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// One UI frame each `FRAME_MS` of 4 ms passes, VA's home showing WAVE1
/// at slot 0; WAVE1's played place and its cell's, after each frame.
fn frames(b: &mut Bench, n: u32, mut each: impl FnMut(u32, f32, f32)) {
    for f in 1..=n {
        b.passes((FRAME_MS / PASS_MS) as usize);
        b.ui.update(UiTick::for_test());
        each(
            f * FRAME_MS,
            b.played(WAVE1),
            b.ui.renderer.anim[0].current(),
        );
    }
}

/// VA, WAVE1 on CC 20 at 0, a note sounding, its cell shown and settled.
fn wave1_at_rest() -> Bench {
    let mut b = Bench::new(Sound::plain_init(EngineType::Va));
    b.map(P1, 20, WAVE1);
    b.pass(&[(20, 0)]);
    b.note();
    assert_eq!(b.ui.page_def().id, VA_HOME.id);
    frames(&mut b, 40, |_, _, _| {});
    assert_eq!(b.ui.renderer.anim[0].current(), 0.0);
    b
}

/// A single CC after silence (spec § 5): the sound crosses in the 15 ms
/// floor plus the 30 ms knob glide, and the cell shows it as quickly,
/// lerped, never a snap: on the unit it crawled for a second.
#[test]
fn a_cc_jump_shows_as_fast_as_it_sounds() {
    let mut b = wave1_at_rest();
    b.pass(&[(20, 127)]);
    // Played: a 15 ms ramp, then the one-pole's τ.
    b.passes(((15 + 30) / PASS_MS) as usize);
    assert!(b.played(WAVE1) > 0.6, "{} at 45 ms", b.played(WAVE1));
    let mut first = None;
    frames(&mut b, 6, |ms, played, cell| {
        first.get_or_insert(cell);
        if ms >= 200 {
            assert_eq!(shown(played), 127, "played at {ms} ms");
            assert_eq!(shown(cell), 127, "shown {cell} at {ms} ms");
        }
    });
    assert!(first.unwrap() < 1.0, "the cell lerps, never snaps");
}

/// A sweep to each end at 5 ms a step: the cell shows the end within
/// 200 ms of the last CC, as the sound has it.
#[test]
fn a_swept_end_shows_promptly() {
    let mut b = wave1_at_rest();
    for (from, to) in [(0u8, 127u8), (127, 0)] {
        let up = to > from;
        for k in 0..=127u8 {
            let v = if up { k } else { 127 - k };
            b.pass_with(vec![b.ev(P1, 20, v)], None, 5, 4);
            if k % 10 == 0 {
                b.ui.update(UiTick::for_test());
            }
        }
        frames(&mut b, 4, |_, _, _| {});
        assert_eq!(shown(b.played(WAVE1)), to, "played");
        assert_eq!(shown(b.ui.renderer.anim[0].current()), to, "shown");
    }
}
