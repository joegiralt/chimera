// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// `bytes` as P0000001 on a fresh card, then loaded through
/// `load_project` and through boot: the status each shows.
fn status_after_load(bytes: &[u8]) -> [chimera_core::project::ProjectStatus; 2] {
    use chimera_core::project::{
        LoadLink, ProjectFile, boot_project, list_projects, load_project, project_file,
        project_status,
    };
    use chimera_core::storage::{Card, ProjectId, Side};
    use chimera_hal::store::{ByteSink, Dir, Store};
    use chimera_hal::testkit::MemStore;
    let mut s = MemStore::new(1);
    let vol = s.mount().unwrap();
    s.make_dir(vol, Dir::Chimera).unwrap();
    s.make_dir(vol, Dir::Projects).unwrap();
    let id = ProjectId::new(1).unwrap();
    let side = project_file(id).side(Side::A);
    s.write(vol, side, &mut |w: &mut dyn ByteSink| w.put(bytes))
        .unwrap();
    let mut file = None;
    let _ = list_projects(&mut Card::new(), &mut s, &mut |e| file = Some(e.file()));
    let file: ProjectFile = file.expect("listed");
    let (mut p, t) = Project::boxed();
    let go = common::project::confirm_load(&p, t, file);
    let out = load_project(&mut Card::new(), &mut s, &mut p, go, &LoadLink::new());
    assert!(out.note.is_none(), "{:?}", out.note);
    let loaded = project_status(&p, t);
    let (mut b, t) = Project::boxed();
    assert_eq!(
        boot_project(&mut Card::new(), &mut s, Some(id), &mut b),
        None
    );
    [loaded, project_status(&b, t)]
}

/// ADR 0078's ruling: a load that took less than the file, or that a save
/// would write otherwise, is never Saved. A whole file is; a damaged ORBIT
/// record or a file from before ORBIT reads Modified, and loads.
#[test]
fn a_lossy_load_reads_modified() {
    use chimera_core::project::ProjectStatus::{Modified, Saved};
    let p = fixture_project();
    assert_eq!(status_after_load(&encode(&p)), [Saved; 2]);
    let damaged = edited(&p, |r| {
        let i = find(r, RecordTag::OrbitNotes, &[LIVE, 1]);
        r[i].1[7] = 200;
    });
    assert_eq!(status_after_load(&damaged), [Modified; 2]);
    // Bits past B in a chord's tones, or past the 12 in a set: dropped.
    for (tag, head, at, bit) in [
        (RecordTag::OrbitChord, &[LIVE, 1][..], 6, 0x80),
        (RecordTag::OrbitScale, &[LIVE][..], 2, 0x10),
    ] {
        let f = edited(&p, |r| {
            let i = find(r, tag, head);
            r[i].1[at] |= bit;
        });
        assert!(loaded_lossy(&f).1, "{tag:?}");
        assert_eq!(status_after_load(&f), [Modified; 2], "{tag:?}");
    }
    let v1 = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/v1/project.prj"
    ))
    .unwrap();
    assert_eq!(status_after_load(&v1), [Modified; 2], "before ORBIT");
}

/// ADR 0083: an edit on scene 1, unsaved by SCN, then scene 2 landed: the
/// project file carries scene 1's edit in its slot, and loads it back.
#[cfg(feature = "orbit")]
#[test]
fn a_left_scenes_edits_round_trip() {
    use chimera_core::orbit::runner::OrbitView;
    use chimera_core::ui::UiState;
    use chimera_hal::ButtonId::Seq;
    use chimera_hal::EncoderId::{B, E};
    use screen::{Input, feed, hold};
    let mut ui = Box::new(UiState::new());
    hold(&mut ui, Seq);
    feed(&mut ui, Input::turn(B, -9)); // KEY A → C
    assert_eq!(ui.project().orbit().scene(S[0]).chords.tonic, PitchClass::C);
    feed(&mut ui, Input::turn(E, 1)); // SCENE → 2
    // Stopped: the runner adopts at once; its view lands it.
    let v = OrbitView {
        playing: S[1],
        acked: ui.orbit().log().head(),
        ..OrbitView::default()
    };
    ui.set_orbit_view(&v);
    assert_eq!(ui.project().orbit().current(), S[1]);
    let q = loaded(&encode(ui.project()));
    assert_eq!(q.orbit().current(), S[1]);
    assert_eq!(q.orbit().scene(S[0]).chords.tonic, PitchClass::C);
    assert_eq!(*q.orbit().scene(S[0]), *ui.project().orbit().scene(S[0]));
}

/// A file from before ADR 0083 can hold `live` edited past its slot: it
/// loads as stored, `live` and the slot each as written (no legacy
/// compat: the edits restart when the slot lands).
#[test]
fn an_old_files_live_loads_as_stored() {
    let mut p = new_project();
    p.orbit_mut().live_mut_for_test().chords.tonic = PitchClass::G;
    let q = loaded(&encode(&p));
    assert_eq!(*q.orbit().scene(S[0]), Scene::init());
    assert_eq!(q.orbit().live().chords.tonic, PitchClass::G);
}

/// One rule for every lossy decode (private #318, ADR 0312): a Part's Sound read
/// leniently (here a FILTER entry this firmware doesn't know, skipped)
/// reads Modified as a lossy ORBIT record does, never Saved: a save would
/// write other bytes.
#[test]
fn a_leniently_read_sound_reads_modified() {
    use chimera_core::addr::BlockRef;
    use chimera_core::project::ProjectStatus::Modified;
    let p = fixture_project();
    let filter = BlockRef::Filter.disk_code().unwrap();
    let f = edited(&p, |r| {
        let part = find(r, RecordTag::Part, &[]);
        let i = part
            + r[part..]
                .iter()
                .position(|(t, b)| *t == RecordTag::Block.code() && b.first() == Some(&filter))
                .expect("Part 1's FILTER");
        r[i].1.extend_from_slice(&[250, 0, 0, 0, 0]);
    });
    assert!(loaded_lossy(&f).1, "an entry skipped");
    assert_eq!(status_after_load(&f), [Modified; 2]);
}
