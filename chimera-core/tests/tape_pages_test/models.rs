// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn model_change_applies_machine_defaults() {
    let mut ui = ui_at_deck();
    {
        let t = ui.params_mut().tape_mut().expect("a TAPE Sound");
        (t.start, t.end, t.tape, t.age) = (0.2, 0.7, 0.4, 0.3);
        t.wow = chimera_core::dsp::tape_engine::Wow::Warble;
        (t.motion, t.size) = (-0.4, 0.9);
    }
    let r = SourceRef {
        crc: 7,
        frames: 100,
        rate: 48_000,
    };
    ui.project_mut()
        .edit_part(chimera_core::project::PartId::ALL[0])
        .sound
        .source = Some(TapeSource { r, tune: None });
    settle(&mut ui);
    let settled = render_ui(&ui).hash();
    feed(&mut ui, Input::turn(EncoderId::A, 1)); // PLAY → STRETCH
    let t = *ui.params().tape();
    assert_eq!(t.model(), TapeModel::Stretch);
    assert_eq!(t.motion, 0.5);
    assert_eq!(t.stretch, chimera_core::dsp::tape_engine::STRETCH_DEFAULTS);
    assert_eq!((t.start, t.end, t.tape, t.age), (0.2, 0.7, 0.4, 0.3));
    assert_eq!(t.wow, chimera_core::dsp::tape_engine::Wow::Warble);
    assert_eq!(
        ui.project()
            .part(chimera_core::project::PartId::ALL[0])
            .sound
            .source
            .map(|s| s.r),
        Some(r)
    );
    // STRETCH writes ONE's ENV 1 (ADR 0204): its SPEED, FAST, is a new
    // page context, so the page lands at once, as a KIND change does.
    let now = render_ui(&ui).hash();
    settle(&mut ui);
    assert_eq!(now, render_ui(&ui).hash(), "a re-seeded page eases nothing");
    assert_ne!(settled, render_ui(&ui).hash());

    // The matrix reads the new machine's labels.
    assert_eq!(ui.matrix_state.ctx().tape, TapeMachine::Stretch);

    // Back onto WALK, still LOOP, then DIRECTION onto FORWARD: its FADE
    // holding, LENGTH the whole window.
    feed(&mut ui, Input::turn(EncoderId::A, -1)); // PLAY
    assert_eq!(ui.params().tape().way(), Way::Loop);
    feed(&mut ui, Input::turn(EncoderId::D, -2)); // FORWARD
    let t = *ui.params().tape();
    assert_eq!((t.way(), t.size), (Way::One, 1.0));
    assert_eq!(t.drag, chimera_core::dsp::tape_engine::FADE_HOLD);
    assert_eq!((t.start, t.end), (0.2, 0.7), "the window is the source's");
    // ONE's hit (private #698, ADR 0180): ENV 1 FAST, at its floor, holding full.
    let e = ui.params().envelopes[0];
    assert_eq!(
        (e.speed, e.attack, e.sustain),
        (chimera_core::dsp::modulator::EnvSpeed::Fast, 0.0, 1.0)
    );

    // MODEL turned past its end changes nothing, so writes nothing.
    ui.params_mut().tape_mut().expect("a TAPE Sound").slice =
        chimera_core::dsp::tape_engine::SliceCode::new(5);
    ui.params_mut().tape_mut().expect("a TAPE Sound").drag = 0.5;
    feed(&mut ui, Input::turn(EncoderId::A, -1));
    assert_eq!(ui.params().tape().way(), Way::One);
    assert_eq!(ui.params().tape().slice.code(), 5);
    assert_eq!(ui.params().tape().drag, 0.5);

    // A Sound loaded on a machine keeps what it stored.
    {
        let t = ui.params_mut().tape_mut().expect("a TAPE Sound");
        t.machine = TapeMachine::Scrub;
        t.motion = 0.2;
    }
    feed(&mut ui, Input::default());
    settle(&mut ui);
    assert_eq!(ui.params().tape().motion, 0.2);
}

