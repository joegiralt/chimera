// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// A card whose SYSTEM holds a saved theme (BRIGHT 40), and no last
/// project.
fn owner_card() -> (MemStore, SystemSettings) {
    let mut s = MemStore::new(1);
    let mut card = Card::new();
    let (mut sync, mut set, _) = SystemSync::boot(&mut card, &mut s);
    set.theme.bright = Bright::new(40);
    assert_eq!(
        sync.on_exit(&mut card, &mut s, &mut set, None),
        Ok(Exit::Wrote)
    );
    (s, set)
}

fn system_on(s: &mut impl Store) -> SystemSettings {
    SystemSync::boot(&mut Card::new(), s).1
}

/// Booted with no card, then a card goes in: a save keeps its
/// theme, adds the last project, and the UI takes the theme.
#[test]
fn a_save_after_a_late_card_keeps_its_theme() {
    door();
    let (mut s, owner) = owner_card();
    s.eject();
    let mut card = Card::new();
    let (mut sync, mut set, _) = SystemSync::boot(&mut card, &mut s);
    s.insert();
    let mut ui = Box::new(UiState::new());
    ui.project_mut().edit_fx().delay.mix = 0.8;
    let f = at(&mut s, 3);
    ui.save_project(
        &mut card,
        &mut s,
        &mut sync,
        &mut set,
        save_to(ui.project(), f),
    );
    let now = system_on(&mut s);
    assert_eq!((now.theme, now.last_project), (owner.theme, Some(id(3))));
    assert_eq!(ui.theme(), owner.theme, "the card's theme applies");
    assert_eq!(set, now);
}

/// SYSTEM reads time out until `.1` is set.
struct Flaky(MemStore, bool);

impl Store for Flaky {
    fn clear_read_fault(&mut self) {}
    fn mount(&mut self) -> Result<VolumeId, StoreError> {
        self.0.mount()
    }

    fn list(
        &mut self,
        v: VolumeId,
        d: Dir,
        f: &mut dyn FnMut(FileName, u32),
    ) -> Result<(), StoreError> {
        self.0.list(v, d, f)
    }

    fn read(
        &mut self,
        v: VolumeId,
        file: FileName,
        sink: &mut dyn ReadSink,
    ) -> Result<(), StoreError> {
        if !self.1
            && [Side::A, Side::B]
                .map(|s| AbFile::SYSTEM.side(s))
                .contains(&file)
        {
            return Err(StoreError::Timeout);
        }
        self.0.read(v, file, sink)
    }

    fn write(
        &mut self,
        v: VolumeId,
        file: FileName,
        body: &mut dyn FnMut(&mut dyn ByteSink) -> Result<(), StoreError>,
    ) -> Result<u32, StoreError> {
        self.0.write(v, file, body)
    }

    fn delete(&mut self, v: VolumeId, f: FileName) -> Result<(), StoreError> {
        self.0.delete(v, f)
    }

    fn make_dir(&mut self, v: VolumeId, d: Dir) -> Result<(), StoreError> {
        self.0.make_dir(v, d)
    }
}

/// SYSTEM unread at boot (a timeout), then a save: the card's theme
/// stays, whether the card reads by then or not.
#[test]
fn a_save_after_an_unread_system_keeps_its_theme() {
    door();
    for reads_by_then in [true, false] {
        let (mem, owner) = owner_card();
        let mut s = Flaky(mem, false);
        let mut card = Card::new();
        let (mut sync, mut set, _) = SystemSync::boot(&mut card, &mut s);
        s.1 = reads_by_then;
        let mut ui = Box::new(UiState::new());
        ui.project_mut().edit_fx().delay.mix = 0.8;
        let f = at(&mut s, 3);
        ui.save_project(
            &mut card,
            &mut s,
            &mut sync,
            &mut set,
            save_to(ui.project(), f),
        );
        assert_eq!(ui.step_toast(0), show("SAVED"), "the project landed");
        let now = system_on(&mut s.0);
        assert_eq!(now.theme, owner.theme, "reads: {reads_by_then}");
        let last = reads_by_then.then_some(id(3));
        assert_eq!(now.last_project, last, "reads: {reads_by_then}");
    }
}

/// The write failed, then System is entered and left with nothing
/// changed: the card's SYSTEM is taken, not overwritten with defaults,
/// and the last project still lands.
#[test]
fn a_failed_write_then_an_idle_system_exit_keeps_the_theme() {
    door();
    let (mem, owner) = owner_card();
    let mut s = Flaky(mem, false);
    let mut card = Card::new();
    let (mut sync, mut set, _) = SystemSync::boot(&mut card, &mut s);
    let mut ui = Box::new(UiState::new());
    ui.project_mut().edit_fx().delay.mix = 0.8;
    let f = at(&mut s, 3);
    ui.save_project(
        &mut card,
        &mut s,
        &mut sync,
        &mut set,
        save_to(ui.project(), f),
    );
    s.1 = true;
    screen::tap(&mut ui, chimera_hal::ButtonId::Menu);
    ui.sync_system(
        chimera_core::errand::Errand::HOST,
        &mut sync,
        &mut card,
        &mut s,
        &mut set,
    );
    screen::tap(&mut ui, chimera_hal::ButtonId::Menu);
    ui.sync_system(
        chimera_core::errand::Errand::HOST,
        &mut sync,
        &mut card,
        &mut s,
        &mut set,
    );
    let now = system_on(&mut s.0);
    assert_eq!((now.theme, now.last_project), (owner.theme, Some(id(3))));
    assert_eq!(ui.theme(), owner.theme);
}

