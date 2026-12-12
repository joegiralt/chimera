// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! No single-letter names in Rust (ADR 0342).
//!
//! Reads `cargo clippy --message-format=json -- -W clippy::min_ident_chars`
//! output (`just idents` runs it over every crate and the shipping feature
//! sets) and counts each file's single-letter names. Allowed: `x` and `y`
//! for screen coordinates and DSP samples only (clippy.toml; review holds
//! that scope; indices are named, never `i` or `j`), `_`, generic and
//! lifetime parameters (clippy never flags them), and a closure's
//! parameters when its body sits on the same line (`.map(|v| v * 2)`);
//! anything else names what it holds.
//!
//! tools/idents-baseline.txt is a ratchet over the names that predate the
//! rule: a file may not gain one, a file not listed may have none, and a
//! file that lost some must lower its line (`IDENTS_LOWER=1 just idents`
//! lowers and drops lines, never raises or adds one; a file `git diff -M`
//! sees renamed carries its line). A move-only split may carry a file's
//! count to the new file by hand; the baseline is held to its merge-base
//! copy (the ratchet module), so no line or the total rises and a new path
//! needs a matching drop. `#[allow]` or `#[expect]` of the lint in any .rs
//! file fails.
//!
//! `IDENTS_RECOUNT=1` writes every file's count as it is, raising lines:
//! only for a change of the rule itself (an allowed name taken away),
//! decided in an ADR, the rule change and its recount alone in a
//! `baseline: …` commit, as its own pull request or the first commit of one
//! (ADR 0342). The merge-base check fails the rise on any branch whose base
//! has the list; the maintainer approves it by checking that pull request
//! with `CHIMERA_RATCHET_BASE` set to the recount commit, after reading its
//! diff, so every later commit is still held.

pub mod scan;

use crate::ratchet::{self, BaseComparison, Baseline, Counts, NewPaths, Place};
use crate::repo::{self, switch};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::PathBuf;
use std::process::ExitCode;

pub const LINT: &str = "clippy::min_ident_chars";
const BASELINE: &str = "tools/idents-baseline.txt";
const HEADER: &str = "\
# Single-letter names that predate the rule (ADR 0342), a count per file:
# a ratchet that only goes down. `just idents` fails if a file gains one,
# if a file not listed has any, or if a count fell and its line was not
# lowered (`IDENTS_LOWER=1 just idents` lowers and drops).
";
/// Silencing the lint instead of naming the thing: the lint itself, its
/// group, or every warning.
pub const SILENCES: [&str; 3] = ["clippy::min_ident_chars", "clippy::restriction", "warnings"];

const USAGE: &str = "\
usage: chimera-tools idents [--baseline FILE] CLIPPY_JSON... (`-` for stdin)
       chimera-tools idents --static   # no clippy: bypasses, base check";

/// Each flagged name's place in clippy's JSON lines, one-line closure
/// parameters left out, each place once.
pub fn findings<'line>(
    messages: impl IntoIterator<Item = &'line str>,
    source: &str,
) -> Result<BTreeSet<Place>, String> {
    let skip = |span: &ratchet::SpanText<'_>| {
        scan::one_line_closure_param(span.text, span.highlight_start)
    };
    ratchet::findings(messages, source, &BTreeSet::from([LINT]), Some(&skip))
}

/// Why `counts` breaks the ratchet `allowed`, a line a file.
pub fn judge(counts: &Counts, allowed: &Baseline) -> Vec<String> {
    ratchet::judge(
        counts,
        allowed,
        "single-letter names",
        "name what it holds (ADR 0342)",
    )
}

pub fn dump(allowed: &Baseline) -> String {
    ratchet::dump(HEADER, allowed)
}

/// Each crate's (a path's first part) total.
pub fn by_crate(counts: &Counts) -> BTreeMap<String, u64> {
    let mut crates = BTreeMap::new();
    for (path, count) in counts {
        let krate = path
            .as_str()
            .split('/')
            .next()
            .unwrap_or_default()
            .to_owned();
        *crates.entry(krate).or_insert(0) += count;
    }
    crates
}

