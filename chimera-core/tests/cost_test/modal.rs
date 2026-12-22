// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// A route into PITCH or FINE retunes Modal's strings every block: billed
/// `ModalEngine::PITCH` (a host estimate) on any route, at amount 0 too,
/// SYMP `HALO_PITCH` more for its halo's seven targets;
/// Algo's pitch rides its per-block operator update.
#[test]
fn a_pitch_route_on_modal_bills_the_retune() {
    use chimera_core::addr::{BlockRef, ParamAddr};
    use chimera_core::dsp::modal::ModalEngine;
    use chimera_core::params::PitchParams;
    assert_eq!(ModalEngine::PITCH, Cost(30));
    assert_eq!(ModalEngine::HALO_PITCH, Cost(23));
    let routed = |q, amount| {
        let mut ms = ModState::from_registry(&chimera_core::mod_path::ModDestRegistry::new(), 8);
        let d = ms.push(ParamAddr::new(BlockRef::Pitch, q)).unwrap();
        ms.set_route(ModSource::Lfo1.index(), d, amount);
        ms
    };
    let modal = ParamSnapshot::for_engine(EngineType::Modal);
    // The pitch wheel (private #437) may retune any Modal voice, so every one bills
    // the retune whether or not a route does.
    let bare = EngineSlot::cost(&modal, &ModState::new());
    assert_eq!(bare, ModalEngine::cost(modal.modal()) + ModalEngine::PITCH);
    for q in [PitchParams::PITCH, PitchParams::FINE] {
        for amount in [127, 0] {
            assert_eq!(EngineSlot::cost(&modal, &routed(q, amount)), bare);
        }
    }
    let mut symp = modal.clone();
    symp.modal_mut().expect("a MODAL Sound").mode =
        chimera_core::dsp::modal::ResonatorMode::Sympathetic;
    assert_eq!(
        EngineSlot::cost(&symp, &routed(PitchParams::PITCH, 127)),
        EngineSlot::cost(&symp, &ModState::new())
    );
    assert_eq!(
        EngineSlot::cost(&symp, &ModState::new()),
        ModalEngine::cost(symp.modal()) + ModalEngine::PITCH + ModalEngine::HALO_PITCH
    );
    // ALGO steps its pitch a block; an LFO that can move it past a
    // semitone ramps it, billed by the Instrument once a publish (private #164),
    // so the engine's own bill stays as it was.
    let algo = ParamSnapshot::for_engine(EngineType::Algo);
    assert_eq!(
        EngineSlot::cost(&algo, &routed(PitchParams::PITCH, 127)),
        EngineSlot::cost(&algo, &ModState::new())
    );
    use chimera_core::dsp::engines::pitch_ramps;
    assert!(pitch_ramps(&routed(PitchParams::PITCH, 127)));
    // ±100 cents of FINE, or a vibrato at 2, never pass a semitone.
    assert!(!pitch_ramps(&routed(PitchParams::FINE, 127)));
    assert!(!pitch_ramps(&routed(PitchParams::PITCH, 2)));
}

/// A route into STRUCTURE can keep SYMP's halo gliding between chords:
/// billed `ModalEngine::CHORD` (estimated) on any route, at amount 0
/// too; the other models' STRUCTURE is billed with them.
#[test]
fn a_structure_route_on_symp_bills_the_chord_glide() {
    use chimera_core::addr::{BlockRef, ParamAddr};
    use chimera_core::dsp::modal::{ModalEngine, ModalParams, ResonatorMode};
    assert_eq!(ModalEngine::CHORD, Cost(80));
    let routed = |amount| {
        let mut ms = ModState::from_registry(&chimera_core::mod_path::ModDestRegistry::new(), 8);
        let d = ms
            .push(ParamAddr::new(BlockRef::Modal, ModalParams::STRUCTURE))
            .unwrap();
        ms.set_route(ModSource::Lfo1.index(), d, amount);
        ms
    };
    for mode in [
        ResonatorMode::String,
        ResonatorMode::Modal,
        ResonatorMode::Bowed,
        ResonatorMode::Sympathetic,
    ] {
        let mut p = ParamSnapshot::for_engine(EngineType::Modal);
        p.modal_mut().expect("a MODAL Sound").mode = mode;
        let bare = EngineSlot::cost(&p, &ModState::new());
        let extra = if mode == ResonatorMode::Sympathetic {
            ModalEngine::CHORD
        } else {
            Cost(0)
        };
        for amount in [127, 0] {
            assert_eq!(
                EngineSlot::cost(&p, &routed(amount)),
                bare + extra,
                "{mode:?}"
            );
        }
    }
}

