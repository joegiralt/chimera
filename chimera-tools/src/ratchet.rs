// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The ratchet lists' shared rules (ADR 0342): the clippy baselines
//! (idents' and lint-ratchet's) against the merge base, the renames a
//! lowering follows, and the per-file counting both clippy ratchets share.
//!
//! The base is the merge base of HEAD and the base ref:
//! `$CHIMERA_RATCHET_BASE` if set (CI sets it to the pull request's
//! target), else `git config chimera.ratchetBase` (set it to an
//! integration branch, `origin/0.4` while 0.4 is open), else `origin/HEAD`,
//! the remote's default branch. A list absent at the base is new: nothing
//! to compare. A base ref that can't be found skips the comparison with a
//! note, and fails it under CI (`CI` 1 or true), where a skip would pass
//! every list unchecked.

use crate::repo::{RepoPath, git, switch};
use std::collections::{BTreeMap, BTreeSet};

/// A ratchet list: each file's allowed count.
pub type Baseline = BTreeMap<RepoPath, u64>;
/// Each file's count as the code stands.
pub type Counts = BTreeMap<RepoPath, u64>;
/// Renames since the base: new path to old.
pub type Moves = BTreeMap<RepoPath, RepoPath>;

/// One place a lint flags: file, line and column (1-based).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place {
    pub path: RepoPath,
    pub line: u64,
    pub column: u64,
}

/// The ref the merge base is taken with.
pub fn base_ref() -> String {
    base_ref_from(
        std::env::var("CHIMERA_RATCHET_BASE").ok(),
        git(&["config", "--get", "chimera.ratchetBase"]),
    )
}

fn base_ref_from(env: Option<String>, configured: Option<String>) -> String {
    let configured = configured.unwrap_or_default().trim().to_owned();
    match env.filter(|value| !value.is_empty()) {
        Some(value) => value,
        None if !configured.is_empty() => configured,
        None => "origin/HEAD".to_owned(),
    }
}

/// The merge base of HEAD and `base_ref()`, if git finds one.
pub fn merge_base() -> Option<String> {
    git(&["merge-base", "HEAD", &base_ref()]).map(|found| found.trim().to_owned())
}

/// `path`'s text at commit `base`, or None.
fn text_at(base: &str, path: &str) -> Option<String> {
    git(&["show", &format!("{base}:{path}")])
}

/// Renames from `git diff -M` between `base` (HEAD if None) and the
/// working tree.
pub fn renames(base: Option<&str>) -> Moves {
    let listing = git(&["diff", "-M", "--name-status", base.unwrap_or("HEAD")]).unwrap_or_default();
    listing
        .lines()
        .filter_map(|row| match row.split('\t').collect::<Vec<_>>().as_slice() {
            [status, old, new] if status.starts_with('R') => {
                Some((RepoPath::new(*new), RepoPath::new(*old)))
            }
            _ => None,
        })
        .collect()
}

fn old_to_new(moved: &Moves) -> BTreeMap<&RepoPath, &RepoPath> {
    moved.iter().map(|(new, old)| (old, new)).collect()
}

/// `allowed` with each renamed path's line carried to its new path.
pub fn follow(allowed: &Baseline, moved: &Moves) -> Baseline {
    let new_of = old_to_new(moved);
    allowed
        .iter()
        .map(|(path, line)| ((*new_of.get(path).unwrap_or(&path)).clone(), *line))
        .collect()
}

/// Whether paths new to the list may come in (a split's new file), each
/// against a matching drop elsewhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewPaths {
    WithMatchingDrop,
    Refused,
}

