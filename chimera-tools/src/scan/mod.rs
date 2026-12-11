// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The secrets and personal-data scan of this repo (ADR 0349): emails,
//! tokens, keys, home paths, hostnames, audio and bank data, private paths
//! and the deny list's words. Any hit fails.
//!
//! ```text
//! chimera-tools scan <dir> [--no-deny]
//! ```
//!
//! In a git checkout it reads every blob of HEAD and of the index, whatever
//! the worktree holds, then the worktree's own copies and the untracked
//! files git does not ignore; a directory that is not a checkout, every file
//! under it. A symlink is its target's text, never followed. File names are
//! scanned too. Anything listed that cannot be read fails, and so does
//! reading nothing. Not read: history before HEAD, commit messages and
//! authors, ignored untracked files, submodules and nested repos.
//!
//! The deny list is read from outside the tree (`$OSS_DENY_FILE` or
//! ~/.config/chimera/oss-deny.txt).

mod walk;

pub use walk::{Git, walk};

use crate::private::private;
use regex::Regex;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::LazyLock;

const USAGE: &str = "usage: chimera-tools scan <dir> [--no-deny]";

fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("a fixed pattern")
}

/// Addresses that may appear: upstream authors' notices and package metadata.
const EMAIL_OK: [&str; 5] = [
    "emilie.o.gillet@gmail.com",
    "oneill@pcg-random.org",
    "i@izs.me",
    "ian@cygnus.com",
    "noreply@anthropic.com",
];
static EMAIL: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"\b[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}\b")
});
static TOKEN: LazyLock<Regex> = LazyLock::new(|| pattern(r"[a-z0-9][a-z0-9._%+@-]*"));
static PIECE: LazyLock<Regex> = LazyLock::new(|| pattern(r"[._%+@-]"));
static STRINGS: LazyLock<regex::bytes::Regex> =
    LazyLock::new(|| regex::bytes::Regex::new(r"(?-u)[\x20-\x7e]{6,}").expect("a fixed pattern"));
static SEED_WAV: LazyLock<Regex> = LazyLock::new(|| pattern(r"(^|/)fuzz/seeds/[^/]+/[^/]+\.wav$"));
const SEED_WAV_MAX: usize = 4096;
/// Audio, banks and dumps: never published. WAVs only as tiny fuzz seeds.
const DATA_SUFFIXES: [&str; 11] = [
    ".syx", ".bnk", ".mix", ".aif", ".aiff", ".flac", ".mp3", ".ogg", ".m4a", ".zip", ".7z",
];

