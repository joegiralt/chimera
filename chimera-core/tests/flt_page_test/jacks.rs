// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// `back_to_flt`, then down to FLT › JACK (MOD, FX, JACK).
fn to_jacks(ui: &mut UiState) {
    back_to_flt(ui, true);
    feed(ui, Input::press(ButtonId::Edit));
    feed(ui, Input::press(ButtonId::Edit));
}

fn fixed(s: &Sound, src: ModSource, c: FixedCol) -> Option<i8> {
    (s.mod_state.fixed_present(c) & 1 << src.index() != 0)
        .then(|| s.mod_state.fixed_amount(src.index(), c))
}

/// The matrix's own edit of cell (`src`, `c`), synced as the UI syncs.
fn matrix_set(s: &mut Sound, src: ModSource, c: FixedCol, a: i8) {
    let mut m = MatrixState::new();
    m.rebuild_sources(chain_def_for(s.engine()).mod_sources);
    m.rebuild_dests_from_registry(&s.dest_registry);
    m.load_amounts(&s.mod_state);
    m.set(src.index(), c.index(), a);
    m.sync_into(&mut s.mod_state);
}

/// Spec § 2: one stored value, two places to edit it.
#[test]
fn fm3_and_qm_are_views_of_one_cell() {
    let mut s = Sound::plain_init(EngineType::Algo);
    for (slot, src, c) in [
        (JackSlot::Fm3, ModSource::Lfo1, FixedCol::Freq),
        (JackSlot::Qm, ModSource::Env3, FixedCol::Q),
    ] {
        set_jack_amount(&mut s, slot, 50);
        assert_eq!(fixed(&s, src, c), Some(50), "{slot:?}");
        matrix_set(&mut s, src, c, -20);
        assert_eq!(jack_amount(&s, slot), -20, "{slot:?}");
    }
    for (v, src) in [
        (RouteView::Freq(ModSource::Env1), ModSource::Env1),
        (RouteView::Freq(ModSource::Note), ModSource::Note),
        (RouteView::Keybd, ModSource::Note),
    ] {
        matrix_set(&mut s, src, FixedCol::Freq, 33);
        assert_eq!(route_amount(&s, v), 33, "{v:?}");
    }
    // The jack picks the row: FM3 now reads LFO 2's cell.
    matrix_set(&mut s, ModSource::Lfo2, FixedCol::Freq, 9);
    assert!(s.params.filter.set_fm3_src(Jack::Mod(ModSource::Lfo2)));
    assert_eq!(jack_amount(&s, JackSlot::Fm3), 9);
}

/// The knob on FLT › MOD writes the cell the matrix shows.
#[test]
fn the_fm3_and_qm_knobs_write_their_cells() {
    let mut ui = on_flt(EngineType::Algo);
    feed(&mut ui, Input::press(ButtonId::Edit)); // FLT › MOD
    let lfo1 = ui
        .mod_state()
        .fixed_amount(ModSource::Lfo1.index(), FixedCol::Freq);
    feed(&mut ui, Input::turn(EncoderId::C, 7)); // FM3
    feed(&mut ui, Input::turn(EncoderId::E, -5)); // QM
    let m = ui.mod_state();
    assert_eq!(
        m.fixed_amount(ModSource::Lfo1.index(), FixedCol::Freq),
        lfo1 + 7
    );
    assert_eq!(m.fixed_amount(ModSource::Env3.index(), FixedCol::Q), -5);
    assert_eq!(
        ui.matrix_state
            .route(ModSource::Env3.index(), FixedCol::Q.addr()),
        Some(-5)
    );
}

/// Every cell other than (`a`, `c`) and (`b`, `c`) is as it was.
fn others_unchanged(x: &Sound, y: &Sound, moved: [(ModSource, FixedCol); 2]) {
    for src in ModSource::ALL {
        for c in FixedCol::ALL {
            if !moved.contains(&(src, c)) {
                assert_eq!(fixed(x, src, c), fixed(y, src, c), "{src:?} → {c:?}");
            }
        }
    }
    let (m, n) = (&x.mod_state, &y.mod_state);
    assert_eq!(m.num_dests(), n.num_dests());
    for d in 0..m.num_dests() {
        assert_eq!((m.dest(d), m.present(d)), (n.dest(d), n.present(d)));
        for src in 0..m.num_sources() {
            assert_eq!(m.amount(src, d), n.amount(src, d));
        }
    }
}