/// Why `head` loosens `base`, a line a problem: a line rose, the total
/// rose, or a new path came without a matching drop. A renamed path
/// (`moved`, new to old) carries its old line.
pub fn compare(
    base: &Baseline,
    head: &Baseline,
    moved: &Moves,
    new_paths: NewPaths,
    what: &str,
) -> Vec<String> {
    let mut errors = Vec::new();
    let carried: BTreeMap<&RepoPath, u64> = moved
        .iter()
        .filter(|(new, old)| base.contains_key(*old) && !base.contains_key(*new))
        .filter_map(|(new, old)| base.get(old).map(|line| (new, *line)))
        .collect();
    let mut fresh = 0;
    for (path, line) in head {
        match base.get(path).or_else(|| carried.get(path)) {
            None => {
                fresh += line;
                if new_paths == NewPaths::Refused {
                    errors.push(format!(
                        "{what}: {path} is new on the list (base has none): split the file instead"
                    ));
                }
            }
            Some(before) if line > before => {
                errors.push(format!(
                    "{what}: {path} rose from {before} to {line} since the merge base"
                ));
            }
            Some(_) => {}
        }
    }
    let new_of = old_to_new(moved);
    let freed: u64 = base
        .iter()
        .map(|(path, line)| {
            let renamed = new_of.get(path).unwrap_or(&path);
            let after = head
                .get(*renamed)
                .or_else(|| head.get(path))
                .copied()
                .unwrap_or(0);
            line.saturating_sub(after)
        })
        .sum();
    if new_paths == NewPaths::WithMatchingDrop && fresh > freed {
        errors.push(format!("{what}: {fresh} on new paths, only {freed} dropped elsewhere: a new line needs a matching drop"));
    }
    let (before, after) = (base.values().sum::<u64>(), head.values().sum::<u64>());
    if after > before {
        errors.push(format!(
            "{what}: the total rose from {before} to {after} since the merge base"
        ));
    }
    errors
}

/// What comparing a list with its merge-base copy found.
#[derive(Debug, Default)]
pub struct BaseCheck {
    pub errors: Vec<String>,
    /// Why nothing was compared, when nothing was.
    pub note: Option<String>,
}

/// `compare` of the list file `relative` at the merge base with `head`.
pub fn against_base(
    relative: &str,
    head: &Baseline,
    new_paths: NewPaths,
    what: &str,
) -> Result<BaseCheck, String> {
    against(
        merge_base().as_deref(),
        &base_ref(),
        switch("CI"),
        relative,
        head,
        new_paths,
        what,
    )
}

/// `against_base` with the merge base (None: none found), the ref it was
/// sought with and whether this is CI given.
fn against(
    base: Option<&str>,
    base_name: &str,
    under_ci: bool,
    relative: &str,
    head: &Baseline,
    new_paths: NewPaths,
    what: &str,
) -> Result<BaseCheck, String> {
    let Some(base) = base else {
        let why = format!("{what}: no merge base with {base_name}");
        if under_ci {
            return Ok(BaseCheck {
                errors: vec![format!(
                    "{why}: CI must compare (fetch-depth 0, CHIMERA_RATCHET_BASE)"
                )],
                note: None,
            });
        }
        return Ok(BaseCheck {
            errors: Vec::new(),
            note: Some(format!("{why}, base comparison skipped")),
        });
    };
    let Some(text) = text_at(base, relative) else {
        return Ok(BaseCheck {
            errors: Vec::new(),
            note: Some(format!(
                "{what}: not at the merge base (a new list), nothing to compare"
            )),
        });
    };
    let errors = compare(&load(&text)?, head, &renames(Some(base)), new_paths, what);
    Ok(BaseCheck { errors, note: None })
}

/// A span's first text line, as clippy gives it: the line and where the
/// flagged name starts in it (1-based, in characters).
pub struct SpanText<'text> {
    pub text: &'text str,
    pub highlight_start: u64,
}

/// Each place one of `codes` flags in clippy's JSON lines
/// (`--message-format=json`), workspace files only, each place once;
/// `skip` leaves a place out by its span's first text line.
pub fn findings<'line>(
    messages: impl IntoIterator<Item = &'line str>,
    codes: &BTreeSet<&str>,
    skip: Option<&dyn Fn(&SpanText<'_>) -> bool>,
) -> Result<BTreeSet<Place>, String> {
    let mut places = BTreeSet::new();
    for raw in messages {
        let raw = raw.trim();
        if !raw.starts_with('{') {
            continue;
        }
        let record: serde_json::Value =
            serde_json::from_str(raw).map_err(|error| format!("clippy JSON: {error}"))?;
        if record.get("reason").and_then(serde_json::Value::as_str) != Some("compiler-message") {
            continue;
        }
        let Some(message) = record.get("message").filter(|message| message.is_object()) else {
            continue;
        };
        let code = message
            .get("code")
            .and_then(|code| code.get("code"))
            .and_then(serde_json::Value::as_str);
        if !code.is_some_and(|code| codes.contains(code)) {
            continue;
        }
        for span in message
            .get("spans")
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
        {
            let file = span
                .get("file_name")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default();
            if span.get("is_primary").and_then(serde_json::Value::as_bool) != Some(true)
                || file.starts_with('/')
            {
                continue;
            }
            if let Some(skip) = skip {
                let first = span.get("text").and_then(|text| text.get(0));
                let text = SpanText {
                    text: first
                        .and_then(|text| text.get("text"))
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or_default(),
                    highlight_start: first
                        .and_then(|text| text.get("highlight_start"))
                        .and_then(serde_json::Value::as_u64)
                        .unwrap_or(0),
                };
                if skip(&text) {
                    continue;
                }
            }
            let number = |key: &str| {
                span.get(key)
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(0)
            };
            places.insert(Place {
                path: RepoPath::new(normpath(file)),
                line: number("line_start"),
                column: number("column_start"),
            });
        }
    }
    Ok(places)
}

