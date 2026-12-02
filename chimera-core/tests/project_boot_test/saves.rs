// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn save_writes_the_last_project() {
    door();
    let mut s = MemStore::new(1);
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
    assert_eq!(last_on_card(&mut s), Some(id(3)));
    assert_eq!(b.ui.step_toast(0), show("SAVED"));
    assert_eq!(b.ui.step_toast(Toast::SAVED_MS - 1), show("SAVED"));
    assert_eq!(b.ui.step_toast(1), ToastStep::Ended, "a save's time");
    assert_eq!(
        project_status(b.ui.project(), b.ui.template()),
        ProjectStatus::Saved
    );

    // A failed save leaves SYSTEM.
    let f4 = at(&mut s, 4);
    s.eject();
    b.ui.save_project(
        &mut b.card,
        &mut s,
        &mut b.sync,
        &mut b.settings,
        save_to(b.ui.project(), f4),
    );
    assert_eq!(b.ui.step_toast(0), show("NO CARD: NEW PROJECT"));
    s.insert();
    assert_eq!(
        (b.settings.last_project, last_on_card(&mut s)),
        (Some(id(3)), Some(id(3)))
    );
}

/// Deleting the project SYSTEM names (possible after `+ NEW`) clears it,
/// so the next boot isn't PROJECT NOT FOUND; deleting another leaves it.
#[test]
fn delete_forgets_the_last_project() {
    door();
    let mut s = MemStore::new(1);
    let mut b = boot_system(&mut s);
    let (f3, f4) = (at(&mut s, 3), at(&mut s, 4));
    b.ui.save_project(
        &mut b.card,
        &mut s,
        &mut b.sync,
        &mut b.settings,
        save_to(b.ui.project(), f3),
    );
    b.ui.save_project(
        &mut b.card,
        &mut s,
        &mut b.sync,
        &mut b.settings,
        save_to(b.ui.project(), f4),
    );
    assert_eq!(last_on_card(&mut s), Some(id(4)));
    let go = ReplaceGuard::check(b.ui.project(), b.ui.template(), ProjectSource::New)
        .expect("Saved never asks");
    let link = LoadLink::new();
    let _ = b.ui.load_project(
        &mut b.card,
        &mut s,
        &mut b.sync,
        &mut b.settings,
        go,
        &link,
        settle,
    );

    let c = confirm_delete_of(&mut s, f3);
    b.ui.delete_project(&mut b.card, &mut s, &mut b.sync, &mut b.settings, c);
    assert_eq!(
        (b.settings.last_project, last_on_card(&mut s)),
        (Some(id(4)), Some(id(4))),
        "another project: kept"
    );
    let c = confirm_delete_of(&mut s, f4);
    b.ui.delete_project(&mut b.card, &mut s, &mut b.sync, &mut b.settings, c);
    assert_eq!(
        (b.settings.last_project, last_on_card(&mut s)),
        (None, None),
        "the last project: cleared"
    );
    let mut again = boot_system(&mut s);
    let last = again.settings.last_project;
    again.ui.boot_project(&mut again.card, &mut s, last);
    assert_eq!(again.ui.step_toast(0), show("NEW PROJECT"));
}

/// `want` as SYSTEM's next generation on `s`, written as it stands.
fn save_system(s: &mut MemStore, want: &SystemSettings) {
    use chimera_core::storage::{SystemCheck, encode_system, save_ab};
    Card::new()
        .run(s, |st, r| {
            st.make_dir(r.volume(), Dir::Chimera)?;
            save_ab(
                st,
                r,
                AbFile::SYSTEM,
                &mut SystemCheck::new(),
                None,
                &mut |w| encode_system(want, w),
            )
        })
        .and_then(|o| o.result)
        .unwrap();
}

/// A card SYSTEM wasn't read from: a delete there clears its own last
/// project, and its theme still applies (untouched defaults never go over
/// it).
#[test]
fn delete_forgets_on_the_card_it_deletes_from() {
    door();
    let mut s = MemStore::new(1);
    let mut b = boot_system(&mut s);
    let f3 = at(&mut s, 3);
    b.ui.save_project(
        &mut b.card,
        &mut s,
        &mut b.sync,
        &mut b.settings,
        save_to(b.ui.project(), f3),
    );
    // Its theme, changed outside this UI.
    let mut card_side = SystemSync::boot(&mut Card::new(), &mut s).1;
    card_side.theme.bright = Bright::new(40);
    save_system(&mut s, &card_side);

    let mut b = boot_system(&mut MemStore::new(9));
    let c = confirm_delete_of(&mut s, f3);
    b.ui.delete_project(&mut b.card, &mut s, &mut b.sync, &mut b.settings, c);
    assert_eq!(last_on_card(&mut s), None);
    assert_eq!(
        SystemSync::boot(&mut Card::new(), &mut s).1.theme,
        card_side.theme,
        "the card's theme kept"
    );
}

/// The project lands, SYSTEM's write fails: the toast is the save's.
#[test]
fn a_failed_system_write_keeps_the_saved_toast() {
    door();
    let mut s = NoSystemWrites(MemStore::new(1));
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
    assert_eq!(b.ui.step_toast(0), show("SAVED"));
    assert_eq!(
        project_status(b.ui.project(), b.ui.template()),
        ProjectStatus::Saved
    );
    assert_eq!(last_on_card(&mut s.0), None);
    assert_eq!(b.settings.last_project, None, "RAM mirrors the card");

    // Retried at the next System exit, with nothing else changed.
    let mut s = s.0;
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
    assert_eq!(last_on_card(&mut s), Some(id(3)));
}

/// Every write but SYSTEM's lands.
struct NoSystemWrites(MemStore);

impl Store for NoSystemWrites {
    fn clear_read_fault(&mut self) {}
    fn mount(&mut self) -> Result<VolumeId, StoreError> {
        self.0.mount()
    }

    fn list(
        &mut self,
        vol: VolumeId,
        dir: Dir,
        f: &mut dyn FnMut(FileName, u32),
    ) -> Result<(), StoreError> {
        self.0.list(vol, dir, f)
    }

    fn read(
        &mut self,
        vol: VolumeId,
        file: FileName,
        sink: &mut dyn ReadSink,
    ) -> Result<(), StoreError> {
        self.0.read(vol, file, sink)
    }

    fn write(
        &mut self,
        vol: VolumeId,
        file: FileName,
        body: &mut dyn FnMut(&mut dyn ByteSink) -> Result<(), StoreError>,
    ) -> Result<u32, StoreError> {
        if [Side::A, Side::B]
            .map(|s| AbFile::SYSTEM.side(s))
            .contains(&file)
        {
            return Err(StoreError::Full);
        }
        self.0.write(vol, file, body)
    }

    fn delete(&mut self, vol: VolumeId, file: FileName) -> Result<(), StoreError> {
        self.0.delete(vol, file)
    }

    fn make_dir(&mut self, vol: VolumeId, dir: Dir) -> Result<(), StoreError> {
        self.0.make_dir(vol, dir)
    }
}
