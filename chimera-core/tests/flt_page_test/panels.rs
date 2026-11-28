// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn panels_follow_the_type() {
    use chimera_core::ui::draw::text_width;
    use chimera_core::ui::filter_panel::PanelTarget as T;
    use chimera_core::ui::theme::{CELL_COL_W, FONT_LABEL};
    let labels = |k| {
        (0..12)
            .filter_map(|i| knob(k, i).map(|n| n.label))
            .filter(|&l| l != "STABILITY")
            .collect::<Vec<_>>()
    };
    assert_eq!(
        labels(FilterKind::Svf),
        [
            "MODE", "FREQ", "Q", "ENV AMT", "KEYBOARD", "FREQ MOD", "FEEDBACK", "RES MOD",
            "FREQ SRC", "RES SRC"
        ]
    );
    assert_eq!(labels(FilterKind::Dirty), labels(FilterKind::Svf));
    assert_eq!(labels(FilterKind::Ladder), labels(FilterKind::Svf));
    // SEM: its MODE knob, FREQ, RES, CLEAN's FLT › MOD and OUTPUT in its F.
    assert_eq!(
        labels(FilterKind::Sem),
        [
            "MODE", "FREQ", "RES", "ENV AMT", "KEYBOARD", "FREQ MOD", "FEEDBACK", "RES MOD",
            "OUTPUT", "FREQ SRC", "RES SRC"
        ]
    );
    assert_eq!(
        labels(FilterKind::K2040),
        [
            "VOICE", "CUTOFF", "RES", "ENV AMT", "KEYBOARD", "FREQ MOD", "FEEDBACK", "RES MOD",
            "FREQ SRC", "RES SRC"
        ]
    );
    let t = |k, i| knob(k, i).map(|n| n.target);
    let t_sem = |i| t(FilterKind::Sem, i);
    assert_eq!(t_sem(0), Some(T::Filter(FilterParams::MORPH)));
    assert_eq!(t_sem(8), Some(T::Filter(FilterParams::MODE)));
    assert_eq!(
        t(FilterKind::K2040, 0),
        Some(T::Filter(FilterParams::VOICE))
    );
    assert_eq!(t(FilterKind::K2040, 3), Some(T::Route(ModSource::Env1)));
    assert_eq!(t(FilterKind::K2040, 4), Some(T::Keybd));
    assert_eq!(t(FilterKind::Svf, 0), Some(T::Filter(FilterParams::MODE)));
    assert_eq!(t(FilterKind::Svf, 3), Some(T::Route(ModSource::Env1)));
    assert_eq!(t(FilterKind::Svf, 4), Some(T::Route(ModSource::Note)));
    for k in FilterKind::BUILT {
        assert_eq!(t(k, 1), Some(T::Filter(FilterParams::CUTOFF)));
        assert_eq!(t(k, 2), Some(T::Filter(FilterParams::RESONANCE)));
        assert_eq!(t(k, 5), Some(T::JackAmount(JackSlot::Fm3)));
        // FB beside the FM amounts; the jacks on FLT › JACK (ADR 0190).
        assert_eq!(t(k, 6), Some(T::Filter(FilterParams::FB)));
        assert_eq!(t(k, 7), Some(T::JackAmount(JackSlot::Qm)));
        if k != FilterKind::Sem {
            assert_eq!(t(k, 8), None);
        }
        assert_eq!(t(k, 10), Some(T::Filter(FilterParams::FM3_IN)));
        assert_eq!(t(k, 11), Some(T::Filter(FilterParams::QM_IN)));
        // The chip's cell, FLT › FX's F: STABILITY on the four-pole kinds
        // and SEM (ADR 0168, 0192).
        let chip = k.has_chip().then_some(T::Filter(FilterParams::STAB));
        assert_eq!(t(k, 9), chip);
        assert_eq!(knob(k, 9).map(|n| n.label), chip.map(|_| "STABILITY"));
        assert_eq!(t(k, 12), None);
        for i in (0..12).filter(|&i| knob(k, i).is_some()) {
            let n = knob(k, i).unwrap();
            let w = text_width(&FONT_LABEL, n.label, 0);
            assert!(w <= CELL_COL_W - 4, "{k:?} {i} {:?}: {w}px", n.label);
        }
    }
    // The 2040's one MODE has no cell: KIND's readout names it.
    use chimera_core::ui::view::{self, SlotCtx};
    let mut s = Sound::plain_init(EngineType::Algo);
    s.params.filter.set_kind(FilterKind::K2040);
    let ctx = SlotCtx::read(&s.params, chimera_core::addr::Op::A);
    let mode = ParamAddr::new(BlockRef::Filter, FilterParams::MODE);
    for def in [&FILTER, &FILTER_MOD] {
        assert!((0..6).all(|i| view::view(def, i, &ctx).addr() != Some(mode)));
    }
    assert_eq!(view::view(&FILTER, 3, &ctx).label(), "VOICE");
}

#[test]
fn keybd_steps_off_half_full() {
    assert_eq!(keybd_step(0, 1), 64);
    assert_eq!(keybd_step(64, 1), 127);
    assert_eq!(keybd_step(127, 1), 127);
    assert_eq!(keybd_step(100, -1), 64);
    assert_eq!(keybd_step(30, 1), 64);
    assert_eq!(keybd_step(30, -1), 0);
    assert_eq!(keybd_step(0, -1), 0);
    assert_eq!(keybd_step(-40, 1), 0);
    use chimera_core::block::ValFmt;
    use chimera_core::ui::fmt::{FmtBuf, fmt_val};
    use chimera_core::ui::renderer::amount_value;
    let shown = |a| {
        let mut b = FmtBuf::new();
        fmt_val(&mut b, amount_value(a), ValFmt::Keybd);
        b.as_str().to_string()
    };
    assert_eq!(
        [shown(0), shown(64), shown(127), shown(100)],
        ["OFF", "HALF", "FULL", "+79%"]
    );
}

/// The 2040's KEYBD knob (FLT › MOD) steps NOTE → FREQ.
#[test]
fn keybd_knob_steps_the_note_route() {
    let mut ui = on_flt(EngineType::Algo);
    feed(&mut ui, Input::turn(EncoderId::A, 1)); // TYPE: 2040
    assert_eq!(ui.params().filter.kind(), FilterKind::K2040);
    feed(&mut ui, Input::press(ButtonId::Edit)); // FLT › MOD
    let note = |ui: &UiState| {
        ui.mod_state()
            .fixed_amount(ModSource::Note.index(), FixedCol::Freq)
    };
    feed(&mut ui, Input::turn(EncoderId::B, 1));
    assert_eq!(note(&ui), keybd_step(0, 1).max(64));
    feed(&mut ui, Input::turn(EncoderId::B, 1));
    assert_eq!(note(&ui), 127);
    feed(&mut ui, Input::turn(EncoderId::B, -2));
    assert_eq!(note(&ui), 0);
}
