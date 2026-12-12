// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Per-file ratchets on clippy lints (chimera#3, ADR 0348), built like
//! idents' (ADR 0342).
//!
//! `just clippy-main`, which CI runs on every pull request, adds `flags`'
//! lints to its clippy runs as `--force-warn` (so `-D warnings` leaves them
//! warnings), pipes each run through `tee` (the ratchets' records to a
//! file, every other diagnostic printed as clippy renders it) and counts
//! the lot. The firmware target's runs (the default build, no default
//! features, ORBIT, the bank2-gate aid and the jump stub) build no test: a
//! firmware ratchet counts the code those builds compile, their build
//! scripts included. The host runs (`--host`) cover every crate's targets,
//! tests among them. `RATCHETS` names each list,
//! tools/<name>-baseline.txt, its lints and the runs that feed it.
//!
//! A place two of a ratchet's lints flag (`x as u8`) counts once. Each
//! list holds like idents': no file gains one, a file not listed has none,
//! a file that lost some lowers its line (`LINTS_LOWER=1 just clippy-main`
//! lowers and drops, never raises), and the list is held to its merge-base
//! copy (the ratchet module): no line or total rises, and a new path (a
//! split's new file) needs a matching drop elsewhere, so a move-only split
//! carries its counts by hand. `#[allow]` or `#[expect]` of a ratchet's
//! lint in any .rs file fails: fix the code instead.
//!
//! `LINTS_RECOUNT=1` writes every list as the code counts, raising lines:
//! only for a change of the rule itself (a lint added to a ratchet),
//! decided in an ADR, the rule change and its recount alone in a
//! `baseline: …` commit, as its own pull request or the first commit of
//! one, approved as IDENTS_RECOUNT is (ADR 0342): the maintainer checks it
//! with `CHIMERA_RATCHET_BASE` set to the recount commit.

use crate::idents::{self, scan};
use crate::ratchet::{self, BaseComparison, Baseline, NewPaths};
use crate::repo::{self, switch};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// The clippy runs that feed a ratchet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Firmware,
    Host,
    Both,
}

impl Side {
    fn says(self) -> &'static str {
        match self {
            Self::Firmware => "the firmware target's runs",
            Self::Host => "the host runs, tests included",
            Self::Both => "the firmware and host runs",
        }
    }

    /// Whether a run on `run` feeds a ratchet on `self`.
    fn fed_by(self, run: Self) -> bool {
        self == run || self == Self::Both
    }
}

/// One ratchet: its list's name, the runs that feed it, its lints, what
/// it counts and what to do instead.
pub struct Ratchet {
    pub name: &'static str,
    pub side: Side,
    pub codes: &'static [&'static str],
    pub what: &'static str,
    pub hint: &'static str,
}

impl Ratchet {
    pub fn codes(&self) -> BTreeSet<&'static str> {
        self.codes.iter().copied().collect()
    }
}

/// Burning every list down is chimera#30.
pub const RATCHETS: [Ratchet; 9] = [
    Ratchet {
        name: "panics",
        side: Side::Firmware,
        codes: &[
            "clippy::unwrap_used",
            "clippy::expect_used",
            "clippy::panic",
            "clippy::indexing_slicing",
        ],
        what: "panics",
        hint: "a checked access or a typed error instead",
    },
    Ratchet {
        name: "casts",
        side: Side::Firmware,
        codes: &[
            "clippy::as_conversions",
            "clippy::cast_possible_truncation",
            "clippy::cast_sign_loss",
            "clippy::cast_lossless",
            "clippy::cast_precision_loss",
        ],
        what: "casts",
        hint: "a newtype's conversion, `From`, or a checked `try_from` instead",
    },
    Ratchet {
        name: "numbers",
        side: Side::Firmware,
        codes: &["clippy::default_numeric_fallback"],
        what: "untyped numbers",
        hint: "give the literal its type (`0.5_f32`, `3_u8`)",
    },
    Ratchet {
        name: "asserts",
        side: Side::Host,
        codes: &["clippy::missing_assert_message"],
        what: "bare asserts",
        hint: "say what broke in the assert's message",
    },
    Ratchet {
        name: "unsafe-ops",
        side: Side::Both,
        codes: &["clippy::multiple_unsafe_ops_per_block"],
        what: "multi-operation unsafe blocks",
        hint: "one unsafe operation a block, each with its SAFETY comment",
    },
    Ratchet {
        name: "lets",
        side: Side::Both,
        codes: &[
            "clippy::let_underscore_must_use",
            "clippy::let_underscore_untyped",
        ],
        what: "`let _`s",
        hint: "handle the result, or name its type (`let _: Result<…> =`) where dropping it is meant",
    },
    Ratchet {
        name: "wildcards",
        side: Side::Both,
        codes: &["clippy::wildcard_enum_match_arm"],
        what: "wildcard enum arms",
        hint: "name the variants, so a new one fails to compile",
    },
    Ratchet {
        name: "same-arms",
        side: Side::Both,
        codes: &["clippy::match_same_arms"],
        what: "same-bodied arms",
        hint: "join the patterns into one arm",
    },
    Ratchet {
        name: "float-cmp",
        side: Side::Firmware,
        codes: &["clippy::float_cmp"],
        what: "float `==`s",
        hint: "compare within a tolerance, or the bits where exact is meant",
    },
];

