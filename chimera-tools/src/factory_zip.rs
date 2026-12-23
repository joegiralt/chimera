// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! `factory-v1.zip`: the card's CHIMERA folder as a tester copies it over
//! the bootloader's SD card access. Every factory Sound (the public set's
//! and TAPE's) in SOUNDS, the TAPE sources in TAPES, the demo projects in
//! PROJECTS, the factory controller maps (`just engine-maps`) in MAPS, one
//! CHIMERA root and nothing beside it. Refuses a pack whose counts aren't
//! the two builds' manifests', that lacks a source a TAPE Sound plays, or
//! that lacks an engine's map or holds SUGGEST (ADR 0323).
//!
//! ```text
//! chimera-tools factory-zip <factory-sounds/public> <tapes-v1> <factory-maps> <out.zip>
//! ```

use regex::Regex;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::LazyLock;

fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("a fixed pattern")
}

/// The 16 TX81Z-inspired ports ship public (ADR 0138).
static PORTS: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"CHIMERA/SOUNDS/S91000(1[0-9]|2[0-5])\.A$"));
static SOUND: LazyLock<Regex> = LazyLock::new(|| pattern(r"^CHIMERA/SOUNDS/S\d{7}\.A$"));
static PROJECT: LazyLock<Regex> = LazyLock::new(|| pattern(r"^CHIMERA/PROJECTS/P\d{7}\.A$"));
static SOURCE: LazyLock<Regex> = LazyLock::new(|| pattern(r"^CHIMERA/TAPES/[0-9A-F]{8}\.SRC$"));
static MAP: LazyLock<Regex> = LazyLock::new(|| pattern(r"^CHIMERA/MAPS/[0-9A-Z]{5,8}\.A$"));

/// The factory maps' files, one an engine (ADR 0323), by their stems
/// (`midi_map::stem`); SUGGEST's (ADR 0264) is no longer shipped.
pub const ENGINE_MAPS: [&str; 6] = [
    "ALGODE32", "MODA3D52", "VA2B02", "TAPE2C4E", "DRUME1A7", "PRISA695",
];
const SUGGEST: &str = "SUGG05F6";
/// Every entry's time: 2026-01-01 00:00, DOS-packed.
const DOS_DATE: u16 = ((2026 - 1980) << 9) | (1 << 5) | 1;

/// The public build's manifest: how many Sounds and demo projects it made.
pub struct PublicManifest {
    pub sounds: usize,
    pub projects: usize,
}

/// A TAPE Sound: its file and the source (CRC) it plays.
pub struct TapeSound {
    pub file: String,
    pub source: String,
}

/// The TAPE build's manifest: its Sounds and its sources' CRCs.
pub struct TapeManifest {
    pub sounds: Vec<TapeSound>,
    pub sources: Vec<String>,
}

/// The two builds' manifests: the public set's and TAPE's.
pub struct Manifests {
    pub public: PublicManifest,
    pub tapes: TapeManifest,
}

/// `value`'s list `key`, or an error naming `place` and the key.
fn list<'value>(value: &'value Value, key: &str, place: &str) -> Result<&'value [Value], String> {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .ok_or_else(|| format!("{place}: no `{key}` list"))
}

/// `value`'s text `key`, or an error naming `place` and the key.
fn text(value: &Value, key: &str, place: &str) -> Result<String, String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| format!("{place}: an entry with no `{key}` text"))
}

impl PublicManifest {
    pub fn parse(value: &Value, place: &str) -> Result<Self, String> {
        Ok(Self {
            sounds: list(value, "sounds", place)?.len(),
            projects: list(value, "projects", place)?.len(),
        })
    }
}

impl TapeManifest {
    pub fn parse(value: &Value, place: &str) -> Result<Self, String> {
        Ok(Self {
            sounds: list(value, "sounds", place)?
                .iter()
                .map(|sound| {
                    Ok(TapeSound {
                        file: text(sound, "file", place)?,
                        source: text(sound, "source", place)?,
                    })
                })
                .collect::<Result<_, String>>()?,
            sources: list(value, "sources", place)?
                .iter()
                .map(|source| text(source, "crc", place))
                .collect::<Result<_, String>>()?,
        })
    }
}

/// The `*.A` files in `folder`, by name.
fn a_files(folder: &Path) -> Vec<(String, PathBuf)> {
    let mut found: Vec<(String, PathBuf)> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| {
            (
                entry.file_name().to_string_lossy().into_owned(),
                entry.path(),
            )
        })
        .filter(|(name, _)| name.ends_with(".A"))
        .collect();
    found.sort();
    found
}

fn manifest(path: &Path) -> Result<Value, String> {
    let text =
        std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    serde_json::from_str(&text).map_err(|error| format!("{}: {error}", path.display()))
}

