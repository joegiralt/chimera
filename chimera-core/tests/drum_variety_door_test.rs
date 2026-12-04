// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! DRUM VARIETY and RANDOMIZE behind bank 2's door (ADR 0372), under
//! `bank2` on a host. Closed, a hit plays as set at any VARIETY and a
//! RANDOMIZE turn writes nothing; open, a turn rolls the selected pad
//! from the base kit, TARGET rolls nothing, and every amount back at OFF
//! restores the base; a project loaded and saved closed keeps its
//! VARIETY. The door is a process-wide static: the tests share it.
#![cfg(all(feature = "bank2", feature = "test-support"))]

mod common;
mod screen;

use chimera_core::bank2::{Bank2Status, DOOR_CELL, NEEDS_UPDATE, closed_text};
use chimera_core::dsp::drum::types::{Kit, PadId, Variety};
use chimera_core::dsp::drum::view::KitWriter;
use chimera_core::params::EngineType;
use chimera_core::project::{PartId, Project};
use chimera_core::randomize::kern::roll_kit;
use chimera_core::randomize::{Randomize, Seed};
use chimera_hal::{ButtonId, EncoderId};
use chimera_midi::value::U7;
use common::drum::{PLAY_BUDGET, drum_rig};
use common::project::{decode, encode};
use screen::{Input, feed, to_leaf};

const P1: PartId = PartId::ALL[0];

/// The door is the process's one: a test holds it for its whole run.
static DOOR: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Pair 1 while pad 3 is struck four times, 40 blocks apart.
fn play(writer: &mut KitWriter, kit: &Kit) -> Vec<f32> {
    writer.reset();
    let mut rig = drum_rig(writer, PLAY_BUDGET, &Kit::DEFAULT, kit);
    let mut out = Vec::new();
    for block in 0..160 {
        if block % 40 == 0 {
            rig.note_on_vel(0, 2, 100);
        }
        rig.render(1);
        out.extend_from_slice(&rig.out()[0]);
    }
    out
}

#[test]
fn closed_plays_and_rolls_as_set_open_varies_and_rolls() {
    let _door = DOOR.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    // Closed, both cells say so rather than store a VARIETY nothing plays.
    for cell in [
        chimera_core::ui::view::VARIETY,
        chimera_core::ui::view::KIT_VARIETY,
    ] {
        assert_eq!(
            closed_text(cell, 64.0, Some(Bank2Status::Empty)),
            Some(NEEDS_UPDATE)
        );
    }
    let mut writer = KitWriter::take().unwrap();
    let mut varied = Kit::DEFAULT;
    for pad in PadId::ALL {
        varied.pad_mut(pad).set_variety(Variety::new(U7::MAX));
    }
    DOOR_CELL.close();
    let plain = play(&mut writer, &Kit::DEFAULT);
    assert_eq!(
        play(&mut writer, &varied),
        plain,
        "closed, every hit as set"
    );
    DOOR_CELL.open_host();
    assert_ne!(play(&mut writer, &varied), plain, "open, the hits vary");

    let mut ui = Box::new(screen::stack_ui());
    screen::init_part_engine(&mut ui, P1, EngineType::Drum);
    feed(&mut ui, Input::press(ButtonId::B1));
    to_leaf(&mut ui, &["PART", "RANDOMIZE"]);
    let base = *ui.project().kit(P1);
    assert!(
        ui.slot_ctx_for_test().drum,
        "SETTINGS reads a DRUM Part as DRUM"
    );

    DOOR_CELL.close();
    let rev = ui.project().rev();
    feed(&mut ui, Input::turn(EncoderId::E, 1));
    assert_eq!(*ui.project().kit(P1), base, "closed, nothing rolls");
    assert_eq!(
        ui.project().rev(),
        rev,
        "closed, the kit isn't even written"
    );

    DOOR_CELL.open_host();
    feed(&mut ui, Input::turn(EncoderId::E, 1));
    let rolls = Randomize {
        seed: Seed::new(1),
        ..Randomize::DEFAULT
    };
    let pad = ui.project().selected_pad(P1);
    let mut want = base;
    roll_kit(&mut want, &base, pad, &rolls);
    assert_eq!(*ui.project().kit(P1), want, "open, the pad rolls seed 1");
    assert_eq!(ui.project().part(P1).sound.engine(), EngineType::Drum);

    // TARGET only picks what the next turn rolls.
    let rolled = *ui.project().kit(P1);
    feed(&mut ui, Input::turn(EncoderId::F, 1));
    assert_eq!(*ui.project().kit(P1), rolled, "TARGET rolls nothing");
    // KIT: every pad from the same base.
    feed(&mut ui, Input::turn(EncoderId::E, 1));
    let mut want = base;
    let kit_rolls = Randomize {
        seed: Seed::new(2),
        target: chimera_core::randomize::Target::Kit,
        ..Randomize::DEFAULT
    };
    roll_kit(&mut want, &base, pad, &kit_rolls);
    assert_eq!(
        *ui.project().kit(P1),
        want,
        "a KIT roll starts from the base"
    );

    // An edit elsewhere (another Part's Sound) keeps the base: it keys on
    // the kit's own records.
    ui.project_mut()
        .edit_part(PartId::ALL[1])
        .sound
        .params
        .out
        .volume = 0.5;
    // Every amount back at OFF: the base again.
    for enc in [EncoderId::A, EncoderId::B, EncoderId::C, EncoderId::D] {
        feed(&mut ui, Input::turn(enc, -3));
    }
    assert_eq!(*ui.project().kit(P1), base, "all OFF restores the kit");
}

/// A varied project loaded with the door closed keeps its `KitVariety`
/// unread and saves it back as read: reloaded open, VARIETY is intact.
#[test]
fn closed_load_and_save_keeps_variety() {
    let _door = DOOR.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    use chimera_core::dsp::drum::types::KitVariety;
    let (mut varied, _) = Project::boxed();
    let kit = varied.kit_mut(P1);
    kit.pad_mut(PadId::ALL[2])
        .set_variety(Variety::new(U7::new(90).unwrap()));
    kit.set_variety(KitVariety::new(170).unwrap());
    let want = *varied.kit(P1);
    DOOR_CELL.open_host();
    let file = encode(&varied);
    DOOR_CELL.close();
    let (mut closed, _) = Project::boxed();
    decode(&file, &mut closed).unwrap();
    assert_eq!(
        closed.kit(P1).variety(),
        KitVariety::DEFAULT,
        "closed plays as set"
    );
    let saved = encode(&closed);
    DOOR_CELL.open_host();
    let (mut reopened, _) = Project::boxed();
    decode(&saved, &mut reopened).unwrap();
    assert_eq!(*reopened.kit(P1), want);

    // A plain project decoded over the closed-loaded one, still closed:
    // each Part's kit is reset before its records (`Kit::reset` clears the
    // kept bytes), so nothing of the first one's VARIETY is kept or saved.
    DOOR_CELL.close();
    let (plain, _) = Project::boxed();
    let plain_file = encode(&plain);
    decode(&saved, &mut closed).unwrap();
    decode(&plain_file, &mut closed).unwrap();
    assert_eq!(closed.kit(P1).kept_variety(), None);
    let resaved = encode(&closed);
    DOOR_CELL.open_host();
    let (mut again, _) = Project::boxed();
    decode(&resaved, &mut again).unwrap();
    assert_eq!(*again.kit(P1), *plain.kit(P1));
}
