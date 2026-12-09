// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The factory DRUM kits (`tools/factory-sounds/drum.toml`): a kit's
//! lines build its `Kit` by the editor's addresses, its groove parses,
//! each bad line fails with its line, and the built file loads from the
//! FACTORY shelf with its kit.

use chimera_core::dsp::drum::groups::VoiceGroups;
use chimera_core::dsp::drum::types::{ChokeGroup, Kit, Knob, Machine, PadId, PadMachine, Tonal};
use chimera_core::params::EngineType;
use chimera_core::project::{
    LibPage, LibraryPart, PageAt, PartFrom, PartId, PartSource, Project, ReplaceGuard, Shelf,
    list_library, read_library_sound,
};
use chimera_core::storage::{BuildStamp, Card, sound_crc};
use chimera_desktop::factory_sounds::{build, source};
use chimera_hal::store::{Dir, FileName, Store};
use chimera_hal::testkit::MemStore;

const STAMP: BuildStamp = BuildStamp::new("0.4.1", "1a2b3c4d", false);
const SOURCES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../tools/factory-sounds");

/// A valid kit; each bad test changes one line.
const KIT: &str = r#"[[sound]]
id = "S9100299"
name = "TEST KIT"
engine = "DRUM"
note = "A TEST KIT"
demo = "poly"
plays = ""
home = "C4"
groove = "120: 1 x...x...x...x...; 8 x.x.x.x.x.x.x.x."
KIT.TONAL = "02"
PAD2.MACHINE = "PLAIN SINE"
PAD2.KNOB_A = "90"
PAD2.LEVEL = "100"
PAD2.PAN = "-20"
PAD2.CHOKE = "OFF"
PAD2_FLT.MODE = "BP2"
PAD2_RT1.SOURCE = "LFO"
PAD2_RT1.AMOUNT = "-40"
"#;

fn with(number: usize, line: &str) -> String {
    KIT.lines()
        .enumerate()
        .map(|(at, was)| if at + 1 == number { line } else { was })
        .collect::<Vec<_>>()
        .join("\n")
}

fn run(text: &str) -> Result<Vec<source::Source>, String> {
    let sources = source::parse(text, "bad.toml")?;
    source::check(&sources)?;
    Ok(sources)
}

fn fails(text: &str, line: usize, what: &str) {
    let err = run(text).expect_err("a bad kit must fail");
    assert!(
        err.contains(&format!("bad.toml:{line}:")) && err.contains(what),
        "want bad.toml:{line} naming {what}, got: {err}"
    );
}

#[test]
fn a_kit_starts_from_the_tone_kit_and_takes_its_lines() {
    let kit_src = &run(KIT).unwrap()[0];
    assert_eq!(kit_src.engine, EngineType::Drum);
    let kit = &kit_src.kit;
    assert_eq!(kit.tonal(), Tonal::Pad(PadId::ALL[1]));
    let pad = kit.pad(PadId::ALL[1]);
    assert_eq!(pad.machine(), PadMachine::Machine(Machine::PlainSine));
    assert_eq!(pad.knobs().get(Knob::A).get().get(), 90);
    assert_eq!(pad.level().get(), 100);
    assert_eq!(pad.pan().get(), -20);
    assert_eq!(pad.choke(), ChokeGroup::Off);
    assert_eq!(
        pad.sound()
            .routes()
            .route(chimera_core::dsp::drum::sound::RouteId::ALL[0])
            .amount()
            .get(),
        -40
    );
    // Every other pad is the TONE kit's (`Kit::tone`, INIT's before ADR 0387).
    for other in PadId::ALL
        .into_iter()
        .filter(|&other| other != PadId::ALL[1])
    {
        assert_eq!(kit.pad(other), Kit::tone().pad(other));
    }
    let groove = kit_src.groove.as_ref().unwrap();
    assert_eq!(groove.bpm, 120.0);
    assert_eq!(groove.steps(), 16);
    assert_eq!(groove.rows[1].0, PadId::ALL[7]);
    assert_eq!(&groove.rows[0].1[..5], &[100, 0, 0, 0, 100]);
}

