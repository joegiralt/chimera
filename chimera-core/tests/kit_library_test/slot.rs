// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! A DRUM slot holds its kit (ADR 0391, private #1050).

use super::*;

/// private #1050, ADR 0391: a DRUM slot holds its kit. SAVE TO PROJ, a
/// load into another Part, RELOAD and a project's save and load carry
/// it, and a Part on it reads Clean.
#[test]
fn a_drum_slot_holds_its_kit() {
    use chimera_core::project::Origin;
    let (mut proj, template) = drum_project();
    edit_kit(&mut proj, P1);
    let kit = *proj.kit(P1);
    let new_slot = part_actions(&proj, P1)
        .iter()
        .find(|action| matches!(action.kind(), PartActionKind::NewSlot(_)))
        .unwrap();
    proj.apply_part_action(new_slot).unwrap();
    let Origin::Slot { slot, .. } = proj.part(P1).origin() else {
        panic!("saved to a slot");
    };
    assert_eq!(
        part_status(&proj, P1),
        PartStatus::Clean,
        "SAVE TO PROJ holds the kit"
    );

    // Into another Part: the slot's kit, Clean.
    let into_p2 = PartSource {
        part: P2,
        from: PartFrom::Slot(slot),
    };
    let confirmed = ReplaceGuard::check(&proj, template, into_p2).expect("P2 has nothing to lose");
    proj.replace_part(confirmed).unwrap();
    assert_eq!(*proj.kit(P2), kit, "the slot's kit lands on another Part");
    assert_eq!(
        part_status(&proj, P2),
        PartStatus::Clean,
        "that Part reads Clean"
    );

    // RELOAD over a kit edit asks first, then brings the slot's kit back.
    proj.kit_mut(P1).set_tonal(Tonal::Off);
    assert_eq!(
        part_status(&proj, P1),
        PartStatus::Edited(Edits::Kit),
        "a kit edit reads Edited"
    );
    let reload = PartSource {
        part: P1,
        from: PartFrom::Slot(slot),
    };
    let notice = ReplaceGuard::check(&proj, template, reload).unwrap_err();
    assert_eq!(
        notice.prompt(),
        Prompt::SavePartFirst,
        "RELOAD over an unsaved kit asks first"
    );
    let confirmed = notice.into_pending().anyway(&proj);
    proj.replace_part(confirmed).unwrap();
    assert_eq!(*proj.kit(P1), kit, "RELOAD brings the slot's kit back");
    assert_eq!(
        part_status(&proj, P1),
        PartStatus::Clean,
        "and the Part reads Clean"
    );

    // A project's save and load: the slot keeps its kit, its Parts Clean.
    let mut st = card();
    let mut card = Card::new();
    let note = save_at(&mut card, &mut st, &mut proj, 1);
    assert!(matches!(note, ProjectNote::Saved(_)), "{note:?}");
    let (mut loaded, tq) = Project::boxed();
    let mut found = None;
    let listed = list_projects(&mut card, &mut st, &mut |entry| found = Some(entry));
    assert!(listed.note.is_none(), "{:?}", listed.note);
    let entry = found.unwrap();
    let from = ProjectSource::File {
        id: entry.id,
        vol: entry.vol,
    };
    let confirmed = ReplaceGuard::check(&loaded, tq, from).unwrap();
    let out = load_project(&mut card, &mut st, &mut loaded, confirmed, &LoadLink::new());
    assert!(out.note.is_none(), "{:?}", out.note);
    for part in [P1, P2] {
        assert_eq!(*loaded.kit(part), kit, "{part:?}");
        assert_eq!(part_status(&loaded, part), PartStatus::Clean, "{part:?}");
    }
    // And the loaded slot's RELOAD lands it.
    loaded.kit_mut(P2).set_tonal(Tonal::Off);
    let reload = PartSource {
        part: P2,
        from: PartFrom::Slot(slot),
    };
    let confirmed = ReplaceGuard::check(&loaded, tq, reload)
        .unwrap_err()
        .into_pending()
        .anyway(&loaded);
    loaded.replace_part(confirmed).unwrap();
    assert_eq!(
        *loaded.kit(P2),
        kit,
        "a loaded project's slot still lands its kit"
    );
}