/// Each zip path and the file it holds, and the two manifests.
pub fn entries(
    public: &Path,
    tapes: &Path,
    maps: &Path,
) -> Result<(BTreeMap<String, PathBuf>, Manifests), String> {
    let (public_path, tapes_path) = (public.join("manifest.json"), tapes.join("manifest.json"));
    let found = Manifests {
        public: PublicManifest::parse(
            &manifest(&public_path)?,
            &public_path.display().to_string(),
        )?,
        tapes: TapeManifest::parse(&manifest(&tapes_path)?, &tapes_path.display().to_string())?,
    };
    let mut out = BTreeMap::new();
    for sub in ["SOUNDS", "PROJECTS"] {
        for (name, path) in a_files(&public.join("CHIMERA").join(sub)) {
            out.insert(format!("CHIMERA/{sub}/{name}"), path);
        }
    }
    for (name, path) in a_files(&maps.join("CHIMERA/MAPS")) {
        out.insert(format!("CHIMERA/MAPS/{name}"), path);
    }
    for sound in &found.tapes.sounds {
        out.insert(
            format!("CHIMERA/SOUNDS/{}", sound.file),
            tapes.join(&sound.file),
        );
    }
    for crc in &found.tapes.sources {
        out.insert(
            format!("CHIMERA/TAPES/{crc}.SRC"),
            tapes.join(format!("{crc}.SRC")),
        );
    }
    Ok((out, found))
}

/// What's wrong with a zip of `names`, against the manifests.
pub fn problems(names: &[String], found: &Manifests) -> Vec<String> {
    let mut bad = Vec::new();
    let count = |rule: &Regex| names.iter().filter(|name| rule.is_match(name)).count();
    let (sounds, projects, maps) = (
        count(&SOUND),
        count(&PROJECT),
        names
            .iter()
            .filter(|name| MAP.is_match(name))
            .collect::<Vec<_>>(),
    );
    let sources: std::collections::BTreeSet<&String> =
        names.iter().filter(|name| SOURCE.is_match(name)).collect();
    if maps.is_empty() {
        bad.push("no controller maps".to_owned());
    }
    let has_map = |stem: &str| {
        maps.iter()
            .any(|name| **name == format!("CHIMERA/MAPS/{stem}.A"))
    };
    for stem in ENGINE_MAPS.iter().filter(|stem| !has_map(stem)) {
        bad.push(format!("no {stem}.A engine map"));
    }
    if has_map(SUGGEST) {
        bad.push("SUGGEST is no longer shipped".to_owned());
    }
    let (tape_sounds, tape_sources) = (&found.tapes.sounds, &found.tapes.sources);
    let want = found.public.sounds + tape_sounds.len();
    if sounds != want {
        bad.push(format!("{sounds} Sounds, not {want}"));
    }
    let demos = found.public.projects;
    if projects != demos {
        bad.push(format!("{projects} projects, not {demos}"));
    }
    if sources.is_empty() {
        bad.push("no TAPE sources".to_owned());
    } else if sources.len() != tape_sources.len() {
        bad.push(format!(
            "{} TAPE sources, not {}",
            sources.len(),
            tape_sources.len()
        ));
    }
    for sound in tape_sounds {
        if !sources.contains(&format!("CHIMERA/TAPES/{}.SRC", sound.source)) {
            bad.push(format!(
                "{} plays {}.SRC, not in the zip",
                sound.file, sound.source
            ));
        }
    }
    if names.iter().filter(|name| PORTS.is_match(name)).count() != 16 {
        bad.push("not all 16 ports".to_owned());
    }
    let stray = names.len() - sounds - projects - sources.len() - maps.len();
    if stray != 0 {
        bad.push(format!(
            "{stray} files outside SOUNDS, PROJECTS, TAPES and MAPS"
        ));
    }
    bad
}

fn le16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn le32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn u32_of(count: usize) -> Result<u32, String> {
    u32::try_from(count).map_err(|_| "factory zip: over 4 GB, past a plain zip".to_owned())
}