/// SYSTEM's last project names a project on that card only: P3 saved on
/// card A never becomes card B's last project, so B doesn't boot its own,
/// unrelated P0000003.
#[test]
fn the_last_project_stays_on_its_card() {
    door();
    let mut s = MemStore::new(1);
    let mut b = boot_system(&mut s);
    b.ui.project_mut().edit_fx().delay.mix = 0.8;
    let fa = at(&mut s, 3);
    b.ui.save_project(
        &mut b.card,
        &mut s,
        &mut b.sync,
        &mut b.settings,
        save_to(b.ui.project(), fa),
    );
    assert_eq!(system_on(&mut s).last_project, Some(id(3)));

    // Card B: its own P0000003 and a SYSTEM naming P0000007.
    let mut card_b = MemStore::new(2);
    let (mut other, _) = full();
    put_project(&mut card_b, &mut other, 3);
    {
        let mut c = Card::new();
        let (mut sync, mut set, _) = SystemSync::boot(&mut c, &mut card_b);
        let f = at(&mut card_b, 7);
        sync.write(&mut c, &mut card_b, &mut set, f).unwrap();
    }
    let mut a = std::mem::replace(&mut s, card_b);

    // A theme change on B, then leaving System, writes B's SYSTEM.
    screen::tap(&mut b.ui, chimera_hal::ButtonId::Menu);
    b.ui.sync_system(
        chimera_core::errand::Errand::HOST,
        &mut b.sync,
        &mut b.card,
        &mut s,
        &mut b.settings,
    );
    let mut t = b.ui.theme();
    t.bright = Bright::new(55);
    b.ui.set_theme(t);
    screen::tap(&mut b.ui, chimera_hal::ButtonId::Menu);
    b.ui.sync_system(
        chimera_core::errand::Errand::HOST,
        &mut b.sync,
        &mut b.card,
        &mut s,
        &mut b.settings,
    );
    let on_b = system_on(&mut s);
    assert_eq!(on_b.theme, t, "B took the theme");
    assert_eq!(
        on_b.last_project,
        Some(id(7)),
        "B keeps its own last project"
    );

    // A save of A's project while B is in is refused, and SYSTEM's write
    // with it: B's last project is still its own.
    b.ui.save_project(
        &mut b.card,
        &mut s,
        &mut b.sync,
        &mut b.settings,
        save_to(b.ui.project(), fa),
    );
    assert_eq!(system_on(&mut s).last_project, Some(id(7)));
    // Bound by hand to A's card, a write on B does nothing, not even
    // RAM's theme.
    b.settings.theme.bright = Bright::new(60);
    assert_eq!(
        b.sync.write(&mut b.card, &mut s, &mut b.settings, fa),
        Ok(Exit::Unchanged)
    );
    assert_eq!(system_on(&mut s), on_b);

    // Back on A, A's SYSTEM still names P3.
    std::mem::swap(&mut s, &mut a);
    assert_eq!(system_on(&mut s).last_project, Some(id(3)));
}

/// A save puts the last project on a card with no SYSTEM; the theme is
/// still the untouched defaults, so a card swapped in after keeps its own
/// theme when System is left.
#[test]
fn the_last_project_is_no_theme_change() {
    door();
    let mut s = MemStore::new(5);
    let mut b = boot_system(&mut s);
    b.ui.project_mut().edit_fx().delay.mix = 0.8;
    let f = at(&mut s, 3);
    b.ui.save_project(
        &mut b.card,
        &mut s,
        &mut b.sync,
        &mut b.settings,
        save_to(b.ui.project(), f),
    );
    assert_eq!(b.settings.last_project, Some(id(3)));

    let (mut s, owner) = owner_card();
    screen::tap(&mut b.ui, chimera_hal::ButtonId::Menu);
    b.ui.sync_system(
        chimera_core::errand::Errand::HOST,
        &mut b.sync,
        &mut b.card,
        &mut s,
        &mut b.settings,
    );
    screen::tap(&mut b.ui, chimera_hal::ButtonId::Menu);
    b.ui.sync_system(
        chimera_core::errand::Errand::HOST,
        &mut b.sync,
        &mut b.card,
        &mut s,
        &mut b.settings,
    );
    assert_eq!(system_on(&mut s), owner, "the user's card is untouched");
    assert_eq!(b.ui.theme(), owner.theme, "and its theme applies");
}
