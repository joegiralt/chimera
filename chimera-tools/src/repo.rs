// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The checkout the tools run on: its root, git, and its tracked files.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The repo's root: this crate's parent, so a tool reads the worktree it
/// was built from, wherever it is run.
pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

/// A repo-relative, `/`-separated path, as git lists it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RepoPath(String);

impl RepoPath {
    pub fn new(path: impl Into<String>) -> Self {
        Self(path.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The file on disk, under `root`.
    pub fn under(&self, root: &Path) -> PathBuf {
        root.join(&self.0)
    }
}

impl std::fmt::Display for RepoPath {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(&self.0)
    }
}

/// git's stdout in the repo, or None if it failed or is not installed.
pub fn git(args: &[&str]) -> Option<String> {
    let done = Command::new("git")
        .arg("-C")
        .arg(root())
        .args(args)
        .output()
        .ok()?;
    done.status
        .success()
        .then(|| String::from_utf8_lossy(&done.stdout).into_owned())
}

/// `git ls-files -z` of the given pathspecs, in git's order.
pub fn ls_files(root: &Path, pathspecs: &[&str]) -> Result<Vec<RepoPath>, String> {
    let done = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["ls-files", "-z", "--"])
        .args(pathspecs)
        .output()
        .map_err(|error| format!("git ls-files: {error}"))?;
    if !done.status.success() {
        return Err(format!(
            "git ls-files failed: {}",
            String::from_utf8_lossy(&done.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&done.stdout)
        .split('\0')
        .filter(|path| !path.is_empty())
        .map(RepoPath::new)
        .collect())
}

/// Every tracked `.rs` file's text, invalid UTF-8 replaced.
pub fn tracked_sources() -> Result<BTreeMap<RepoPath, String>, String> {
    let root = root();
    ls_files(&root, &["*.rs"])?
        .into_iter()
        .map(|path| {
            let bytes =
                std::fs::read(path.under(&root)).map_err(|error| format!("{path}: {error}"))?;
            Ok((path, String::from_utf8_lossy(&bytes).into_owned()))
        })
        .collect()
}

/// True only for `1` or `true` (any case) in the environment variable
/// `name`: `0`, `no` and empty are off.
pub fn switch(name: &str) -> bool {
    std::env::var(name).is_ok_and(|value| switched_on(&value))
}

/// Whether a switch's value turns it on: `1` or `true`, any case.
pub fn switched_on(value: &str) -> bool {
    matches!(value.trim().to_lowercase().as_str(), "1" | "true")
}

/// `1,234`: a count with thousands' commas.
pub fn thousands(count: usize) -> String {
    let digits = count.to_string();
    let mut out = String::new();
    for (idx, digit) in digits.chars().enumerate() {
        if idx > 0 && (digits.len() - idx).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}
