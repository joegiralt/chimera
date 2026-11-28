// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// CUSTOM's cursor eases the short way: across 11 and 0 it moves one
/// note, not round the circle.
#[test]
fn the_cursor_eases_the_short_way() {
    use chimera_core::ui::animation::nearest;
    let nearest_turn = |from, to: u8| nearest(from, to as f32, 12.0);
    assert_eq!(nearest_turn(0.0, 11), -1.0);
    assert_eq!(nearest_turn(11.0, 0), 12.0);
    assert_eq!(nearest_turn(-1.0, 11), -1.0);
    assert_eq!(nearest_turn(12.0, 1), 13.0);
    assert_eq!(nearest_turn(3.0, 5), 5.0);
    assert_eq!(nearest_turn(2.5, 8), 8.0);
    assert_eq!(nearest_turn(2.0, 9), -3.0);
    // Mid-ease, the circle draws between the two notes, near the top.
    let mut ui = Box::new(screen::ui_for("orbit_custom"));
    feed(&mut ui, Input::turn(A, -6)); // 6 → 0
    screen::settle(&mut ui);
    feed(&mut ui, Input::turn(A, -1)); // 0 → 11
    let mid = screen::render_ui(&ui).px;
    ui.update(chimera_core::ui::animation::UiTick::for_test());
    let moving = screen::render_ui(&ui).px;
    screen::settle(&mut ui);
    let rest = screen::render_ui(&ui).px;
    assert!(mid != moving && moving != rest, "it eases");
    assert_eq!(ui.orbit().cursor, 11);
    // The circle's lower half (y 112..180) never sees the cursor pass.
    let low = |px: &[u16]| px[112 * screen::W..180 * screen::W].to_vec();
    assert!(low(&moving) == low(&rest), "not round the bottom");
}

/// ORB at phase 0.3, ring 1 just fired: every ring's steps round its
/// circle, a hit filled, an accent ringed in INK2, the step under the
/// clock lit, ring 5 dark (muted); the progression's first segment lit;
/// the sweep at 0.3 of the turn. One tick after ring 1 fires again its
/// step flashes, and is back by the third.
#[test]
fn orb_page_golden() {
    use chimera_core::orbit::RingIdx;
    use chimera_core::orbit::euclid::accents;
    use chimera_core::ui::animation::UiTick;
    use chimera_core::ui::orbit::draw::{BAND_R, orb_xy, ring_r};
    let ui = screen::ui_for("orbit_orb");
    assert_eq!(ui.page_def().id, ORBIT_ORB.id);
    let fb = render("orbit_orb");
    let scene = Scene::init();
    let phase = screen::phase(0.3);
    let step_xy = |r: RingIdx, i: usize, n: usize| orb_xy(i as f32 / n as f32, ring_r(r) as f32);
    for r in RingIdx::ALL {
        let ring = &scene.rings[r.get() as usize].ring;
        let mask = ring.hits_mask();
        let steps = ring.fill().steps();
        let n = steps.get() as usize;
        let now = step_at(phase, steps) as usize;
        let accented = accents(mask, ring.accent());
        for i in 0..n {
            let (x, y) = step_xy(r, i, n);
            let want = match (ring.mute, mask.is_hit(i), i == now) {
                (true, true, _) => theme::PILL_EDGE,
                (true, false, _) => theme::FAINT,
                (false, true, true) => theme::INK,
                (false, true, false) => theme::ACCENT,
                (false, false, _) => theme::BAR_REST,
            };
            assert_eq!(fb.at(x, y), want, "ring {} step {i}", r.get() + 1);
            if accented.is_hit(i) && !ring.mute {
                assert_eq!(
                    fb.at(x + 4, y),
                    theme::INK2,
                    "ring {} accent {i}",
                    r.get() + 1
                );
            }
        }
    }
    assert!(scene.rings[4].ring.mute, "ring 5 is the muted one");

    // The progression: four segments, the first lit while it plays.
    let segs = scene.chords.segs.get() as usize;
    assert_eq!(segs, 4);
    for s in 0..segs {
        let (x, y) = orb_xy((s as f32 + 0.5) / segs as f32, BAND_R as f32);
        let want = if s == 0 {
            theme::ACCENT
        } else {
            theme::ACCENT_SOFT
        };
        assert_eq!(fb.at(x, y), want, "segment {s}");
    }

    // The sweep: a line at 0.3 of the turn, between the outer rings.
    let mid = (ring_r(RingIdx::ALL[0]) + ring_r(RingIdx::ALL[1])) as f32 / 2.0;
    let (x, y) = orb_xy(0.3, mid);
    let near = (-1..=1).flat_map(|dx| (-1..=1).map(move |dy| (x + dx, y + dy)));
    assert!(
        near.clone().any(|(x, y)| fb.at(x, y) == theme::MID),
        "the hand at 0.3"
    );
    let (x, y) = orb_xy(0.8, mid);
    assert_eq!(fb.at(x, y), theme::BG, "no hand across");

    // Ring 1 fires again: its step flashes, larger, and fades by the third tick.
    let mut ui = Box::new(ui);
    let r1 = RingIdx::ALL[0];
    let steps = scene.rings[0].ring.fill().steps();
    let (x, y) = step_xy(r1, step_at(phase, steps) as usize, steps.get() as usize);
    let at_rest = screen::render_ui(&ui);
    assert_eq!(at_rest.at(x + 3, y), theme::BG, "at rest, a small dot");
    let mut v = screen::orb_view(0.3);
    v.rings[0].fired = 2;
    ui.set_orbit_view(&v);
    ui.update(UiTick::for_test());
    let lit = screen::render_ui(&ui);
    assert_eq!(lit.at(x + 3, y), theme::INK, "the flash");
    ui.update(UiTick::for_test());
    ui.update(UiTick::for_test());
    assert!(
        screen::render_ui(&ui).px == at_rest.px,
        "back by the third tick"
    );
}

