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

/// What a hit is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rule {
    HomePath,
    PrivateKey,
    GitHubToken,
    AwsKey,
    SlackToken,
    ApiKey,
    SecretAssignment,
    PrivateAddress,
    LocalHostname,
    AgentPath,
    FlattenedHomePath,
    PrivatePage,
    PrivateNotePath,
    Email,
    AudioOrBankData,
    Audio,
    SysexDump,
    PrivatePath,
    DeniedWord,
}

impl Rule {
    /// The name a hit is reported under.
    pub const fn name(self) -> &'static str {
        match self {
            Self::HomePath => "home path",
            Self::PrivateKey => "private key",
            Self::GitHubToken => "GitHub token",
            Self::AwsKey => "AWS key",
            Self::SlackToken => "Slack token",
            Self::ApiKey => "API key",
            Self::SecretAssignment => "secret assignment",
            Self::PrivateAddress => "private address",
            Self::LocalHostname => "local hostname",
            Self::AgentPath => "agent path",
            Self::FlattenedHomePath => "flattened home path",
            Self::PrivatePage => "private page",
            Self::PrivateNotePath => "private note path",
            Self::Email => "email",
            Self::AudioOrBankData => "audio or bank data",
            Self::Audio => "audio",
            Self::SysexDump => "sysex dump",
            Self::PrivatePath => "private path",
            Self::DeniedWord => "denied word",
        }
    }
}

impl std::fmt::Display for Rule {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(self.name())
    }
}

static PATTERNS: LazyLock<Vec<(Rule, Regex)>> = LazyLock::new(|| {
    vec![
        (
            Rule::HomePath,
            pattern(
                r"/home/[A-Za-z0-9._-]+|/Users/[A-Za-z][A-Za-z0-9._-]*/|[Cc]:\\\\?Users\\\\?[A-Za-z]",
            ),
        ),
        (
            Rule::PrivateKey,
            pattern(r"-{5}BEGIN [A-Z0-9 ]*PRIVATE KEY-{5}"),
        ),
        (
            Rule::GitHubToken,
            pattern(r"\b(?:gh[pousr]_[A-Za-z0-9]{36,}|github_pat_[A-Za-z0-9_]{22,})"),
        ),
        (Rule::AwsKey, pattern(r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b")),
        (Rule::SlackToken, pattern(r"\bxox[abprs]-[A-Za-z0-9-]{10,}")),
        (
            Rule::ApiKey,
            pattern(r"\bsk-(?:ant-)?[A-Za-z0-9_-]{24,}|\bAIza[0-9A-Za-z_-]{35}\b"),
        ),
        (
            Rule::SecretAssignment,
            pattern(
                r#"(?i)\b(?:api[_-]?key|secret|passw(?:or)?d|auth[_-]?token|access[_-]?token)\b\s*[:=]\s*["'][^"'\s]{12,}["']"#,
            ),
        ),
        (
            Rule::PrivateAddress,
            pattern(r"\b(?:192\.168|10\.\d{1,3}|172\.(?:1[6-9]|2\d|3[01]))\.\d{1,3}\.\d{1,3}\b"),
        ),
        (
            Rule::LocalHostname,
            pattern(r"(?:@|//)[A-Za-z0-9-]+\.(?:local|lan|home\.arpa)\b"),
        ),
        (Rule::AgentPath, pattern(r"/tmp/claude[-]")),
        (Rule::FlattenedHomePath, pattern(r"-home-[a-z]")),
    ]
});

/// In the docs (.md) only: pages on claude.ai (private artifacts) and paths
/// into private notes. Code and the tools' tests say these in their own words.
static DOC_PATTERNS: LazyLock<Vec<(Rule, Regex)>> = LazyLock::new(|| {
    vec![
        (
            Rule::PrivatePage,
            pattern(r"claude\.ai/(?:code/)?artifact/"),
        ),
        (
            Rule::PrivateNotePath,
            pattern(r"~/dev/|\.superpowers/ledgers"),
        ),
    ]
});

/// One hit: its rule and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub rule: Rule,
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

/// The words of the file at `path`, none if there is none. A list that is
/// there but can't be read (not UTF-8, no permission) fails: it never
/// scans as if empty.
pub fn deny_words(path: &Path) -> Result<Words, String> {
    if !path.is_file() {
        return Ok(Words::new());
    }
    let text = std::fs::read_to_string(path)
        .map_err(|error| format!("scan: deny list {} cannot be read: {error}", path.display()))?;
    Ok(splitlines(&text)
        .into_iter()
        .map(|line| line.trim().to_lowercase())
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect())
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
        return deny_words(Path::new(env));
    }
    if default.is_file() {
        return deny_words(default);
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
    let mut hit = |rule: Rule, detail: String| hits.push(Hit { rule, detail });
    let low = path.to_lowercase();
    if DATA_SUFFIXES.iter().any(|suffix| low.ends_with(suffix)) {
        hit(Rule::AudioOrBankData, path.to_owned());
    }
    if low.ends_with(".wav") && !(SEED_WAV.is_match(path) && data.len() <= SEED_WAV_MAX) {
        hit(Rule::Audio, path.to_owned());
    }
    let trimmed = data
        .iter()
        .rposition(|byte| *byte != 0)
        .map_or(&data[..0], |last| &data[..=last]);
    if data.len() >= 2 && data[0] == 0xF0 && trimmed.last() == Some(&0xF7) {
        hit(Rule::SysexDump, path.to_owned());
    }
    if private(path) {
        hit(Rule::PrivatePath, path.to_owned());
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
                hit(Rule::Email, format!("{place}: {}", email.as_str()));
            }
        }
        for (rule, found) in
            PATTERNS
                .iter()
                .chain(if doc { DOC_PATTERNS.iter() } else { [].iter() })
        {
            if let Some(found) = found.find(line) {
                hit(
                    *rule,
                    format!(
                        "{place}: {}",
                        found.as_str().chars().take(60).collect::<String>()
                    ),
                );
            }
        }
        if denied(line, words) {
            hit(Rule::DeniedWord, place);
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
