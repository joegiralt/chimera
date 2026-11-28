// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// The Sound a library load of `n` takes.
fn load_sound<S: Store>(s: &mut S, n: u32) -> Option<Sound> {
    let mut got = Sound::init(EngineType::Algo);
    let mut kept = chimera_core::midi_map::KeptMap::EMPTY;
    Card::new()
        .run(s, |s, r| {
            load_ab_in_place(
                s,
                r,
                library_file(LibId::new(n).unwrap()),
                &mut LibraryDecoder::new(&mut got, &mut kept),
            )
        })
        .ok()?
        .result
        .ok()?;
    Some(got)
}

fn sound_put(path: &str, body: &[u8], over: bool) -> String {
    let line = put_line(path, body);
    match over {
        true => line.replace('\n', " --over\n"),
        false => line,
    }
}

#[test]
fn ls_sounds_lists_the_library() {
    let mut s = FatStore::new(fat16(16_384, 1));
    let vol = card(&mut s);
    assert_eq!(ask(&mut s, "ls sounds\n", b""), "ERR ls: FILE NOT FOUND\n");
    library(&mut s);
    let f = FileName::new(Dir::Projects, b"P0000001", b"A").unwrap();
    s.make_dir(vol, Dir::Projects).unwrap();
    s.write(vol, f, &mut |w| w.put(b"project")).unwrap();
    let len = |i, g| sound_bytes(i, g).len();
    assert_eq!(
        ask(&mut s, "LS Sounds\n", b""),
        format!(
            "S0000001.A {}\nS0000002.A {}\nS0000002.B {}\nS9000001.A {}\nOK\n",
            len(0, 1),
            len(1, 1),
            len(1, 2),
            len(2, 1)
        )
    );
}

#[test]
fn a_sound_put_onto_a_free_id_loads_and_forgets_the_page() {
    let mut s = FatStore::new(fat16(16_384, 1));
    card(&mut s);
    let body = sound_bytes(3, 7);
    let mut unit = Fake::new(&mut s);
    let (said, _) = ask_unit(
        &mut unit,
        &sound_put("/chimera/sounds/s0000005.b", &body, false),
        &lines(&body),
        0,
    );
    assert_eq!(said, "READY\nOK\n");
    assert_eq!(unit.forgotten, 1);
    let a = on_card(&mut s, "S0000005.A").unwrap();
    let h = peek_header(a[..28].try_into().unwrap()).unwrap();
    assert_eq!(h.generation, Generation::FIRST, "the unit's generation");
    assert_eq!(on_card(&mut s, "S0000005.B"), None);
    assert!(load_sound(&mut s, 5).unwrap().bits_eq(&sound_of(3)));
    clean(s.device());
}

#[test]
fn put_onto_an_existing_id_refuses_unless_over() {
    let mut s = FatStore::new(fat16(16_384, 1));
    library(&mut s);
    let before = on_card(&mut s, "S0000001.A").unwrap();
    let body = sound_bytes(3, 1);
    for path in ["/CHIMERA/SOUNDS/S0000001.A", "/CHIMERA/SOUNDS/S0000001.B"] {
        let (said, unread) = ask_on(&mut s, &sound_put(path, &body, false), &lines(&body), 0);
        assert_eq!(said, "ERR put: exists\n");
        assert_eq!(unread, lines(&body).len(), "no data taken");
    }
    assert_eq!(on_card(&mut s, "S0000001.A").unwrap(), before);
    assert_eq!(on_card(&mut s, "S0000001.B"), None);
    // A torn pair is a pair: refused too.
    overwrite(&mut s, "S0000002.A", b"");
    overwrite(&mut s, "S0000002.B", b"");
    let said = ask(
        &mut s,
        &sound_put("/CHIMERA/SOUNDS/S0000002.A", &body, false),
        &lines(&body),
    );
    assert_eq!(said, "ERR put: exists\n");
    // The factory id is taken by the same rule.
    let said = ask(
        &mut s,
        &sound_put("/CHIMERA/SOUNDS/S9000001.A", &body, false),
        &lines(&body),
    );
    assert_eq!(said, "ERR put: exists\n");
    clean(s.device());
}

