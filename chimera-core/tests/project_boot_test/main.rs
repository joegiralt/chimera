// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Boot loads SYSTEM's last project (projects spec § Boot); the UI's save
//! and load record it there (§ SYSTEM) and show their notes.

#[path = "../common/mod.rs"]
mod common;
#[path = "../screen/mod.rs"]
mod screen;

use chimera_core::block::Block;
use chimera_core::params::{EngineType, FilterParams};
use chimera_core::project::test_support::{
    FlipOnSecondRead, confirm_delete_of, full, same, save_to,
};
use chimera_core::project::{
    LOAD_LINK, Line, LoadLink, PartFrom, PartId, PartSource, Project, ProjectFile, ProjectNote,
    ProjectSource, ProjectStatus, ReplaceGuard, Subject, TemplateCrc, project_crc, project_file,
    project_status, save_project,
};
use chimera_core::storage::Exit;
use chimera_core::storage::{AbFile, Card, FileError, ProjectId, Side, SystemSettings, SystemSync};
use chimera_core::ui::UiState;
use chimera_core::ui::animation::UiTick;
use chimera_core::ui::busy::{Toast, ToastStep};
use chimera_core::ui::theme_settings::Bright;
use chimera_hal::store::{ByteSink, Dir, FileName, ReadSink, Store, StoreError, VolumeId};
use chimera_hal::testkit::{Hooked, MemStore, StoreHook};
use common::codec_util::encode_project;

mod boot;
mod loads;
mod pages;
mod saves;
mod themes;

fn id(n: u32) -> ProjectId {
    ProjectId::new(n).unwrap()
}

fn at(s: &mut impl Store, n: u32) -> ProjectFile {
    ProjectFile::for_test(id(n), s.mount().unwrap())
}

fn show(s: &str) -> ToastStep {
    ToastStep::Show(Line::new(s))
}

/// SYSTEM's last project, as the next boot reads it.
fn last_on_card(s: &mut impl Store) -> Option<ProjectId> {
    SystemSync::boot(&mut Card::new(), s).1.last_project
}

/// Bank 2's door open, as the unit opens it before the UI and NEW: under
/// `bank2` a closed one writes and reads no Sound's map. The cell is the
/// process's, so each test opens it before its first project.
fn door() {
    chimera_core::bank2::DOOR_CELL.open_host_if_linked();
}

/// `p` saved as `P000000n`, outside any UI.
fn put_project(s: &mut impl Store, p: &mut Project, n: u32) {
    let f = at(s, n);
    let note = save_project(&mut Card::new(), s, p, save_to(p, f)).out;
    assert!(matches!(note, ProjectNote::Saved(_)), "{note:?}");
}

/// A fresh UI after SYSTEM's boot, as the shells build it.
struct Booted {
    ui: Box<UiState>,
    card: Card,
    sync: SystemSync,
    settings: SystemSettings,
}

fn boot_system(s: &mut impl Store) -> Booted {
    let mut card = Card::new();
    let (sync, settings, _) = SystemSync::boot(&mut card, s);
    let mut ui = Box::new(UiState::new());
    ui.set_theme(settings.theme);
    Booted {
        ui,
        card,
        sync,
        settings,
    }
}

fn file_go(ui: &UiState, f: ProjectFile) -> chimera_core::project::Confirmed<ProjectSource> {
    let src = ProjectSource::File {
        id: f.id(),
        vol: f.vol(),
    };
    ReplaceGuard::check(ui.project(), ui.template(), src)
        .unwrap_or_else(|n| n.into_pending().anyway(ui.project()))
}

/// A card in the slot that times out on every call.
struct Timeout;

impl Store for Timeout {
    fn clear_read_fault(&mut self) {}
    fn mount(&mut self) -> Result<VolumeId, StoreError> {
        Err(StoreError::Timeout)
    }
    fn list(
        &mut self,
        _: VolumeId,
        _: Dir,
        _: &mut dyn FnMut(FileName, u32),
    ) -> Result<(), StoreError> {
        Err(StoreError::Timeout)
    }
    fn read(&mut self, _: VolumeId, _: FileName, _: &mut dyn ReadSink) -> Result<(), StoreError> {
        Err(StoreError::Timeout)
    }
    fn write(
        &mut self,
        _: VolumeId,
        _: FileName,
        _: &mut dyn FnMut(&mut dyn ByteSink) -> Result<(), StoreError>,
    ) -> Result<u32, StoreError> {
        Err(StoreError::Timeout)
    }
    fn delete(&mut self, _: VolumeId, _: FileName) -> Result<(), StoreError> {
        Err(StoreError::Timeout)
    }
    fn make_dir(&mut self, _: VolumeId, _: Dir) -> Result<(), StoreError> {
        Err(StoreError::Timeout)
    }
}

/// A shell's publish: settle at once (no audio runs here).
fn settle(swap: chimera_core::project::Swap, _: &UiState) {
    let _ = swap.settle(&LoadLink::new(), || false);
}

/// Counts the card writes it passes on.
struct CountWrites<S> {
    inner: S,
    writes: std::rc::Rc<std::cell::Cell<u32>>,
}

impl<S: Store> Store for CountWrites<S> {
    fn clear_read_fault(&mut self) {}
    fn mount(&mut self) -> Result<VolumeId, StoreError> {
        self.inner.mount()
    }
    fn list(
        &mut self,
        vol: VolumeId,
        dir: Dir,
        f: &mut dyn FnMut(FileName, u32),
    ) -> Result<(), StoreError> {
        self.inner.list(vol, dir, f)
    }
    fn read(
        &mut self,
        vol: VolumeId,
        file: FileName,
        sink: &mut dyn ReadSink,
    ) -> Result<(), StoreError> {
        self.inner.read(vol, file, sink)
    }
    fn write(
        &mut self,
        vol: VolumeId,
        file: FileName,
        body: &mut dyn FnMut(&mut dyn ByteSink) -> Result<(), StoreError>,
    ) -> Result<u32, StoreError> {
        self.writes.set(self.writes.get() + 1);
        self.inner.write(vol, file, body)
    }
    fn delete(&mut self, vol: VolumeId, file: FileName) -> Result<(), StoreError> {
        self.writes.set(self.writes.get() + 1);
        self.inner.delete(vol, file)
    }
    fn make_dir(&mut self, vol: VolumeId, dir: Dir) -> Result<(), StoreError> {
        self.writes.set(self.writes.get() + 1);
        self.inner.make_dir(vol, dir)
    }
}

/// A project whose Part 1 is a Modal INIT, edited, on another page and
/// engine than NEW's.
fn modal_project() -> (Box<Project>, TemplateCrc) {
    let (mut p, t) = Project::boxed();
    let src = PartSource {
        part: PartId::ALL[0],
        from: PartFrom::Init(EngineType::Modal),
    };
    let c = ReplaceGuard::check(&p, t, src).expect("a Clean Part");
    p.replace_part(c).unwrap();
    p.edit_part(PartId::ALL[0])
        .sound
        .params
        .filter
        .set(FilterParams::CUTOFF, 300.0);
    (p, t)
}

fn shown(ui: &UiState) -> [f32; 6] {
    ui.renderer.anim.each_ref().map(|a| a.current())
}