/// A relative path with `.`, empty parts and `dir/..` folded, as Python's
/// `os.path.normpath` does.
fn normpath(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|last| *last != "..") => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    if parts.is_empty() {
        ".".to_owned()
    } else {
        parts.join("/")
    }
}

/// Each file's count of `places`.
pub fn per_file(places: &BTreeSet<Place>) -> Counts {
    let mut counts = Counts::new();
    for place in places {
        *counts.entry(place.path.clone()).or_insert(0) += 1;
    }
    counts
}

/// A baseline: `<path> <count>` a line, `#` comments.
pub fn load(text: &str) -> Result<Baseline, String> {
    let mut allowed = Baseline::new();
    for (number, raw) in text.lines().enumerate().map(|(idx, raw)| (idx + 1, raw)) {
        let line = raw.split('#').next().unwrap_or_default().trim();
        if line.is_empty() {
            continue;
        }
        let fields: Vec<&str> = line.split_whitespace().collect();
        let [path, count] = fields.as_slice() else {
            return Err(format!("line {number}: want `<path> <count>`: {raw:?}"));
        };
        let Some(count) = count
            .bytes()
            .all(|byte| byte.is_ascii_digit())
            .then(|| count.parse::<u64>().ok())
            .flatten()
        else {
            return Err(format!("line {number}: want `<path> <count>`: {raw:?}"));
        };
        if allowed.insert(RepoPath::new(*path), count).is_some() {
            return Err(format!("line {number}: {path} twice"));
        }
    }
    Ok(allowed)
}

/// Why `counts` breaks the ratchet `allowed`, a line a file: `what` names
/// the counted thing, `hint` says what to do instead.
pub fn judge(counts: &Counts, allowed: &Baseline, what: &str, hint: &str) -> Vec<String> {
    let paths: BTreeSet<&RepoPath> = counts.keys().chain(allowed.keys()).collect();
    paths
        .into_iter()
        .filter_map(|path| {
            let (count, limit) = (
                counts.get(path).copied().unwrap_or(0),
                allowed.get(path).copied().unwrap_or(0),
            );
            match count.cmp(&limit) {
                std::cmp::Ordering::Greater => {
                    Some(format!("{path}: {count} {what}, {limit} allowed: {hint}"))
                }
                std::cmp::Ordering::Less => Some(format!(
                    "{path}: {count} {what}, under its baseline line of {limit}: lower it"
                )),
                std::cmp::Ordering::Equal => None,
            }
        })
        .collect()
}

/// `allowed` lowered to `counts`, files at zero dropped; never raised. A
/// renamed file (`moved`, new path to old) carries its line.
pub fn lowered(counts: &Counts, allowed: &Baseline, moved: &Moves) -> Baseline {
    follow(allowed, moved)
        .into_iter()
        .map(|(path, limit)| {
            let count = limit.min(counts.get(&path).copied().unwrap_or(0));
            (path, count)
        })
        .filter(|(_, count)| *count > 0)
        .collect()
}

/// A list's text: its header, then `<path> <count>` lines in path order.
pub fn dump(header: &str, allowed: &Baseline) -> String {
    let mut text = header.to_owned();
    for (path, count) in allowed {
        text.push_str(&format!("{path} {count}\n"));
    }
    text
}

#[cfg(test)]
#[path = "ratchet_tests.rs"]
mod tests;