/// A zip of `files` (name, bytes), deflated, every entry dated 2026-01-01
/// and `rw-r--r--`.
pub fn zip(files: &[(String, Vec<u8>)]) -> Result<Vec<u8>, String> {
    let (mut out, mut central) = (Vec::new(), Vec::new());
    for (name, data) in files {
        let packed = miniz_oxide::deflate::compress_to_vec(data, 6);
        let (crc, offset) = (crc32fast::hash(data), u32_of(out.len())?);
        let (packed_len, data_len, name_len) = (
            u32_of(packed.len())?,
            u32_of(data.len())?,
            u16::try_from(name.len()).map_err(|_| format!("{name}: too long"))?,
        );
        // version, flags, deflate, time, date, crc, sizes, name, no extra.
        let common = |head: &mut Vec<u8>| {
            for half in [20, 0, 8, 0, DOS_DATE] {
                le16(head, half);
            }
            for word in [crc, packed_len, data_len] {
                le32(head, word);
            }
            le16(head, name_len);
            le16(head, 0);
        };
        le32(&mut out, 0x0403_4b50);
        common(&mut out);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&packed);
        le32(&mut central, 0x0201_4b50);
        // Made by Unix, zip 2.0.
        le16(&mut central, 3 << 8 | 20);
        common(&mut central);
        // No comment, disk 0, no internal attributes, rw-r--r--.
        for half in [0, 0, 0] {
            le16(&mut central, half);
        }
        le32(&mut central, 0o644 << 16);
        le32(&mut central, offset);
        central.extend_from_slice(name.as_bytes());
    }
    let (count, at, size) = (
        u16::try_from(files.len()).map_err(|_| "factory zip: too many files".to_owned())?,
        u32_of(out.len())?,
        u32_of(central.len())?,
    );
    out.extend_from_slice(&central);
    le32(&mut out, 0x0605_4b50);
    for half in [0, 0, count, count] {
        le16(&mut out, half);
    }
    le32(&mut out, size);
    le32(&mut out, at);
    le16(&mut out, 0);
    Ok(out)
}

fn read16(data: &[u8], at: usize) -> Option<usize> {
    data.get(at..at + 2)
        .map(|bytes| usize::from(u16::from_le_bytes([bytes[0], bytes[1]])))
}

fn read32(data: &[u8], at: usize) -> Option<usize> {
    data.get(at..at + 4).and_then(|bytes| {
        usize::try_from(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])).ok()
    })
}

/// The names a zip's central directory lists, in order.
pub fn names(data: &[u8]) -> Option<Vec<String>> {
    let end = (0..data.len().saturating_sub(21))
        .rev()
        .find(|at| data.get(*at..at + 4) == Some(&b"PK\x05\x06"[..]))?;
    let (count, mut at) = (read16(data, end + 10)?, read32(data, end + 16)?);
    let mut found = Vec::new();
    for _ in 0..count {
        if data.get(at..at + 4) != Some(&b"PK\x01\x02"[..]) {
            return None;
        }
        let (name_len, extra, comment) = (
            read16(data, at + 28)?,
            read16(data, at + 30)?,
            read16(data, at + 32)?,
        );
        found.push(String::from_utf8_lossy(data.get(at + 46..at + 46 + name_len)?).into_owned());
        at += 46 + name_len + extra + comment;
    }
    Some(found)
}

/// Pack the zip at `dst`, or say why not; its folders' counts.
pub fn pack(public: &Path, tapes: &Path, maps: &Path, dst: &Path) -> Result<Vec<String>, String> {
    let refuse = |bad: Vec<String>| format!("factory zip: {}", bad.join("; "));
    let (files, found) = entries(public, tapes, maps)?;
    let listed: Vec<String> = files.keys().cloned().collect();
    let mut bad = problems(&listed, &found);
    bad.extend(
        files
            .iter()
            .filter(|(_, path)| !path.is_file())
            .map(|(name, path)| format!("{name} has no {}", path.display())),
    );
    if !bad.is_empty() {
        return Err(refuse(bad));
    }
    let mut held = Vec::new();
    for (name, path) in &files {
        held.push((
            name.clone(),
            std::fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?,
        ));
    }
    std::fs::write(dst, zip(&held)?).map_err(|error| format!("{}: {error}", dst.display()))?;
    // What was written, checked again: the central directory read back
    // from disk, so a short or failed write is caught. It is this writer's
    // own format read by this reader, so a format bug both share would pass
    // here; the test `unzip_reads_it` (`unzip -t` and `-p` of this writer)
    // holds it to the zip format.
    let written = std::fs::read(dst)
        .ok()
        .and_then(|data| names(&data))
        .ok_or_else(|| format!("factory zip: {} does not read back", dst.display()))?;
    let bad = problems(&written, &found);
    if !bad.is_empty() {
        return Err(refuse(bad));
    }
    Ok(["SOUNDS", "TAPES", "PROJECTS", "MAPS"]
        .iter()
        .map(|folder| {
            format!(
                "CHIMERA/{folder}: {}",
                written
                    .iter()
                    .filter(|name| name.starts_with(&format!("CHIMERA/{folder}/")))
                    .count()
            )
        })
        .collect())
}

/// `factory-zip PUBLIC TAPES MAPS OUT`.
pub fn main(args: &[String]) -> Result<ExitCode, String> {
    let [public, tapes, maps, out] = args else {
        return Err("usage: chimera-tools factory-zip <factory-sounds/public> <tapes-v1> <factory-maps> <out.zip>".to_owned());
    };
    for line in pack(
        Path::new(public),
        Path::new(tapes),
        Path::new(maps),
        Path::new(out),
    )? {
        println!("{line}");
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
#[path = "factory_zip_tests.rs"]
mod tests;