#[test]
fn repatch_moves_exactly_one_route() {
    let mut s = Sound::plain_init(EngineType::Algo);
    s.mod_state
        .set_fixed(ModSource::Lfo1.index(), FixedCol::Freq, 40);
    s.mod_state
        .set_fixed(ModSource::Env2.index(), FixedCol::Q, -12);
    let before = s.clone();
    assert!(repatch(&mut s, JackSlot::Fm3, Jack::Mod(ModSource::Lfo2)));
    assert_eq!(s.params.filter.fm3_src(), Jack::Mod(ModSource::Lfo2));
    assert_eq!(fixed(&s, ModSource::Lfo2, FixedCol::Freq), Some(40));
    assert_eq!(fixed(&s, ModSource::Lfo1, FixedCol::Freq), None);
    let freq = |src| (src, FixedCol::Freq);
    others_unchanged(&before, &s, [freq(ModSource::Lfo1), freq(ModSource::Lfo2)]);
    // QM IN: ENV 3 holds no route, so none moves, and none appears.
    let before = s.clone();
    assert!(repatch(&mut s, JackSlot::Qm, Jack::Mod(ModSource::Lfo3)));
    assert_eq!(s.params.filter.qm_src(), Jack::Mod(ModSource::Lfo3));
    assert_eq!(fixed(&s, ModSource::Lfo3, FixedCol::Q), None);
    others_unchanged(&before, &s, [(ModSource::Env3, FixedCol::Q); 2]);
    // To itself: nothing to move.
    let before = s.clone();
    assert!(repatch(&mut s, JackSlot::Qm, Jack::Mod(ModSource::Lfo3)));
    assert!(s.bits_eq(&before));
}

/// Review Focus 5: no free cell, no move; the jack stays where it was.
#[test]
fn repatch_with_every_target_occupied_changes_nothing() {
    let mut s = Sound::plain_init(EngineType::Algo);
    for j in Jack::FM3_CHOICES {
        if let Jack::Mod(m) = j {
            s.mod_state.set_fixed(m.index(), FixedCol::Freq, 7);
        }
    }
    for j in Jack::QM_CHOICES {
        if let Jack::Mod(m) = j {
            s.mod_state.set_fixed(m.index(), FixedCol::Q, 7);
        }
    }
    // The taps' cells too: OP5's and OP6's.
    for op in chimera_core::taps::TapOp::ALL {
        s.params.taps.set(op, FixedCol::Freq, 7);
        s.params.taps.set(op, FixedCol::Q, 7);
    }
    let before = s.clone();
    for (slot, choices) in [
        (JackSlot::Fm3, &Jack::FM3_CHOICES[..]),
        (JackSlot::Qm, &Jack::QM_CHOICES[..]),
    ] {
        for &j in choices {
            if j != slot.default() {
                assert!(!repatch(&mut s, slot, j), "{slot:?} → {j:?}");
                assert!(s.bits_eq(&before), "{slot:?} → {j:?}");
            }
        }
    }
    assert_eq!(s.params.filter.fm3_src(), Jack::Mod(ModSource::Lfo1));
    assert_eq!(s.params.filter.qm_src(), Jack::Mod(ModSource::Env3));
}

/// FM3 IN through the UI: a detent moves the cable to the next free
/// source, skipping an occupied one.
#[test]
fn turning_fm3_in_moves_the_cable_past_an_occupied_cell() {
    let mut ui = on_flt(EngineType::Algo);
    let s = ui.project_mut().edit_part(PartId::ALL[0]).sound;
    s.mod_state
        .set_fixed(ModSource::Lfo1.index(), FixedCol::Freq, 40);
    s.mod_state
        .set_fixed(ModSource::Lfo2.index(), FixedCol::Freq, 11);
    to_jacks(&mut ui);
    feed(&mut ui, Input::turn(EncoderId::C, 1)); // FM3 IN: LFO 2 is taken
    assert_eq!(ui.params().filter.fm3_src(), Jack::Mod(ModSource::Lfo3));
    let m = ui.mod_state();
    assert_eq!(m.fixed_amount(ModSource::Lfo3.index(), FixedCol::Freq), 40);
    assert_eq!(m.fixed_amount(ModSource::Lfo2.index(), FixedCol::Freq), 11);
    assert_eq!(
        m.fixed_present(FixedCol::Freq) & 1 << ModSource::Lfo1.index(),
        0
    );
    assert_eq!(
        ui.matrix_state.route(ModSource::Lfo3.index(), CUTOFF),
        Some(40),
        "the matrix shows the move"
    );
}

