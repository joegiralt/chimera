// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// A DRUM Sound's library file beside the rig, and Part 1 on INIT DRUM
/// with one pad off its default.
fn kit_rig() -> Rig {
    use chimera_core::dsp::drum::types::{Machine, PadId};
    let mut r = Rig::new();
    let mut s = Sound::init(EngineType::Drum);
    s.name = SoundName::new("A KIT").unwrap();
    r.library_with(&s);
    screen::load_init(&mut r.ui, EngineType::Drum);
    r.ui.project_mut()
        .kit_mut(P1)
        .pad_mut(PadId::ALL[0])
        .set_machine(Machine::PlainSine.into());
    r
}

/// Whether the open prompt is the kit's question (`None`: no prompt).
fn kit_asked(r: &Rig) -> Option<bool> {
    let (_, why) = r.ui.prompt_words_for_test()?;
    Some(why.as_str() == "KIT NOT IN LIBRARY")
}

/// I-a (private #949): a kit-only edit under a DRUM library load asks about the
/// kit, REPLACE or CANCEL: no SAVE PART FIRST (the library's kit guard,
/// ADR 0305), so no slot is saved however it is answered.
#[test]
fn a_kit_only_edit_asks_about_the_kit_not_the_sound() {
    use chimera_core::dsp::drum::types::Kit;
    let mut r = kit_rig();
    let slots = r.ui.project().pool().sound_count();
    r.start_load();
    // The library's one prompt state, its reason the kit.
    assert_eq!(r.ui.prompt_kind_for_test(), Some(AskKind::LoadLibrary));
    let (q, why) = r.ui.prompt_words_for_test().unwrap();
    assert_eq!(
        (q.as_str(), why.as_str()),
        ("LOAD INTO P1?", "KIT NOT IN LIBRARY")
    );
    // It opens on CANCEL: a reflex EDIT loses nothing.
    let kit = *r.ui.project().kit(P1);
    tap(&mut r.ui, ButtonId::Edit);
    assert!(!r.ui.prompt_open() && !r.ui.card_pending());
    assert_eq!(*r.ui.project().kit(P1), kit);
    assert_eq!(r.ui.project().pool().sound_count(), slots);
    // Asked again, REPLACE: the one load's slot, the file's kit.
    r.press(ButtonId::Edit);
    assert_eq!(kit_asked(&r), Some(true));
    r.turn(EncoderId::A, -1);
    tap(&mut r.ui, ButtonId::Edit);
    r.work();
    assert!(r.toast().starts_with("LOADED TO SLOT "));
    assert_eq!(*r.ui.project().kit(P1), Kit::DEFAULT);
    assert_eq!(r.ui.project().pool().sound_count(), slots + 1);
}

/// The Sound edited too: SAVE PART FIRST saves the Sound and its kit to a
/// slot (ADR 0391), so the kit has nothing to lose and no kit question
/// follows: the load goes ahead.
#[test]
fn save_part_first_keeps_the_kit_and_loads() {
    use chimera_core::dsp::drum::types::Kit;
    let mut r = kit_rig();
    r.edit_part();
    let slots = r.ui.project().pool().sound_count();
    r.start_load();
    assert_eq!(kit_asked(&r), Some(false));
    // SAVE PART FIRST is the pill it opens on.
    tap(&mut r.ui, ButtonId::Edit);
    assert_eq!(r.ui.project().pool().sound_count(), slots + 1);
    assert_eq!(kit_asked(&r), None, "the slot holds the kit: no question");
    r.work();
    assert!(r.toast().starts_with("LOADED TO SLOT "));
    assert_eq!(*r.ui.project().kit(P1), Kit::DEFAULT);
    assert_eq!(r.ui.project().pool().sound_count(), slots + 2);
}

/// SAVE PART FIRST over a slot P2 plays: the Stale Parts' question comes
/// once the load ends. Private #1060 dropped it with a kit question asked
/// between the save and the load; since the slot holds the kit (ADR 0391)
/// none is asked there, and a kit-only edit's question has no SAVE PART
/// FIRST before it, so no path drops a waiting Stale Parts' question now.
#[test]
fn save_part_first_asks_about_stale_parts_after_its_load() {
    use chimera_core::dsp::drum::types::{Machine, PadId};
    use chimera_core::project::{PartFrom, PartSource, ReplaceGuard};
    let mut r = kit_rig();
    let mut sound = Sound::init(EngineType::Drum);
    sound.name = SoundName::new("SHARED").unwrap();
    let slot = r.ui.project().pool().first_free().unwrap();
    let template = r.ui.template();
    let project = r.ui.project_mut();
    project.pool_store(slot, &sound).unwrap();
    for part in [P1, PartId::ALL[1]] {
        let src = PartSource {
            part,
            from: PartFrom::Slot(slot),
        };
        let checked = match ReplaceGuard::check(project, template, src) {
            Ok(checked) => checked,
            Err(needs) => needs.into_pending().anyway(project),
        };
        project.replace_part(checked).unwrap();
    }
    project
        .kit_mut(P1)
        .pad_mut(PadId::ALL[0])
        .set_machine(Machine::PlainSine.into());
    r.edit_part();
    r.start_load();
    // SAVE PART FIRST is the pill it opens on.
    tap(&mut r.ui, ButtonId::Edit);
    assert_eq!(kit_asked(&r), None, "the slot holds the kit: no question");
    r.work();
    assert!(r.toast().starts_with("LOADED TO SLOT "));
    assert_eq!(
        r.ui.prompt_kind_for_test(),
        Some(AskKind::UpdateStale),
        "P2's slot moved on: asked once the load ended"
    );
}
