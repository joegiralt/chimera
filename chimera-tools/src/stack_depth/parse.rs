// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The disassembly read into functions: frames, calls, tail calls,
//! pointer calls, and every word the image holds.

use regex::Regex;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("a fixed pattern")
}

static HEADER: LazyLock<Regex> = LazyLock::new(|| pattern(r"^([0-9a-f]{8}) <(.+)>:$"));
/// The mnemonic follows the address (and raw bytes, if shown) after a tab.
static INSN: LazyLock<Regex> = LazyLock::new(|| pattern(r"^\s*[0-9a-f]+:[^\t]*\t(\S+)\s*(.*)$"));
/// A branch's target: the whole demangled name, nested `<…>` and all.
static TARGET: LazyLock<Regex> = LazyLock::new(|| pattern(r"0x[0-9a-f]+ <(.+)>(?:\s+@.*)?$"));
/// A target inside a function: `<name+0x1c>`.
static OFFSET: LazyLock<Regex> = LazyLock::new(|| pattern(r"\+0x[0-9a-f]+$"));
/// A conditional branch, `bne.w` and kin: one to another function's start
/// is a conditional tail call.
static COND_B: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^b(?:eq|ne|cs|hs|cc|lo|mi|pl|vs|vc|hi|ls|ge|lt|gt|le)(?:\.w)?$"));
static DATA_ROW: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^ ([0-9a-f]+) ((?:[0-9a-f]{8} ?){1,4})"));
static RANGE: LazyLock<Regex> = LazyLock::new(|| pattern(r"^([rsd])(\d+)-[rsd](\d+)$"));
static SUB_SP: LazyLock<Regex> = LazyLock::new(|| pattern(r"^sp,\s*(?:sp,\s*)?#(0x[0-9a-f]+|\d+)"));
static MOVW: LazyLock<Regex> = LazyLock::new(|| pattern(r"^(r\d+|ip|lr),\s*#(0x[0-9a-f]+|\d+)"));
static POINTER: LazyLock<Regex> = LazyLock::new(|| pattern(r"^(?:r\d+|ip|lr)\b"));

/// One function: its frame, the functions it calls and tail-calls, and
/// how many calls it makes through a pointer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Func {
    pub frame: u64,
    pub calls: BTreeSet<String>,
    pub tails: BTreeSet<String>,
    pub pointer_calls: u64,
}

impl Func {
    #[cfg(test)]
    #[cfg(test)]
    /// A function with only a frame and its calls (a test's).
    pub fn leaf(frame: u64, calls: &[&str], pointer_calls: u64) -> Self {
        Self {
            frame,
            calls: calls.iter().map(|call| (*call).to_owned()).collect(),
            tails: BTreeSet::new(),
            pointer_calls,
        }
    }
}

/// Functions by name, their start addresses, and every word the image
/// holds (where function pointers live).
#[derive(Debug, Default)]
pub struct Image {
    pub funcs: BTreeMap<String, Func>,
    pub starts: BTreeMap<String, u64>,
    pub words: BTreeSet<u64>,
}

/// An immediate as objdump prints it: `0x…` hex or decimal.
fn immediate(text: &str) -> Option<u64> {
    text.strip_prefix("0x").map_or_else(
        || text.parse().ok(),
        |hex| u64::from_str_radix(hex, 16).ok(),
    )
}

/// Registers in a push list: `{r4, r5, lr}` or `{d8-d15}`.
pub fn regs(operands: &str) -> u64 {
    operands
        .trim_matches(|char| matches!(char, '{' | '}' | ' '))
        .split(',')
        .map(|part| {
            RANGE.captures(part.trim()).map_or(1, |range| {
                let bound = |idx: usize| {
                    range
                        .get(idx)
                        .and_then(|digits| digits.as_str().parse::<u64>().ok())
                        .unwrap_or(0)
                };
                (bound(3) + 1).saturating_sub(bound(2))
            })
        })
        .sum()
}

fn target(args: &str) -> Option<&str> {
    TARGET
        .captures(args)
        .and_then(|found| found.get(1))
        .map(|name| name.as_str())
        .filter(|name| !OFFSET.is_match(name))
}