/// The groups that would silence a ratchet's lints wholesale.
pub const GROUPS: [&str; 3] = ["clippy::restriction", "clippy::pedantic", "warnings"];

/// Every ratchet's lints.
pub fn every() -> BTreeSet<&'static str> {
    RATCHETS
        .iter()
        .flat_map(|spec| spec.codes.iter().copied())
        .collect()
}

const USAGE: &str = "\
usage: chimera-tools lint-ratchet FIRMWARE_JSON... [--host HOST_JSON...]
       chimera-tools lint-ratchet --static   # no clippy: bypasses, base check
       chimera-tools lint-ratchet --flags firmware|host|both   # the lints, as --force-warn
       cargo clippy --message-format=json-diagnostic-rendered-ansi … | chimera-tools lint-ratchet --tee FILE";

fn list_path(folder: &Path, name: &str) -> PathBuf {
    folder.join(format!("{name}-baseline.txt"))
}

pub fn header(spec: &Ratchet) -> String {
    let mut lints: Vec<&str> = spec
        .codes
        .iter()
        .map(|code| code.split("::").nth(1).unwrap_or(code))
        .collect();
    lints.sort_unstable();
    format!(
        "# The {} ({}; {}) that\n\
         # predate the rule (chimera#3, ADR 0348), a count per file: a ratchet\n\
         # that only goes down. `just clippy-main` fails if a file gains one, if\n\
         # a file not listed has any, or if a count fell and its line was not\n\
         # lowered (`LINTS_LOWER=1 just clippy-main` lowers and drops).\n",
        spec.what,
        lints.join(", "),
        spec.side.says(),
    )
}

/// The `--force-warn` flags a run on `side` adds.
pub fn flags(side: Side) -> String {
    let codes: BTreeSet<&str> = RATCHETS
        .iter()
        .filter(|spec| spec.side.fed_by(side))
        .flat_map(|spec| spec.codes.iter().copied())
        .collect();
    codes
        .iter()
        .map(|code| format!("--force-warn {code}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Each compiler message among `lines` (read as they come, so clippy's
/// other diagnostics show at once): a ratchet's to `kept` (a JSON line),
/// any other to `shown` as clippy rendered it.
pub fn tee(
    lines: impl IntoIterator<Item = Result<String, String>>,
    kept: &mut impl Write,
    shown: &mut impl Write,
) -> Result<(), String> {
    let every = every();
    for (number, raw) in lines.into_iter().enumerate() {
        let raw = raw?;
        let raw = raw.as_str();
        let record: serde_json::Value = if raw.starts_with('{') {
            serde_json::from_str(raw)
                .map_err(|error| format!("stdin:{}: clippy JSON: {error}", number + 1))?
        } else {
            serde_json::Value::Null
        };
        if record.get("reason").and_then(serde_json::Value::as_str) != Some("compiler-message") {
            continue;
        }
        let message = &record["message"];
        let code = message
            .get("code")
            .and_then(|code| code.get("code"))
            .and_then(serde_json::Value::as_str);
        let written = if code.is_some_and(|code| every.contains(code)) {
            writeln!(kept, "{}", raw.trim_end_matches('\n'))
        } else if let Some(rendered) = message
            .get("rendered")
            .and_then(serde_json::Value::as_str)
            .filter(|text| !text.is_empty())
        {
            write!(shown, "{rendered}")
        } else {
            Ok(())
        };
        written.map_err(|error| format!("tee: {error}"))?;
    }
    Ok(())
}

/// What needs no clippy: the bypasses, and each list in `allowed` against
/// its merge-base copy when `base` holds them there.
fn static_errors(
    allowed: &BTreeMap<&str, Baseline>,
    base: BaseComparison,
) -> Result<Vec<String>, String> {
    let silences: BTreeSet<&str> = every().into_iter().chain(GROUPS).collect();
    let mut errors: Vec<String> = scan::bypasses(&repo::tracked_sources()?, &silences)
        .into_iter()
        .map(|place| {
            format!("{place}: silences a ratchet's lint: fix the code instead (chimera#3)")
        })
        .collect();
    if base == BaseComparison::Held {
        for spec in &RATCHETS {
            let head = allowed.get(spec.name).cloned().unwrap_or_default();
            let relative = format!("tools/{}-baseline.txt", spec.name);
            let found = ratchet::against_base(
                &relative,
                &head,
                NewPaths::WithMatchingDrop,
                &format!("{} baseline", spec.name),
            )?;
            errors.extend(found.errors);
            if let Some(note) = found.note {
                println!("{note}");
            }
        }
    }
    Ok(errors)
}

fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))
}

