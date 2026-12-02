// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn boot_loads_the_last_project() {
    door();
    let mut s = MemStore::new(1);
    let (mut p, _) = full();
    put_project(&mut s, &mut p, 2);
    let mut b = boot_system(&mut s);
    let f = at(&mut s, 2);
    b.sync
        .write(&mut b.card, &mut s, &mut b.settings, f)
        .unwrap();

    let mut b = boot_system(&mut s);
    assert_eq!(b.settings.last_project, Some(id(2)));
    // A project stores only its TYPE's knobs: a load forgets the rest
    // (reverb TYPEs spec § A TYPE change loads that TYPE's knobs).
    use chimera_core::dsp::reverb::{KnobMemory, ReverbParams, ReverbType};
    let hall = ReverbParams::default().with_type(ReverbType::Hall, &KnobMemory::new());
    b.ui.rev_knobs_mut().store(&hall);
    assert!(b.ui.rev_knobs().recall(ReverbType::Hall).is_some());
    b.ui.boot_project(&mut b.card, &mut s, b.settings.last_project);
    assert_eq!(*b.ui.rev_knobs(), KnobMemory::new(), "the load clears it");
    same(&p, b.ui.project());
    assert_eq!(
        project_status(b.ui.project(), b.ui.template()),
        ProjectStatus::Saved
    );
    assert_eq!(b.ui.project().meta().file(), Some(at(&mut s, 2)));
    assert_eq!(b.ui.step_toast(0), ToastStep::Idle, "a load says nothing");
    assert_eq!(LOAD_LINK.epoch(), 0, "boot never bumps");

    // Bound to this card: SAVE lands here, and a swapped card refuses it.
    b.ui.project_mut().edit_fx().reverb.mix = 0.2;
    let f = b.ui.project().meta().file().unwrap();
    b.ui.save_project(
        &mut b.card,
        &mut s,
        &mut b.sync,
        &mut b.settings,
        save_to(b.ui.project(), f),
    );
    assert_eq!(
        b.ui.step_toast(0),
        show("SAVED: P2 DIFFERS FROM SLOT 04"),
        "full()'s edited Part"
    );
    s.swap(9);
    b.ui.project_mut().edit_fx().reverb.mix = 0.3;
    b.ui.save_project(
        &mut b.card,
        &mut s,
        &mut b.sync,
        &mut b.settings,
        save_to(b.ui.project(), f),
    );
    assert_eq!(b.ui.step_toast(0), show("CARD CHANGED: FULL"));
    assert_eq!(
        project_status(b.ui.project(), b.ui.template()),
        ProjectStatus::Modified
    );
    assert_eq!(
        last_on_card(&mut s),
        None,
        "nothing written to the new card"
    );
}

#[test]
fn boot_without_a_last_id_is_new_and_says_so() {
    door();
    let mut s = MemStore::new(1);
    let mut b = boot_system(&mut s);
    assert_eq!(b.settings.last_project, None);
    b.ui.project_mut().edit_fx().delay.mix = 0.8;
    b.ui.boot_project(&mut b.card, &mut s, None);
    assert_eq!(b.ui.step_toast(0), show("NEW PROJECT"));
    assert_eq!(
        b.ui.step_toast(Toast::ERROR_MS - 1),
        show("NEW PROJECT"),
        "an error's time"
    );
    assert_eq!(b.ui.step_toast(1), ToastStep::Ended);
    assert_eq!(
        project_status(b.ui.project(), b.ui.template()),
        ProjectStatus::Pristine
    );
    assert_eq!(b.ui.project().meta().file(), None);
}

/// No card: SYSTEM's defaults name no project, and the toast says why.
#[test]
fn boot_without_a_card_says_no_card() {
    door();
    let mut s = MemStore::new(1);
    s.eject();
    let mut b = boot_system(&mut s);
    assert_eq!(b.settings.last_project, None);
    b.ui.project_mut().edit_fx().delay.mix = 0.8;
    b.ui.boot_project(&mut b.card, &mut s, None);
    assert_eq!(b.ui.step_toast(0), show("NO CARD"));
    assert_eq!(
        project_status(b.ui.project(), b.ui.template()),
        ProjectStatus::Pristine
    );
    assert_eq!(b.card, Card::Absent);

    // A card that won't mount: its fault, not NEW PROJECT.
    let mut s = Timeout;
    let mut b = boot_system(&mut s);
    b.ui.boot_project(&mut b.card, &mut s, None);
    let want = ProjectNote::Card {
        err: StoreError::Timeout,
        subject: None,
    };
    assert_eq!(b.ui.step_toast(0), ToastStep::Show(want.line()));
}