/// What a hit is: a rule's name and its pattern.
type Rule = (&'static str, Regex);

static PATTERNS: LazyLock<Vec<Rule>> = LazyLock::new(|| {
    vec![
        (
            "home path",
            pattern(
                r"/home/[A-Za-z0-9._-]+|/Users/[A-Za-z][A-Za-z0-9._-]*/|[Cc]:\\\\?Users\\\\?[A-Za-z]",
            ),
        ),
        (
            "private key",
            pattern(r"-{5}BEGIN [A-Z0-9 ]*PRIVATE KEY-{5}"),
        ),
        (
            "GitHub token",
            pattern(r"\b(?:gh[pousr]_[A-Za-z0-9]{36,}|github_pat_[A-Za-z0-9_]{22,})"),
        ),
        ("AWS key", pattern(r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b")),
        ("Slack token", pattern(r"\bxox[abprs]-[A-Za-z0-9-]{10,}")),
        (
            "API key",
            pattern(r"\bsk-(?:ant-)?[A-Za-z0-9_-]{24,}|\bAIza[0-9A-Za-z_-]{35}\b"),
        ),
        (
            "secret assignment",
            pattern(
                r#"(?i)\b(?:api[_-]?key|secret|passw(?:or)?d|auth[_-]?token|access[_-]?token)\b\s*[:=]\s*["'][^"'\s]{12,}["']"#,
            ),
        ),
        (
            "private address",
            pattern(r"\b(?:192\.168|10\.\d{1,3}|172\.(?:1[6-9]|2\d|3[01]))\.\d{1,3}\.\d{1,3}\b"),
        ),
        (
            "local hostname",
            pattern(r"(?:@|//)[A-Za-z0-9-]+\.(?:local|lan|home\.arpa)\b"),
        ),
        ("agent path", pattern(r"/tmp/claude[-]")),
        ("flattened home path", pattern(r"-home-[a-z]")),
    ]
});

/// In the docs (.md) only: pages on claude.ai (private artifacts) and paths
/// into private notes. Code and the tools' tests say these in their own words.
static DOC_PATTERNS: LazyLock<Vec<Rule>> = LazyLock::new(|| {
    vec![
        ("private page", pattern(r"claude\.ai/(?:code/)?artifact/")),
        (
            "private note path",
            pattern(r"~/dev/|\.superpowers/ledgers"),
        ),
    ]
});

/// One hit: its rule and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub rule: &'static str,
    pub detail: String,
}

/// The deny list's words, lowercased.
pub type Words = BTreeSet<String>;

/// Python's `str.splitlines`: every line break it knows, none kept, no
/// empty last line.
pub fn splitlines(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((at, char)) = chars.next() {
        if matches!(
            char,
            '\n' | '\r'
                | '\u{0b}'
                | '\u{0c}'
                | '\u{1c}'
                | '\u{1d}'
                | '\u{1e}'
                | '\u{85}'
                | '\u{2028}'
                | '\u{2029}'
        ) {
            lines.push(&text[start..at]);
            start = at + char.len_utf8();
            if char == '\r' && chars.peek().is_some_and(|(_, next)| *next == '\n') {
                chars.next();
                start += 1;
            }
        }
    }
    if start < text.len() {
        lines.push(&text[start..]);
    }
    lines
}

/// The words of the file at `path`, none if there is none.
pub fn deny_words(path: &Path) -> Words {
    if !path.is_file() {
        return Words::new();
    }
    let text = std::fs::read_to_string(path).unwrap_or_default();
    splitlines(&text)
        .into_iter()
        .map(|line| line.trim().to_lowercase())
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect()
}

/// The deny list: `$OSS_DENY_FILE` (`env`) must exist when set; with no
/// list at all only `allow_none` (`--no-deny`) goes on, and says so.
pub fn require_deny_words(
    env: Option<&str>,
    default: &Path,
    allow_none: bool,
) -> Result<Words, String> {
    if let Some(env) = env.filter(|env| !env.is_empty()) {
        if !Path::new(env).is_file() {
            return Err(format!("scan: OSS_DENY_FILE={env} does not exist"));
        }
        return Ok(deny_words(Path::new(env)));
    }
    if default.is_file() {
        return Ok(deny_words(default));
    }
    if !allow_none {
        return Err(format!(
            "scan: no deny list at {} (set OSS_DENY_FILE, or pass --no-deny to skip that rule)",
            default.display()
        ));
    }
    eprintln!(
        "scan: --no-deny: no deny list at {}, that rule skipped",
        default.display()
    );
    Ok(Words::new())
}

/// Whether `text` holds a denied word: a lowercased token or a piece of one.
pub fn denied(text: &str, words: &Words) -> bool {
    if words.is_empty() {
        return false;
    }
    let lower = text.to_lowercase();
    TOKEN.find_iter(&lower).any(|token| {
        words.contains(token.as_str())
            || PIECE
                .split(token.as_str())
                .any(|piece| words.contains(piece))
    })
}

/// A binary's printable runs, as `strings` finds them.
pub fn strings(data: &[u8]) -> Vec<String> {
    STRINGS
        .find_iter(data)
        .map(|run| String::from_utf8_lossy(run.as_bytes()).into_owned())
        .collect()
}

fn text(data: &[u8]) -> Option<&str> {
    if data.contains(&0) {
        None
    } else {
        std::str::from_utf8(data).ok()
    }
}

/// The hits in one file.
pub fn scan_file(path: &str, data: &[u8], words: &Words) -> Vec<Hit> {
    let mut hits = Vec::new();
    let mut hit = |rule: &'static str, detail: String| hits.push(Hit { rule, detail });
    let low = path.to_lowercase();
    if DATA_SUFFIXES.iter().any(|suffix| low.ends_with(suffix)) {
        hit("audio or bank data", path.to_owned());
    }
    if low.ends_with(".wav") && !(SEED_WAV.is_match(path) && data.len() <= SEED_WAV_MAX) {
        hit("audio", path.to_owned());
    }
    let trimmed = data
        .iter()
        .rposition(|byte| *byte != 0)
        .map_or(&data[..0], |last| &data[..=last]);
    if data.len() >= 2 && data[0] == 0xF0 && trimmed.last() == Some(&0xF7) {
        hit("sysex dump", path.to_owned());
    }
    if private(path) {
        hit("private path", path.to_owned());
    }
    let doc = low.ends_with(".md");
    let lines: Vec<String> = text(data).map_or_else(
        || strings(data),
        |text| splitlines(text).into_iter().map(str::to_owned).collect(),
    );
    let numbered = lines
        .iter()
        .enumerate()
        .map(|(idx, line)| (format!("{path}:{}", idx + 1), line.as_str()));
    for (place, line) in std::iter::once((path.to_owned(), path)).chain(numbered) {
        for email in EMAIL.find_iter(line) {
            if !EMAIL_OK.contains(&email.as_str().to_lowercase().as_str()) {
                hit("email", format!("{place}: {}", email.as_str()));
            }
        }
        for (rule, found) in
            PATTERNS
                .iter()
                .chain(if doc { DOC_PATTERNS.iter() } else { [].iter() })
        {
            if let Some(found) = found.find(line) {
                hit(
                    rule,
                    format!(
                        "{place}: {}",
                        found.as_str().chars().take(60).collect::<String>()
                    ),
                );
            }
        }
        if denied(line, words) {
            hit("denied word", place);
        }
    }
    hits
}

/// The deny list's default home, outside the tree.
fn deny_file() -> PathBuf {
    std::env::var_os("HOME")
        .map_or_else(PathBuf::new, PathBuf::from)
        .join(".config/chimera/oss-deny.txt")
}

/// Every hit in the tree at `root`.
pub fn scan(root: &Path, words: &Words, git: &Git) -> Result<Vec<Hit>, String> {
    Ok(walk(root, git)?
        .iter()
        .flat_map(|(path, data)| scan_file(path, data, words))
        .collect())
}

/// `scan DIR [--no-deny]`.
pub fn main(args: &[String]) -> Result<ExitCode, String> {
    let Some((dir, rest)) = args
        .split_first()
        .filter(|(dir, rest)| !dir.starts_with("--") && rest.iter().all(|arg| arg == "--no-deny"))
    else {
        eprintln!("{USAGE}");
        return Ok(ExitCode::from(2));
    };
    let env = std::env::var("OSS_DENY_FILE").ok();
    let words = require_deny_words(env.as_deref(), &deny_file(), !rest.is_empty())?;
    if !words.is_empty() {
        eprintln!("scan: deny list {} words", words.len());
    }
    let hits = scan(Path::new(dir), &words, &Git::system())?;
    for hit in &hits {
        eprintln!("scan: {}: {}", hit.rule, hit.detail);
    }
    if hits.is_empty() {
        println!("scan: clean");
        Ok(ExitCode::SUCCESS)
    } else {
        eprintln!("scan: {} hits: not publishable", hits.len());
        Ok(ExitCode::FAILURE)
    }
}

#[cfg(test)]
mod tests;
