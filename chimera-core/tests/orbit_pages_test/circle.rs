// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Ring 3 of the init scene at phase 0.3, playing: every step a dot on the
/// band's centre line, a hit filled, the step under the clock lit.
#[test]
fn ring_rhythm_golden() {
    let ui = screen::ui_for("orbit_rhythm");
    assert_eq!(ui.page_def().id, ORBIT_RHYTHM.id);
    let fb = render("orbit_rhythm");
    let ring = Scene::init().rings[2].ring;
    let mask = ring.hits_mask();
    let steps = ring.fill().steps();
    assert_eq!((steps.get(), mask.hits()), (1, 1));
    let n = steps.get() as usize;
    let now = step_at(screen::phase(0.3), steps) as usize;
    let w = (theme::VIZ_RIGHT - theme::VIZ_LEFT) as f32 / n as f32;
    for i in 0..n {
        let x = theme::VIZ_LEFT + (w * (i as f32 + 0.5)) as i32;
        let centre = fb.at(x, theme::VIZ_BAND_MID);
        let want = match (mask.is_hit(i), i == now) {
            (true, true) => theme::INK,
            (true, false) => theme::ACCENT,
            (false, _) => theme::BAR_REST,
        };
        assert_eq!(centre, want, "step {i}");
        let top = fb.at(x, theme::VIZ_BAND_MID - 14);
        let lit = if i == now {
            theme::ACCENT_SOFT
        } else {
            theme::BG
        };
        assert_eq!(top, lit, "the clock's step {i}");
    }
}

/// ORB › CUSTOM, the controller ruling (ADR 0079, amended 2026-10-03):
/// SCALE (C) turned to CUSTOM opens the circle on the scale it was; A
/// walks the cursor, B sets and clears; the root stays; EDIT on ORB opens
/// it whichever cell was turned last (named: ADR 0084).
#[test]
fn orb_custom_circle() {
    let mut ui = Box::new(crate::screen::stack_ui());
    let chords = |ui: &UiState| ui.project().orbit().live().chords;
    let page = |ui: &UiState| ui.page_def().id;
    hold(&mut ui, Seq);
    assert_eq!(page(&ui), ORBIT_ORB.id);
    assert_eq!(chords(&ui).scale, ScaleKind::Minor);

    // SCALE (C) from MINOR up to CUSTOM: the circle, holding MINOR.
    feed(&mut ui, Input::turn(C, 9));
    assert_eq!(chords(&ui).scale, ScaleKind::Custom);
    assert_eq!(page(&ui), ORBIT_CUSTOM.id);
    assert_eq!(chords(&ui).custom, Scale::MINOR);

    // A: the cursor round the 12, both ways.
    assert_eq!(ui.orbit().cursor, 0);
    feed(&mut ui, Input::turn(A, 13));
    assert_eq!(ui.orbit().cursor, 1);
    feed(&mut ui, Input::turn(A, -2));
    assert_eq!(ui.orbit().cursor, 11);
    feed(&mut ui, Input::turn(A, 2));
    assert_eq!(ui.orbit().cursor, 1);

    // B right sets the minor second, again and again; left clears it.
    let has = |ui: &UiState, i: usize| chords(ui).custom.contains(Interval::ALL[i]);
    assert!(!has(&ui, 1));
    for _ in 0..2 {
        feed(&mut ui, Input::turn(B, 3));
        assert!(has(&ui, 1));
    }
    let set = chords(&ui).custom;
    for _ in 0..2 {
        feed(&mut ui, Input::turn(B, -1));
        assert!(!has(&ui, 1));
    }
    assert_eq!(chords(&ui).custom, set.toggle(Interval::ALL[1]));

    // The root can't be cleared.
    feed(&mut ui, Input::turn(A, -1));
    assert_eq!(ui.orbit().cursor, 0);
    feed(&mut ui, Input::turn(B, -5));
    assert!(has(&ui, 0));
    assert_eq!(chords(&ui).custom, Scale::MINOR);

    // EDIT: back to ORB, and again to CUSTOM.
    tap(&mut ui, Edit);
    assert_eq!(page(&ui), ORBIT_ORB.id);
    tap(&mut ui, Edit);
    assert_eq!(page(&ui), ORBIT_CUSTOM.id);

    // KEY (B), then BPM (F), turned last: EDIT still goes down to CUSTOM.
    for e in [B, chimera_hal::EncoderId::F] {
        tap(&mut ui, Edit);
        assert_eq!(page(&ui), ORBIT_ORB.id);
        feed(&mut ui, Input::turn(e, 1));
        feed(&mut ui, Input::turn(e, -1));
        assert_eq!(chords(&ui).scale, ScaleKind::Custom);
        tap(&mut ui, Edit);
        assert_eq!(page(&ui), ORBIT_CUSTOM.id, "{e:?} turned last");
    }
    tap(&mut ui, Edit);

    // A set no named scale is stays the user's when SCALE comes back.
    feed(&mut ui, Input::turn(C, 1));
    assert_eq!(
        chords(&ui).scale,
        ScaleKind::Custom,
        "CUSTOM is SCALE's top"
    );
    tap(&mut ui, Edit);
    assert_eq!(page(&ui), ORBIT_CUSTOM.id, "SCALE again");
    feed(&mut ui, Input::turn(A, 1));
    feed(&mut ui, Input::turn(B, 1));
    let own = chords(&ui).custom;
    assert!(!Scale::ALL.contains(&own));
    tap(&mut ui, Edit);
    feed(&mut ui, Input::turn(C, -2));
    assert_eq!(chords(&ui).scale, ScaleKind::PentatonicMajor);
    feed(&mut ui, Input::turn(C, 2));
    assert_eq!(page(&ui), ORBIT_CUSTOM.id);
    assert_eq!(chords(&ui).custom, own);

    // The screen: `orbit_custom` in `screen_golden_test`.
    let ui = screen::ui_for("orbit_custom");
    assert_eq!(page(&ui), ORBIT_CUSTOM.id);
}
