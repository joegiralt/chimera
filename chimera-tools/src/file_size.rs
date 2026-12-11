// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! File size limits for Rust (ADR 0342): every tracked .rs file, source
//! and test alike, over 1,000 lines is a warning (the soft limit), over
//! 2,000 fails (the hard limit): split it.

use crate::repo::{self, RepoPath, thousands};
use std::collections::BTreeMap;
use std::process::ExitCode;

const SOFT: usize = 1000;
const HARD: usize = 2000;

/// What a file's length breaks.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Verdict {
    pub warnings: Vec<String>,
    pub errors: Vec<String>,
}

/// The verdict on `counts` (each file's lines), longest first.
pub fn judge(counts: &BTreeMap<RepoPath, usize>) -> Verdict {
    let mut rows: Vec<(&RepoPath, usize)> =
        counts.iter().map(|(path, lines)| (path, *lines)).collect();
    rows.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| left.0.cmp(right.0)));
    let mut verdict = Verdict::default();
    for (path, lines) in rows {
        if lines > HARD {
            verdict.errors.push(format!(
                "{path}: {lines} lines, over the {}-line hard limit: split it (CONTRIBUTING.md, Code rules)",
                thousands(HARD)
            ));
        } else if lines > SOFT {
            verdict.warnings.push(format!(
                "{path}: {lines} lines, over the {}-line soft limit",
                thousands(SOFT)
            ));
        }
    }
    verdict
}

/// Lines as a reader counts them: each newline ends one, and text after
/// the last is one more.
fn lines(bytes: &[u8]) -> usize {
    let ended = bytes.iter().filter(|byte| **byte == b'\n').count();
    ended + usize::from(bytes.last().is_some_and(|last| *last != b'\n'))
}

pub fn main() -> Result<ExitCode, String> {
    let root = repo::root();
    let mut counts = BTreeMap::new();
    for path in repo::ls_files(&root, &["*.rs"])? {
        let bytes = std::fs::read(path.under(&root)).map_err(|error| format!("{path}: {error}"))?;
        counts.insert(path, lines(&bytes));
    }
    let verdict = judge(&counts);
    for warning in &verdict.warnings {
        println!("warning: {warning}");
    }
    for error in &verdict.errors {
        eprintln!("error: {error}");
    }
    println!(
        "file size: {} files over {} lines",
        verdict.warnings.len(),
        thousands(SOFT)
    );
    Ok(crate::verdict(&verdict.errors))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counts(rows: &[(&str, usize)]) -> BTreeMap<RepoPath, usize> {
        rows.iter()
            .map(|(path, lines)| (RepoPath::new(*path), *lines))
            .collect()
    }

    #[test]
    fn under_soft_is_silent() {
        assert_eq!(
            judge(&counts(&[("a.rs", 1000)])),
            Verdict::default(),
            "at the soft limit"
        );
    }

    #[test]
    fn over_soft_warns() {
        let verdict = judge(&counts(&[("a.rs", 1001), ("b.rs", 2000)]));
        assert_eq!(verdict.warnings.len(), 2, "{verdict:?}");
        assert!(verdict.errors.is_empty(), "{verdict:?}");
    }

    #[test]
    fn over_hard_fails() {
        let verdict = judge(&counts(&[("a.rs", 2001)]));
        assert!(verdict.errors[0].contains("hard limit"), "{verdict:?}");
    }

    #[test]
    fn lines_count_as_python_reads_them() {
        assert_eq!(lines(b""), 0, "empty");
        assert_eq!(lines(b"a\nb\n"), 2, "ended");
        assert_eq!(lines(b"a\nb"), 2, "unended");
    }
}