/// `llvm-objdump -d` output, optionally followed by `-s` of the data
/// sections: their words are where function pointers live.
pub fn parse<'line>(lines: impl IntoIterator<Item = &'line str>) -> Image {
    let mut img = Image::default();
    let mut ends: BTreeMap<String, u64> = BTreeMap::new();
    let (mut current, mut data, mut table): (Option<String>, bool, bool) = (None, false, false);
    let mut low: BTreeMap<String, u64> = BTreeMap::new();
    let mut dumped: Vec<(u64, u64)> = Vec::new();
    for line in lines {
        let line = line.trim_end_matches('\n');
        if line.starts_with("Contents of section") {
            data = true;
            continue;
        }
        if data {
            if let Some(row) = DATA_ROW.captures(line) {
                let at = row
                    .get(1)
                    .and_then(|at| u64::from_str_radix(at.as_str(), 16).ok())
                    .unwrap_or(0);
                for (idx, group) in row
                    .get(2)
                    .map_or("", |groups| groups.as_str())
                    .split_whitespace()
                    .enumerate()
                {
                    if let Ok(bytes) = u32::from_str_radix(group, 16) {
                        dumped.push((at + 4 * idx as u64, u64::from(bytes.swap_bytes())));
                    }
                }
            }
            continue;
        }
        if let Some(header) = HEADER.captures(line) {
            let name = header.get(2).map_or("", |name| name.as_str()).to_owned();
            let start = header
                .get(1)
                .and_then(|at| u64::from_str_radix(at.as_str(), 16).ok())
                .unwrap_or(0);
            img.funcs.insert(name.clone(), Func::default());
            img.starts.insert(name.clone(), start);
            current = Some(name);
            low.clear();
            table = false;
            continue;
        }
        let (Some(insn), Some(name)) = (INSN.captures(line), current.as_ref()) else {
            continue;
        };
        if let Some(addr) = line
            .split(':')
            .next()
            .and_then(|addr| u64::from_str_radix(addr.trim(), 16).ok())
        {
            ends.insert(name.clone(), addr + 4);
        }
        let op = insn.get(1).map_or("", |op| op.as_str());
        let args = insn.get(2).map_or("", |args| args.as_str());
        let Some(func) = img.funcs.get_mut(name) else {
            continue;
        };
        // A `tbb`/`tbh` table's offsets, up to the next instruction, are
        // data the disassembler shows as `.word`s: never a pointer.
        if op == "tbb" || op == "tbh" {
            table = true;
        } else if !op.starts_with('.') {
            table = false;
        }
        match op {
            ".word" => {
                if !table && let Some(word) = args.split_whitespace().next().and_then(immediate) {
                    img.words.insert(word);
                }
            }
            "push" | "push.w" => func.frame += 4 * regs(args),
            "vpush" => func.frame += if args.contains('d') { 8 } else { 4 } * regs(args),
            "sub" | "sub.w" | "subw" => {
                if let Some(bytes) = SUB_SP
                    .captures(args)
                    .and_then(|found| found.get(1))
                    .and_then(|bytes| immediate(bytes.as_str()))
                {
                    func.frame += bytes;
                }
            }
            "movw" | "movt" => {
                if let Some(found) = MOVW.captures(args) {
                    let register = found.get(1).map_or("", |register| register.as_str());
                    let value = found
                        .get(2)
                        .and_then(|value| immediate(value.as_str()))
                        .unwrap_or(0);
                    if op == "movw" {
                        low.insert(register.to_owned(), value);
                    } else if let Some(bottom) = low.remove(register) {
                        img.words.insert(value << 16 | bottom);
                    }
                }
            }
            "bl" => {
                if let Some(callee) = target(args) {
                    func.calls.insert(callee.to_owned());
                }
            }
            _ if op == "b" || op == "b.w" || COND_B.is_match(op) => {
                if let Some(callee) = target(args).filter(|callee| *callee != name.as_str()) {
                    func.tails.insert(callee.to_owned());
                }
            }
            _ if (op.starts_with("blx") || (op == "bx" && args.trim() != "lr"))
                && POINTER.is_match(args.trim()) =>
            {
                func.pointer_calls += 1
            }
            _ => {}
        }
    }
    // A dumped word inside a function is its instruction bytes (bank 2's
    // code shares `.bank2` with the door's table): its literals came in as
    // `.word`s above, the rest is never a pointer.
    let mut spans: Vec<(u64, u64)> = img
        .starts
        .iter()
        .map(|(name, start)| (*start, ends.get(name).copied().unwrap_or(*start)))
        .collect();
    spans.sort_unstable();
    for (at, word) in dumped {
        let inside = spans
            .partition_point(|(start, _)| *start <= at)
            .checked_sub(1)
            .and_then(|idx| spans.get(idx))
            .is_some_and(|(_, end)| at < *end);
        if !inside {
            img.words.insert(word);
        }
    }
    img
}
