// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Frozen v1 card files (ADR 0045): every later firmware loads them and
//! renders them identically. The fixtures are written once and never again.

mod common;

use std::path::PathBuf;

use chimera_core::addr::BlockRef;
use chimera_core::block::{Block, ParamId};
use chimera_core::dsp::modal::{BankModes, ResonatorMode, damp_for, damp_from_v1_decay};
use chimera_core::dsp::note_to_freq;
use chimera_core::factory::factory_sound;
use chimera_core::name::{ProjectName, SoundName};
use chimera_core::params::{EngineType, FilterParams, OutParams, ParamSnapshot};
use chimera_core::preset::Sound;
use chimera_core::project::{
    Origin, PartFrom, PartId, PartSource, Project, SlotId, SoundStatus, part_block, sound_status,
};
use chimera_core::storage::{
    BuildStamp, Card, FileError, FileKind, Generation, Header, MIGRATIONS, Note, TRANSLATIONS,
    decode_block, encode_library_sound, sound_crc, write_file,
};
use chimera_hal::BLOCK_SIZE;
use common::codec_util::{
    SYSTEM_FIXTURE, SYSTEM_MIDI_FIXTURE, VecSink, decode, decode_into, encode, fix_crc,
    record_offsets, system_file, system_fixture_settings, system_midi_fixture_settings,
};
use common::project::{decode as decode_project, encode as encode_project, load};
use common::{
    SR, assert_stable, fnv1a, fundamental_hz, octave_clear, play_modal, play_modal_at, render_sound,
};

/// The factory Sounds the v1 fixtures were written from: the eight before
/// the formant demos joined the bank.
const V1_FACTORY: usize = 8;

/// A factory Sound as the frozen files hold it: before the default map.
fn frozen(i: usize) -> Sound {
    let mut s = factory_sound(i).unwrap();
    s.map = chimera_core::midi_map::MidiMap::EMPTY;
    s
}

/// The v1 corpus: name, and the Sound it was written from.
fn sources() -> Vec<(String, Sound)> {
    let mut v: Vec<_> = (0..V1_FACTORY)
        .map(|i| (format!("factory_{i}.snd"), frozen(i)))
        .collect();
    v.push(("init_algo.snd".into(), v1_init(EngineType::Algo)));
    v.push(("init_modal.snd".into(), v1_init(EngineType::Modal)));
    // TAPE's INIT as TAPE Task 12 saved it: engine code 2 frozen (ADR 0045).
    v.push(("init_tape.snd".into(), v1_init_tape()));
    // A library Sound (library spec): factory 0 behind a `Build` record.
    v.push((LIBRARY_FIXTURE.into(), frozen(0)));
    // A described one (showcase spec § 1): factory 1 behind `Build` and `Note`.
    // Not `factory_1.snd`: that name is the frozen v1 file.
    v.push((DESCRIBED_FIXTURE.into(), frozen(1)));
    // VA's INIT as VA Task 10 saved it: engine code 3 frozen.
    v.push(("init_va.snd".into(), Sound::plain_init(EngineType::Va)));
    v
}

/// `library_1.snd`: factory 0, stamped by `encode_library_sound`.
const LIBRARY_FIXTURE: &str = "library_1.snd";
/// `described_1.snd`: factory 1, stamped, with a `Note`.
const DESCRIBED_FIXTURE: &str = "described_1.snd";

/// `name`'s fixture bytes as written: a library Sound carries its stamp.
fn written(name: &str, s: &Sound) -> Vec<u8> {
    if name != LIBRARY_FIXTURE && name != DESCRIBED_FIXTURE {
        return encode(s);
    }
    let note = (name == DESCRIBED_FIXTURE)
        .then(|| Note::new("PLAY SOFT FOR PAD, HARD FOR BRASS").unwrap());
    let h = Header {
        kind: FileKind::Sound,
        generation: Generation::FIRST,
        name: Some(s.name),
    };
    let mut sink = VecSink(Vec::new());
    let stamp = BuildStamp::new("0.1.0", "dev", false);
    write_file(&mut sink, &h, &mut |w| {
        encode_library_sound(s, &stamp, note.as_ref(), w)
    })
    .unwrap();
    sink.0
}

/// INIT as the v1 fixtures saved it: OUT LEVEL 0.8 and every operator's
/// RR 8, before ADR 0063 moved them. An old INIT loads as it was saved.
fn v1_init(engine: EngineType) -> Sound {
    let mut s = Sound::plain_init(engine);
    s.params.out.volume = 0.8;
    if let Some(algo) = s.params.algo_mut() {
        for o in &mut algo.ops {
            o.rr = 8;
        }
    }
    s
}