/// A jack that skips an occupied source says so in the focus band; one
/// that skips nothing stays quiet.
#[test]
fn skipping_a_source_in_use_shows_a_note() {
    let mut ui = on_flt(EngineType::Algo);
    to_jacks(&mut ui);
    feed(&mut ui, Input::turn(EncoderId::C, 1)); // FM3 IN: LFO 1 → LFO 2, free
    assert_eq!(ui.prime_status(), None);
    let s = ui.project_mut().edit_part(PartId::ALL[0]).sound;
    s.mod_state
        .set_fixed(ModSource::Lfo3.index(), FixedCol::Freq, 11);
    feed(&mut ui, Input::turn(EncoderId::C, 1)); // LFO 3 is taken
    assert_eq!(ui.prime_status(), Some(PrimeStatus::SourceInUse));
    assert_eq!(PrimeStatus::SourceInUse.label(), "SOURCE IN USE");
    assert_ne!(ui.params().filter.fm3_src(), Jack::Mod(ModSource::Lfo3));
    feed(&mut ui, Input::turn(EncoderId::E, 1)); // the next input retires it
    assert_eq!(ui.prime_status(), None);
}

/// MIX + MINUS on any route view deletes that cell's route, and the view's
/// hint says so (ADR 0086).
#[test]
fn mix_minus_on_a_route_view_deletes_its_route() {
    use chimera_core::ui::view::{self, SlotCtx};
    let mut ui = on_flt(EngineType::Algo);
    feed(&mut ui, Input::press(ButtonId::Edit)); // FLT › MOD
    feed(&mut ui, Input::turn(EncoderId::E, 9)); // QM: ENV 3 → Q
    assert!(ui.mod_state().fixed_present(FixedCol::Q) != 0);
    feed(&mut ui, Input::chord(ButtonId::Mix, ButtonId::Minus));
    assert_eq!(ui.mod_state().fixed_present(FixedCol::Q), 0);
    let ctx = SlotCtx::read(ui.params(), chimera_core::addr::Op::A);
    for i in [0, 1, 2, 4] {
        assert_eq!(
            view::view(&FILTER_MOD, i, &ctx).hint(&ctx),
            mod_grid::DELETE,
            "{i}"
        );
    }
    feed(&mut ui, Input::turn(EncoderId::B, 1)); // FM2
    feed(&mut ui, Input::chord(ButtonId::Mix, ButtonId::Minus));
    assert_eq!(
        ui.mod_state().fixed_present(FixedCol::Freq) & 1 << ModSource::Note.index(),
        0
    );
}

/// Priming a permanent column's param reports ALREADY ROUTED.
#[test]
fn mix_plus_on_a_fixed_param_reports_already_routed() {
    let mut ui = on_flt(EngineType::Algo);
    for enc in [EncoderId::F, EncoderId::C] {
        feed(&mut ui, Input::turn(enc, 1)); // FREQ, Q
        feed(&mut ui, Input::chord(ButtonId::Mix, ButtonId::Plus));
        assert_eq!(
            ui.prime_status(),
            Some(PrimeStatus::AlreadyRouted),
            "{enc:?}"
        );
    }
}

/// A jack on OP 5 or OP 6 off ALGO acts as its default (L-new-2).
#[test]
fn a_tap_jack_off_algo_is_its_default() {
    use chimera_core::taps::TapOp;
    for (slot, default) in [
        (JackSlot::Fm3, Jack::Mod(ModSource::Lfo1)),
        (JackSlot::Qm, Jack::Mod(ModSource::Env3)),
    ] {
        assert_eq!(slot.default(), default);
        let tap = Jack::Tap(TapOp::Op6);
        assert_eq!(tap.effective(EngineType::Modal, default), default);
        assert_eq!(tap.effective(EngineType::Algo, default), tap);
        assert_eq!(
            Jack::Mod(ModSource::Vel).effective(EngineType::Modal, default),
            Jack::Mod(ModSource::Vel)
        );
    }
    let mut sound = Sound::plain_init(EngineType::Modal);
    assert!(sound.params.filter.set_fm3_src(Jack::Tap(TapOp::Op5)));
    sound
        .mod_state
        .set_fixed(ModSource::Lfo1.index(), FixedCol::Freq, 21);
    assert_eq!(jack_amount(&sound, JackSlot::Fm3), 21);
    assert_eq!(TapOp::Op5.op_index(), 4);
    assert_eq!(TapOp::Op6.op_index(), 5);
    assert_eq!((TapOp::Op5.tag(), TapOp::Op6.tag()), ("OP5", "OP6"));
}

/// The jacks are patching, not sound: not in the sweep.
#[test]
fn the_jacks_are_not_swept() {
    let reg = common::sweep::registry(false);
    assert!(!reg.iter().any(|param| param.block == BlockRef::Filter
        && (param.spec.id == FilterParams::FM3_IN || param.spec.id == FilterParams::QM_IN)));
    assert!(
        reg.iter()
            .any(|param| param.block == BlockRef::Filter && param.spec.id == FilterParams::VOICE)
    );
}
