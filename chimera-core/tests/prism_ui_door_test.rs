// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! PRISM's UI door (PRISM pictures plan Task 1): the tone select is bank
//! 2's, reached through `notes::Ask::Prism`; closed, every stub answers
//! nothing and a PRISM Part stays on its closed chain; and a Part's
//! sounding tones are published with its formant view.

mod common;
mod screen;

use std::sync::{Mutex, MutexGuard};

use chimera_core::addr::Tone;
use chimera_core::bank2::DOOR_CELL;
use chimera_core::hw::SampleBudget;
use chimera_core::params::EngineType;
use chimera_core::ui::UiState;
use chimera_core::ui::prism::{PrismCell, ToneSel};
use chimera_core::ui::view::View;
use chimera_hal::{ButtonId, EncoderId};
use common::inst_rig::InstRig;
use common::prism::{BLOCKS_PER_S, bell_pad};
use screen::{Input, feed, load_init, stack_ui};

/// The door is process-wide: one test at a time opens or closes it.
static DOOR: Mutex<()> = Mutex::new(());

fn door() -> MutexGuard<'static, ()> {
    let guard = DOOR.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    DOOR_CELL.open_host_if_linked();
    guard
}

/// Part 1 on PRISM INIT, on its home.
fn prism() -> UiState {
    let mut ui = stack_ui();
    load_init(&mut ui, EngineType::Prism);
    ui
}

fn mix(ui: &mut UiState, button: ButtonId) {
    feed(ui, Input::chord(ButtonId::Mix, button));
    feed(ui, Input::release(button));
    feed(ui, Input::release(ButtonId::Mix));
}

#[test]
fn tone_select_moves_behind_the_door() {
    let _door = door();
    let mut ui = prism();
    assert_eq!(ui.selected_tone(), ToneSel::One(Tone::A));
    // TONE's turn stops at A and at ALL.
    feed(&mut ui, Input::turn(EncoderId::A, -3));
    assert_eq!(ui.selected_tone(), ToneSel::One(Tone::A), "stops at A");
    feed(&mut ui, Input::turn(EncoderId::A, 2));
    assert_eq!(ui.selected_tone(), ToneSel::One(Tone::C));
    feed(&mut ui, Input::turn(EncoderId::A, 9));
    assert_eq!(ui.selected_tone(), ToneSel::All, "stops at ALL");
    assert_eq!(ui.cell_text_for_test(0).as_str(), "ALL");
    // ALL's cells read a dash until ALL edits (Task 5).
    let ctx = ui.slot_ctx_for_test();
    let home = chimera_core::ui::nav::PartChain::Prism.def().blocks[0].def;
    assert!(matches!(
        chimera_core::ui::view::view(home, 2, &ctx),
        View::Prism {
            cell: PrismCell::All(..),
            ..
        }
    ));
    assert_eq!(ui.cell_text_for_test(2).as_str(), "\u{2014}");
    // MIX + PLUS wraps from ALL to A, MIX + MINUS back to ALL.
    mix(&mut ui, ButtonId::Plus);
    assert_eq!(ui.selected_tone(), ToneSel::One(Tone::A));
    mix(&mut ui, ButtonId::Minus);
    assert_eq!(ui.selected_tone(), ToneSel::All);
    assert_eq!(ui.cell_text_for_test(0).as_str(), "ALL");
}

#[cfg(all(feature = "bank2", feature = "test-support"))]
#[test]
fn closed_stubs_answer_nothing() {
    use chimera_core::bank2::prism;
    use chimera_core::dsp::prism::params::ToneParams;
    use chimera_core::ui::block_def::Half;
    let _door = door();
    let mut ui = prism();
    DOOR_CELL.close();
    let ctx = ui.slot_ctx_for_test();
    let sound = ui
        .project()
        .part(chimera_core::project::PartId::ALL[0])
        .sound
        .params
        .clone();
    let cells = [
        PrismCell::Tone,
        PrismCell::All(ToneParams::LEVEL, Half::Tone),
    ];
    for cell in cells {
        assert!(prism::words(cell, &ctx, &sound).is_none(), "{cell:?}");
        assert!(!prism::turn(&mut ui, cell, 1), "{cell:?}");
    }
    assert!(prism::hint(&ctx).is_none());
    let press = Input::chord(ButtonId::Mix, ButtonId::Plus);
    assert!(!prism::keys(&mut ui, &press));
    let was = ui.selected_tone();
    mix(&mut ui, ButtonId::Plus);
    feed(&mut ui, Input::turn(EncoderId::A, 1));
    assert_eq!(ui.selected_tone(), was, "a press changes nothing closed");
    DOOR_CELL.open_host();
}

#[cfg(all(feature = "bank2", feature = "test-support"))]
#[test]
fn closed_prism_part_is_on_the_closed_chain() {
    use chimera_core::bank2::{Bank2Status, NEEDS_UPDATE_CELL, closed_part};
    use chimera_core::ui::block_registry::PRISM_CLOSED_CHAIN;
    use chimera_core::ui::nav::PartChain;
    let _door = door();
    DOOR_CELL.close();
    assert!(core::ptr::eq(PartChain::Prism.def(), &PRISM_CLOSED_CHAIN));
    assert_eq!(
        closed_part(EngineType::Prism, Some(Bank2Status::Empty)),
        Some(NEEDS_UPDATE_CELL),
        "the header says UPDATE"
    );
    DOOR_CELL.open_host();
    assert!(!core::ptr::eq(PartChain::Prism.def(), &PRISM_CLOSED_CHAIN));
}

#[test]
fn part_publishes_its_sounding_tones() {
    let _door = door();
    let mut rig = InstRig::with_budget(SampleBudget::for_cpu(u32::MAX));
    *rig.shared.parts[0].params = bell_pad();
    rig.note_on(0, 60);
    rig.render(1);
    assert_eq!(rig.inst.formant_views()[0].tones, 4, "every tone sounds");
    rig.render(BLOCKS_PER_S / 5);
    assert_eq!(
        rig.inst.formant_views()[0].tones,
        3,
        "the strike gave its tone back"
    );
    assert_eq!(rig.inst.formant_views()[1].tones, 0, "Part 2 sounds none");
}
