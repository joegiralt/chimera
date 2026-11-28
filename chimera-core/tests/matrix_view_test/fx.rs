// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

/// An FX pot reads the type's word: the header its short, the band its
/// label (ADR 0155); OFF and the unnamed ones keep their spec's.
#[test]
fn a_routed_fx_pot_is_named_by_the_type() {
    use chimera_core::addr::{BlockRef, ParamAddr};
    use chimera_core::dsp::voice_fx::params::{FxType, VoiceFxParams as X};
    use chimera_core::ui::fmt::FmtBuf;
    use chimera_core::ui::mod_grid::{DestCtx, ModDest, fmt_readout_dest, fx_cell};
    let dest = |p| ModDest {
        addr: ParamAddr::new(BlockRef::VoiceFx, p),
        label: [0; 8],
    };
    let band = |p, fx| {
        let mut b = FmtBuf::new();
        fmt_readout_dest(
            &mut b,
            "LFO 1",
            &dest(p),
            DestCtx {
                fx,
                ..DestCtx::DEFAULT
            },
        );
        b.as_str().to_string()
    };
    let short = |p, fx| fx_cell(dest(p).addr, fx).map(|c| c.short);
    assert_eq!(band(X::P2, FxType::Soft), "FX TONE");
    assert_eq!(short(X::P2, FxType::Soft), Some("TONE"));
    assert_eq!(band(X::P1, FxType::Soft), "FX DRIVE");
    assert_eq!(short(X::P1, FxType::Soft), Some("DRV"));
    assert_eq!(band(X::P2, FxType::Fold), "FX SYMMETRY");
    assert_eq!(short(X::P2, FxType::Fold), Some("SYM"));
    assert_eq!(band(X::P1, FxType::Fuzz), "FX SUSTAIN");
    assert_eq!(band(X::P3, FxType::Fuzz), "FX VOLUME");
    // TYPE, PLACE and MIX keep their spec labels; OFF names nothing.
    for p in [X::TYPE, X::PLACE, X::MIX] {
        assert_eq!(short(p, FxType::Soft), None);
    }
    assert_eq!(short(X::P1, FxType::Off), None);
    assert_eq!(band(X::MIX, FxType::Soft), "FX MIX");
}

#[test]
fn the_fx_column_is_the_fixed_fourth() {
    use chimera_core::dsp::voice_fx::params::VoiceFxParams as X;
    use chimera_core::modulation::FixedCol;
    assert_eq!(FixedCol::Fx.tag(), "FX");
    assert_eq!(FixedCol::Fx.index(), 3);
    assert_eq!(FixedCol::Fx.addr().param, X::P1);
}
