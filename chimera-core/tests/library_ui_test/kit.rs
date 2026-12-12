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

/// SAVE PART FIRST over a slot P2 plays, on a DRUM Part: the slot keeps the
/// kit too (ADR 0391), so no kit question follows, and the Stale Parts'
/// question comes once the load ends.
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

/// An ALGO Part keeping an edited kit from DRUM, its Sound edited, on a
/// slot P2 plays: a DRUM library load asks SAVE PART FIRST, whose save
/// (an ALGO slot) can't keep the kit, then the kit's question. That one
/// dropped by a Part key takes the Stale Parts' question with it, and it
/// never pops after a later load (private #1060).
#[test]
fn a_dropped_kit_question_drops_the_stale_parts_question() {
    use chimera_core::project::{PartFrom, PartSource, ReplaceGuard};
    let mut rig = kit_rig();
    let mut sound = Sound::init(EngineType::Algo);
    sound.name = SoundName::new("SHARED").unwrap();
    let slot = rig.ui.project().pool().first_free().unwrap();
    let template = rig.ui.template();
    let project = rig.ui.project_mut();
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
    rig.edit_part();
    rig.start_load();
    // SAVE PART FIRST is the pill it opens on.
    tap(&mut rig.ui, ButtonId::Edit);
    assert_eq!(kit_asked(&rig), Some(true), "the kit asks after the save");
    rig.press(ButtonId::B2);
    assert!(!rig.ui.prompt_open(), "dropped");
    rig.work();
    // A later load, its questions answered REPLACE.
    rig.start_load();
    for _ in 0..2 {
        match kit_asked(&rig) {
            None => break,
            Some(true) => rig.turn(EncoderId::A, -1),
            Some(false) => rig.turn(EncoderId::A, 1),
        }
        tap(&mut rig.ui, ButtonId::Edit);
    }
    rig.work();
    assert!(rig.toast().starts_with("LOADED TO SLOT "));
    assert_ne!(
        rig.ui.prompt_kind_for_test(),
        Some(AskKind::UpdateStale),
        "the dropped Stale Parts' question never pops"
    );
}

/// P1 an ALGO Part keeping an edited kit from DRUM, `edited` or not, on a
/// slot P2 plays too; the browser open on P1, and a DRUM slot to load,
/// whose kit is its own.
fn slot_rig(edited: bool) -> (Rig, chimera_core::project::PartSource) {
    use chimera_core::dsp::drum::types::{Machine, PadId};
    use chimera_core::project::test_support::save_part_to;
    use chimera_core::project::{PartFrom, PartSource, ReplaceGuard};
    let mut rig = kit_rig();
    let template = rig.ui.template();
    let project = rig.ui.project_mut();
    let drum = project.pool().first_free().unwrap();
    save_part_to(project, P1, drum);
    project
        .kit_mut(P1)
        .pad_mut(PadId::ALL[1])
        .set_machine(Machine::PlainNoise.into());
    let mut sound = Sound::init(EngineType::Algo);
    sound.name = SoundName::new("SHARED").unwrap();
    let shared = project.pool().first_free().unwrap();
    project.pool_store(shared, &sound).unwrap();
    for part in [P1, PartId::ALL[1]] {
        let src = PartSource {
            part,
            from: PartFrom::Slot(shared),
        };
        let checked = match ReplaceGuard::check(project, template, src) {
            Ok(checked) => checked,
            Err(needs) => needs.into_pending().anyway(project),
        };
        project.replace_part(checked).unwrap();
    }
    if edited {
        rig.edit_part();
    }
    let src = PartSource {
        part: P1,
        from: PartFrom::Slot(drum),
    };
    (rig, src)
}

/// A slot load over a kit kept out of play asks the library's kit
/// question (ADR 0402): CANCEL loads nothing, REPLACE lands the slot's.
#[test]
fn a_slot_load_over_a_kit_out_of_play_asks_about_it() {
    let (mut rig, src) = slot_rig(false);
    let kept = *rig.ui.project().kit(P1);
    rig.ui.load_for_test(src);
    let (question, why) = rig.ui.prompt_words_for_test().unwrap();
    assert_eq!(
        (question.as_str(), why.as_str()),
        ("LOAD INTO P1?", "KIT NOT IN LIBRARY")
    );
    // It opens on CANCEL.
    tap(&mut rig.ui, ButtonId::Edit);
    assert!(!rig.ui.prompt_open());
    let project = rig.ui.project();
    assert_eq!(project.part(P1).sound.engine(), EngineType::Algo);
    assert_eq!(*project.kit(P1), kept);
    rig.ui.load_for_test(src);
    rig.turn(EncoderId::A, -1);
    tap(&mut rig.ui, ButtonId::Edit);
    assert!(!rig.ui.prompt_open());
    let project = rig.ui.project();
    assert_eq!(project.part(P1).sound.engine(), EngineType::Drum);
    assert_ne!(*project.kit(P1), kept, "the slot's kit");
}

