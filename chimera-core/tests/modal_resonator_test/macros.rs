// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

const MACROS: [chimera_core::block::ParamId; 4] = [
    ModalParams::STRUCTURE,
    ModalParams::BRIGHT,
    ModalParams::DAMP,
    ModalParams::POS,
];

/// `p` through a voice: note 48 held `blocks`, plucked again at each of
/// `plucks`.
fn play_voice(p: &ParamSnapshot, mods: &ModState, blocks: usize, plucks: &[usize]) -> Vec<f32> {
    play_voice_at(48, p, mods, blocks, plucks)
}

/// LFO 1 on each macro a model reads, at full depth, moves its sound and
/// adds no click past a strike; Bowed's DAMP is routed through a release. Plucked again just after 1 s, where
/// the LFO is near +0.5: POS is heard at a pluck, and its ends null alike.
/// The bank, at 48 modes, flags nothing on DAMP or POS, held at either end
/// or routed. Its high STRUCTURE and BRIGHT drive the output tanh and flag
/// by themselves (private issue #231), so there
/// it may flag no more than the macro held at either end. So may Bowed's
/// BRIGHT: open, its output is the bow's sawtooth, a step each period.
#[test]
fn macros_are_routable() {
    let second = SR as usize / BLOCK_SIZE;
    let pluck = second + second / 60;
    let strikes = [0, pluck];
    let flags = |out: &[f32]| -> Vec<(usize, f32)> {
        clicks(out)
            .into_iter()
            .filter(|&(i, _)| {
                let b = i / BLOCK_SIZE;
                !strikes.iter().any(|&s| (s..s + ATTACK_BLOCKS).contains(&b))
            })
            .collect()
    };
    for mode in MODES {
        let mut p = ParamSnapshot::for_engine(EngineType::Modal);
        p.modal_mut().expect("a MODAL Sound").mode = mode;
        p.modal_mut().expect("a MODAL Sound").modes = BankModes::M48;
        p.lfos[0].rate = 5.0;
        for id in MACROS.into_iter().filter(|&id| reads(mode, id)) {
            // Bowed's DAMP is its ring after the lift: heard through a release.
            if mode == ResonatorMode::Bowed && id == ModalParams::DAMP {
                let addr = ParamAddr::new(BlockRef::Modal, id);
                let [dry, wet] = [0, 127].map(|a| {
                    let mut rig = Rig::new(SR);
                    let mods = routes(addr, a);
                    let v = Velocity::new(100).unwrap();
                    rig.note_on(MidiNote::new(48).unwrap(), v, &p);
                    let mut out = Vec::new();
                    let mut block = [0.0; BLOCK_SIZE];
                    for b in 0..2 * second {
                        if b == second {
                            rig.note_off();
                        }
                        rig.render(&mut block, &p, &mods);
                        out.extend_from_slice(&block);
                    }
                    at_model_level(out, mode)
                });
                let d = rms_diff(&dry, &wet);
                assert!(d > 1e-3, "Bowed DAMP: the route changes nothing ({d})");
                assert!(clicks(&wet).is_empty(), "Bowed DAMP: {:?}", clicks(&wet));
                continue;
            }
            let addr = ParamAddr::new(BlockRef::Modal, id);
            let [dry, wet] =
                [0, 127].map(|a| play_voice(&p, &routes(addr, a), 2 * second, &[pluck]));
            let d = rms_diff(&dry, &wet);
            assert!(d > 1e-3, "{mode:?} {id:?}: the route changes nothing ({d})");
            // The bow's open output is its Helmholtz sawtooth, a step a
            // period: at BRIGHT 1 it flags held, as the bank's tanh does.
            let bow_bright = mode == ResonatorMode::Bowed && id == ModalParams::BRIGHT;
            let held = if mode == ResonatorMode::Modal || bow_bright {
                [0.0, 1.0]
                    .map(|v| {
                        let mut held = p.clone();
                        held.modal_mut().expect("a MODAL Sound").set(id, v);
                        flags(&play_voice(&held, &ModState::new(), 2 * second, &[pluck])).len()
                    })
                    .into_iter()
                    .max()
                    .unwrap()
            } else {
                0
            };
            let hot = bow_bright
                || mode == ResonatorMode::Modal
                    && (id == ModalParams::STRUCTURE || id == ModalParams::BRIGHT);
            assert!(hot || held == 0, "{mode:?} {id:?}: held, {held} clicks");
            let n = flags(&wet).len();
            assert!(
                n <= held,
                "{mode:?} {id:?}: routed, {n} clicks, {held} held"
            );
        }
    }
}