#[test]
fn bad_kit_lines_fail_with_their_line() {
    fails(
        &with(11, "PAD2.MACHINE = \"TONE BONGO\""),
        11,
        "unknown value TONE BONGO",
    );
    // PLAIN SINE has no knob E: nothing is stored.
    fails(&with(12, "PAD2.KNOB_E = \"90\""), 12, "is stored as 0");
    fails(&with(12, "PAD2.KNOB_A = \"128\""), 12, "is stored as 127");
    fails(&with(12, "PAD13.KNOB_A = \"9\""), 12, "not a kit address");
    fails(&with(10, "KIT.TONAL = \"13\""), 10, "unknown value 13");
    fails(&with(9, "groove = \"120: 1 x...\""), 9, "16 or 32");
    fails(
        &with(9, "groove = \"120: 1 ................\""),
        9,
        "no hit",
    );
    fails(
        &with(9, "groove = \"20: 1 x...............\""),
        9,
        "40-300 BPM",
    );
    fails(
        &with(9, "groove = \"120: 13 x...............\""),
        9,
        "pad 13",
    );
    let va = with(4, "engine = \"VA\"").replace("groove = ", "# groove = ");
    fails(&va, 10, "a kit line; this Sound is VA");
}

#[test]
fn a_machine_after_its_pads_knob_lines_fails() {
    // MACHINE resets the pad's knobs: after PAD3.KNOB_A it would undo it.
    let late = format!("{KIT}PAD3.KNOB_A = \"60\"\nPAD3.MACHINE = \"TONE TOM\"\n");
    let err = run(&late).unwrap_err();
    assert!(
        err.contains("bad.toml:20:") && err.contains("comes first"),
        "{err}"
    );
    // Before them, and after another pad's, it is fine (PAD2's above).
    run(&format!(
        "{KIT}PAD3.MACHINE = \"TONE TOM\"\nPAD3.KNOB_A = \"60\"\n"
    ))
    .unwrap();
}

/// A golden kit builds to committed bytes (beside ALGO's `golden.A`): a
/// kit codec change is a byte diff.
#[test]
fn golden_kit_builds_to_committed_bytes() {
    let dir = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/factory_sounds/"
    );
    let text = std::fs::read_to_string(format!("{dir}golden_drum.toml")).unwrap();
    let sources = source::parse(&text, "golden_drum.toml").unwrap();
    let bytes = source::file_bytes(&sources[0], &STAMP).unwrap();
    let path = format!("{dir}golden_drum.A");
    if std::env::var_os("GOLDEN_RECORD").is_some() {
        std::fs::write(&path, &bytes).unwrap();
    }
    assert_eq!(
        bytes,
        std::fs::read(&path).unwrap(),
        "GOLDEN_RECORD=1 rewrites"
    );
}

#[test]
fn a_kit_needs_a_groove() {
    let err = run(&with(9, "")).unwrap_err();
    assert!(err.contains("needs a groove"), "{err}");
}

#[test]
fn a_kit_past_eight_voice_groups_fails() {
    // INIT's eight, with pad 3 out of A: nine.
    let nine = format!("{KIT}PAD3.CHOKE = \"OFF\"\n");
    let err = run(&nine).unwrap_err();
    assert!(err.contains("9 voice groups"), "{err}");
}

#[test]
fn every_committed_kit_fits_eight_voice_groups_and_has_a_groove() {
    let all = build::sources(std::path::Path::new(SOURCES)).unwrap();
    let kits: Vec<_> = all
        .iter()
        .filter(|src| src.engine == EngineType::Drum)
        .collect();
    assert!(kits.len() >= 8, "{} kits", kits.len());
    for src in kits {
        let name = src.name.as_str();
        assert!(VoiceGroups::of(&src.kit) <= VoiceGroups::MAX, "{name}");
        assert!(src.groove.is_some(), "{name}");
    }
}

/// The approval binds the kit and the groove too.
#[test]
fn a_kit_or_groove_change_moves_the_approval_crc() {
    let base = source::approval_crc(&run(KIT).unwrap()[0]).unwrap();
    let knob = source::approval_crc(&run(&with(12, "PAD2.KNOB_A = \"91\"")).unwrap()[0]).unwrap();
    let tempo = source::approval_crc(
        &run(&with(
            9,
            "groove = \"121: 1 x...x...x...x...; 8 x.x.x.x.x.x.x.x.\"",
        ))
        .unwrap()[0],
    )
    .unwrap();
    assert_ne!(base, knob);
    assert_ne!(base, tempo);
}