/// TAPE's INIT as TAPE Task 12 saved it: LENGTH 1, before INIT's LOOP
/// took 0.8 (private #698).
fn v1_init_tape() -> Sound {
    let mut s = Sound::plain_init(EngineType::Tape);
    s.params.tape_mut().expect("a TAPE Sound").size = 1.0;
    s
}

fn path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/v1")
        .join(name)
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(path(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// Creates `path` with `bytes`, refusing an existing file: re-recording a
/// frozen fixture means deleting it on purpose.
fn write_new(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?
        .write_all(bytes)
}

/// Creates `name` unless it exists; `false` when it was already there.
fn write_fixture(name: &str, bytes: &[u8]) -> bool {
    match write_new(&path(name), bytes) {
        Ok(()) => true,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            println!("kept   {name}");
            false
        }
        Err(e) => panic!("{name}: {e}"),
    }
}

/// Run once with `FIXTURE_WRITE=1 cargo test -p chimera-core --test
/// codec_compat_test -- --ignored --nocapture`, then commit the files and
/// paste the printed rows into the tables. Frozen from there on: a fixture
/// that exists is kept, so a later one is added by the same run.
#[test]
#[ignore]
fn write_v1_fixtures() {
    assert!(
        std::env::var_os("FIXTURE_WRITE").is_some(),
        "FIXTURE_WRITE=1"
    );
    let sys = system_file(&system_fixture_settings());
    if write_fixture(SYSTEM_FIXTURE, &sys) {
        println!("system ({}, {:#018x}),", sys.len(), fnv1a_bytes(&sys));
    }
    let midi = system_file(&system_midi_fixture_settings());
    if write_fixture(SYSTEM_MIDI_FIXTURE, &midi) {
        println!(
            "system midi ({}, {:#018x}),",
            midi.len(),
            fnv1a_bytes(&midi)
        );
    }
    let prj = encode_project(&fixture_project());
    if write_fixture(PROJECT_FIXTURE, &prj) {
        println!("project ({}, {:#018x}),", prj.len(), fnv1a_bytes(&prj));
        let (mut p, _) = Project::boxed();
        decode_project(&prj, &mut p).unwrap();
        println!("fx");
        for b in FX_BLOCKS {
            let blk = part_block(
                &p.part(PartId::ALL[0]).sound,
                &p.part(PartId::ALL[0]).mix,
                &p.perf().fx,
                b,
            );
            println!(
                "    ({}, &{:?}),",
                b.disk_code().unwrap(),
                values(&*blk.unwrap())
            );
        }
        println!("mix");
        for id in PartId::ALL {
            println!("    &{:?},", values(&p.part(id).mix));
        }
    }
    for (name, s) in sources() {
        let bytes = written(&name, &s);
        if !write_fixture(&name, &bytes) {
            continue;
        }
        let d = decode(&bytes).unwrap();
        let h = fnv1a(&render_sound(&d.params, &d.mod_state));
        println!("render (\"{name}\", {h:#018x}),");
        println!(
            "bytes  (\"{name}\", {}, {:#018x}),",
            bytes.len(),
            fnv1a_bytes(&bytes)
        );
    }
}

#[test]
fn write_new_refuses_an_existing_file() {
    let p = std::env::temp_dir().join(format!("chimera_fixture_{}", std::process::id()));
    write_new(&p, b"x").unwrap();
    let e = write_new(&p, b"y").unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::AlreadyExists);
    assert_eq!(std::fs::read(&p).unwrap(), b"x");
    std::fs::remove_file(&p).unwrap();
}