/// ADR 0391: an entry with no kit (a 0.4 project's) leaves the Part's,
/// and another engine's entry never holds one.
#[test]
fn a_slot_with_no_kit_leaves_the_parts() {
    use chimera_core::project::{Origin, SlotId};
    let (mut proj, template) = drum_project();
    let bare = SlotId::ALL[20];
    proj.pool_store(bare, &Sound::init(EngineType::Drum))
        .unwrap();
    edit_kit(&mut proj, P1);
    let kit = *proj.kit(P1);
    let src = PartSource {
        part: P1,
        from: PartFrom::Slot(bare),
    };
    let confirmed = match ReplaceGuard::check(&proj, template, src) {
        Ok(confirmed) => confirmed,
        Err(notice) => notice.into_pending().anyway(&proj),
    };
    proj.replace_part(confirmed).unwrap();
    assert_eq!(*proj.kit(P1), kit, "a slot with no kit leaves the Part's");
    // Read as kit-edited until saved: the slot holds no kit.
    assert_eq!(
        part_status(&proj, P1),
        PartStatus::Edited(Edits::Kit),
        "a 0.4 slot's Part reads kit-edited"
    );

    for engine in OTHERS {
        init(&mut proj, template, P2, engine);
        edit_kit(&mut proj, P2);
        let new_slot = part_actions(&proj, P2)
            .iter()
            .find(|action| matches!(action.kind(), PartActionKind::NewSlot(_)))
            .unwrap();
        proj.apply_part_action(new_slot).unwrap();
        let Origin::Slot { slot, .. } = proj.part(P2).origin() else {
            panic!("saved to a slot");
        };
        // As a Sound stored with no Part (no kit) is written.
        let alone = SlotId::ALL[21];
        let sound = proj.part(P2).sound.clone();
        proj.pool_store(alone, &sound).unwrap();
        let pool = proj.pool();
        assert_eq!(
            pool.get(slot).unwrap().bytes(),
            pool.get(alone).unwrap().bytes(),
            "{engine:?}: the Sound's alone"
        );
    }
}

/// A DRUM Part's edited kit saved into a new slot: the slot.
pub(super) fn saved_to_a_slot(proj: &mut Project, part: PartId) -> chimera_core::project::SlotId {
    use chimera_core::project::Origin;
    let new_slot = part_actions(proj, part)
        .iter()
        .find(|action| matches!(action.kind(), PartActionKind::NewSlot(_)))
        .unwrap();
    proj.apply_part_action(new_slot).unwrap();
    let Origin::Slot { slot, .. } = proj.part(part).origin() else {
        panic!("saved to a slot");
    };
    slot
}

/// Part `part` loads `slot`, whatever the guard asks.
pub(super) fn load_slot(
    proj: &mut Project,
    template: TemplateCrc,
    part: PartId,
    slot: chimera_core::project::SlotId,
) {
    let src = PartSource {
        part,
        from: PartFrom::Slot(slot),
    };
    let confirmed = match ReplaceGuard::check(proj, template, src) {
        Ok(confirmed) => confirmed,
        Err(notice) => notice.into_pending().anyway(proj),
    };
    proj.replace_part(confirmed).unwrap();
}

/// ADR 0391 decision 1: a library load's slot holds the file's kit too.
/// Another Part's load of that slot and RELOAD bring it, and after a
/// project's save and load the Parts on it read Clean.
#[test]
fn a_library_loads_slot_holds_the_files_kit() {
    use chimera_core::project::Origin;
    let p3 = PartId::ALL[2];
    let (mut saver, _) = drum_project();
    edit_kit(&mut saver, P1);
    let kit = *saver.kit(P1);
    let mut st = card();
    let file = save_part(&mut st, &mut saver, P1);

    let (mut proj, template) = drum_project();
    load(&mut st, &mut proj, template, P2, file);
    assert_eq!(*proj.kit(P2), kit, "the file's kit lands");
    let Origin::Slot { slot, .. } = proj.part(P2).origin() else {
        panic!("a library load fills a slot");
    };
    load_slot(&mut proj, template, p3, slot);
    assert_eq!(*proj.kit(p3), kit, "the library load's slot holds the kit");

    proj.kit_mut(P2).set_tonal(Tonal::Off);
    load_slot(&mut proj, template, P2, slot);
    assert_eq!(*proj.kit(P2), kit, "RELOAD brings the file's kit back");

    let mut card_state = Card::new();
    let note = save_at(&mut card_state, &mut st, &mut proj, 1);
    assert!(matches!(note, ProjectNote::Saved(_)), "{note:?}");
    let (mut loaded, loaded_template) = Project::boxed();
    let mut found = None;
    let listed = list_projects(&mut card_state, &mut st, &mut |entry| found = Some(entry));
    assert!(listed.note.is_none(), "{:?}", listed.note);
    let entry = found.unwrap();
    let from = ProjectSource::File {
        id: entry.id,
        vol: entry.vol,
    };
    let confirmed = ReplaceGuard::check(&loaded, loaded_template, from).unwrap();
    let out = load_project(
        &mut card_state,
        &mut st,
        &mut loaded,
        confirmed,
        &LoadLink::new(),
    );
    assert!(out.note.is_none(), "{:?}", out.note);
    for part in [P2, p3] {
        assert_eq!(*loaded.kit(part), kit, "{part:?}");
        assert_eq!(part_status(&loaded, part), PartStatus::Clean, "{part:?}");
    }
}

