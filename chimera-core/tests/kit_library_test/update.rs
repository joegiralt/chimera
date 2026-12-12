// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! UPDATE of the Parts a save over their slot leaves Stale never drops a
//! kit of their own (ADR 0402).

use chimera_core::project::{ActionRefused, PartAction, PartSet, SlotId};

use super::slot::{load_slot, saved_to_a_slot};
use super::*;

/// P1's Sound over `slot`, which it plays: the Parts UPDATE is offered.
fn save_over(proj: &mut Project, slot: SlotId) -> PartSet {
    let over = action(proj, P1, PartActionKind::OverSlot(slot));
    proj.apply_part_action(over).unwrap()
}

fn action(proj: &Project, part: PartId, kind: PartActionKind) -> PartAction {
    part_actions(proj, part)
        .iter()
        .find(|action| action.kind() == kind)
        .expect("offered")
}

fn turn_cutoff(proj: &mut Project, part: PartId) {
    proj.edit_part(part).sound.params.filter.cutoff *= 0.5;
}

/// P1 and P2 on one DRUM slot, its kit theirs.
fn shared() -> (Box<Project>, TemplateCrc, SlotId) {
    let (mut proj, template) = drum_project();
    edit_kit(&mut proj, P1);
    let slot = saved_to_a_slot(&mut proj, P1);
    load_slot(&mut proj, template, P2, slot);
    (proj, template, slot)
}

/// P2 plays the slot's kit: offered, and UPDATE lands the new one.
#[test]
fn an_update_lands_the_kit_a_save_moved() {
    let (mut proj, _, slot) = shared();
    turn_cutoff(&mut proj, P1);
    proj.kit_mut(P1).set_tonal(Tonal::Off);
    assert_eq!(save_over(&mut proj, slot), PartSet::EMPTY.with(P2));
    let update = action(&proj, P2, PartActionKind::Revert(slot));
    proj.apply_part_action(update).unwrap();
    assert_eq!(proj.kit(P2), proj.kit(P1), "the slot's new kit");
    assert_eq!(part_status(&proj, P2), PartStatus::Clean);
}

/// P2 edited its own kit: not offered, so it stays Edited and its RELOAD
/// asks.
#[test]
fn a_save_offers_no_update_to_a_part_with_its_own_kit_edit() {
    let (mut proj, template, slot) = shared();
    proj.kit_mut(P2).set_tonal(Tonal::Off);
    turn_cutoff(&mut proj, P1);
    assert_eq!(save_over(&mut proj, slot), PartSet::EMPTY);
    assert_eq!(part_status(&proj, P2), PartStatus::Edited(Edits::Kit));
    let from = PartFrom::Slot(slot);
    let asked = ReplaceGuard::check(&proj, template, PartSource { part: P2, from });
    assert_eq!(asked.unwrap_err().prompt(), Prompt::SavePartFirst);
}

/// P2's edited kit is the one P1 saves: nothing to lose, so offered.
#[test]
fn a_save_of_the_same_kit_offers_the_update() {
    let (mut proj, _, slot) = shared();
    proj.kit_mut(P2).set_tonal(Tonal::Off);
    proj.kit_mut(P1).set_tonal(Tonal::Off);
    turn_cutoff(&mut proj, P1);
    assert_eq!(save_over(&mut proj, slot), PartSet::EMPTY.with(P2));
}

/// P1 and P2 on an ALGO slot, P2 keeping an edited kit from DRUM. A
/// program change's recall leaves P1 a DRUM Sound as an edit of that slot,
/// which P1 saves: P2 is Stale on a slot with a kit. Not offered, refused
/// if applied, and P2's own load asks KIT NOT IN LIBRARY.
#[test]
fn an_update_never_drops_a_kit_out_of_play() {
    let (mut proj, template) = drum_project();
    init(&mut proj, template, P2, EngineType::Drum);
    edit_kit(&mut proj, P2);
    let kept = *proj.kit(P2);
    let slot = SlotId::ALL[40];
    let mut sound = Sound::init(EngineType::Algo);
    sound.name = SoundName::new("SHARED").unwrap();
    proj.pool_store(slot, &sound).unwrap();
    load_slot(&mut proj, template, P1, slot);
    let from = PartFrom::Slot(slot);
    load_slot(&mut proj, template, P2, slot);
    assert_eq!(*proj.kit(P2), kept, "kept out of play");

    let mut recalled = Sound::init(EngineType::Drum);
    proj.program_load(PartSource { part: P1, from }, &mut recalled, true)
        .unwrap();
    assert_eq!(save_over(&mut proj, slot), PartSet::EMPTY);
    assert_eq!(part_status(&proj, P2), PartStatus::Stale(slot));

    let update = action(&proj, P2, PartActionKind::Revert(slot));
    assert_eq!(proj.apply_part_action(update), Err(ActionRefused::Gone));
    assert_eq!(*proj.kit(P2), kept);
    let load = ReplaceGuard::check(&proj, template, PartSource { part: P2, from }).unwrap();
    let Err(ReplaceError::Kit(asked)) = proj.replace_part(load) else {
        panic!("its own load asks");
    };
    assert_eq!(asked.prompt(), Prompt::KitUnsaved);
}

/// The kit edited while UPDATE's prompt was open: refused, as a Sound
/// edited then is.
#[test]
fn an_update_refuses_a_kit_edited_since_it_was_offered() {
    let (mut proj, _, slot) = shared();
    turn_cutoff(&mut proj, P1);
    assert_eq!(save_over(&mut proj, slot), PartSet::EMPTY.with(P2));
    let update = action(&proj, P2, PartActionKind::Revert(slot));
    proj.kit_mut(P2).set_tonal(Tonal::Off);
    let edited = *proj.kit(P2);
    assert_eq!(proj.apply_part_action(update), Err(ActionRefused::Gone));
    assert_eq!(*proj.kit(P2), edited);
}
