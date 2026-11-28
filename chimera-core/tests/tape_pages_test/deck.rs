// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

fn fits_band(s: &str) {
    let w = draw::text_width(&theme::FONT_LABEL, s, 0);
    assert!(w <= theme::CONTENT_W, "{s}: {w} px");
}

#[test]
fn chain_opens_on_deck() {
    let shorts: Vec<_> = TAPE_CHAIN
        .blocks
        .iter()
        .map(|b| b.map.unwrap_or(b.def.short))
        .collect();
    assert_eq!(shorts, ["SRC", "DECK", "FLT", "AMP", "MOD"]);
    assert_eq!(TAPE_CHAIN.home().node(), 1);
    assert_eq!(TAPE_CHAIN.home().sub(), 0);
    assert!(core::ptr::eq(
        nav::chain_def_for(EngineType::Tape),
        &TAPE_CHAIN
    ));
    let subs: Vec<u16> = TAPE_CHAIN.blocks[1]
        .sub_pages
        .iter()
        .map(|d| d.id)
        .collect();
    assert_eq!(subs, [TAPE_MODEL.id, PITCH.id]);
    assert_eq!((TAPE_SRC.id, TAPE_DECK.id, TAPE_MODEL.id), (93, 94, 95));
    // A load lands there.
    let mut ui = chimera_core::ui::UiState::new();
    load_init(&mut ui, EngineType::Tape);
    plus(&mut ui, 1);
    assert_eq!(page_def_id(&ui), TAPE_DECK.id);
}

/// DECK: MODEL, then the machine's knobs (ADR 0178); WALK's are LENGTH,
/// FADE, DIRECTION, POSITION and DRIFT on every path (ADR 0203). None is
/// dimmed.
#[test]
fn deck_holds_the_glyphs_knobs() {
    let play = ["LENGTH", "FADE", "DIRECTION", "POSITION", "DRIFT"];
    let want: [(Way, [&str; 5]); 7] = [
        (Way::One, play),
        (Way::Loop, play),
        (Way::Ping, play),
        (Way::Tron, play),
        (Way::Scrub, ["FINGER", "SPEED", "LENGTH", "XFADE", "DRAG"]),
        (
            Way::Stretch,
            ["TYPE", "SPEED", "LENGTH", "D-TIME", "POSITION"],
        ),
        (Way::Wave, ["FRAME", "SCAN", "RANGE", "--", "--"]),
    ];
    for (w, cells) in want {
        let ctx = ctx_on(w);
        let got = labels(&TAPE_DECK, &ctx);
        assert_eq!(got[0], "MODEL");
        assert_eq!(got[1..], cells, "{w:?}");
        for (k, c) in machine(w.machine()).deck.iter().enumerate() {
            assert_eq!(view::view(&TAPE_DECK, k + 1, &ctx).addr(), Some(tape(c.id)));
            let live = live_on(w);
            // STRETCH dims the other TYPE's (ADR 0204).
            let other = TapeEngine::stretch_only(live.params.tape.kind, c.id).is_some();
            assert_eq!(view::dimmed(tape(c.id), &live), other, "{w:?} {}", c.label);
        }
    }
}

/// The model page: TAPE, AGE and WOW in the same cells on every machine,
/// then what else the machine reads: WALK's TRON, XFADE and RETRIG.
#[test]
fn model_page_cells() {
    let play = ["TRON", "XFADE", "RETRIG"];
    let want: [(Way, [&str; 3]); 7] = [
        (Way::One, play),
        (Way::Loop, play),
        (Way::Ping, play),
        (Way::Tron, play),
        (Way::Scrub, ["KEY", "--", "--"]),
        (Way::Stretch, ["GRAIN", "SPRAY", "END"]),
        (Way::Wave, ["--", "--", "--"]),
    ];
    let pages = ["WALK", "WALK", "WALK", "WALK", "SCRUB", "STRCH", "WAVE"];
    for ((w, cells), page) in want.into_iter().zip(pages) {
        let mut ctx = ctx_on(w);
        ctx.unpitched = false;
        let got = labels(&TAPE_MODEL, &ctx);
        assert_eq!(got[..3], ["TAPE", "AGE", "WOW"], "{w:?}");
        assert_eq!(got[3..], cells, "{w:?}");
        for (k, c) in machine(w.machine()).cells.iter().enumerate() {
            assert_eq!(
                view::view(&TAPE_MODEL, k + 3, &ctx).addr(),
                Some(tape(c.id))
            );
            if w == Way::Stretch {
                // STRETCH dims the other TYPE's (ADR 0204).
                let live = live_on(w);
                let other = TapeEngine::stretch_only(live.params.tape.kind, c.id).is_some();
                assert_eq!(view::dimmed(tape(c.id), &live), other, "{w:?} {}", c.label);
            }
        }
        for (k, id) in [(0, P::TAPE), (1, P::AGE), (2, P::WOW)] {
            assert_eq!(view::view(&TAPE_MODEL, k, &ctx).addr(), Some(tape(id)));
            assert!(!view::dimmed(tape(id), &live_on(w)), "{w:?} {id:?}");
        }
        let models = Models {
            tape: w.machine(),
            ..Models::default()
        };
        assert_eq!(page_label(&TAPE_MODEL, models), page, "{w:?}");
        assert_eq!(page_label(&TAPE_DECK, models), "DECK");
    }
}

