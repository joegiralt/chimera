// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// The UI's stand-ins (spec § UI): VEL stands in at 1, a B slot at ½; the
/// CUTOFF animator moves by the octave law at that value, and with it
/// FLT's mark: the bar reads the set value (ADR 0351). From 20 Hz, so no
/// offset here reaches the top.
#[test]
fn stand_ins_move_the_cutoff_mark() {
    use chimera_core::dsp::modulator::EnvType;
    use chimera_core::modulation::amount_scale;
    let mut ui = on_flt(EngineType::Algo);
    ui.params_mut().filter.cutoff = 20.0;
    ui.update(UiTick::for_test());
    let base = ui.renderer.anim[5].target();
    let spec = CUTOFF.spec().unwrap();
    let mark = |ui: &mut UiState, src: ModSource, amount: i8| {
        ui.mod_state_mut()
            .set_fixed(src.index(), FixedCol::Freq, amount);
        ui.update(UiTick::for_test());
        let t = ui.renderer.anim[5].target();
        ui.mod_state_mut().set_fixed(src.index(), FixedCol::Freq, 0);
        t
    };
    let vel = spec.offset_normalized(base, amount_scale(100));
    assert!(vel > base && vel < 1.0);
    assert_eq!(mark(&mut ui, ModSource::Vel, 100), vel, "VEL at 1");

    assert_eq!(ui.params().envelopes[2].env_type, EnvType::B);
    let half = spec.offset_normalized(base, 0.5 * amount_scale(127));
    assert!(half > base && half < 1.0);
    assert_eq!(
        mark(&mut ui, ModSource::Env3, 127),
        half,
        "ENV 3 (B) at 1/2"
    );
}

/// Spec § Tests "Kinds and modes", over every built kind.
#[test]
fn every_kind_keeps_its_mode_in_its_list() {
    for k in FilterKind::BUILT {
        assert!(!k.modes().is_empty(), "{k:?}");
        let mut p = FilterParams::default();
        p.set_kind(k);
        assert!(k.modes().contains(&p.mode()));
        for m in FilterMode::ALL {
            let took = p.set_mode(m);
            assert_eq!(took, k.modes().contains(&m), "{k:?} {m:?}");
            assert!(k.modes().contains(&p.mode()));
        }
        // A MODE write past the list lands on its last mode.
        p.set(FilterParams::MODE, 99.0);
        assert_eq!(p.mode(), *k.modes().last().unwrap(), "{k:?}");
        // A KIND change keeps MODE if the new kind has it, else its default.
        let q = kind_change(p, k);
        assert_eq!(q.mode(), p.mode());
    }
}

/// Every KIND change, from every mode of every built kind: MODE stays if
/// the new kind has it, else lands on the new kind's `default_mode()`, never
/// its `modes()[0]`. With CLEAN alone the fallback can't
/// run; it runs once a kind lacks one of another's modes: DIRTY HP2 →
/// CLEAN must land on LP4, not LP1.
#[test]
fn kind_change_falls_back_to_the_default_mode() {
    let mut fell_back = 0;
    for from in FilterKind::BUILT {
        for &m in from.modes() {
            let mut p = FilterParams::default();
            p.set_kind(from);
            assert!(p.set_mode(m));
            for to in FilterKind::BUILT {
                let q = kind_change(p, to);
                assert_eq!(q.kind(), to);
                if to.modes().contains(&m) {
                    assert_eq!(q.mode(), m, "{from:?} {m:?} → {to:?}");
                } else {
                    fell_back += 1;
                    assert_eq!(q.mode(), to.default_mode(), "{from:?} {m:?} → {to:?}");
                }
                assert_eq!(
                    (q.cutoff, q.resonance, q.level),
                    (p.cutoff, p.resonance, p.level)
                );
            }
        }
    }
    // Every kind holds every mode only while CLEAN is the one built.
    let all = |k: FilterKind| FilterMode::ALL.iter().all(|m| k.modes().contains(m));
    assert_eq!(fell_back == 0, FilterKind::BUILT.iter().all(|&k| all(k)));
}

/// `applies` names exactly the filter parameters on the kind's panel.
#[test]
fn applies_matches_the_panel() {
    for k in FilterKind::BUILT {
        let p = filter_panel::panel(k);
        let on = |id| {
            p.main
                .iter()
                .chain(p.mods.iter())
                .chain(p.chip.iter())
                .chain(filter_panel::JACKS.iter())
                .any(|n| n.target == PanelTarget::Filter(id))
        };
        for s in FILTER_SPECS.iter() {
            // LEVEL is FLT › FX's INPUT, outside the kind's panel.
            let want = on(s.id)
                || s.id == FilterParams::KIND
                || s.id == FilterParams::MODE
                || s.id == FilterParams::LEVEL;
            assert_eq!(filter_panel::applies(k, s.id), want, "{k:?} {:?}", s.id);
        }
    }
}

/// TYPE is live once a second kind is built: a detent a kind, CLEAN to
/// 2040 (whose one MODE shows fixed) to DIRTY to LADDER (keeping LP2) to
/// SEM (LP2's code is its MODE output), each at its default MODE or the
/// one it keeps, and held at the last; a TYPE change leaves the matrix
/// byte-identical. (TYPE is an enum the registry refuses to prime.)
#[test]
fn type_steps_the_built_kinds_and_never_edits_the_matrix() {
    use chimera_core::ui::view::{self, SlotCtx};
    let s = chimera_core::preset::Sound::plain_init(EngineType::Algo);
    let ctx = SlotCtx::read(&s.params, chimera_core::addr::Op::A);
    assert!(!view::is_dimmed(
        &view::view(&chimera_core::ui::block_registry::FILTER, 0, &ctx),
        &s,
        &ctx
    ));
    let mut ui = on_flt(EngineType::Algo);
    let before = format!("{:?}", ui.mod_state());
    for (kind, mode) in [
        (FilterKind::K2040, FilterMode::Lp24),
        (FilterKind::Dirty, FilterMode::Lp12),
        // DIRTY's LP2 is LADDER's too: MODE stays (spec § 7).
        (FilterKind::Ladder, FilterMode::Lp12),
        (FilterKind::Sem, FilterMode::Lp12),
        (FilterKind::Sem, FilterMode::Lp12),
    ] {
        feed(&mut ui, Input::turn(EncoderId::A, 1));
        assert_eq!(ui.params().filter.kind(), kind);
        assert_eq!(ui.params().filter.mode(), mode);
        assert_eq!(format!("{:?}", ui.mod_state()), before);
    }
    feed(&mut ui, Input::chord(ButtonId::Mix, ButtonId::Plus));
    assert_eq!(ui.prime_status(), Some(PrimeStatus::NotModulatable));
    feed(&mut ui, Input::turn(EncoderId::A, -5));
    assert_eq!(ui.params().filter.kind(), FilterKind::Svf);
    assert_eq!(format!("{:?}", ui.mod_state()), before);
}
