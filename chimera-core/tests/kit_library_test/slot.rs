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
