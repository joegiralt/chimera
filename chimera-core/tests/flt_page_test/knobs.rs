// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

const ENC: [EncoderId; 6] = [
    EncoderId::A,
    EncoderId::B,
    EncoderId::C,
    EncoderId::D,
    EncoderId::E,
    EncoderId::F,
];

/// 32 blocks of note 72 (so KEY moves the cutoff) from the UI's Sound.
fn render(ui: &UiState) -> Vec<f32> {
    let mut v = Rig::new(chimera_hal::SAMPLE_RATE);
    v.note_on(MidiNote::new(72).unwrap(), Velocity::DEFAULT, ui.params());
    let mut out = Vec::new();
    let mut b = [0.0f32; BLOCK_SIZE];
    for _ in 0..32 {
        v.render(&mut b, ui.params(), ui.mod_state());
        out.extend_from_slice(&b);
    }
    out
}

/// Every filter knob on FLT, FLT › MOD and FLT › FX changes a held note on
/// every engine once turned (a route knob once its route is nonzero). FX
/// and PLACE are the slot's: OFF, then a type at DRIVE 0, is silent.
#[test]
fn every_flt_knob_changes_a_held_note() {
    // DRUM plays pads, not notes: `drum_engine_test`. PRISM is silent
    // until its engine (PRISM Task 6).
    for ct in EngineType::ALL
        .into_iter()
        .filter(|&e| !matches!(e, EngineType::Drum | EngineType::Prism))
    {
        for (sub, slots) in [
            (0, &[3usize, 5, 2][..]),
            (1, &[0usize, 1, 2, 4][..]),
            (2, &[0usize][..]),
        ] {
            for &slot in slots {
                let mut ui = on_flt(ct);
                for _ in 0..sub {
                    feed(&mut ui, Input::press(ButtonId::Edit));
                }
                let before = render(&ui);
                feed(&mut ui, Input::turn(ENC[slot], 40));
                assert_ne!(render(&ui), before, "{ct:?} page {sub} slot {slot}");
            }
        }
    }
}

/// Fills Part 1's registry (every column but the fixed ones) and reloads it
/// (re-entering Part 1); `clear` also deletes its FREQ routes.
fn full_registry(ui: &mut UiState, clear: bool) {
    let sound = ui.project_mut().edit_part(PartId::ALL[0]).sound;
    for b in BlockRef::ALL {
        for s in b.specs() {
            let a = ParamAddr::new(b, s.id);
            if a.modulatable() {
                let _ = sound.dest_registry.add(a, *b"FILL\0\0\0\0");
            }
        }
    }
    let mut ms = chimera_core::modulation::ModState::from_registry(&sound.dest_registry, 8);
    if !clear {
        for s in ModSource::ALL {
            let c = FixedCol::Freq;
            if sound.mod_state.fixed_present(c) & 1 << s.index() != 0 {
                ms.set_fixed(s.index(), c, sound.mod_state.fixed_amount(s.index(), c));
            }
        }
    }
    sound.mod_state = ms;
    part_1_home(ui);
    for _ in 0..flt_node(EngineType::Algo) {
        feed(ui, Input::press(ButtonId::Plus));
    }
}

/// A route knob writes the fixed FREQ column, creating its route.
#[test]
fn a_route_knob_creates_its_route() {
    let mut ui = on_flt(EngineType::Algo);
    full_registry(&mut ui, true);
    assert_eq!(ui.mod_state().fixed_present(FixedCol::Freq), 0);
    feed(&mut ui, Input::press(ButtonId::Edit)); // FLT › MOD
    feed(&mut ui, Input::turn(EncoderId::A, 5)); // FM1
    assert_eq!(
        ui.mod_state()
            .fixed_amount(ModSource::Env1.index(), FixedCol::Freq),
        5
    );
    // The knob and the matrix cell show the same amount.
    settle(&mut ui);
    assert_eq!(amount_of(ui.renderer.anim[0].current()), 5);
}

/// FREQ is a permanent column: a full registry never turns a route knob off.
#[test]
fn a_full_registry_keeps_the_route_knob_on() {
    let mut ui = on_flt(EngineType::Algo);
    full_registry(&mut ui, false);
    assert_eq!(ui.mod_state().num_dests(), MAX_MOD_DESTS);
    feed(&mut ui, Input::press(ButtonId::Edit)); // FLT › MOD
    feed(&mut ui, Input::turn(EncoderId::B, 5)); // FM2
    assert_eq!(ui.prime_status(), None);
    let note = ui
        .mod_state()
        .fixed_amount(ModSource::Note.index(), FixedCol::Freq);
    assert_eq!(
        ui.matrix_state.route(ModSource::Note.index(), CUTOFF),
        Some(note)
    );
}