/// ORB's encoders: A picks the ring, one to five; F sets the BPM.
#[test]
fn orb_encoders() {
    use chimera_hal::EncoderId::F;
    let mut ui = Box::new(crate::screen::stack_ui());
    hold(&mut ui, Seq);
    assert_eq!(ui.page_def().id, ORBIT_ORB.id);
    let ring = |ui: &UiState| ui.location().orbit().unwrap().ring().get();
    assert_eq!(ring(&ui), 0);
    feed(&mut ui, Input::turn(A, 2));
    assert_eq!(ring(&ui), 2);
    assert_eq!(ui.page_def().id, ORBIT_ORB.id);
    feed(&mut ui, Input::turn(A, 9));
    assert_eq!(ring(&ui), 4);
    feed(&mut ui, Input::turn(A, -9));
    assert_eq!(ring(&ui), 0);
    let bpm = |ui: &UiState| ui.project().orbit().bpm.get();
    assert_eq!(bpm(&ui), 120);
    feed(&mut ui, Input::turn(F, 5));
    assert_eq!(bpm(&ui), 125);
    feed(&mut ui, Input::turn(F, -10));
    assert_eq!(bpm(&ui), 115);
}

/// Under a MIDI clock F is inert: the internal BPM waits for the fallback.
/// Back on the internal clock it turns again.
#[test]
fn orb_bpm_is_inert_under_midi() {
    use chimera_core::orbit::runner::OrbitView;
    use chimera_hal::EncoderId::F;
    let mut ui = Box::new(crate::screen::stack_ui());
    hold(&mut ui, Seq);
    let bpm = |ui: &UiState| ui.project().orbit().bpm.get();
    ui.set_orbit_view(&screen::midi_view(0.0));
    feed(&mut ui, Input::turn(F, 5));
    assert_eq!(bpm(&ui), 120, "dimmed under MIDI");
    ui.set_orbit_view(&OrbitView::default());
    feed(&mut ui, Input::turn(F, 5));
    assert_eq!(bpm(&ui), 125);
}

/// `OrbitStatus::IDLE` is what `of` makes of the runner's first view:
/// the two derivations can't drift.
#[test]
fn idle_is_the_first_view() {
    use chimera_core::orbit::runner::OrbitView;
    use chimera_core::ui::orbit::OrbitStatus;
    assert_eq!(OrbitStatus::IDLE, OrbitStatus::of(&OrbitView::default()));
}