/// Modal is billed per model (private #49), and STRING and SYMP for BODY and the
/// ensemble when on: host estimates until the bench's MDL rows (Modal 2
/// step A, task 12; `modal` in chimera-stm32/src/bench/routing.rs) read them.
/// Voices beside the whole FX bus at its worst, on rev V and rev Y: the
/// costlier models get fewer, as they must. BANK's and SYMP's out clip,
/// stmlib's rational curve for `tanhf` (ADR 0097), gave BANK a third voice
/// on rev V and SYMP one more on most rows. STRING and BOWED then billed as
/// the 0.3 unit reads them (ADR 0218); SYMP and BOWED from the 2026-11-16
/// readings (ADR 0275); all from the 0.4 unit's rows (ADR 0343).
#[test]
fn modal_bills_each_model() {
    use chimera_core::dsp::modal::{BankModes, ModalEngine, ResonatorMode};
    let sound = |mode, body, ens_mix| {
        let mut p = ParamSnapshot::for_engine(EngineType::Modal);
        let settings = p.modal_mut().expect("a MODAL Sound");
        (settings.mode, settings.body, settings.ens_mix) = (mode, body, ens_mix);
        p
    };
    use ResonatorMode::{Bowed, Modal, String, Sympathetic};
    // Voices on rev V and rev Y, then with the master tape (ADR 0055).
    for (p, billed, voices, taped) in [
        (sound(String, 0.0, 0.0), 305, (12, 12), (12, 11)),
        (sound(String, 0.3, 0.0), 375, (12, 10), (12, 10)),
        (sound(String, 0.3, 0.5), 515, (10, 8), (9, 7)),
        (sound(Bowed, 0.3, 0.5), 550, (9, 7), (9, 7)),
        (sound(Sympathetic, 0.0, 0.0), 685, (7, 6), (7, 5)),
        (sound(Sympathetic, 0.3, 0.0), 755, (7, 5), (6, 5)),
        (sound(Sympathetic, 0.3, 0.5), 895, (6, 4), (6, 4)),
        (sound(Modal, 0.3, 0.5), 1_840, (3, 2), (3, 2)),
    ] {
        let (rev_v, rev_y) = if cfg!(feature = "master-tape") {
            taped
        } else {
            voices
        };
        let m = (p.modal().mode, p.modal().body, p.modal().ens_mix);
        let engine = EngineSlot::cost(&p, &ModState::new());
        // The model's own bill, then the wheel's retune (private #437).
        let halo = if p.modal().mode == Sympathetic {
            ModalEngine::HALO_PITCH
        } else {
            Cost(0)
        };
        assert_eq!(ModalEngine::cost(p.modal()), Cost(billed), "{m:?}");
        assert_eq!(engine, Cost(billed) + ModalEngine::PITCH + halo, "{m:?}");
        let voice = Voice::cost(&p, &ModState::new()).0;
        let at = |hz| {
            let budget = SampleBudget::for_cpu(hz).as_cost().0;
            ((budget - FxBus::COST.0 - PART_FIRST.0) / voice).min(MAX_VOICES as u32)
        };
        assert_eq!(
            (at(CPU_HZ_REV_V), at(CPU_HZ_REV_Y)),
            (rev_v, rev_y),
            "{m:?}"
        );
    }
    // The bank scales with its modes: 48, the most, is 16 more than 32.
    let mut bank = sound(Modal, 0.0, 0.0);
    bank.modal_mut().expect("a MODAL Sound").modes = BankModes::M48;
    assert_eq!(ModalEngine::cost(bank.modal()), Cost(1_840 + 16 * 45));
}

/// A bow from C6 up re-takes its lock correction each block while FORCE
/// or SPEED eases (`grip`, a loop re-split). No route can move them: they
/// are no modulation destination, so only a knob moves them, briefly, in
/// the headroom (ADR 0061), and nothing is billed. Made modulatable, they
/// need a bill as PITCH's.
#[test]
fn force_and_speed_take_no_route_so_the_bows_retune_bills_none() {
    use chimera_core::addr::{BlockRef, ParamAddr};
    use chimera_core::dsp::modal::ModalParams;
    for q in [ModalParams::FORCE, ModalParams::SPEED] {
        let addr = ParamAddr::new(BlockRef::Modal, q);
        assert!(!addr.modulatable(), "{q:?}");
        let mut ms = ModState::from_registry(&chimera_core::mod_path::ModDestRegistry::new(), 8);
        assert_eq!(ms.push(addr), None, "{q:?}");
    }
}

/// STEAL GLIDE retunes a gliding Modal voice every block, as a PITCH
/// route does: billed `ModalEngine::PITCH`, once beside a route; ALGO's
/// glide rides its per-block operator update (private #254).
#[test]
fn a_glide_steal_bills_the_retune() {
    use chimera_core::addr::{BlockRef, ParamAddr};
    use chimera_core::dsp::modal::{ModalEngine, ResonatorMode};
    use chimera_core::params::{PitchParams, Steal};
    let pitch_route = || {
        let mut ms = ModState::from_registry(&chimera_core::mod_path::ModDestRegistry::new(), 8);
        let d = ms
            .push(ParamAddr::new(BlockRef::Pitch, PitchParams::PITCH))
            .unwrap();
        ms.set_route(ModSource::Lfo1.index(), d, 127);
        ms
    };
    for mode in [
        ResonatorMode::String,
        ResonatorMode::Modal,
        ResonatorMode::Bowed,
        ResonatorMode::Sympathetic,
    ] {
        let mut p = ParamSnapshot::for_engine(EngineType::Modal);
        p.modal_mut().expect("a MODAL Sound").mode = mode;
        let cut = EngineSlot::cost(&p, &ModState::new());
        p.pitch.steal = Steal::Glide;
        let glide = EngineSlot::cost(&p, &ModState::new());
        let halo = if mode == ResonatorMode::Sympathetic {
            ModalEngine::HALO_PITCH
        } else {
            Cost(0)
        };
        assert_eq!(glide, cut, "{mode:?}");
        assert_eq!(
            cut,
            ModalEngine::cost(p.modal()) + ModalEngine::PITCH + halo,
            "{mode:?}"
        );
        assert_eq!(EngineSlot::cost(&p, &pitch_route()), glide, "{mode:?}");
    }
    let mut algo = ParamSnapshot::for_engine(EngineType::Algo);
    let cut = EngineSlot::cost(&algo, &ModState::new());
    algo.pitch.steal = Steal::Glide;
    assert_eq!(EngineSlot::cost(&algo, &ModState::new()), cut);
}