/// Every committed kit's file, put on a card as the factory pack puts it,
/// lists on the FACTORY shelf and loads into a Part with its kit.
#[test]
fn every_committed_kit_loads_from_the_factory_shelf_with_its_kit() {
    let all = build::sources(std::path::Path::new(SOURCES)).unwrap();
    for src in all.iter().filter(|src| src.engine == EngineType::Drum) {
        let bytes = source::file_bytes(src, &STAMP).unwrap();
        let mut st = MemStore::new(1);
        let vol = st.mount().unwrap();
        st.make_dir(vol, Dir::Chimera).unwrap();
        st.make_dir(vol, Dir::Sounds).unwrap();
        let stem = format!("{}", src.id);
        let name = FileName::new(Dir::Sounds, stem.as_bytes(), b"A").unwrap();
        st.write(vol, name, &mut |sink| sink.put(&bytes)).unwrap();

        let mut page = Box::new(LibPage::EMPTY);
        list_library(
            &mut Card::new(),
            &mut st,
            Shelf::Factory,
            PageAt::First,
            &mut page,
        )
        .out
        .unwrap();
        let entry = page.entries().iter().flatten().next().expect("listed");
        let file = page.file(entry).unwrap();

        let (mut project, template) = Project::boxed();
        let p1 = PartId::ALL[0];
        let init = PartSource {
            part: p1,
            from: PartFrom::Init(EngineType::Algo),
        };
        let confirmed = match ReplaceGuard::check(&project, template, init) {
            Ok(confirmed) => confirmed,
            Err(asked) => asked.into_pending().anyway(&project),
        };
        project.replace_part(confirmed).unwrap();
        let confirmed =
            match ReplaceGuard::check(&project, template, LibraryPart { part: p1, file }) {
                Ok(confirmed) => confirmed,
                Err(asked) => asked.into_pending().anyway(&project),
            };
        let confirmed = match ReplaceGuard::kit(&project, template, confirmed) {
            Ok(confirmed) => confirmed,
            Err(asked) => asked.into_pending().anyway(&project),
        };
        let read = read_library_sound(&mut Card::new(), &mut st, &mut project, confirmed)
            .out
            .expect("read");
        project.adopt(read, None).expect("adopt");
        assert_eq!(
            project.part(p1).sound.engine(),
            EngineType::Drum,
            "{}",
            src.name.as_str()
        );
        assert_eq!(project.kit(p1), &src.kit, "{}", src.name.as_str());
        assert_eq!(
            sound_crc(&project.part(p1).sound),
            sound_crc(&source::to_sound(src).unwrap()),
            "{}",
            src.name.as_str()
        );
    }
}

/// Every factory kit's groove passes the kit QA's limiter gate (ADR 0382:
/// DRUM plays 9 dB up and each kit's `trim` holds its groove under
/// `LIMIT_SINGLE_DB`).
#[test]
fn every_factory_kit_groove_passes_the_limiter_gate() {
    use chimera_desktop::factory_sounds::qa::{kit, measure::LIMIT_SINGLE_DB};
    let all = build::sources(std::path::Path::new(SOURCES)).unwrap();
    let kits: Vec<_> = all
        .iter()
        .filter(|s| s.engine == EngineType::Drum)
        .collect();
    assert!(!kits.is_empty());
    for src in kits {
        let limited = kit::groove_limited_db(src).unwrap();
        assert!(
            limited <= LIMIT_SINGLE_DB,
            "{}: its groove limited {limited:.2} dB, over {LIMIT_SINGLE_DB}",
            src.name.as_str()
        );
    }
}

/// The trims ADR 0382 measured: each kit's highest `trim`, to 0.1 dB, its
/// groove under the limiter gate, with its groove's peak and RMS before
/// (DRUM 9 dB down at the old trim) and after. `--ignored --nocapture`.
#[test]
#[ignore = "measures ADR 0382's trims"]
fn measure_kit_trims() {
    use chimera_desktop::factory_sounds::qa::{kit, measure::LIMIT_SINGLE_DB};
    let all = build::sources(std::path::Path::new(SOURCES)).unwrap();
    for src in all.iter().filter(|s| s.engine == EngineType::Drum) {
        let at = |trim: f32| {
            let mut trimmed = src.clone();
            trimmed.trim = trim;
            trimmed
        };
        let today = kit::groove_peak_rms(&at(src.trim - 9.0)).unwrap();
        let limited = |trim: f32| kit::groove_limited_db(&at(trim)).unwrap();
        let mut trim = src.trim;
        while limited(trim) > LIMIT_SINGLE_DB {
            trim -= 1.0;
        }
        while limited(trim + 0.1) <= LIMIT_SINGLE_DB && trim + 0.1 <= src.trim + 1e-3 {
            trim += 0.1;
        }
        let trim = (trim * 10.0).round() / 10.0;
        let after = kit::groove_peak_rms(&at(trim)).unwrap();
        println!(
            "{}: trim {:+.1} -> {:+.1} ({:+.1}); untrimmed {:.2} dB limited, trimmed {:.2}; peak {:.1} -> {:.1}, RMS {:.1} -> {:.1}",
            src.name.as_str(),
            src.trim,
            trim,
            trim - src.trim,
            kit::groove_limited_db(src).unwrap(),
            kit::groove_limited_db(&at(trim)).unwrap(),
            today.0,
            after.0,
            today.1,
            after.1
        );
    }
}

