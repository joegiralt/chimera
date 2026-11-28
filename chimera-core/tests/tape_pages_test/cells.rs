// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn tape_pages_have_no_other_gestures() {
    for m in Way::ALL {
        let ctx = ctx_on(m);
        for def in [&TAPE_SRC, &TAPE_DECK, &TAPE_MODEL] {
            for i in 0..6 {
                let v = view::view(def, i, &ctx);
                // MIX + SEQ's learn, every mappable cell's, START's and
                // END's onset snap, and SCRUB's FINGER: a key places it.
                let h = v.hint(&ctx);
                let window = v
                    .addr()
                    .is_some_and(|a| matches!(a.param, P::START | P::END));
                let finger = m == Way::Scrub && v.addr() == Some(tape(P::POSITION));
                assert!(
                    (window && h == view::ONSET_HINT)
                        || (finger && h == view::KEY_HINT)
                        || h.iter().all(|g| *g == view::LEARN),
                    "{m:?} {} {i}",
                    def.short
                );
            }
        }
    }
}

/// A TAPE column reads the machine's label and short; a machine change
/// bumps the matrix's revision, so the headers redraw.
#[test]
fn matrix_columns_read_the_machine() {
    use chimera_core::ui::mod_grid::{DestCtx, MatrixState, ModDest, draw_grid, fmt_route_dest};
    let dest = ModDest {
        addr: tape(P::MOTION),
        label: [0; 8],
    };
    let name = |tape| {
        let mut b = FmtBuf::new();
        let c = DestCtx {
            tape,
            ..DestCtx::DEFAULT
        };
        fmt_route_dest(&mut b, &dest, c);
        b.as_str().to_owned()
    };
    // WALK reads no MOTION (its DRIFT is a param of its own, ADR 0203).
    assert_eq!(name(TapeMachine::Walk), "TPE MOTION");
    assert_eq!(name(TapeMachine::Stretch), "TPE SPEED");
    assert_eq!(name(TapeMachine::Wave), "TPE SCAN");
    let mut m = MatrixState::new();
    m.dests[0] = Some(dest);
    m.num_dests = 1;
    let grid = |m: &MatrixState| {
        let mut fb = Fb::new();
        draw_grid(&mut fb, m, 0, 0);
        fb.hash()
    };
    let walk = grid(&m);
    let rev = m.rev;
    m.set_tape(TapeMachine::Stretch);
    assert_ne!(m.rev, rev);
    assert_ne!(grid(&m), walk, "the header still reads MOT");
    m.set_tape(TapeMachine::Walk);
    assert_eq!(grid(&m), walk);
}

/// What a machine ignores is dimmed where it still shows (the matrix's
/// columns): WALK reads no MOTION, SCRUB no DRIFT. No TAPE page shows such
/// a cell (`deck_holds_the_glyphs_knobs`).
#[test]
fn cells_a_machine_ignores_are_dimmed() {
    let dim = |m, id| view::dimmed(tape(id), &live_on(m));
    for w in [Way::One, Way::Loop, Way::Ping, Way::Tron] {
        assert!(dim(w, P::MOTION), "{w:?} MOTION");
        for id in [
            P::POSITION,
            P::SIZE,
            P::DRAG,
            P::MODE,
            P::TRON,
            P::DRIFT,
            P::START,
            P::END,
        ] {
            assert!(!dim(w, id), "{w:?} {id:?}");
        }
    }
    for id in [P::MODE, P::TRON, P::DRIFT, P::RETRIG] {
        assert!(dim(Way::Scrub, id), "SCRUB {id:?}");
    }
}

/// ONE's FADE ends in HOLD: elsewhere the top step is a time, as
/// TRON's and SCRUB's are.
#[test]
fn fade_reads_hold_only_in_one() {
    use chimera_core::ui::fmt::fmt_val;
    let text = |m| {
        let ctx = ctx_on(m);
        let fmt = view::shown_fmt(tape(P::DRAG), &ctx).unwrap();
        let mut b = FmtBuf::new();
        fmt_val(&mut b, 1.0, fmt);
        b.as_str().to_owned()
    };
    assert_eq!(text(Way::One), "HOLD");
    assert_eq!(text(Way::Loop), "500 ms");
    assert_eq!(text(Way::Ping), "500 ms");
    // TRON's pad always lifts: no HOLD, FORWARD or not.
    assert_eq!(text(Way::Tron), "500 ms");
}

/// Each TAPE cell with an engine law reads its unit (review of private #761):
/// TRON once through's LENGTH is the tape, as STRETCH's LENGTH; SCRUB's
/// LENGTH its loop; FADE and DRAG 10 to 500 ms; DRIFT a share; SPEED a
/// factor of the source's own. A loop's LENGTH stays a share of its
/// window, 0 to 127.
#[test]
fn tape_cells_read_their_units() {
    use chimera_core::ui::fmt::fmt_val;
    let text = |m, id, v| {
        let fmt = view::shown_fmt(tape(id), &ctx_on(m)).unwrap();
        let mut b = FmtBuf::new();
        fmt_val(&mut b, v, fmt);
        b.as_str().to_owned()
    };
    for (m, id, v, want) in [
        (Way::Tron, P::SIZE, 1.0, "8.0 s"),
        (Way::Tron, P::SIZE, 0.0, "250 ms"),
        (Way::Loop, P::SIZE, 1.0, "127"),
        (Way::One, P::SIZE, 1.0, "127"),
        (Way::Scrub, P::SIZE, 66.0 / 128.0, "70 ms"),
        (Way::Scrub, P::SIZE, 1.0, "2.0 s"),
        (Way::Scrub, P::SIZE, 0.0, "2.0 ms"),
        (Way::One, P::DRAG, 0.3, "32 ms"),
        (Way::Loop, P::DRAG, 0.0, "10 ms"),
        (Way::Scrub, P::DRAG, 0.3, "32 ms"),
        (Way::Loop, P::DRIFT, 0.25, "25%"),
        (Way::Stretch, P::MOTION, 0.75, "1.00x"),
        (Way::Stretch, P::MOTION, 0.5, "0.00x"),
        (Way::Stretch, P::MOTION, 1.0, "2.00x"),
        (Way::Stretch, P::MOTION, 0.0, "-1.00x"),
        (Way::Scrub, P::MOTION, 0.75, "1.00x"),
        (Way::Scrub, P::MOTION, 0.0, "-2.00x"),
    ] {
        assert_eq!(text(m, id, v), want, "{m:?} {id:?} at {v}");
    }
    // The engine's laws are the ones the cells print.
    use chimera_core::dsp::modulator::law::{DRAG_TIME, SCRUB_LENGTH, STRETCH_LENGTH};
    use chimera_core::dsp::tape_engine::{LoopTime, drag_s};
    for k in 0..=16 {
        let x = k as f32 / 16.0;
        let near = |a: f32, b: f32| (a / b - 1.0).abs() < 2e-3;
        assert!(
            near(SCRUB_LENGTH.at(x), LoopTime::of_length(x).seconds()),
            "{x}"
        );
        assert!(near(DRAG_TIME.at(x), drag_s(x)), "{x}");
        assert!(near(STRETCH_LENGTH.at(x), 0.25 * 32f32.powf(x)), "{x}");
    }
}