#[test]
fn scrub_finger_jogs() {
    let mut ui = ui_at_deck();
    feed(&mut ui, Input::turn(EncoderId::A, 2)); // PLAY → SCRUB
    assert_eq!(ui.params().tape().model(), TapeModel::Scrub);
    let drag = ui.params().tape().drag;
    assert_eq!(ui.params().tape().position, 0.0);
    // 8 detents in 125 ms.
    for k in 0..8u32 {
        feed(&mut ui, Input::turn(EncoderId::B, 1).at(1_000 + k * 16));
    }
    let turned = ui.params().tape().position;
    assert!(turned > 0.0, "the finger moved nothing");
    // The last turn's pass ran at 0.5 of the window a second.
    let mut last = turned;
    let mut prev_step = f32::MAX;
    for k in 1..=200u32 {
        feed(&mut ui, Input::default().at(1_112 + k * 16));
        let p = ui.params().tape().position;
        let step = p - last;
        assert!(
            (0.0..=0.5 * 0.016 + 1e-6).contains(&step),
            "pass {k}: {step}"
        );
        assert!(step <= prev_step + 1e-7, "pass {k}: the glide sped up");
        (last, prev_step) = (p, step);
    }
    // A stop: the glide's whole travel is the speed × τ.
    let tau = chimera_core::dsp::tape_engine::drag_s(drag);
    assert!(prev_step < 1e-6, "still moving: {prev_step}");
    assert!(
        (last - turned - 0.5 * tau).abs() < 0.01,
        "{last} {turned} {tau}"
    );

    // The reel stops at the tape's end.
    ui.params_mut().tape_mut().expect("a TAPE Sound").position = 0.99;
    for k in 0..8u32 {
        feed(&mut ui, Input::turn(EncoderId::B, 8).at(5_000 + k * 16));
    }
    for k in 1..=30u32 {
        feed(&mut ui, Input::default().at(5_112 + k * 16));
    }
    assert_eq!(ui.params().tape().position, 1.0);

    // WALK's POSITION steps 1/128 a detent.
    let mut ui = ui_at_deck();
    feed(&mut ui, Input::turn(EncoderId::E, 1).at(1_000));
    feed(&mut ui, Input::default().at(1_016));
    assert_eq!(ui.params().tape().position, 1.0 / 128.0);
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
    for ((way, cells), page) in want.into_iter().zip(pages) {
        let mut ctx = ctx_on(way);
        ctx.unpitched = false;
        let got = labels(&TAPE_MODEL, &ctx);
        assert_eq!(got[..3], ["TAPE", "AGE", "WOW"], "{way:?}");
        assert_eq!(got[3..], cells, "{way:?}");
        for (index, cell) in machine(way.machine()).cells.iter().enumerate() {
            assert_eq!(
                view::view(&TAPE_MODEL, index + 3, &ctx).addr(),
                Some(tape(cell.id))
            );
            if way == Way::Stretch {
                // STRETCH dims the other TYPE's (ADR 0204).
                let live = live_on(way);
                let other = TapeEngine::stretch_only(live.params.tape().kind, cell.id).is_some();
                assert_eq!(
                    view::dimmed(tape(cell.id), &live),
                    other,
                    "{way:?} {}",
                    cell.label
                );
            }
        }
        for (index, id) in [(0, P::TAPE), (1, P::AGE), (2, P::WOW)] {
            assert_eq!(view::view(&TAPE_MODEL, index, &ctx).addr(), Some(tape(id)));
            assert!(!view::dimmed(tape(id), &live_on(way)), "{way:?} {id:?}");
        }
        let models = Models {
            tape: way.machine(),
            ..Models::default()
        };
        assert_eq!(page_label(&TAPE_MODEL, models), page, "{way:?}");
        assert_eq!(page_label(&TAPE_DECK, models), "DECK");
    }
}

/// MODEL reads the machine's page name, which fits a cell's bar (STRETCH
/// doesn't); the header spells it out. The machines are verbs (ADR 0203).
#[test]
fn model_names_fit_the_cell() {
    assert_eq!(MODEL_NAMES, ["WALK", "STRCH", "SCRUB", "WAVE"]);
    for (machine, name) in MACHINES.iter().zip(MODEL_NAMES) {
        assert_eq!(machine.page, name);
        let width = draw::text_width(&theme::FONT_VALUE, name, 0);
        assert!(width <= theme::CELL_BAR_W, "{name}: {width} px");
    }
    let full = ["WALK", "STRETCH", "SCRUB", "WAVE"];
    for (kind, want) in TapeMachine::ALL.into_iter().zip(full) {
        let models = Models {
            tape: kind,
            ..Models::default()
        };
        let header = chimera_core::ui::components::header_text(
            chimera_core::ui::components::Head::Sound(chimera_core::project::PartId::ALL[0]),
            &TAPE_MODEL,
            models,
            chimera_core::dsp::filter::FilterKind::Svf,
            "",
            chimera_core::part::DacPair::P1,
            None,
        );
        assert_eq!(header.name.as_str(), want);
    }
    for name in DIRECTION_NAMES {
        let width = draw::text_width(&theme::FONT_VALUE, name, 0);
        assert!(width <= theme::CELL_COL_W - 4, "{name}: {width} px");
    }
}
