// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Boot on the loaded project's own Part: its engine, page and values.
#[test]
fn boot_shows_the_loaded_part() {
    door();
    let mut s = MemStore::new(1);
    let (mut p, _) = modal_project();
    put_project(&mut s, &mut p, 4);
    let mut b = boot_system(&mut s);
    let f = at(&mut s, 4);
    b.sync
        .write(&mut b.card, &mut s, &mut b.settings, f)
        .unwrap();
    let mut b = boot_system(&mut s);
    b.ui.boot_project(&mut b.card, &mut s, b.settings.last_project);
    assert_eq!(
        b.ui.project().part(b.ui.active_part).sound.engine(),
        EngineType::Modal
    );
    let now = shown(&b.ui);
    for _ in 0..500 {
        b.ui.update(UiTick::for_test());
    }
    let settled = shown(&b.ui);
    for i in 0..6 {
        assert!((now[i] - settled[i]).abs() < 1e-4, "slot {i}");
    }
}

fn at_home(engine: EngineType) -> chimera_core::ui::nav::Location {
    chimera_core::ui::nav::Location::pages(
        PartId::ALL[0],
        chimera_core::ui::nav::chain_def_for(engine).home(),
    )
}

/// From Part 1's home, PLUS to FLT.
fn to_flt(ui: &mut UiState) {
    for _ in 0..2 {
        screen::feed(ui, screen::Input::press(chimera_hal::ButtonId::Plus));
    }
    assert_eq!(
        ui.page_def().id,
        chimera_core::ui::block_registry::FILTER.id
    );
}

/// Load project `n` from the card into `b`'s UI.
fn load_file(b: &mut Booted, s: &mut MemStore, n: u32) {
    let go = file_go(&b.ui, at(s, n));
    let swap = b.ui.load_project(
        &mut b.card,
        s,
        &mut b.sync,
        &mut b.settings,
        go,
        &LoadLink::new(),
        settle,
    );
    assert!(swap.is_some());
}

/// A boot onto a Modal Part 1 lands on Modal's home, RES, not on the
/// Algo page index it booted on (ADR 0066).
#[test]
fn boot_onto_a_modal_part_lands_on_res() {
    door();
    let mut s = MemStore::new(1);
    let (mut p, _) = modal_project();
    put_project(&mut s, &mut p, 4);
    let mut b = boot_system(&mut s);
    let f = at(&mut s, 4);
    b.sync
        .write(&mut b.card, &mut s, &mut b.settings, f)
        .unwrap();
    let mut b = boot_system(&mut s);
    b.ui.boot_project(&mut b.card, &mut s, b.settings.last_project);
    assert_eq!(b.ui.location(), at_home(EngineType::Modal));
    assert_eq!(
        b.ui.page_def().id,
        chimera_core::ui::block_registry::MODAL_1.id
    );
}

#[test]
fn a_load_that_changes_the_engine_lands_on_its_home() {
    door();
    let mut s = MemStore::new(1);
    let (mut p, _) = modal_project();
    put_project(&mut s, &mut p, 4);
    let mut b = boot_system(&mut s);
    to_flt(&mut b.ui);
    load_file(&mut b, &mut s, 4);
    assert_eq!(b.ui.location(), at_home(EngineType::Modal));
}

#[test]
fn a_same_engine_load_keeps_the_page() {
    door();
    let mut s = MemStore::new(1);
    let (mut p, _) = full();
    put_project(&mut s, &mut p, 5);
    let mut b = boot_system(&mut s);
    assert_eq!(
        p.part(PartId::ALL[0]).sound.engine(),
        b.ui.project().part(PartId::ALL[0]).sound.engine()
    );
    to_flt(&mut b.ui);
    let flt = b.ui.location();
    load_file(&mut b, &mut s, 5);
    assert_eq!(b.ui.location(), flt);
}

/// ADR 0099: a load refused as AUDIO BUSY (a voice still holds a source
/// after the kill) still publishes, but it is no load: the project, its
/// file and SYSTEM's last project stay as they were.
#[test]
fn a_busy_refusal_is_no_load() {
    door();
    use chimera_core::project::SourceRef;
    let mut s = MemStore::new(1);
    let (mut p, _) = full();
    put_project(&mut s, &mut p, 5);
    let (mut other, _) = full();
    put_project(&mut s, &mut other, 6);
    let link = LoadLink::new();
    let mut b = boot_system(&mut s);
    let go = file_go(&b.ui, at(&mut s, 5));
    let load = |b: &mut Booted, s: &mut MemStore, go| {
        b.ui.load_project(
            &mut b.card,
            s,
            &mut b.sync,
            &mut b.settings,
            go,
            &link,
            settle,
        )
    };
    assert!(load(&mut b, &mut s, go).is_some());
    // A source a voice holds and never lets go; no audio acks the kill.
    let r = SourceRef {
        crc: 0x5EED,
        frames: 64,
        rate: 24_000,
    };
    let held = b.ui.project_mut().source_store(r, &[1; 40]).unwrap();
    let mut tok = b.ui.project().pool().table().reader().unwrap();
    let _ = tok.begin_block();
    tok.store_sounding(held.bit());
    let before = project_crc(b.ui.project());
    // RAM's SYSTEM moved off the card's: any SYSTEM sync would write it.
    b.settings.last_project = Some(id(9));

    let go = file_go(&b.ui, at(&mut s, 6));
    let writes = std::rc::Rc::new(std::cell::Cell::new(0));
    let mut counted = CountWrites {
        inner: s,
        writes: writes.clone(),
    };
    let swap = b.ui.load_project(
        &mut b.card,
        &mut counted,
        &mut b.sync,
        &mut b.settings,
        go,
        &link,
        settle,
    );
    let mut s = counted.inner;
    assert!(swap.is_some(), "still published");
    assert_eq!(writes.get(), 0, "no SYSTEM write");
    assert_eq!(b.ui.step_toast(0), show("AUDIO BUSY, NOT LOADED: P0000006"));
    assert_eq!(project_crc(b.ui.project()), before, "untouched");
    assert_eq!(b.ui.project().meta().file().map(|f| f.id()), Some(id(5)));
    assert_eq!(
        (b.settings.last_project, last_on_card(&mut s)),
        (Some(id(9)), Some(id(5)))
    );
}
