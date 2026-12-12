// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! factory-zip packs the whole card set, or refuses
//! (tools/test_factory_zip.py's cases).

use super::*;
use crate::testdir::TestDir;
use serde_json::json;

/// A public set of 18 Sounds (the 16 ports among them) and 2 projects, a
/// TAPE set of 2 Sounds playing `sources`, and the five engine maps.
fn builds(dir: &TestDir, sources: &[&str]) -> (PathBuf, PathBuf, PathBuf) {
    let root = dir.path();
    let (public, tapes, maps) = (root.join("public"), root.join("tapes"), root.join("maps"));
    let made = |path: PathBuf, bytes: &[u8]| {
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("a folder");
        std::fs::write(path, bytes).expect("a file");
    };
    for stem in ENGINE_MAPS {
        made(maps.join(format!("CHIMERA/MAPS/{stem}.A")), b"m");
    }
    for number in 10..28 {
        made(
            public.join(format!("CHIMERA/SOUNDS/S91000{number:02}.A")),
            b"s",
        );
    }
    for number in [1, 2] {
        made(
            public.join(format!("CHIMERA/PROJECTS/P000000{number}.A")),
            b"p",
        );
    }
    made(
        public.join("manifest.json"),
        json!({"sounds": vec![json!({}); 18], "projects": vec![json!({}); 2]})
            .to_string()
            .as_bytes(),
    );
    for crc in sources {
        made(tapes.join(format!("{crc}.SRC")), b"x");
    }
    let sounds: Vec<Value> = sources
        .iter()
        .enumerate()
        .map(|(idx, crc)| json!({"file": format!("S900000{}.A", idx + 1), "source": crc}))
        .collect();
    for sound in &sounds {
        made(tapes.join(sound["file"].as_str().expect("a file")), b"t");
    }
    let tape_manifest = json!({"sources": sources.iter().map(|crc| json!({"crc": crc})).collect::<Vec<_>>(), "sounds": sounds});
    made(
        tapes.join("manifest.json"),
        tape_manifest.to_string().as_bytes(),
    );
    (public, tapes, maps)
}

const SOURCES: [&str; 2] = ["0BADF00D", "12345678"];

fn packed(dir: &TestDir) -> Result<Vec<String>, String> {
    let (public, tapes, maps) = builds(dir, &SOURCES);
    pack(&public, &tapes, &maps, &dir.path().join("f.zip"))
}

fn refused(dir: &TestDir) -> String {
    let (public, tapes, maps) = (
        dir.path().join("public"),
        dir.path().join("tapes"),
        dir.path().join("maps"),
    );
    pack(&public, &tapes, &maps, &dir.path().join("f.zip")).expect_err("refused")
}

#[test]
fn one_chimera_root_with_every_sound_source_and_project() {
    let dir = TestDir::new("zip-whole");
    let counts = packed(&dir).expect("packed");
    assert_eq!(
        counts,
        [
            "CHIMERA/SOUNDS: 20",
            "CHIMERA/TAPES: 2",
            "CHIMERA/PROJECTS: 2",
            "CHIMERA/MAPS: 5"
        ],
        "counts"
    );
    let data = std::fs::read(dir.path().join("f.zip")).expect("the zip");
    let found = names(&data).expect("names");
    assert!(
        found.iter().all(|name| name.starts_with("CHIMERA/")),
        "{found:?}"
    );
    for want in ["CHIMERA/TAPES/0BADF00D.SRC", "CHIMERA/TAPES/12345678.SRC"] {
        assert!(found.iter().any(|name| name == want), "{want}");
    }
    for stem in ENGINE_MAPS {
        assert!(found.contains(&format!("CHIMERA/MAPS/{stem}.A")), "{stem}");
    }
}

#[test]
fn every_entry_inflates_to_its_file() {
    let files = vec![
        ("CHIMERA/A".to_owned(), b"hello hello hello".to_vec()),
        ("CHIMERA/B".to_owned(), Vec::new()),
    ];
    let data = zip(&files).expect("zipped");
    assert_eq!(
        names(&data),
        Some(vec!["CHIMERA/A".to_owned(), "CHIMERA/B".to_owned()]),
        "names"
    );
    let mut at = 0;
    for (name, want) in &files {
        assert_eq!(&data[at..at + 4], b"PK\x03\x04", "{name}");
        let field = |offset: usize, width: usize| {
            data[at + offset..at + offset + width]
                .iter()
                .rev()
                .fold(0_usize, |sum, byte| sum << 8 | usize::from(*byte))
        };
        let (packed_len, name_len) = (field(18, 4), field(26, 2));
        assert_eq!(field(14, 4), crc32fast::hash(want) as usize, "{name}'s crc");
        let start = at + 30 + name_len;
        let inflated = miniz_oxide::inflate::decompress_to_vec(&data[start..start + packed_len])
            .expect("inflates");
        assert_eq!(&inflated, want, "{name}");
        at = start + packed_len;
    }
}

#[test]
fn no_map_refuses() {
    let dir = TestDir::new("zip-no-map");
    let (_, _, maps) = builds(&dir, &SOURCES);
    for stem in ENGINE_MAPS {
        std::fs::remove_file(maps.join(format!("CHIMERA/MAPS/{stem}.A"))).expect("removed");
    }
    assert!(refused(&dir).contains("no controller maps"), "no maps");
}

#[test]
fn a_missing_engine_map_refuses() {
    let dir = TestDir::new("zip-engine-map");
    let (_, _, maps) = builds(&dir, &SOURCES);
    std::fs::remove_file(maps.join("CHIMERA/MAPS/DRUME1A7.A")).expect("removed");
    assert!(refused(&dir).contains("no DRUME1A7.A engine map"), "DRUM's");
}