/// A SYSTEM the card holds but this firmware can't read keeps the
/// defaults, and the boot says why instead of only NEW PROJECT (private #197).
#[test]
fn boot_with_an_unreadable_system_says_why() {
    door();
    let mut s = MemStore::new(1);
    let vol = s.mount().unwrap();
    s.make_dir(vol, Dir::Chimera).unwrap();
    s.write(vol, AbFile::SYSTEM.side(Side::A), &mut |w| {
        w.put(b"not a chimera file, not at all")
    })
    .unwrap();
    let mut card = Card::new();
    let (_, settings, note) = SystemSync::boot(&mut card, &mut s);
    assert_eq!(settings.last_project, None);
    let mut ui = Box::new(UiState::new());
    ui.boot_project(&mut card, &mut s, settings.last_project);
    ui.show_system_note(note);
    let want = ProjectNote::File {
        err: FileError::Truncated,
        subject: Subject::System,
    };
    assert_eq!(ui.step_toast(0), ToastStep::Show(want.line()));
    assert_eq!(want.line(), Line::new("FILE IS CUT SHORT: SYSTEM"));

    // A missing SYSTEM or no card: the project's own note stands.
    let mut s = MemStore::new(1);
    let mut card = Card::new();
    let (_, settings, note) = SystemSync::boot(&mut card, &mut s);
    let mut ui = Box::new(UiState::new());
    ui.boot_project(&mut card, &mut s, settings.last_project);
    ui.show_system_note(note);
    assert_eq!(ui.step_toast(0), show("NEW PROJECT"));
}

/// Each reason boot falls back to NEW: the note, and NEW whatever the
/// project held before.
#[test]
fn boot_reasons() {
    door();
    let (mut src, _) = full();
    let good = encode_project(&src);
    let mut bad = good.clone();
    bad[good.len() / 2] ^= 0x40;
    let corrupt = |s: &mut MemStore| {
        let v = s.mount().unwrap();
        s.make_dir(v, Dir::Chimera).unwrap();
        s.make_dir(v, Dir::Projects).unwrap();
        for side in [Side::A, Side::B] {
            s.write(v, project_file(id(3)).side(side), &mut |w| w.put(&bad))
                .unwrap();
        }
    };

    let check = |ui: &UiState, want: ProjectNote| {
        assert_eq!(project_crc(ui.project()), ui.template().get(), "{want:?}");
        assert_eq!(ui.project().meta().file(), None, "{want:?}");
        assert_eq!(LOAD_LINK.epoch(), 0, "{want:?}: no bump");
    };
    let dirty = |ui: &mut UiState| ui.project_mut().edit_fx().chorus.mode = 2;

    // No card.
    let mut s = MemStore::new(1);
    s.eject();
    let mut b = boot_system(&mut s);
    dirty(&mut b.ui);
    b.ui.boot_project(&mut b.card, &mut s, Some(id(3)));
    let want = ProjectNote::Card {
        err: StoreError::NoCard,
        subject: None,
    };
    assert_eq!(b.ui.step_toast(0), ToastStep::Show(want.line()));
    assert_eq!(want.line().as_str(), "NO CARD");
    check(&b.ui, want);

    // Missing.
    let mut s = MemStore::new(1);
    let mut b = boot_system(&mut s);
    dirty(&mut b.ui);
    b.ui.boot_project(&mut b.card, &mut s, Some(id(3)));
    let want = ProjectNote::Missing(Subject::File(id(3)));
    assert_eq!(b.ui.step_toast(0), ToastStep::Show(want.line()));
    assert_eq!(want.line().as_str(), "PROJECT NOT FOUND: P0000003");
    check(&b.ui, want);

    // Corrupt: pass 1 fails.
    let mut s = MemStore::new(1);
    corrupt(&mut s);
    let mut b = boot_system(&mut s);
    dirty(&mut b.ui);
    b.ui.boot_project(&mut b.card, &mut s, Some(id(3)));
    let want = ProjectNote::File {
        err: FileError::BadCrc,
        subject: Subject::File(id(3)),
    };
    assert_eq!(b.ui.step_toast(0), ToastStep::Show(want.line()));
    check(&b.ui, want);

    // Clobbered: pass 2 fails after writing the project.
    let mut mem = MemStore::new(1);
    put_project(&mut mem, &mut src, 3);
    let mut s = FlipOnSecondRead::new(mem, project_file(id(3)).side(Side::A));
    let mut b = boot_system(&mut s);
    b.ui.boot_project(&mut b.card, &mut s, Some(id(3)));
    assert_eq!(s.reads(), 2, "pass 2 ran");
    let want = ProjectNote::LoadFailed(Subject::File(id(3)));
    assert_eq!(b.ui.step_toast(0), ToastStep::Show(want.line()));
    check(&b.ui, want);
}