/// Review Focus 3: MODES latches at note-on. A ringing 48-mode note keeps
/// its 48 modes and its bill until it ends; the next note plays 16.
#[test]
fn modes_change_keeps_sounding_notes_and_their_bill() {
    let mut p48 = ParamSnapshot::for_engine(EngineType::Modal);
    p48.modal_mut().expect("a MODAL Sound").mode = ResonatorMode::Modal;
    p48.modal_mut().expect("a MODAL Sound").modes = BankModes::M48;
    let mut p16 = p48.clone();
    p16.modal_mut().expect("a MODAL Sound").modes = BankModes::M16;
    let mods = ModState::new();
    let (note, vel) = (MidiNote::new(60).unwrap(), Velocity::new(100).unwrap());
    let run = |change: bool| {
        let mut rig = Rig::new(SR);
        rig.note_on(note, vel, &p48);
        let mut bits = Vec::new();
        let mut block = [0.0; BLOCK_SIZE];
        for b in 0..100 {
            let p = if change && b >= 50 { &p16 } else { &p48 };
            rig.render(&mut block, p, &mods);
            if b >= 50 {
                bits.extend(block.map(f32::to_bits));
                assert!(rig.is_active(), "block {b}: the note ended");
                let want = if change {
                    Cost(ModalEngine::COST_MODE.0 * 32)
                } else {
                    Cost::ZERO
                };
                assert_eq!(rig.held_model_extra(p), want, "block {b}");
            }
        }
        (bits, rig)
    };
    let (unchanged, _) = run(false);
    let (changed, mut rig) = run(true);
    assert!(
        changed == unchanged,
        "a MODES edit reached the sounding note"
    );
    rig.note_on(note, vel, &p16);
    let mut block = [0.0; BLOCK_SIZE];
    rig.render(&mut block, &p16, &mods);
    assert_eq!(rig.held_model_extra(&p16), Cost::ZERO);
    // Billed over a STRING edit: exactly the 16-mode bank's cost.
    let mut string = p16.clone();
    string.modal_mut().expect("a MODAL Sound").mode = ResonatorMode::String;
    let over = ModalEngine::cost(p16.modal()).0 - ModalEngine::cost(string.modal()).0;
    assert_eq!(rig.held_model_extra(&string), Cost(over), "plays 16 modes");
}

/// The ensemble latches at note-on, and so does its bill: an edit that
/// turns it off under a sounding note bills it until it ends. BODY is live
/// (ADR 0360): turned off, it is billed until it has landed. Either turned
/// on is billed at once, from the params.
#[test]
fn body_and_ensemble_keep_their_bill() {
    let mods = ModState::new();
    let (note, vel) = (MidiNote::new(60).unwrap(), Velocity::new(100).unwrap());
    for mode in [ResonatorMode::String, ResonatorMode::Sympathetic] {
        let mut on = ParamSnapshot::for_engine(EngineType::Modal);
        let settings = on.modal_mut().expect("a MODAL Sound");
        (settings.mode, settings.body, settings.ens_mix) = (mode, 0.3, 0.5);
        let mut off = on.clone();
        let settings = off.modal_mut().expect("a MODAL Sound");
        (settings.body, settings.ens_mix) = (0.0, 0.0);
        let mut rig = Rig::new(SR);
        rig.note_on(note, vel, &on);
        let mut block = [0.0; BLOCK_SIZE];
        rig.render(&mut block, &on, &mods);
        assert_eq!(
            rig.held_model_extra(&off),
            ModalEngine::BODY + ModalEngine::ENSEMBLE,
            "{mode:?}: both still play"
        );
        let turned = match mode {
            ResonatorMode::String => ModalEngine::TURNED_STRING,
            ResonatorMode::Modal | ResonatorMode::Bowed | ResonatorMode::Sympathetic => {
                ModalEngine::TURNED_SYMPATHETIC
            }
        };
        // BODY glides to 0 (30 ms), billed until it lands, and its turn to
        // the note's end (ADR 0360)
        rig.render(&mut block, &off, &mods);
        assert_eq!(
            rig.held_model_extra(&off),
            ModalEngine::BODY + ModalEngine::ENSEMBLE + turned,
            "{mode:?}: BODY is on its way"
        );
        for _ in 0..200 {
            rig.render(&mut block, &off, &mods);
        }
        assert_eq!(
            rig.held_model_extra(&off),
            ModalEngine::ENSEMBLE + turned,
            "{mode:?}: BODY landed"
        );
        assert_eq!(rig.held_model_extra(&on), Cost::ZERO, "{mode:?}");
        // Turned on mid-note: the note plays without the ensemble, and is
        // billed for both.
        let mut rig = Rig::new(SR);
        rig.note_on(note, vel, &off);
        rig.render(&mut block, &on, &mods);
        assert_eq!(rig.held_model_extra(&on), Cost::ZERO, "{mode:?}");
        assert_eq!(
            ModalEngine::cost(on.modal()),
            ModalEngine::cost(off.modal()) + ModalEngine::BODY + ModalEngine::ENSEMBLE,
            "{mode:?}"
        );
    }
}