/// What needs no clippy: the bypasses, and `allowed` against the merge
/// base's baseline when `base` holds it there.
fn static_errors(allowed: &Baseline, base: BaseComparison) -> Result<Vec<String>, String> {
    let silences = BTreeSet::from(SILENCES);
    let mut errors: Vec<String> = scan::bypasses(&repo::tracked_sources()?, &silences)
        .into_iter()
        .map(|place| {
            format!("{place}: silences clippy::min_ident_chars: name the thing instead (ADR 0342)")
        })
        .collect();
    if base == BaseComparison::Held {
        let found = ratchet::against_base(
            BASELINE,
            allowed,
            NewPaths::WithMatchingDrop,
            "idents baseline",
        )?;
        errors.extend(found.errors);
        if let Some(note) = found.note {
            println!("{note}");
        }
    }
    Ok(errors)
}

fn read(path: &std::path::Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))
}

pub fn main(args: &[String]) -> Result<ExitCode, String> {
    let default = repo::root().join(BASELINE);
    let (baseline, args): (PathBuf, &[String]) = match args {
        [flag, path, rest @ ..] if flag == "--baseline" && !path.starts_with('-') => {
            (PathBuf::from(path), rest)
        }
        [flag, ..] if flag == "--baseline" => {
            eprintln!("--baseline takes a file\n{USAGE}");
            return Ok(ExitCode::from(2));
        }
        _ => (default.clone(), args),
    };
    let base = if baseline == default {
        BaseComparison::Held
    } else {
        BaseComparison::Skipped
    };
    let shown = baseline.display().to_string();
    if args == ["--static"] {
        // CI's cargo-free job: the bypasses and the baseline against its base.
        let errors = static_errors(&ratchet::load(&read(&baseline)?, &shown)?, base)?;
        for error in &errors {
            eprintln!("error: {error}");
        }
        let verdict = if errors.is_empty() { "ok" } else { "failed" };
        println!("idents: {verdict} without clippy (bypasses, baseline against its base)");
        return Ok(crate::verdict(&errors));
    }
    if args.is_empty() || args.iter().any(|arg| arg.starts_with("--")) {
        eprintln!("{USAGE}");
        return Ok(ExitCode::from(2));
    }
    let mut places = BTreeSet::new();
    for path in args {
        let text = if path == "-" {
            let mut text = String::new();
            std::io::stdin()
                .read_to_string(&mut text)
                .map_err(|error| format!("stdin: {error}"))?;
            text
        } else {
            read(std::path::Path::new(path))?
        };
        let source = if path == "-" { "stdin" } else { path.as_str() };
        places.extend(findings(text.lines(), source)?);
    }
    let counts = ratchet::per_file(&places);
    let mut allowed = ratchet::load(&read(&baseline)?, &shown)?;
    if switch("IDENTS_RECOUNT") {
        allowed = counts.clone();
        write(&baseline, &dump(&allowed))?;
        println!(
            "idents: baseline recounted as it is (a rule change: commit it alone, named in its ADR)"
        );
    } else if switch("IDENTS_LOWER") {
        allowed = ratchet::lowered(
            &counts,
            &allowed,
            &ratchet::renames(ratchet::merge_base().as_deref()),
        );
        write(&baseline, &dump(&allowed))?;
    }
    let mut errors = judge(&counts, &allowed);
    errors.extend(static_errors(&allowed, base)?);
    for error in &errors {
        eprintln!("error: {error}");
    }
    let crates: Vec<String> = by_crate(&counts)
        .iter()
        .map(|(krate, count)| format!("{krate} {count}"))
        .collect();
    let crates = if crates.is_empty() {
        "none".to_owned()
    } else {
        crates.join(", ")
    };
    let total: u64 = counts.values().sum();
    println!(
        "single-letter names: {total} in {} files ({crates})",
        counts.len()
    );
    Ok(crate::verdict(&errors))
}

pub fn write(path: &std::path::Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|error| format!("{}: {error}", path.display()))
}

#[cfg(test)]
mod tests;