/// The factory NIMBLE kit (ADR 0381) is `Kit::nimble`, line for line.
#[test]
fn the_nimble_kit_is_kit_nimble() {
    let all = build::sources(std::path::Path::new(SOURCES)).unwrap();
    let nimble = all
        .iter()
        .find(|src| src.name.as_str() == "NIMBLE")
        .expect("drum.toml holds NIMBLE");
    assert_eq!(nimble.kit, Kit::nimble());
}

/// The kits inspired by the 606, 808 and 909 on the NIMBLE line: each
/// one's groove, dry through the limiter, pinned. `GOLDEN_RECORD=1`
/// prints them.
#[test]
fn the_oh_kits_grooves_are_pinned() {
    use chimera_desktop::factory_sounds::qa::kit;
    const WANT: [(&str, u64); 3] = [
        ("6OH6", 0xee4c_1996_058e_87fd),
        ("8OH8", 0xf059_9881_5a13_c1e9),
        ("9OH9", 0x051a_7bab_8ee3_7b21),
    ];
    let all = build::sources(std::path::Path::new(SOURCES)).unwrap();
    for (name, want) in WANT {
        let src = all.iter().find(|src| src.name.as_str() == name).unwrap();
        let got = kit::groove_render(src).unwrap().iter().fold(
            0xcbf2_9ce4_8422_2325_u64,
            |hash, sample| {
                sample
                    .to_bits()
                    .to_le_bytes()
                    .iter()
                    .fold(hash, |hash, byte| {
                        (hash ^ u64::from(*byte)).wrapping_mul(0x100_0000_01b3)
                    })
            },
        );
        if std::env::var_os("GOLDEN_RECORD").is_some() {
            println!("{name}: {got:#018x}");
            continue;
        }
        assert_eq!(got, want, "{name}: GOLDEN_RECORD=1 prints it");
    }
}

/// Every factory kit passes the kit QA, and its pad gates are exempt on
/// exactly its NONE pads (ADR 0381): a NONE pad has nothing to hear, every
/// other pad is measured.
#[test]
fn every_factory_kit_passes_qa_and_exempts_only_its_none_pads() {
    use chimera_desktop::factory_sounds::qa::{Check, kit, measure::Verdict};
    let all = build::sources(std::path::Path::new(SOURCES)).unwrap();
    let kits: Vec<_> = all
        .iter()
        .filter(|s| s.engine == EngineType::Drum)
        .collect();
    assert!(!kits.is_empty());
    for src in kits {
        let name = src.name.as_str();
        let report = kit::gates(src).unwrap();
        for pad in PadId::ALL {
            let none = match src.kit.pad(pad).machine() {
                PadMachine::None => true,
                PadMachine::Machine(_) => false,
            };
            let verdicts: Vec<_> = report
                .gates
                .iter()
                .filter(|gate| gate.check == Check::Pad(pad))
                .map(|gate| &gate.verdict)
                .collect();
            assert_eq!(verdicts.len(), 1, "{name}: pad {pad:?} has one pad gate");
            assert_eq!(
                matches!(verdicts[0], Verdict::Exempt(_)),
                none,
                "{name}: pad {pad:?} exempt exactly when NONE"
            );
        }
        let failed: Vec<_> = report
            .gates
            .iter()
            .filter(|gate| gate.verdict == Verdict::Fail)
            .map(|gate| format!("{:?} {:.2}", gate.check, gate.value))
            .collect();
        assert!(report.passes(), "{name} fails QA: {failed:?}");
    }
}

/// QA's every gate on the NIMBLE-line kits.
#[test]
#[ignore = "prints the kit gates"]
fn nimble_line_kits_gates() {
    use chimera_desktop::factory_sounds::qa::kit;
    let all = build::sources(std::path::Path::new(SOURCES)).unwrap();
    for name in ["NIMBLE", "6OH6", "8OH8", "9OH9"] {
        let src = all.iter().find(|src| src.name.as_str() == name).unwrap();
        let report = kit::gates(src).unwrap();
        for gate in &report.gates {
            println!(
                "{name} {:?} {:.2} {:?}",
                gate.check, gate.value, gate.verdict
            );
        }
    }
}
