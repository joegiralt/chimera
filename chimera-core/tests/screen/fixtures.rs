// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// A named screen-golden case: a case name paired with the input sequence
/// that produces it.
pub type ScreenCase = (&'static str, fn(&mut UiState));

/// Every screen the goldens lock, one or more per page type (spec § Testing).
/// MST's place on the Mix chain: after TAPE only with `master-tape`
/// (ADR 0055). The mixer opens on SENDS, node 1 (ADR 0057); the FX come
/// after the Part's SENDS.
pub(super) const MST: usize = if cfg!(feature = "master-tape") { 6 } else { 5 };
pub const CHO: usize = 2;
pub const DLY: usize = 3;
pub const REV: usize = 4;
#[cfg(feature = "master-tape")]
pub(super) const TAPE: usize = 5;

/// The build the LIBRARY screens compare stamps with.
const LIB_THIS: chimera_core::storage::BuildStamp =
    chimera_core::storage::BuildStamp::new("0.1.0", "02e440e2", false);

/// `name` in the library as `engine`, stamped by `stamp`.
pub fn lib_sound(
    st: &mut MemStore,
    name: &str,
    engine: EngineType,
    stamp: &chimera_core::storage::BuildStamp,
) {
    let mut s = Sound::init(engine);
    s.name = chimera_core::name::SoundName::new(name).unwrap();
    chimera_core::project::save_library_sound(&mut Card::new(), st, &s, s.name, stamp)
        .out
        .unwrap();
}

/// A library file `S<id>.A` cut short at 20 bytes.
pub fn lib_cut_short(st: &mut MemStore, id: u32) {
    use chimera_hal::store::{ByteSink, Dir, FileName, Store};
    let v = st.mount().unwrap();
    let _ = st.make_dir(v, Dir::Chimera);
    let _ = st.make_dir(v, Dir::Sounds);
    let id = chimera_core::storage::LibId::new(id).unwrap();
    let f = FileName::new(Dir::Sounds, &id.stem(), b"A").unwrap();
    st.write(v, f, &mut |s: &mut dyn ByteSink| s.put(&[0x43; 20]))
        .unwrap();
}

/// Four Sounds and a cut-short file, newest first: FM BELL (a dirty
/// build), GLASS PLUCK (this build), the cut-short one, WARM BASS.
pub fn lib_card() -> MemStore {
    use chimera_core::storage::BuildStamp;
    let mut st = MemStore::new(1);
    let old = BuildStamp::new("0.1.0", "12345678", false);
    lib_sound(&mut st, "WARM BASS", EngineType::Algo, &old);
    lib_cut_short(&mut st, 2);
    lib_sound(&mut st, "GLASS PLUCK", EngineType::Modal, &LIB_THIS);
    let dirty = BuildStamp::new("0.1.0", "aabbccdd", true);
    lib_sound(&mut st, "FM BELL", EngineType::Algo, &dirty);
    st
}

/// Part 1's LIBRARY tab on `st`, listed; `f` drives it from there.
pub fn library_tab(ui: &mut UiState, st: MemStore, f: impl FnOnce(&mut Rig)) {
    ui.set_this_build_for_test(LIB_THIS);
    let mut r = Rig::new(ui, st);
    r.feed(Input::chord(ButtonId::Edit, ButtonId::B1));
    r.feed(Input::turn(EncoderId::B, 1));
    for _ in 0..3 {
        r.feed(Input::turn(EncoderId::A, 0));
    }
    f(&mut r);
}

/// `n` Sounds in the library, SOUND 1 the oldest.
pub(super) fn lib_many(n: u32) -> MemStore {
    let mut st = MemStore::new(1);
    for i in 1..=n {
        let name = format!("SOUND {i}");
        lib_sound(&mut st, &name, EngineType::Algo, &LIB_THIS);
    }
    st
}

/// The build a factory set was made on: line 3 of FACTORY.
const FACTORY_STAMP: chimera_core::storage::BuildStamp =
    chimera_core::storage::BuildStamp::new("0.1.0", "1a2b3c4d", false);

/// `name` installed as factory file `S<id>.A`, described by `note`.
pub fn factory_file(st: &mut MemStore, id: u32, name: &str, engine: EngineType, note: &str) {
    use chimera_core::storage::{
        FileKind, Generation, Header, LibId, Note, encode_library_sound, write_file,
    };
    use chimera_hal::store::{Dir, FileName, Store};
    let mut s = Sound::init(engine);
    s.name = chimera_core::name::SoundName::new(name).unwrap();
    let h = Header {
        kind: FileKind::Sound,
        generation: Generation::FIRST,
        name: Some(s.name),
    };
    let note = Note::new(note).unwrap();
    let v = st.mount().unwrap();
    let _ = st.make_dir(v, Dir::Chimera);
    let _ = st.make_dir(v, Dir::Sounds);
    let id = LibId::new(id).filter(|id| id.is_factory()).unwrap();
    let f = FileName::new(Dir::Sounds, &id.stem(), b"A").unwrap();
    st.write(v, f, &mut |k| {
        write_file(k, &h, &mut |w| {
            encode_library_sound(&s, &FACTORY_STAMP, Some(&note), w)
        })
    })
    .unwrap();
}

/// Three showcase Sounds, each described.
pub fn factory_card() -> MemStore {
    let mut st = MemStore::new(1);
    factory_file(
        &mut st,
        9_100_001,
        "NEON BRASS",
        EngineType::Va,
        "A PAD SOFT, BRASS PLAYED HARD",
    );
    factory_file(
        &mut st,
        9_100_002,
        "VOX CHOIR",
        EngineType::Algo,
        "FM VOWELS, SUNG BY VELOCITY",
    );
    factory_file(
        &mut st,
        9_100_003,
        "GLASS BAR",
        EngineType::Modal,
        "A STRUCK BAR OVER A SLOW SWELL",
    );
    st
}

/// Part 1's FACTORY tab on `st`, listed; `f` drives it from there.
pub fn factory_tab(ui: &mut UiState, st: MemStore, f: impl FnOnce(&mut Rig)) {
    library_tab(ui, st, |r| {
        r.feed(Input::turn(EncoderId::B, 1));
        for _ in 0..3 {
            r.feed(Input::turn(EncoderId::A, 0));
        }
        f(r)
    })
}

/// A pool with one free slot and 16 B: every library Sound won't fit.
pub(super) fn pool_nearly_full(ui: &mut UiState) {
    use chimera_core::project::arena::Cost;
    chimera_core::project::test_support::set_free_to(ui.project_mut(), Cost::of(16));
}
