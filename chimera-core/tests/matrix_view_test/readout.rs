// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn amount_display_value_round_trips() {
    for a in -127..=127i8 {
        assert_eq!(amount_of(amount_value(a)), a);
    }
    assert_eq!(amount_value(0), 0.5);
}

/// The fixture: ENV1→CUTOFF +20, ENV1→FOLD −30, LFO1→CUTOFF +42
/// (selected). Full names, then the amount and its effect in octaves.
#[test]
fn the_readout_names_the_selected_route() {
    let fb = render("mod_matrix");
    let want = drawn(fb.px[0], |d| {
        let t = |d: &mut Fb, s: &str, x: i32| {
            x + draw::text_tracked(d, &theme::FONT_LABEL, s, x, READOUT_Y, theme::ACCENT, 1)
        };
        let x = t(d, "LFO 1", theme::MARGIN_X) + 5;
        let x = x + draw::arrow(d, x, READOUT_Y, theme::ACCENT) + 5;
        t(d, "FILTER CUTOFF", x);
        draw::text(
            d,
            &theme::FONT_VALUE,
            "+42 = +3.3 oct",
            theme::MARGIN_X,
            AMOUNT_Y,
            theme::INK,
        );
    });
    assert!(rows(&fb, GRID_BOTTOM, AMOUNT_Y + 3) == rows(&want, GRID_BOTTOM, AMOUNT_Y + 3));
}

/// The effect follows the destination's offset law: octaves for CUTOFF,
/// a percentage of the span for VCA and the linear params.
#[test]
fn the_readout_states_the_effect_in_the_destinations_units() {
    use chimera_core::addr::{BlockRef, ParamAddr};
    use chimera_core::dsp::voice_fx::params::VoiceFxParams;
    use chimera_core::params::{FilterParams, OutParams};
    use chimera_core::ui::fmt::FmtBuf;
    use chimera_core::ui::mod_grid::fmt_route_effect;
    let effect = |b, id, a| {
        let mut buf = FmtBuf::new();
        fmt_route_effect(&mut buf, ParamAddr::new(b, id).spec().unwrap(), a);
        buf.as_str().to_string()
    };
    let cutoff = FilterParams::CUTOFF;
    assert_eq!(effect(BlockRef::Filter, cutoff, 42), "+42 = +3.3 oct");
    assert_eq!(effect(BlockRef::Filter, cutoff, -127), "-127 = -10.0 oct");
    assert_eq!(effect(BlockRef::Filter, cutoff, 0), "0 = 0 oct");
    assert_eq!(effect(BlockRef::Out, OutParams::VCA, 64), "+64 = +50%");
    assert_eq!(effect(BlockRef::Out, OutParams::VCA, 127), "+127 = +100%");
    assert_eq!(
        effect(BlockRef::VoiceFx, VoiceFxParams::P1, -30),
        "-30 = -24%"
    );
    assert_eq!(effect(BlockRef::VoiceFx, VoiceFxParams::P1, 0), "0 = 0%");
    use chimera_core::params::PitchParams;
    let pitch = PitchParams::PITCH;
    assert_eq!(effect(BlockRef::Pitch, pitch, 32), "+32 = +6.0 st");
    assert_eq!(effect(BlockRef::Pitch, pitch, -127), "-127 = -24.0 st");
    assert_eq!(effect(BlockRef::Pitch, pitch, 0), "0 = 0 st");
    assert_eq!(
        effect(BlockRef::Pitch, PitchParams::FINE, 32),
        "+32 = +25 ct"
    );
    assert_eq!(
        effect(BlockRef::Pitch, PitchParams::FINE, -127),
        "-127 = -100 ct"
    );
    assert_eq!(effect(BlockRef::Pitch, PitchParams::FINE, 0), "0 = 0 ct");
}

/// The voice's pitch reads `VOICE PITCH` in full: `PITCH PITCH` would repeat.
#[test]
fn the_readout_names_the_voice_pitch() {
    use chimera_core::addr::{BlockRef, ParamAddr};
    use chimera_core::params::PitchParams;
    use chimera_core::ui::fmt::FmtBuf;
    use chimera_core::ui::mod_grid::{DestCtx, ModDest, block_tag, fmt_readout_dest};
    let dest = ModDest {
        addr: ParamAddr::new(BlockRef::Pitch, PitchParams::PITCH),
        label: [0; 8],
    };
    let mut buf = FmtBuf::new();
    fmt_readout_dest(&mut buf, "LFO 1", &dest, DestCtx::DEFAULT);
    assert_eq!(buf.as_str(), "VOICE PITCH");
    assert_eq!(block_tag(BlockRef::Pitch), "PIT");
}

/// A cell with no route names it and shows `--` for the amount.
#[test]
fn an_absent_route_reads_dashes() {
    let mut ui = ui_for("mod_matrix");
    feed(&mut ui, Input::turn(EncoderId::B, 3)); // LFO1 → FX: none
    assert!(!ui.matrix_state.is_present(1, 3));
    settle(&mut ui);
    let mut fb = Fb::new();
    ui.render_with_scope(&mut fb, &PerfStats::zero(), &scope_fixture());
    let want = drawn(fb.px[0], |d| {
        let t = |d: &mut Fb, s: &str, x: i32| {
            x + draw::text_tracked(d, &theme::FONT_LABEL, s, x, READOUT_Y, theme::ACCENT, 1)
        };
        let x = t(d, "LFO 1", theme::MARGIN_X) + 5;
        let x = x + draw::arrow(d, x, READOUT_Y, theme::ACCENT) + 5;
        t(d, "FX AMOUNT", x);
        draw::text(
            d,
            &theme::FONT_VALUE,
            "--",
            theme::MARGIN_X,
            AMOUNT_Y,
            theme::MID,
        );
    });
    assert!(rows(&fb, GRID_BOTTOM, AMOUNT_Y + 3) == rows(&want, GRID_BOTTOM, AMOUNT_Y + 3));
}

/// An X cell (OP5 on a registry column) names what the tap reaches and
/// says it is no tap destination, not the column's param and `--`.
#[test]
fn an_x_cell_says_what_it_is() {
    use chimera_core::ui::mod_grid::{X_NOT, X_REACH};
    let fb = render("mod_matrix_algo_taps");
    let want = drawn(fb.px[0], |d| {
        let t = |d: &mut Fb, s: &str, x: i32, y: i32, c| {
            x + draw::text_tracked(d, &theme::FONT_LABEL, s, x, y, c, 1)
        };
        let x = t(d, "OP 5", theme::MARGIN_X, READOUT_Y, theme::ACCENT) + 5;
        let x = x + draw::arrow(d, x, READOUT_Y, theme::ACCENT) + 5;
        t(d, X_REACH, x, READOUT_Y, theme::ACCENT);
        t(d, X_NOT, theme::MARGIN_X, AMOUNT_Y, theme::MID);
    });
    assert!(rows(&fb, GRID_BOTTOM, AMOUNT_Y + 3) == rows(&want, GRID_BOTTOM, AMOUNT_Y + 3));
}