/// A library load dedupes onto a slot only when its Sound and its kit
/// both match: the same file again shares the slot, while a slot holding
/// the Sound with another kit doesn't take the file's.
#[test]
fn a_library_load_dedupes_on_the_sound_and_its_kit() {
    use chimera_core::project::Origin;
    let (mut saver, _) = drum_project();
    edit_kit(&mut saver, P1);
    let kit = *saver.kit(P1);
    let mut st = card();
    let file = save_part(&mut st, &mut saver, P1);

    let (mut proj, template) = drum_project();
    load(&mut st, &mut proj, template, P1, file);
    let Origin::Slot { slot, .. } = proj.part(P1).origin() else {
        panic!("a library load fills a slot");
    };
    let reading = read(&mut st, &mut proj, template, P2, file).unwrap();
    let adopted = proj.adopt(reading, None).unwrap();
    assert!(adopted.deduped, "the same Sound and kit share the slot");
    assert_eq!(adopted.slot, slot);
    assert_eq!(*proj.kit(P2), kit);

    // The file's Sound in a slot with no kit: not the file's slot.
    let (mut other, other_template) = drum_project();
    let mut snd = Sound::clone(&saver.part(P1).sound);
    snd.name = SoundName::new("KITTEST").unwrap();
    let bare = other.pool().first_free().unwrap();
    other.pool_store(bare, &snd).unwrap();
    let reading = read(&mut st, &mut other, other_template, P2, file).unwrap();
    let adopted = other.adopt(reading, None).unwrap();
    assert!(!adopted.deduped, "a slot without the file's kit is another");
    assert_eq!(*other.kit(P2), kit, "the file's kit lands");
}

/// P2 an ALGO Part keeping an edited kit from DRUM, in no file and not the
/// slot's: the load of the DRUM slot it returns, and that slot's kit.
fn out_of_play() -> (Box<Project>, TemplateCrc, PartSource, Kit) {
    let (mut proj, template) = drum_project();
    edit_kit(&mut proj, P1);
    let slot = saved_to_a_slot(&mut proj, P1);
    let kit = *proj.kit(P1);
    init(&mut proj, template, P2, EngineType::Drum);
    edit_kit(&mut proj, P2);
    proj.kit_mut(P2).set_tonal(Tonal::Off);
    init(&mut proj, template, P2, EngineType::Algo);
    let src = PartSource {
        part: P2,
        from: PartFrom::Slot(slot),
    };
    (proj, template, src, kit)
}

/// Never SAVE PART FIRST: an ALGO slot can't hold the kit, so it would
/// ask again for ever. The load asks the kit's own question instead, and
/// touches nothing until it is answered (ADR 0402).
#[test]
fn a_slot_load_asks_about_a_kit_out_of_play() {
    let (mut proj, template, src, slot_kit) = out_of_play();
    let kept = *proj.kit(P2);
    let sound = ReplaceGuard::check(&proj, template, src).expect("no SAVE PART FIRST");
    let Err(ReplaceError::Kit(asked)) = proj.replace_part(sound) else {
        panic!("the kit's question");
    };
    assert_eq!(asked.prompt(), Prompt::KitUnsaved);
    assert_eq!(proj.part(P2).sound.engine(), EngineType::Algo, "no load");
    assert_eq!(*proj.kit(P2), kept, "no kit lost");
    // REPLACE: the slot's Sound and its kit.
    let confirmed = asked.into_pending().anyway(&proj);
    proj.replace_kit(confirmed).unwrap();
    assert_eq!(proj.part(P2).sound.engine(), EngineType::Drum);
    assert_eq!(*proj.kit(P2), slot_kit);
    assert_eq!(part_status(&proj, P2), PartStatus::Clean);
}

/// The Sound edited while the kit's question was open: REPLACE answered
/// about the kit alone, so it is refused.
#[test]
fn a_sound_edited_under_the_kits_question_refuses_the_load() {
    let (mut proj, template, src, _) = out_of_play();
    let sound = ReplaceGuard::check(&proj, template, src).expect("no SAVE PART FIRST");
    let Err(ReplaceError::Kit(asked)) = proj.replace_part(sound) else {
        panic!("the kit's question");
    };
    proj.edit_part(P2).sound.params.filter.cutoff *= 0.5;
    let confirmed = asked.into_pending().anyway(&proj);
    assert_eq!(proj.replace_kit(confirmed), Err(ReplaceError::Changed));
    assert_eq!(proj.part(P2).sound.engine(), EngineType::Algo);
}

