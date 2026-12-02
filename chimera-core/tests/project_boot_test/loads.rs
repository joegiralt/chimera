// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn load_writes_the_last_project() {
    door();
    let mut s = MemStore::new(1);
    let (mut p, _) = full();
    put_project(&mut s, &mut p, 5);
    let (mut other, _) = full();
    put_project(&mut s, &mut other, 6);
    let link = LoadLink::new();
    let mut b = boot_system(&mut s);

    let go = file_go(&b.ui, at(&mut s, 5));
    let swap = b.ui.load_project(
        &mut b.card,
        &mut s,
        &mut b.sync,
        &mut b.settings,
        go,
        &link,
        settle,
    );
    assert!(swap.is_some());
    same(&p, b.ui.project());
    assert_eq!(b.ui.step_toast(0), ToastStep::Idle, "a load says nothing");
    assert_eq!(b.settings.last_project, Some(id(5)));
    assert_eq!(last_on_card(&mut s), Some(id(5)));

    // + NEW leaves it.
    let go = ReplaceGuard::check(b.ui.project(), b.ui.template(), ProjectSource::New)
        .expect("Saved never asks");
    let swap = b.ui.load_project(
        &mut b.card,
        &mut s,
        &mut b.sync,
        &mut b.settings,
        go,
        &link,
        settle,
    );
    assert!(swap.is_some());
    assert_eq!(
        project_status(b.ui.project(), b.ui.template()),
        ProjectStatus::Pristine
    );
    assert_eq!(
        (b.settings.last_project, last_on_card(&mut s)),
        (Some(id(5)), Some(id(5)))
    );

    // So does a fallback to NEW.
    let go = file_go(&b.ui, at(&mut s, 6));
    let mut s = FlipOnSecondRead::new(s, project_file(id(6)).side(Side::A));
    let swap = b.ui.load_project(
        &mut b.card,
        &mut s,
        &mut b.sync,
        &mut b.settings,
        go,
        &link,
        settle,
    );
    assert!(swap.is_some(), "a failed pass 2 still swaps");
    assert_eq!(b.ui.step_toast(0), show("LOAD FAILED: P0000006"));
    assert_eq!(b.ui.project().meta().file(), None);
    assert_eq!(
        (b.settings.last_project, last_on_card(&mut s.inner)),
        (Some(id(5)), Some(id(5)))
    );

    // A pass 1 failure swaps nothing and leaves it.
    let mut s = s.inner;
    let go = file_go(&b.ui, at(&mut s, 7));
    let swap = b.ui.load_project(
        &mut b.card,
        &mut s,
        &mut b.sync,
        &mut b.settings,
        go,
        &link,
        settle,
    );
    assert!(swap.is_none());
    assert_eq!(b.ui.step_toast(0), show("PROJECT NOT FOUND: P0000007"));
    assert_eq!(last_on_card(&mut s), Some(id(5)));
}

/// ADR 0046: from the bump to the publish the audio holds the note
/// queues, so a load's SYSTEM write waits until the shell has published.
#[test]
fn a_load_publishes_before_its_system_write() {
    door();
    let mut mem = MemStore::new(1);
    let (mut p, _) = full();
    put_project(&mut mem, &mut p, 5);
    let mut b = boot_system(&mut mem);
    let writes = std::rc::Rc::new(std::cell::Cell::new(0));
    let mut s = CountWrites {
        inner: mem,
        writes: writes.clone(),
    };
    let link = LoadLink::new();
    let go = file_go(&b.ui, at(&mut s, 5));
    let at_publish = b.ui.load_project(
        &mut b.card,
        &mut s,
        &mut b.sync,
        &mut b.settings,
        go,
        &link,
        |swap, _| {
            let _ = swap.settle(&link, || false);
            writes.get()
        },
    );
    assert_eq!(
        at_publish,
        Some(0),
        "no card write between bump and publish"
    );
    assert!(writes.get() > 0, "SYSTEM written after the publish");
    assert_eq!(last_on_card(&mut s), Some(id(5)));
}

#[test]
fn replaced_ui_snaps() {
    door();
    let mut s = MemStore::new(1);
    let (mut p, _) = modal_project();
    put_project(&mut s, &mut p, 5);
    let mut b = boot_system(&mut s);
    b.ui.update(UiTick::for_test());
    let before = shown(&b.ui);
    assert_ne!(
        b.ui.project().part(b.ui.active_part).sound.engine(),
        EngineType::Modal
    );

    let go = file_go(&b.ui, at(&mut s, 5));
    let swap = b.ui.load_project(
        &mut b.card,
        &mut s,
        &mut b.sync,
        &mut b.settings,
        go,
        &LoadLink::new(),
        settle,
    );
    assert!(swap.is_some());
    assert_eq!(
        b.ui.project().part(b.ui.active_part).sound.engine(),
        EngineType::Modal,
        "the active Part's engine"
    );
    let now = shown(&b.ui);
    // Settled: as many frames as any lerp takes.
    for _ in 0..500 {
        b.ui.update(UiTick::for_test());
    }
    let settled = shown(&b.ui);
    assert_ne!(before, settled, "the page shows other values");
    for i in 0..6 {
        assert!(
            (now[i] - settled[i]).abs() < 1e-4,
            "slot {i}: {} then {}",
            now[i],
            settled[i]
        );
    }
}