fn fnv1a_bytes(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf2_9ce4_8422_2325, |h, &c| {
        (h ^ u64::from(c)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// Each fixture's length and FNV-1a over its bytes: a file regenerated in a
/// newer format fails here, whatever it decodes to.
const FIXTURE_BYTES: &[(&str, usize, u64)] = &[
    ("factory_0.snd", 1159, 0xfd931b0991bfb5db),
    ("factory_1.snd", 1159, 0x38576e610ebea813),
    ("factory_2.snd", 1159, 0x57487b1534947f88),
    ("factory_3.snd", 1159, 0x45fba569228a4998),
    ("factory_4.snd", 1159, 0x22cc59f6294be4d3),
    ("factory_5.snd", 1159, 0xc32781ec0bf54c06),
    ("factory_6.snd", 1175, 0xd2f10cb6fe350953),
    ("factory_7.snd", 1159, 0xc0d43d4e79a25648),
    ("init_algo.snd", 1159, 0x44acd895ff6f6af5),
    ("init_modal.snd", 1159, 0xd122f91342eff62a),
    // Written sparse (pool Task 2), at TAPE Task 12.
    ("init_tape.snd", 160, 0xc6205acfbcaf2836),
    ("library_1.snd", 257, 0xa89d3e8a322ca1fa),
    ("described_1.snd", 269, 0x893658c9cf138330),
    // Written sparse, at VA Task 10.
    ("init_va.snd", 151, 0x63ec203363dcfe8c),
];

/// Every v1 `.snd` fixture, `library_1.snd` included, loads through the
/// library read (`LibraryDecoder` under `load_ab_in_place`) to the Sound
/// the plain decode gives.
#[test]
fn v1_fixtures_load_through_the_library_path() {
    use chimera_core::storage::{LibId, LibraryDecoder, Side, library_file, load_ab_in_place};
    use chimera_hal::store::{Dir, Store};
    use chimera_hal::testkit::MemStore;

    let id = LibId::new(1).unwrap();
    for (name, _) in sources() {
        let bytes = fixture(&name);
        let mut st = MemStore::new(1);
        let vol = st.mount().unwrap();
        st.make_dir(vol, Dir::Chimera).unwrap();
        st.make_dir(vol, Dir::Sounds).unwrap();
        st.write(vol, library_file(id).side(Side::A), &mut |w| w.put(&bytes))
            .unwrap();
        let mut got = Sound::neutral(EngineType::Algo);
        let mut kept = chimera_core::midi_map::KeptMap::EMPTY;
        let mut d = LibraryDecoder::new(&mut got, &mut kept);
        Card::new()
            .run(&mut st, |s, r| {
                load_ab_in_place(s, r, library_file(id), &mut d)
            })
            .unwrap()
            .result
            .unwrap();
        assert_eq!(d.skips(), 0, "{name}");
        assert!(got.bits_eq(&decode(&bytes).unwrap()), "{name}");
    }
}

/// `system.sys`'s length and FNV-1a.
const SYSTEM_FIXTURE_BYTES: (usize, u64) = (65, 0xf544fe6fdcbdda8c);

/// `system_midi.sys`'s length and FNV-1a.
const SYSTEM_MIDI_FIXTURE_BYTES: (usize, u64) = (75, 0x4b20b5e9de7cbffc);

/// The v1 project fixture, written from `fixture_project`.
const PROJECT_FIXTURE: &str = "project.prj";

/// `project.prj`'s length and FNV-1a.
const PROJECT_FIXTURE_BYTES: (usize, u64) = (20624, 0x12b9dada0b932378);

/// The project written before the sends moved to the Sound: they sit in the
/// Part's mix (PART 5-7). Task 3 reads it to test the migration. Written once:
/// Part 0 sends `[0.25, 0.5, 0.75]`; Part 1 (a Modal INIT) `[0.5, 0, 0]`; the
/// rest none; the FX as NEW. Its writer left with PART 5-7.
const SENDS_FIXTURE: &str = "sends.prj";

/// `sends.prj`'s length and FNV-1a.
const SENDS_FIXTURE_BYTES: (usize, u64) = (5353, 0x59724696eec3ac6d);

#[test]
fn sends_fixture_is_frozen() {
    let f = fixture(SENDS_FIXTURE);
    assert_eq!((f.len(), fnv1a_bytes(&f)), SENDS_FIXTURE_BYTES);
}

/// INIT as NEW's pool held it when `project.prj` was written: OUT LEVEL
/// 45/128 and every operator's RR 5 (ADR 0063).
fn prj_init(engine: EngineType) -> Sound {
    let mut s = Sound::plain_init(engine);
    s.params.out.volume = 45.0 / 128.0;
    if let Some(algo) = s.params.algo_mut() {
        for o in &mut algo.ops {
            o.rr = 5;
        }
    }
    s
}

/// Slot 11's edit of `factory_0`.
fn fixture_edits(s: &mut Sound) {
    s.name = SoundName::new("EDITED").unwrap();
    s.params.filter.set(FilterParams::CUTOFF, 2_500.0);
    s.params.out.set(OutParams::VOLUME, 0.5);
}

/// Part 1's further edit, after loading slot 11.
fn fixture_part_edits(s: &mut Sound) {
    s.name = SoundName::new("EDITED AGAIN").unwrap();
    s.params.filter.set(FilterParams::CUTOFF, 900.0);
}

/// NEW, slot 11 an edited copy of slot 0; Part 1 (0-based) from slot 11,
/// then edited; Part 2 from slot 9; delay MIX 0.3; `FIXTURE`.
fn fixture_project() -> Box<Project> {
    let (mut p, t) = Project::boxed();
    let mut s = p.pool().get(SlotId::ALL[0]).unwrap().to_sound();
    fixture_edits(&mut s);
    p.pool_store(SlotId::ALL[11], &s).unwrap();
    for (part, slot) in [(1, 11), (2, 9)] {
        load(
            &mut p,
            t,
            PartSource {
                part: PartId::ALL[part],
                from: PartFrom::Slot(SlotId::ALL[slot]),
            },
        )
        .unwrap();
    }
    fixture_part_edits(p.edit_part(PartId::ALL[1]).sound);
    p.edit_fx().delay.mix = 0.3;
    p.set_name(ProjectName::new("FIXTURE").unwrap());
    p
}

const FX_BLOCKS: [BlockRef; 5] = [
    BlockRef::Chorus,
    BlockRef::Delay,
    BlockRef::Reverb,
    BlockRef::Tape,
    BlockRef::Comp,
];

/// Every `(id, value)` of `blk`, in spec order.
fn values(blk: &dyn Block) -> Vec<(u8, f32)> {
    blk.specs()
        .iter()
        .map(|s| (s.id.0, blk.get(s.id)))
        .collect()
}

/// The FX `project.prj` was written with: (block code, (id, value)*).
const PROJECT_FIXTURE_FX: &[(u8, &[(u8, f32)])] = &[
    (20, &[(0, 0.0), (1, 0.5), (2, 0.5), (3, 0.0)]),
    (
        21,
        &[
            (0, 375.0),
            (1, 0.4),
            (2, 0.15),
            (3, 0.2),
            (4, 0.6),
            (5, 0.3),
            (6, 0.0),
        ],
    ),
    // GRIT (5) is retired: the fixture's 0.3 is skipped.
    (22, &[(1, 0.5), (2, 0.3), (3, 0.5), (4, 0.0)]),
    (23, &[(0, 0.0), (1, 0.5), (2, 0.0), (3, 0.0)]),
    (
        24,
        &[(0, 0.7), (1, 0.0), (2, 0.5), (3, 0.5), (4, 0.0), (5, 1.0)],
    ),
];

/// Each Part's mix in `project.prj`.
const PROJECT_FIXTURE_MIX: [&[(u8, f32)]; 6] = [
    &[
        (0, 0.0),
        (1, 1.0),
        (2, 0.0),
        (3, 0.8),
        (4, 0.0),
        (5, 0.0),
        (6, 0.0),
        (7, 0.0),
    ],
    &[
        (0, 1.0),
        (1, 1.0),
        (2, 0.0),
        (3, 0.8),
        (4, 0.0),
        (5, 0.0),
        (6, 0.0),
        (7, 0.0),
    ],
    &[
        (0, 2.0),
        (1, 1.0),
        (2, 0.0),
        (3, 0.8),
        (4, 0.0),
        (5, 0.0),
        (6, 0.0),
        (7, 0.0),
    ],
    &[
        (0, 3.0),
        (1, 1.0),
        (2, 0.0),
        (3, 0.8),
        (4, 0.0),
        (5, 0.0),
        (6, 0.0),
        (7, 0.0),
    ],
    &[
        (0, 4.0),
        (1, 1.0),
        (2, 0.0),
        (3, 0.8),
        (4, 0.0),
        (5, 0.0),
        (6, 0.0),
        (7, 0.0),
    ],
    &[
        (0, 5.0),
        (1, 1.0),
        (2, 0.0),
        (3, 0.8),
        (4, 0.0),
        (5, 0.0),
        (6, 0.0),
        (7, 0.0),
    ],
];

/// `pinned`'s values in `blk`; a param added since is not pinned.
fn assert_values(blk: &dyn Block, pinned: &[(u8, f32)], what: &str) {
    assert!(!pinned.is_empty(), "{what}: pinned");
    for &(id, v) in pinned {
        assert_eq!(blk.get(ParamId(id)), v, "{what} id {id}");
    }
}

#[test]
fn project_fixture_loads() {
    let f = fixture(PROJECT_FIXTURE);
    assert_eq!((f.len(), fnv1a_bytes(&f)), PROJECT_FIXTURE_BYTES);
    let (mut p, _) = Project::boxed();
    decode_project(&f, &mut p).unwrap();
    assert_eq!(p.meta().name().as_str(), "FIXTURE");

    let slot = |i: usize| p.pool().get(SlotId::ALL[i]).map(|e| e.to_sound());
    for i in 0..V1_FACTORY {
        let want = decode(&fixture(&format!("factory_{i}.snd"))).unwrap();
        assert!(slot(i).unwrap().bits_eq(&want), "slot {i}");
    }
    assert!(slot(8).unwrap().bits_eq(&prj_init(EngineType::Algo)));
    assert!(slot(9).unwrap().bits_eq(&prj_init(EngineType::Modal)));
    let mut edited = decode(&fixture("factory_0.snd")).unwrap();
    fixture_edits(&mut edited);
    assert!(slot(11).unwrap().bits_eq(&edited));
    assert_eq!(p.pool().sound_count(), 11);
    assert!(slot(10).is_none());

    let mut part1 = edited.clone();
    fixture_part_edits(&mut part1);
    let origin = |i: usize| Origin::Slot {
        slot: SlotId::ALL[i],
        generation: p.pool().generation(SlotId::ALL[i]),
        crc: sound_crc(&slot(i).unwrap()),
    };
    for id in PartId::ALL {
        let part = p.part(id);
        let (sound, o) = match id.index() {
            1 => (part1.clone(), origin(11)),
            2 => (prj_init(EngineType::Modal), origin(9)),
            _ => (prj_init(EngineType::Algo), Origin::Init(EngineType::Algo)),
        };
        assert!(part.sound.bits_eq(&sound), "Part {}", id.index());
        assert_eq!(part.origin(), o, "Part {}", id.index());
        assert_values(&part.mix, PROJECT_FIXTURE_MIX[id.index()], "mix");
        // An INIT saved before the default map is no longer INIT.
        let status = match id.index() {
            2 => SoundStatus::Clean,
            _ => SoundStatus::Edited,
        };
        assert_eq!(sound_status(part, p.pool()), status, "Part {}", id.index());
    }

    let first = p.part(PartId::ALL[0]);
    assert_eq!(PROJECT_FIXTURE_FX.len(), FX_BLOCKS.len());
    for (b, &(code, pinned)) in FX_BLOCKS.into_iter().zip(PROJECT_FIXTURE_FX) {
        assert_eq!(b.disk_code(), Some(code));
        let blk = part_block(&first.sound, &first.mix, &p.perf().fx, b).unwrap();
        assert_values(&*blk, pinned, b.disk_ident().unwrap());
    }
    assert_eq!(p.perf().fx.delay.mix, 0.3);
    // Saved before the delay had a TYPE: TAPE, GRAIN's knobs at their
    // defaults (ADR 0202; TAPE's sound is pinned in delay_tape_hash_test).
    let d = p.perf().fx.delay;
    let dflt = chimera_core::dsp::delay::DelayParams::DEFAULT;
    assert_eq!(d.kind(), chimera_core::dsp::delay::DelayType::Tape);
    assert_eq!(d.more, dflt.more);
}

#[test]
fn v1_fixture_bytes_are_frozen() {
    assert_eq!(FIXTURE_BYTES.len(), sources().len());
    let own = [
        (
            SYSTEM_FIXTURE,
            SYSTEM_FIXTURE_BYTES.0,
            SYSTEM_FIXTURE_BYTES.1,
        ),
        (
            SYSTEM_MIDI_FIXTURE,
            SYSTEM_MIDI_FIXTURE_BYTES.0,
            SYSTEM_MIDI_FIXTURE_BYTES.1,
        ),
        (
            PROJECT_FIXTURE,
            PROJECT_FIXTURE_BYTES.0,
            PROJECT_FIXTURE_BYTES.1,
        ),
    ];
    for &(name, len, h) in FIXTURE_BYTES.iter().chain(&own) {
        let f = fixture(name);
        assert_eq!((f.len(), fnv1a_bytes(&f)), (len, h), "{name}");
    }
}

/// FNV-1a of each fixture's render, recorded when the fixtures were written.
const FIXTURE_RENDERS: &[(&str, u64)] = &[
    // Re-recorded, every row, as `golden_test`'s: ADR 0060's DC blocker;
    // SQR BASS and ALGO INIT for the filter's C1 `saturate` (ADR 0063); every
    // row for the harness's 1.6 s release (`OFF_BLOCKS`, ADR 0063); every
    // row for CLEAN's ACCURATE tan and exact divides (private #57); every row for
    // CLEAN's k law and trims (ADR 0096).
    ("factory_0.snd", 0x1cbfa2a144a266a5),
    ("factory_1.snd", 0x1bd3d1c2f05c4f8f),
    ("factory_2.snd", 0x795fd276f0cc224b),
    ("factory_3.snd", 0x8aafe4b466d74229),
    ("factory_4.snd", 0x62fbdd207ea6ef12),
    // Then the voice-end fade (ADR 0096): SQR BASS's −65 dB filter tail.
    // Re-recorded in Task 14: its DRV loads as SOFT with LEVEL cancelling its
    // `MAKE_UP` 0.483 (same loudness, not the same bits).
    ("factory_5.snd", 0xfa8a040324329443),
    ("factory_6.snd", 0x8e3348ab90b89d95),
    // Then the voice-end fade past −80 dB (private #487): its −69 dB DC tail.
    ("factory_7.snd", 0x54f583a5c0edc2d4),
    ("init_algo.snd", 0x39ae97c133decef7),
    // Re-recorded: Modal 2 step A's resonators (spec § Tests), then ADR 0058's gain,
    // then Task 18's DAMP make-up and relative silence (ADR 0056),
    // then the free ring on release (ADR 0062), then CLEAN's ACCURATE tan
    // and exact divides (private #57), and STRING's out_gain 5.7 for it, then
    // CLEAN's k law and trims (ADR 0096).
    ("init_modal.snd", 0x765987bf0ff72ac6),
    // On the rig's second of saw (`common::rig`); re-recorded for TAPE's
    // `out_gain` (ADR 0063, TAPE Task 19), then its smoothstep note-on ramp
    // (private #385), then CLEAN's ACCURATE tan, exact divides, k law and trims
    // (private #57, ADR 0096), then PLAY's FADE release in LOOP (ADR 0170), then
    // AMP's release the one release a note and the fades' power (ADRs 0179,
    // 0182).
    ("init_tape.snd", 0x622941b46488873f),
    // Factory 0's render: the stamp changes no sound.
    ("library_1.snd", 0x1cbfa2a144a266a5),
    // Factory 1's render: the Note changes no sound.
    ("described_1.snd", 0x1bd3d1c2f05c4f8f),
    // On the rig's second of saw, at VA Task 10.
    ("init_va.snd", 0x3739e2ecc6befaf5),
];

#[test]
fn v1_fixtures_render_identically() {
    let names: Vec<_> = sources().into_iter().map(|(n, _)| n).collect();
    assert_eq!(
        names,
        FIXTURE_RENDERS.iter().map(|r| r.0).collect::<Vec<_>>()
    );
    for &(name, want) in FIXTURE_RENDERS {
        let s = decode(&fixture(name)).unwrap();
        assert_eq!(
            fnv1a(&render_sound(&s.params, &s.mod_state)),
            want,
            "{name}"
        );
    }
}

/// The formant fields (spec § 10) load at INIT's values from files that
/// never stored them, and the sound is bit for bit as before.
#[test]
fn old_patches_load_unchanged() {
    for (i, &(name, want)) in FIXTURE_RENDERS.iter().take(V1_FACTORY).enumerate() {
        assert_eq!(name, format!("factory_{i}.snd"));
        let d = decode(&fixture(name)).unwrap();
        let a = d.params.algo();
        assert_eq!(a.ops.map(|o| o.frmt), [69, 83, 111, 123, 123, 123]);
        assert!(
            a.ops
                .iter()
                .all(|o| (o.bw, o.skirt, o.key, o.res, o.vslot) == (72, 1, 0, 0, 0))
        );
        assert_eq!(a.vowel, 50);
        assert_eq!(
            fnv1a(&render_sound(&d.params, &d.mod_state)),
            want,
            "{name}"
        );
    }
}

/// TAPE's engine code is 2 for good (ADR 0045): the frozen INIT loads as
/// TAPE, with its ENV 1 into VCA (`bits_eq` holds while INIT is unchanged;
/// the render row is the lasting pin).
#[test]
fn init_tape_fixture_pins_engine_code_2() {
    use chimera_core::block::DiskCode;
    assert_eq!(EngineType::Tape.disk_code(), 2);
    let s = decode(&fixture("init_tape.snd")).unwrap();
    assert_eq!(s.engine(), EngineType::Tape);
    assert!(s.bits_eq(&v1_init_tape()));
}

/// VA's engine code is 3 for good: the frozen INIT loads as VA.
#[test]
fn init_va_fixture_pins_engine_code_3() {
    use chimera_core::block::DiskCode;
    assert_eq!(EngineType::Va.disk_code(), 3);
    let s = decode(&fixture("init_va.snd")).unwrap();
    assert_eq!(s.engine(), EngineType::Va);
    assert!(s.bits_eq(&Sound::plain_init(EngineType::Va)));
}

/// Every v1 file, saved before STEAL (private #254), steals CUT.
#[test]
fn v1_fixtures_steal_cut() {
    for (name, _) in sources() {
        let s = decode(&fixture(&name)).unwrap();
        assert_eq!(
            s.params.pitch.steal,
            chimera_core::params::Steal::Cut,
            "{name}"
        );
    }
}

/// Holds only while the factory Sounds are unchanged; the render test is the
/// lasting one.
#[test]
fn v1_fixtures_equal_factory() {
    for i in 0..V1_FACTORY {
        let name = format!("factory_{i}.snd");
        let d = decode(&fixture(&name)).unwrap();
        assert!(d.bits_eq(&frozen(i)), "factory_{i}");
    }
}

/// CHOIR, TALK BASS, BREATH and VOX (factory 8–11) encode and decode bit
/// for bit.
#[test]
fn formant_sounds_round_trip() {
    for i in 8..12 {
        let s = factory_sound(i).unwrap();
        assert!(decode(&encode(&s)).unwrap().bits_eq(&s), "F{i}");
    }
}

/// `f` with an unknown record of `len` payload bytes inserted at `at`.
fn with_record(f: &[u8], at: usize, tag: u16, len: usize) -> Vec<u8> {
    let mut f = f.to_vec();
    let mut rec = tag.to_le_bytes().to_vec();
    rec.extend((len as u16).to_le_bytes());
    rec.extend(std::iter::repeat_n(0xA5, len));
    f.splice(at..at, rec);
    fix_crc(&mut f);
    f
}

/// Every record boundary after `Engine` (the first record), and the end.
fn after_engine(f: &[u8]) -> Vec<usize> {
    record_offsets(f)[1..].to_vec()
}

#[test]
fn unknown_non_critical_skipped() {
    for (name, s) in sources() {
        let f = fixture(&name);
        for at in after_engine(&f) {
            let d = decode(&with_record(&f, at, 0x0070, 40)).unwrap();
            assert!(d.bits_eq(&s), "{name} at {at}");
        }
        // Before Engine no record is understood yet.
        let mut t = Sound::neutral(EngineType::Algo);
        let before = record_offsets(&f)[0];
        let f = with_record(&f, before, 0x0070, 40);
        assert_eq!(decode_into(&mut t, &f), Err(FileError::Corrupt), "{name}");
    }
}

/// An old build, which has no `MidiMap`, skips its tag as unknown
/// non-critical (spec § 2): here the tag, with a payload no entry fits.
#[test]
fn midi_map_tag_is_non_critical() {
    for (name, s) in sources() {
        let f = fixture(&name);
        for at in after_engine(&f) {
            let d = decode(&with_record(&f, at, 0x001E, 40)).unwrap();
            assert!(d.bits_eq(&s), "{name} at {at}");
        }
    }
}

#[test]
fn unknown_critical_greys() {
    for (name, _) in sources() {
        let f = fixture(&name);
        for at in record_offsets(&f) {
            let f = with_record(&f, at, 0x8070, 40);
            let mut t = factory_sound(3).unwrap();
            assert_eq!(
                decode_into(&mut t, &f),
                Err(FileError::NeedsNewerFirmware),
                "{name} at {at}"
            );
            assert!(t.bits_eq(&factory_sound(3).unwrap()), "{name} at {at}");
        }
    }
}
#[test]
fn truncated_bad_crc_bad_magic_leave_target() {
    for (name, _) in sources() {
        let good = fixture(&name);
        let mut cases: Vec<(&str, Vec<u8>, FileError)> = Vec::new();
        for cut in [
            0,
            10,
            31,
            32,
            60,
            good.len() / 2,
            good.len() - 4,
            good.len() - 1,
        ] {
            let want = if cut < 32 {
                FileError::Truncated
            } else {
                FileError::BadCrc
            };
            cases.push(("cut", good[..cut].to_vec(), want));
        }
        for at in [
            4,
            6,
            8,
            12,
            28,
            40,
            good.len() / 2,
            good.len() - 5,
            good.len() - 1,
        ] {
            let mut f = good.clone();
            f[at] ^= 0x01;
            cases.push(("flip", f, FileError::BadCrc));
        }
        let mut f = good.clone();
        f[0] ^= 0xFF;
        cases.push(("magic, stale crc", f, FileError::BadCrc));
        for (what, f, want) in cases {
            let mut t = factory_sound(3).unwrap();
            assert_eq!(decode_into(&mut t, &f), Err(want), "{name} {what}");
            assert!(t.bits_eq(&factory_sound(3).unwrap()), "{name} {what}");
        }
        // A bad magic under a valid CRC is the one verdict a bad file gets.
        let mut f = good.clone();
        f[0] ^= 0xFF;
        fix_crc(&mut f);
        let mut t = factory_sound(3).unwrap();
        assert_eq!(decode_into(&mut t, &f), Err(FileError::BadMagic), "{name}");
        assert!(t.bits_eq(&factory_sound(3).unwrap()), "{name}");
    }
}

/// A v1 Modal block in `mode`: every old id, DECAY at `decay`.
fn v1_modal(mode: ResonatorMode, decay: f32) -> Vec<u8> {
    let mut p = vec![1, 0];
    p.extend(u32::from(mode as u8).to_le_bytes());
    let reals = [0.6, decay, 0.9, 0.4, 0.7, 0.5, 0.35, 1.0, 0.1, 0.2, 0.3];
    for (id, v) in (1u8..).zip(reals) {
        p.push(id);
        p.extend(f32::to_le_bytes(v));
    }
    p
}

fn decode_modal(payload: &[u8]) -> ParamSnapshot {
    let mut snap = ParamSnapshot::for_engine(EngineType::Modal);
    decode_block(payload, MIGRATIONS, TRANSLATIONS, Some(&mut snap)).unwrap();
    snap
}

/// Spec § 3: DECAY → DAMP, STIFF or INHARM → STRUCTURE, FDBK dropped; the
/// string models' BRIGHT flips to the new direction. BANK's BURST is its
/// EXCITE; Bowed loads its old sound, now in tune (private #240, ADR 0064).
#[test]
fn old_modal_patches_translate() {
    use ResonatorMode::{Bowed, Modal, String, Sympathetic};
    let init = decode(&fixture("init_modal.snd")).unwrap();
    assert!(init.bits_eq(&v1_init(EngineType::Modal)));
    for mode in [String, Modal, Bowed, Sympathetic] {
        let snap = decode_modal(&v1_modal(mode, 0.2));
        let m = snap.modal();
        let (damp, structure) = match mode {
            Modal => (0.2, 0.7),
            String | Bowed => (damp_from_v1_decay(0.2), 0.35),
            Sympathetic => (damp_from_v1_decay(0.2), 0.7),
        };
        let bright = if mode == Modal { 0.9 } else { 1.0 - 0.9 };
        // v1 Bowed never read them: the old sound's values.
        let (damp, bright, pos) = if mode == Bowed {
            (damp_for(0.12), 1.0, 0.0)
        } else {
            (damp, bright, 0.4)
        };
        assert_eq!((m.damp, m.structure), (damp, structure), "{mode:?}");
        assert_eq!(
            (m.excite, m.bright, m.pos, m.body),
            (0.6, bright, pos, 0.5),
            "{mode:?}"
        );
        // The exciters' hidden values; an old strike keeps its length.
        assert_eq!((m.color, m.force, m.speed), (0.8, 0.5, 0.5), "{mode:?}");
        let burst = if mode == Modal { 0.6 } else { 0.8 };
        assert_eq!(m.burst, burst, "{mode:?}");
        assert_eq!((m.ens_depth, m.ens_rate, m.ens_mix), (0.1, 0.2, 0.3));
        assert_eq!((m.couple, m.halo, m.modes), (0.25, 0.25, BankModes::M32));
    }
}

/// A v1 Bowed patch on the one-loop bow restored in tune (ADR 0064):
/// re-recorded deliberately, then for BRIGHT on the output (its BRIGHT 1
/// no longer opens the loop); its level is `out_gain`'s now, at the VCA.
const BOWED_V1_HELD: u64 = 0x9fb6_8f3a_568a_5b83;
const BOWED_V1_RELEASED: u64 = 0xbe49_7c66_9987_19cf;

/// A v1 Bowed patch plays at its note.
#[test]
fn a_v1_bowed_patch_bows_in_tune() {
    let snap = decode_modal(&v1_modal(ResonatorMode::Bowed, 0.2));
    let second = SR as usize / BLOCK_SIZE;
    let held = play_modal_at(snap.modal(), 48, 127, second, 0);
    let f0 = note_to_freq(48);
    let s = &held[SR as usize / 2..];
    let cents = 1200.0 * (fundamental_hz(s, f0 as f64) / f0 as f64).log2();
    // Bowed's gate (spec § 2 BOWED): a bow moves its pitch a few cents.
    assert!(cents.abs() < 5.0, "{cents:+.2} cents");
    assert!(octave_clear(s, f0), "an octave low");
    let released = play_modal_at(snap.modal(), 48, 127, second, second / 2);
    assert_eq!(fnv1a(&held), BOWED_V1_HELD);
    assert_eq!(fnv1a(&released), BOWED_V1_RELEASED);
}

/// Review focus 4: FDBK 1 at DECAY 0, today's longest, once ran away. It
/// now loads as a plain long STRING.
#[test]
fn an_old_fdbk_1_patch_loads_stable() {
    let snap = decode_modal(&v1_modal(ResonatorMode::String, 0.0));
    let out = play_modal(snap.modal(), 36, 30 * SR as usize / BLOCK_SIZE, 0);
    assert_stable(&out, 1.0, 1.0, "STRING, FDBK 1");
}