/// WALK's page cells a path can't be heard on say why in the band
/// (`tape_note`): XFADE off LOOP, RETRIG off FORWARD and REVERSE with TRON
/// off.
#[test]
fn play_page_notes_say_why() {
    let note = |w: Way, id| view::tape_note(tape(id), &live_on(w));
    assert_eq!(note(Way::Loop, P::XFADE), None);
    assert_eq!(note(Way::Tron, P::XFADE), None);
    assert_eq!(note(Way::One, P::XFADE), Some(view::XFADE_LOOP_ONLY));
    // PING-PONG with TRON on or off: it has no seam, and says so, not
    // that TRON is off (review of private #761, m1).
    assert_eq!(note(Way::Ping, P::XFADE), Some(view::XFADE_NO_SEAM));
    let mut ping_tron = live_on(Way::Ping);
    ping_tron.params.tape.tron = chimera_core::dsp::tape_engine::Tron::On;
    assert_eq!(
        view::tape_note(tape(P::XFADE), &ping_tron),
        Some(view::XFADE_NO_SEAM)
    );
    assert_eq!(note(Way::One, P::RETRIG), None);
    for w in [Way::Loop, Way::Ping] {
        assert_eq!(note(w, P::RETRIG), Some(view::RETRIG_ONCE_ONLY), "{w:?}");
    }
    // FORWARD with TRON on is once through: TRON is why.
    assert_eq!(note(Way::Tron, P::RETRIG), Some(view::RETRIG_TRON_OFF));
    for n in [
        view::XFADE_LOOP_ONLY,
        view::XFADE_NO_SEAM,
        view::RETRIG_ONCE_ONLY,
        view::RETRIG_TRON_OFF,
    ] {
        fits_band(n);
    }
    assert_eq!(note(Way::One, P::TRON), None);
}

/// Off WALK, every param that moves a machine's glyph has its cell on
/// DECK, and every DECK cell moves it. WALK's DECK cells each move the
/// glyph on at least one of its paths (FADE only TRON's blind, DRIFT only
/// the loops'); its XFADE, on its page, moves LOOP's wheel (ADR 0203).
#[test]
fn deck_is_what_moves_the_glyph() {
    use chimera_core::ui::glyph::TAPE_GLYPH_PARAMS;
    use chimera_core::ui::tape_glyph::{GlyphInputs, Pose, TapeGauge};
    let set_of = |w: Way| {
        let (m, d, t) = w.parts();
        let mut set = [
            0.0, 0.1, 0.9, 0.3, 0.6, 0.5, 0.3, 0.0, 0.0, 0.2, 0.0, 0.0, 0.3, 0.4, 0.0,
        ];
        (set[0], set[10], set[11]) = (m.index() as f32 / 3.0, d as u8 as f32 / 3.0, t as u8 as f32);
        set
    };
    let moves = |w: Way, i: usize| {
        let mut set = set_of(w);
        // A STRETCH cell moves the glyph under the TYPE that plays it.
        if TapeEngine::stretch_only(StretchType::Mono, TAPE_GLYPH_PARAMS[i].param).is_some() {
            set[14] = 2.0;
        }
        let base = TapeGauge::of(&GlyphInputs::from_set(set, Pose::Live));
        assert_eq!(base.kind(), w);
        [0.0, 1.0, 2.0].into_iter().any(|v| {
            let mut moved = set;
            moved[i] = v;
            TapeGauge::of(&GlyphInputs::from_set(moved, Pose::Live)).key() != base.key()
        })
    };
    let paths = [Way::One, Way::Loop, Way::Ping, Way::Tron];
    for (i, a) in TAPE_GLYPH_PARAMS.iter().enumerate().skip(1) {
        if matches!(a.param, P::TAPE | P::AGE) {
            continue;
        }
        for w in [Way::Scrub, Way::Stretch, Way::Wave] {
            let on_deck = machine(w.machine()).deck.iter().any(|c| c.id == a.param);
            assert_eq!(moves(w, i), on_deck, "{w:?} {:?}", a.param);
        }
        let on_deck = machine(TapeMachine::Walk)
            .deck
            .iter()
            .any(|c| c.id == a.param);
        let any = paths.iter().any(|&w| moves(w, i));
        if on_deck {
            assert!(any, "PLAY {:?} moves no path's glyph", a.param);
        } else if !matches!(a.param, P::XFADE | P::TRON | P::START | P::END) {
            // START and END are SRC's window, which ONE's match burns;
            // XFADE and TRON, on WALK's page, LOOP's wheel and TRON's blind.
            assert!(!any, "PLAY {:?} moves a glyph off DECK", a.param);
        }
    }
}

/// MODEL reads the machine's page name, which fits a cell's bar (STRETCH
/// doesn't); the header spells it out. The machines are verbs (ADR 0203).
#[test]
fn model_names_fit_the_cell() {
    assert_eq!(MODEL_NAMES, ["WALK", "STRCH", "SCRUB", "WAVE"]);
    for (k, name) in MACHINES.iter().zip(MODEL_NAMES) {
        assert_eq!(k.page, name);
        let w = draw::text_width(&theme::FONT_VALUE, name, 0);
        assert!(w <= theme::CELL_BAR_W, "{name}: {w} px");
    }
    let full = ["WALK", "STRETCH", "SCRUB", "WAVE"];
    for (m, want) in TapeMachine::ALL.into_iter().zip(full) {
        let models = Models {
            tape: m,
            ..Models::default()
        };
        let h = chimera_core::ui::components::header_text(
            chimera_core::ui::components::Head::Sound(chimera_core::project::PartId::ALL[0]),
            &TAPE_MODEL,
            models,
            chimera_core::dsp::filter::FilterKind::Svf,
            "",
            chimera_core::part::DacPair::P1,
            None,
        );
        assert_eq!(h.name.as_str(), want);
    }
    for name in DIRECTION_NAMES {
        let w = draw::text_width(&theme::FONT_VALUE, name, 0);
        assert!(w <= theme::CELL_COL_W - 4, "{name}: {w} px");
    }
}