/// The Sound edited too: SAVE PART FIRST saves it, then the kit's question
/// (once: no loop), and the Stale Parts' after that, whichever its answer.
/// REPLACE under the first asks the kit's too.
#[test]
fn a_slot_load_asks_about_the_sound_then_the_kit() {
    for replace in [false, true] {
        let (mut rig, src) = slot_rig(true);
        rig.ui.load_for_test(src);
        assert_eq!(kit_asked(&rig), Some(false), "the Sound's first");
        // SAVE PART FIRST is the pill it opens on.
        tap(&mut rig.ui, ButtonId::Edit);
        assert_eq!(kit_asked(&rig), Some(true), "then the kit's");
        if replace {
            rig.turn(EncoderId::A, -1);
        }
        tap(&mut rig.ui, ButtonId::Edit);
        assert_eq!(
            rig.ui.prompt_kind_for_test(),
            Some(AskKind::UpdateStale),
            "P2's slot moved on"
        );
        let want = if replace {
            EngineType::Drum
        } else {
            EngineType::Algo
        };
        assert_eq!(rig.ui.project().part(P1).sound.engine(), want);
    }
    let (mut rig, src) = slot_rig(true);
    rig.ui.load_for_test(src);
    rig.turn(EncoderId::A, 1);
    tap(&mut rig.ui, ButtonId::Edit);
    assert_eq!(kit_asked(&rig), Some(true), "REPLACE, then the kit's");
}

/// P1, P2 and P3 on one DRUM slot, its kit theirs, P1's Sound edited and
/// `own` with a kit edit of its own; P1 saves over the slot by
/// SAVE PART FIRST, under a load of INIT ALGO.
fn saved_over_shared(own: &[PartId]) -> Rig {
    use chimera_core::dsp::drum::types::{Machine, PadId};
    use chimera_core::project::test_support::save_part_to;
    use chimera_core::project::{PartFrom, PartSource, ReplaceGuard};
    let mut rig = kit_rig();
    let template = rig.ui.template();
    let project = rig.ui.project_mut();
    let slot = project.pool().first_free().unwrap();
    save_part_to(project, P1, slot);
    for part in [PartId::ALL[1], PartId::ALL[2]] {
        let from = PartFrom::Slot(slot);
        let checked = ReplaceGuard::check(project, template, PartSource { part, from });
        project.replace_part(checked.unwrap()).unwrap();
    }
    for &part in own {
        project
            .kit_mut(part)
            .pad_mut(PadId::ALL[1])
            .set_machine(Machine::PlainNoise.into());
    }
    rig.edit_part();
    rig.ui.load_for_test(PartSource {
        part: P1,
        from: PartFrom::Init(EngineType::Algo),
    });
    assert_eq!(
        rig.ui.prompt_kind_for_test(),
        Some(AskKind::ReplacePart),
        "SAVE PART FIRST"
    );
    tap(&mut rig.ui, ButtonId::Edit);
    assert_eq!(
        rig.ui.project().part(P1).sound.engine(),
        EngineType::Algo,
        "saved, then loaded"
    );
    rig
}

/// UPDATE is offered to P3 alone: P2's own kit edit would go (ADR 0402).
#[test]
fn update_leaves_out_a_part_with_its_own_kit_edit() {
    let mut rig = saved_over_shared(&[PartId::ALL[1]]);
    let kept = *rig.ui.project().kit(PartId::ALL[1]);
    assert_eq!(
        rig.ui.prompt_kind_for_test(),
        Some(AskKind::UpdateStale),
        "P3 is offered"
    );
    let (question, why) = rig.ui.prompt_words_for_test().unwrap();
    let words = format!("{} {}", question.as_str(), why.as_str());
    assert!(words.contains("P3") && !words.contains("P2"), "{words}");
    tap(&mut rig.ui, ButtonId::Edit);
    assert_eq!(
        *rig.ui.project().kit(PartId::ALL[1]),
        kept,
        "P2 keeps its own"
    );
}

#[test]
fn update_does_not_open_with_no_part_to_update() {
    let rig = saved_over_shared(&[PartId::ALL[1], PartId::ALL[2]]);
    assert!(!rig.ui.prompt_open(), "nothing it may update");
}
