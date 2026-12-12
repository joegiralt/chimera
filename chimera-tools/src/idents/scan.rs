// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Reading Rust source as text: one-line closures' parameters, and the
//! `allow`/`expect` lists that would silence a lint. Indices are byte
//! offsets on char boundaries; clippy's columns are characters.

use crate::ratchet::CharColumn;
use crate::repo::RepoPath;
use regex::Regex;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

const OPEN: &str = "([{";
const CLOSE: &str = ")]}";

/// A raw string's head, its hashes captured.
static RAW: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r##"^b?r(#*)""##).expect("a fixed pattern"));
/// A char literal, escapes and all.
static CHAR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^'(?:\\(?:x[0-9a-fA-F]{2}|u\{[0-9a-fA-F]+\}|.)|[^\\'])'").expect("a fixed pattern")
});
/// A closure's head: `|params|` opened after `(`, `,`, `=`, `{`, `=>`, `:`
/// or `return` (an or-pattern's `|` follows a pattern instead), optionally
/// `async` and `move`.
static CLOSURE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:^|[(,={:]|=>|\breturn\b)\s*(?:async\s+)?(?:move\s+)?\|([^|]*)\|")
        .expect("a fixed pattern")
});
/// An `allow(` or `expect(` list's opening.
static LINT_LIST: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(?:allow|expect)\s*\(").expect("a fixed pattern"));

/// The char at byte `idx` of `text` (on a boundary, before its end).
fn char_at(text: &str, idx: usize) -> char {
    text[idx..].chars().next().unwrap_or('\0')
}

/// The byte index just past the char at `idx`, or the end.
fn next_char(text: &str, idx: usize) -> usize {
    (idx + char_at(text, idx).len_utf8()).min(text.len())
}

/// Whether a raw string's head (`r"`, `br#"`) starts at `idx`.
fn raw_head(text: &str, idx: usize) -> bool {
    matches!(char_at(text, idx), 'b' | 'r') && RAW.is_match(&text[idx..])
}

/// The index just past the string or char literal at `text[start]`, or
/// `start` if none starts there (a lifetime, a lone quote).
pub fn skip_literal(text: &str, start: usize) -> usize {
    if let Some(raw) = RAW.captures(&text[start..]) {
        let hashes = raw.get(1).map_or("", |hashes| hashes.as_str());
        let body = start + raw.get(0).map_or(0, |head| head.end());
        let closing = format!("\"{hashes}");
        return text[body..]
            .find(&closing)
            .map_or(text.len(), |at| body + at + 1 + hashes.len());
    }
    match char_at(text, start) {
        '"' => {
            let mut idx = start + 1;
            while idx < text.len() {
                match char_at(text, idx) {
                    '\\' => idx = next_char(text, next_char(text, idx)),
                    '"' => return idx + 1,
                    _ => idx = next_char(text, idx),
                }
            }
            text.len()
        }
        '\'' => CHAR
            .find(&text[start..])
            .map_or(start, |quoted| start + quoted.end()),
        _ => start,
    }
}

/// Whether a closure body that starts at `body` ends on its line: the
/// enclosing delimiter closes (depth under 0), a `,` or `;` at depth 0
/// ends it, or the line ends level (depth 0). An empty body, one only a
/// comment, or one left open (depth over 0) runs on to the next line.
pub fn one_line_body(body: &str) -> bool {
    if body.trim().is_empty() || body.trim_start().starts_with("//") {
        return false;
    }
    let mut depth = 0_i64;
    let mut idx = 0;
    while idx < body.len() {
        if body[idx..].starts_with("//") {
            break;
        }
        let char = char_at(body, idx);
        if matches!(char, '"' | '\'') || raw_head(body, idx) {
            let after = skip_literal(body, idx);
            if after > idx {
                idx = after;
                continue;
            }
        }
        if OPEN.contains(char) {
            depth += 1;
        } else if CLOSE.contains(char) {
            depth -= 1;
            if depth < 0 {
                return true;
            }
        } else if matches!(char, ',' | ';') && depth == 0 {
            return true;
        }
        idx = next_char(body, idx);
    }
    depth == 0
}

/// Whether the 1-based character `column` of `line` falls in the
/// parameters of a closure whose body ends on that line.
pub fn one_line_closure_param(line: &str, column: CharColumn) -> bool {
    for head in CLOSURE.captures_iter(line) {
        let (Some(whole), Some(params)) = (head.get(0), head.get(1)) else {
            continue;
        };
        if CharColumn::before(line, params.start()) < column
            && column <= CharColumn::before(line, params.end())
        {
            return one_line_body(&line[whole.end()..]);
        }
    }
    false
}

/// The items of the `(…)` list opening at `text[start]`, whitespace
/// dropped, string literals (a `reason`) as `""`.
pub fn lint_list(text: &str, start: usize) -> Vec<String> {
    let (mut items, mut current, mut depth, mut idx) = (Vec::new(), String::new(), 0_i64, start);
    while idx < text.len() {
        let char = char_at(text, idx);
        if char == '"' || raw_head(text, idx) {
            idx = skip_literal(text, idx);
            current.push_str("\"\"");
            continue;
        }
        if OPEN.contains(char) {
            depth += 1;
            if depth == 1 {
                idx += 1;
                continue;
            }
        } else if CLOSE.contains(char) {
            depth -= 1;
            if depth == 0 {
                items.push(current);
                return items;
            }
        } else if char == ',' && depth == 1 {
            items.push(std::mem::take(&mut current));
            idx += 1;
            continue;
        }
        if !char.is_whitespace() {
            current.push(char);
        }
        idx = next_char(text, idx);
    }
    items.push(current);
    items
}

/// `text` with comments and string and char literals blanked, newlines
/// kept, so a doc example or a message never counts as an attribute.
pub fn code_only(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut idx = 0;
    while idx < text.len() {
        let char = char_at(text, idx);
        let starts_raw = matches!(char, 'b' | 'r') && {
            // The head within 70 chars, not inside a word (`attr"`).
            let window = text[idx..]
                .char_indices()
                .nth(70)
                .map_or(text.len(), |(at, _)| idx + at);
            let after_word = text[..idx]
                .chars()
                .next_back()
                .is_some_and(|prev| prev.is_alphanumeric() || prev == '_');
            RAW.is_match(&text[idx..window]) && !after_word
        };
        let end = if text[idx..].starts_with("//") {
            text[idx..].find('\n').map_or(text.len(), |at| idx + at)
        } else if text[idx..].starts_with("/*") {
            text[idx + 2..]
                .find("*/")
                .map_or(text.len(), |at| idx + 2 + at + 2)
        } else if matches!(char, '"' | '\'') || starts_raw {
            skip_literal(text, idx)
        } else {
            idx
        };
        if end == idx {
            out.push(char);
            idx = next_char(text, idx);
            continue;
        }
        out.extend(
            text[idx..end]
                .chars()
                .map(|blanked| if blanked == '\n' { '\n' } else { ' ' }),
        );
        idx = end;
    }
    out
}

/// `path:line` of each `allow`/`expect` in `sources` that names one of
/// `silences`; comments and literals never count.
pub fn bypasses(sources: &BTreeMap<RepoPath, String>, silences: &BTreeSet<&str>) -> Vec<String> {
    let mut found = Vec::new();
    for (path, source) in sources {
        let text = code_only(source);
        for hit in LINT_LIST.find_iter(&text) {
            let items = lint_list(&text, hit.end() - 1);
            if items.iter().any(|item| silences.contains(item.as_str())) {
                let line = text[..hit.start()].matches('\n').count() + 1;
                found.push(format!("{path}:{line}"));
            }
        }
    }
    found
}