pub fn main(args: &[String]) -> Result<ExitCode, String> {
    match args {
        [flag, side] if flag == "--flags" => {
            let side = match side.to_lowercase().as_str() {
                "firmware" => Side::Firmware,
                "host" => Side::Host,
                "both" => Side::Both,
                other => return Err(format!("--flags takes firmware, host or both, not {other}")),
            };
            println!("{}", flags(side));
            return Ok(ExitCode::SUCCESS);
        }
        [flag, file] if flag == "--tee" => {
            let mut kept =
                std::fs::File::create(file).map_err(|error| format!("{file}: {error}"))?;
            let lines = std::io::stdin()
                .lock()
                .lines()
                .map(|line| line.map_err(|error| format!("stdin: {error}")));
            tee(lines, &mut kept, &mut std::io::stderr().lock())?;
            return Ok(ExitCode::SUCCESS);
        }
        _ => {}
    }
    let shipped = repo::root().join("tools");
    let (folder, args) = match args {
        [flag, folder, rest @ ..] if flag == "--baselines" => (PathBuf::from(folder), rest),
        _ => (shipped.clone(), args),
    };
    let base = if folder == shipped {
        BaseComparison::Held
    } else {
        BaseComparison::Skipped
    };
    let mode = if switch("LINTS_RECOUNT") {
        Rewrite::Recount
    } else if switch("LINTS_LOWER") {
        Rewrite::Lower
    } else {
        Rewrite::Keep
    };
    lists(&folder, base, args, mode)
}

/// What a counting run does to the lists before it judges them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rewrite {
    /// Judge them as they are.
    Keep,
    /// Lower and drop lines to the counts, never raise (`LINTS_LOWER`).
    Lower,
    /// Write the counts as they are, raising lines (`LINTS_RECOUNT`).
    Recount,
}

/// The ratchets of the lists in `folder` against the clippy records
/// `args` name; `base` says whether they are held to their merge-base
/// copies.
fn lists(
    folder: &Path,
    base: BaseComparison,
    args: &[String],
    mode: Rewrite,
) -> Result<ExitCode, String> {
    let mut allowed: BTreeMap<&str, Baseline> = BTreeMap::new();
    for spec in &RATCHETS {
        let path = list_path(folder, spec.name);
        let list = if path.exists() {
            ratchet::load(&read(&path)?, &path.display().to_string())?
        } else {
            Baseline::new()
        };
        allowed.insert(spec.name, list);
    }
    if args == ["--static"] {
        let errors = static_errors(&allowed, base)?;
        let verdict = if errors.is_empty() { "ok" } else { "failed" };
        println!(
            "lint ratchets: {verdict} without clippy (bypasses, baselines against their base)"
        );
        return Ok(report(&errors));
    }
    if args.is_empty()
        || args
            .iter()
            .any(|arg| arg.starts_with("--") && arg != "--host")
    {
        eprintln!("{USAGE}");
        return Ok(ExitCode::from(2));
    }
    let split = args
        .iter()
        .position(|arg| arg == "--host")
        .unwrap_or(args.len());
    // Each records file and its text, by side.
    let mut files: Vec<(Side, &String, String)> = Vec::new();
    for (idx, path) in args.iter().enumerate() {
        if idx != split {
            let side = if idx > split {
                Side::Host
            } else {
                Side::Firmware
            };
            files.push((side, path, read(Path::new(path))?));
        }
    }
    let (mut errors, mut totals) = (Vec::new(), Vec::new());
    for spec in &RATCHETS {
        let mut places = BTreeSet::new();
        for (_, path, text) in files.iter().filter(|(side, ..)| spec.side.fed_by(*side)) {
            places.extend(ratchet::findings(text.lines(), path, &spec.codes(), None)?);
        }
        let counts = ratchet::per_file(&places);
        let list = allowed.entry(spec.name).or_default();
        match mode {
            Rewrite::Keep => {}
            Rewrite::Lower => {
                *list = ratchet::lowered(
                    &counts,
                    list,
                    &ratchet::renames(ratchet::merge_base().as_deref()),
                );
                idents::write(
                    &list_path(folder, spec.name),
                    &ratchet::dump(&header(spec), list),
                )?;
            }
            Rewrite::Recount => {
                list.clone_from(&counts);
                idents::write(
                    &list_path(folder, spec.name),
                    &ratchet::dump(&header(spec), list),
                )?;
            }
        }
        errors.extend(ratchet::judge(
            &counts,
            list,
            spec.what,
            &format!("{} (chimera#3)", spec.hint),
        ));
        totals.push(format!(
            "{} {} in {} files",
            spec.name,
            counts.values().sum::<u64>(),
            counts.len()
        ));
    }
    errors.extend(static_errors(&allowed, base)?);
    println!("lint ratchets: {}", totals.join(", "));
    Ok(report(&errors))
}

fn report(errors: &[String]) -> ExitCode {
    for error in errors {
        eprintln!("error: {error}");
    }
    crate::verdict(errors)
}

#[cfg(test)]
#[path = "lint_ratchet_tests.rs"]
mod tests;