/// A slot with no kit leaves the Part's, so it asks nothing.
#[test]
fn a_slot_with_no_kit_asks_nothing_about_one_out_of_play() {
    let (mut proj, template, src, _) = out_of_play();
    let kept = *proj.kit(P2);
    let bare = chimera_core::project::SlotId::ALL[20];
    proj.pool_store(bare, &Sound::init(EngineType::Drum))
        .unwrap();
    let from = PartFrom::Slot(bare);
    let confirmed = ReplaceGuard::check(&proj, template, PartSource { from, ..src }).unwrap();
    proj.replace_part(confirmed).unwrap();
    assert_eq!(*proj.kit(P2), kept);
}

/// The slot's first `Kit` record in `proj`'s project file, changed by
/// `edit` (slots come before Parts).
fn with_slot_kit(proj: &Project, edit: impl FnOnce(&mut Vec<u8>, usize, usize)) -> Vec<u8> {
    let mut bytes = common::codec_util::encode_project(proj);
    let offsets = record_offsets(&bytes);
    let at = offsets
        .iter()
        .position(|&offset| {
            u16::from_le_bytes([bytes[offset], bytes[offset + 1]]) == RecordTag::Kit.code()
        })
        .unwrap();
    edit(&mut bytes, offsets[at], offsets[at + 1]);
    fix_crc(&mut bytes);
    bytes
}

/// A project `Slot` holding a kit in part (its `KitSound`s, no `Kit`) is
/// refused by the first pass, before anything moves, not mid-load.
#[test]
fn a_slots_kit_in_part_is_refused_before_the_load() {
    let (mut proj, _) = drum_project();
    edit_kit(&mut proj, P1);
    saved_to_a_slot(&mut proj, P1);
    let bytes = with_slot_kit(&proj, |bytes, from, to| {
        bytes.drain(from..to);
    });
    let (mut target, _) = Project::boxed();
    assert_eq!(
        common::codec_util::project_pass(&mut target, &bytes, false),
        Err(FileError::Corrupt),
        "the first pass refuses a slot's kit in part"
    );
}

/// A slot's kit value this firmware reads as another makes the load lossy
/// (ADR 0312), as a Part's does.
#[test]
fn a_slots_kit_read_as_another_is_lossy() {
    let (mut proj, _) = drum_project();
    edit_kit(&mut proj, P1);
    saved_to_a_slot(&mut proj, P1);
    let bytes = with_slot_kit(&proj, |bytes, from, to| {
        bytes[from + 4..to].fill(0);
    });
    let (mut target, _) = Project::boxed();
    let lossy = common::codec_util::decode_project_lossy(&bytes, &mut target).unwrap();
    assert!(lossy, "an all-zero kit is not what a save writes");
}

/// ADR 0391: an entry's CRC is its Sound's, never its kit's, so a Part
/// on a DRUM slot another Part saved over reads Stale, as any slot's.
#[test]
fn a_save_over_a_drum_slot_stales_its_other_part() {
    let (mut proj, template) = drum_project();
    edit_kit(&mut proj, P1);
    let slot = saved_to_a_slot(&mut proj, P1);
    load_slot(&mut proj, template, P2, slot);
    let was = proj.part(P1).sound.params.filter.cutoff;
    proj.edit_part(P1).sound.params.filter.cutoff = was * 0.5;
    let over = part_actions(&proj, P1)
        .iter()
        .find(|action| action.kind() == PartActionKind::OverSlot(slot))
        .unwrap();
    proj.apply_part_action(over).unwrap();
    assert_eq!(
        sound_status(proj.part(P2), proj.pool()),
        SoundStatus::Stale(slot),
        "the other Part on the slot"
    );
}

/// ADR 0391 point 6: a kit-only edit saves over its slot, as a Sound edit
/// does, and the other Part whose kit was the slot's is told.
#[test]
fn a_kit_only_edit_saves_over_its_slot_and_tells_the_others() {
    let (mut proj, template) = drum_project();
    edit_kit(&mut proj, P1);
    let slot = saved_to_a_slot(&mut proj, P1);
    load_slot(&mut proj, template, P2, slot);
    proj.kit_mut(P1).set_tonal(Tonal::Off);
    assert_eq!(part_status(&proj, P1), PartStatus::Edited(Edits::Kit));
    let over = part_actions(&proj, P1)
        .iter()
        .find(|action| action.kind() == PartActionKind::OverSlot(slot))
        .expect("SAVE over the slot is offered");
    let told = proj.apply_part_action(over).unwrap();
    assert_eq!(part_status(&proj, P1), PartStatus::Clean, "saved");
    assert!(told.contains(P2), "the other Part on the slot is told");
}