#[test]
fn suggest_refuses() {
    let dir = TestDir::new("zip-suggest");
    let (_, _, maps) = builds(&dir, &SOURCES);
    std::fs::write(maps.join("CHIMERA/MAPS/SUGG05F6.A"), b"m").expect("SUGGEST");
    assert!(refused(&dir).contains("SUGGEST"), "SUGGEST");
}

#[test]
fn a_missing_source_refuses() {
    let dir = TestDir::new("zip-source");
    let (_, tapes, _) = builds(&dir, &SOURCES);
    let path = tapes.join("manifest.json");
    let mut found: Value =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("read")).expect("json");
    found["sources"].as_array_mut().expect("sources").pop();
    std::fs::write(&path, found.to_string()).expect("written");
    assert!(
        refused(&dir).contains("12345678.SRC, not in the zip"),
        "the source"
    );
}

#[test]
fn a_source_missing_on_disk_is_named() {
    let dir = TestDir::new("zip-source-disk");
    let (_, tapes, _) = builds(&dir, &SOURCES);
    std::fs::remove_file(tapes.join("12345678.SRC")).expect("removed");
    assert!(
        refused(&dir).contains("CHIMERA/TAPES/12345678.SRC has no"),
        "named"
    );
}

#[test]
fn a_wrong_sound_count_refuses() {
    let listed: Vec<String> = (10..26)
        .map(|number| format!("CHIMERA/SOUNDS/S91000{number:02}.A"))
        .collect();
    let found = Manifests {
        public: PublicManifest {
            sounds: 17,
            projects: 0,
        },
        tapes: TapeManifest {
            sounds: Vec::new(),
            sources: Vec::new(),
        },
    };
    let bad = problems(&listed, &found);
    assert!(
        bad.iter().any(|line| line == "16 Sounds, not 17"),
        "{bad:?}"
    );
    assert!(bad.iter().any(|line| line == "no TAPE sources"), "{bad:?}");
}

/// The release packs through factory-zip and reads the notes' counts off
/// its output: the recipe's own lines, run on good and bad output.
#[test]
fn the_release_reads_its_counts() {
    let just = std::fs::read_to_string(crate::repo::root().join("Justfile")).expect("the Justfile");
    assert!(
        just.contains("counts=$({{tools}} factory-zip "),
        "the release's call"
    );
    let lines: Vec<&str> = just
        .lines()
        .map(str::trim)
        .filter(|line| {
            line.starts_with("sounds=$(sed")
                || line.starts_with("demos=$(sed")
                || line.contains("counts did not parse")
        })
        .collect();
    assert_eq!(lines.len(), 3, "{lines:?}");
    let run = |counts: &str| {
        std::process::Command::new("bash")
            .arg("-c")
            .arg(format!("{}\necho \"$sounds $demos\"", lines.join("\n")))
            .env("counts", counts)
            .output()
            .expect("bash runs")
    };
    let good = run("CHIMERA/SOUNDS: 512\nCHIMERA/TAPES: 9\nCHIMERA/PROJECTS: 4\nCHIMERA/MAPS: 5");
    assert!(good.status.success(), "{good:?}");
    assert_eq!(
        String::from_utf8_lossy(&good.stdout),
        "512 4\n",
        "the counts"
    );
    for bad in [
        "",
        "CHIMERA/SOUNDS: 512",
        "CHIMERA/SOUNDS: many\nCHIMERA/PROJECTS: 4",
    ] {
        let out = run(bad);
        assert!(!out.status.success(), "{bad:?} passed");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("did not parse"),
            "{bad:?}"
        );
    }
}

/// Another reader takes the writer's zip: `unzip -t` tests every entry's
/// CRC and `unzip -p` gives the bytes back (skipped where unzip isn't
/// installed). `names()` reads only this writer's own directory back.
#[test]
fn unzip_reads_it() {
    if std::process::Command::new("unzip")
        .arg("-v")
        .output()
        .is_err()
    {
        return;
    }
    let dir = TestDir::new("zip-unzip");
    let files = vec![
        (
            "CHIMERA/SOUNDS/S9100010.A".to_owned(),
            b"hello hello hello".repeat(40),
        ),
        ("CHIMERA/MAPS/EMPTY.A".to_owned(), Vec::new()),
    ];
    let path = dir.path().join("f.zip");
    std::fs::write(&path, zip(&files).expect("zipped")).expect("written");
    let tested = std::process::Command::new("unzip")
        .arg("-tq")
        .arg(&path)
        .output()
        .expect("unzip runs");
    assert!(
        tested.status.success(),
        "{}",
        String::from_utf8_lossy(&tested.stdout)
    );
    for (name, want) in &files {
        let out = std::process::Command::new("unzip")
            .arg("-p")
            .arg(&path)
            .arg(name)
            .output()
            .expect("unzip -p runs");
        assert_eq!(&out.stdout, want, "{name}");
    }
}

#[test]
fn a_manifest_missing_a_field_is_refused() {
    let place = "tapes/manifest.json";
    for (value, key) in [
        (json!({"sounds": []}), "sources"),
        (
            json!({"sources": [{"crc": "0BADF00D"}], "sounds": [{"file": "S9000001.A"}]}),
            "source",
        ),
        (json!({"sources": [{}], "sounds": []}), "crc"),
    ] {
        let Err(error) = TapeManifest::parse(&value, place) else {
            panic!("{value} parsed");
        };
        assert!(error.contains(place) && error.contains(key), "{error}");
    }
    assert!(
        PublicManifest::parse(&json!({"sounds": []}), place)
            .is_err_and(|error| error.contains("projects")),
        "public"
    );
}