#[test]
fn put_over_replaces_the_unit_way() {
    let mut s = FatStore::new(fat16(16_384, 1));
    library(&mut s);
    let kept = on_card(&mut s, "S0000001.A").unwrap();
    let body = sound_bytes(3, 1);
    let said = ask(
        &mut s,
        &sound_put("/CHIMERA/SOUNDS/S0000001.A", &body, true),
        &lines(&body),
    );
    assert_eq!(said, "READY\nOK\n");
    assert_eq!(on_card(&mut s, "S0000001.A").unwrap(), kept, "A kept");
    let b = on_card(&mut s, "S0000001.B").unwrap();
    let h = peek_header(b[..28].try_into().unwrap()).unwrap();
    assert_eq!(h.generation, Generation::new(2));
    assert!(load_sound(&mut s, 1).unwrap().bits_eq(&sound_of(3)));
    // `--over` onto a free id is a plain put.
    let said = ask(
        &mut s,
        &sound_put("/CHIMERA/SOUNDS/S0000009.A", &body, true),
        &lines(&body),
    );
    assert_eq!(said, "READY\nOK\n");
    clean(s.device());
}

/// The Sound kind's own check runs as the file comes: a project, or a
/// Sound it refuses, never shadows the pair.
#[test]
fn a_sound_put_takes_only_a_sound_the_check_passes() {
    let mut s = FatStore::new(fat16(16_384, 1));
    library(&mut s);
    let project = project_bytes("AVRIL 14", 1);
    let said = ask(
        &mut s,
        &sound_put("/CHIMERA/SOUNDS/S0000001.A", &project, true),
        &lines(&project),
    );
    assert_eq!(said, "READY\nERR put: WRONG FILE TYPE\n");
    // An empty Sound: no Engine record, which the check refuses.
    let h = Header {
        kind: FileKind::Sound,
        generation: Generation::FIRST,
        name: None,
    };
    let mut empty = Bytes(Vec::new());
    write_file(&mut empty, &h, &mut |_| Ok(())).unwrap();
    let said = ask(
        &mut s,
        &sound_put("/CHIMERA/SOUNDS/S0000001.A", &empty.0, true),
        &lines(&empty.0),
    );
    assert!(said.starts_with("READY\nERR put: FILE "), "{said}");
    assert_eq!(on_card(&mut s, "S0000001.B"), None, "the torn side deleted");
    assert!(load_sound(&mut s, 1).unwrap().bits_eq(&sound_of(0)));
    clean(s.device());
}

#[test]
fn rm_deletes_pairs_and_torn_ones_and_refuses_factory_and_missing() {
    let mut s = FatStore::new(fat16(16_384, 1));
    library(&mut s);
    let mut unit = Fake::new(&mut s);
    let rm = |unit: &mut Fake<'_, _>, n: &str| {
        ask_unit(unit, &format!("rm /CHIMERA/SOUNDS/{n}\n"), b"", 0).0
    };
    assert_eq!(rm(&mut unit, "S0000001"), "OK\n");
    assert_eq!(unit.forgotten, 1);
    assert_eq!(rm(&mut unit, "s0000001"), "ERR rm: not found\n");
    assert_eq!(rm(&mut unit, "S0000077"), "ERR rm: not found\n");
    assert_eq!(rm(&mut unit, "S9000001"), "ERR rm: factory\n");
    overwrite(unit.files, "S0000002.A", b"");
    assert_eq!(rm(&mut unit, "S0000002"), "OK\n");
    for gone in ["S0000001.A", "S0000002.A", "S0000002.B"] {
        assert_eq!(on_card(&mut s, gone), None, "{gone}");
    }
    assert!(on_card(&mut s, "S9000001.A").is_some());
    clean(s.device());
}

/// `rm` on a card with no SOUNDS: not found, nothing made.
#[test]
fn rm_without_a_library_is_not_found() {
    let mut s = FatStore::new(fat16(16_384, 1));
    card(&mut s);
    assert_eq!(
        ask(&mut s, "rm /CHIMERA/SOUNDS/S0000001\n", b""),
        "ERR rm: not found\n"
    );
    assert_eq!(ask(&mut s, "ls sounds\n", b""), "ERR ls: FILE NOT FOUND\n");
}
