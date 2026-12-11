// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The bank budgets. Bank 1 is frozen (ADR 0198): a firmware set's bank-1
//! .bin may not outgrow its line in tools/bank1-budget.txt. Bank 2's room
//! (ADR 0272): free space per region from the ELF's end symbols, held to
//! ADR 0251's 8 KB floor on the total and to the set's line in
//! tools/bank2-budget.txt under bank 1's rules. The line is bank 2's bytes
//! in use; the room is S0-S3 plus S4-S5 and S6-S7 less each slot's 1 KB
//! reserve and 32 B end marker.

use crate::repo;
use regex::{Captures, Regex};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::LazyLock;

/// Alignment and inlining noise: a build may sit this far over its line.
pub const SLACK: u64 = 64;
/// Freed room is given back: this far under, the line must come down.
pub const GIVE_BACK: u64 = 1024;
/// ADR 0251: bank 2 keeps 8 KB free, over all three regions; a region
/// under it only warns, ahead of its link failing.
pub const FLOOR: u64 = 8192;

static ADR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\bADR \d{4}\b").expect("a fixed pattern"));

/// A budget file: each firmware set's bytes.
pub type Budgets = BTreeMap<String, u64>;

/// The budgets in `text`; every line names its ADR.
pub fn load(text: &str) -> Result<Budgets, String> {
    let mut out = Budgets::new();
    for (number, raw) in text.lines().enumerate().map(|(idx, raw)| (idx + 1, raw)) {
        let (line, note) = raw.split_once('#').unwrap_or((raw, ""));
        if line.trim().is_empty() {
            continue;
        }
        let fields: Vec<&str> = line.split_whitespace().collect();
        let parsed = match fields.as_slice() {
            [set, bytes] if bytes.bytes().all(|byte| byte.is_ascii_digit()) => {
                bytes.parse::<u64>().ok().map(|bytes| (*set, bytes))
            }
            _ => None,
        };
        let Some((set, bytes)) = parsed else {
            return Err(format!(
                "line {number}: want `<set> <bytes>  # ADR NNNN: why`: {raw:?}"
            ));
        };
        if !ADR.is_match(note) {
            return Err(format!(
                "line {number}: {set}'s budget names no ADR (a raise is an ADR exception): {raw:?}"
            ));
        }
        if out.insert(set.to_owned(), bytes).is_some() {
            return Err(format!("line {number}: {set} twice"));
        }
    }
    Ok(out)
}

/// `text` with `name`'s line set to `size`, its comment kept.
pub fn lower(text: &str, name: &str, size: u64) -> String {
    let line =
        Regex::new(&format!(r"(?m)^({}\s+)\d+", regex::escape(name))).expect("an escaped name");
    line.replacen(text, 1, format!("${{1}}{size}")).into_owned()
}

/// A raise's note, from `BANK1_RAISE` or `BANK2_RAISE`: `ADR NNNN why`.
#[derive(Debug, PartialEq, Eq)]
pub struct RaiseNote {
    adr: String,
    why: String,
}

impl RaiseNote {
    /// The note in `value`, which must start with the ADR it raises under.
    pub fn parse(value: &str) -> Result<Self, String> {
        let value = value.trim();
        match ADR.find(value) {
            Some(found) if found.start() == 0 => Ok(Self {
                adr: found.as_str().to_owned(),
                why: value[found.end()..].trim().to_owned(),
            }),
            _ => Err(format!(
                "a raise names its ADR first (`ADR NNNN why`), not {value:?}: a raise is an ADR exception (ADR 0198)"
            )),
        }
    }
}

/// `text` with `name`'s line raised from `old` to `size`, the raise
/// appended to its comment as `; ADR NNNN +delta why (from old)`.
pub fn raise(text: &str, name: &str, old: u64, size: u64, note: &RaiseNote) -> String {
    let line = Regex::new(&format!(r"(?m)^({}\s+)\d+([^\n]*)$", regex::escape(name)))
        .expect("an escaped name");
    let why = if note.why.is_empty() {
        String::new()
    } else {
        format!(" {}", note.why)
    };
    line.replacen(text, 1, |caps: &Captures| {
        format!(
            "{}{size}{}; {} +{}{why} (from {old})",
            &caps[1],
            caps[2].trim_end(),
            note.adr,
            size.saturating_sub(old)
        )
    })
    .into_owned()
}

/// How a broken line may be mended.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Mend {
    /// Freed room: the line may come down (`*_LOWER`).
    Lower,
    /// Growth: only an ADR raises the line (`*_RAISE`).
    Raise,
    /// No line for the set: add one by hand.
    AddLine,
}

/// What a bank 1 size means for its set's line.
#[derive(Debug, PartialEq, Eq)]
pub enum Bank1 {
    Fits {
        budget: u64,
    },
    /// Why not, and how the line may be mended.
    Breaks {
        why: String,
        mend: Mend,
    },
}

/// The verdict on `size` B for set `name`.
pub fn judge_bank1(name: &str, size: u64, budgets: &Budgets) -> Bank1 {
    let Some(&budget) = budgets.get(name) else {
        return Bank1::Breaks {
            why: format!(
                "bank 1: no budget for {name}: add its line to tools/bank1-budget.txt (ADR 0198)"
            ),
            mend: Mend::AddLine,
        };
    };
    if size > budget + SLACK {
        let why = format!(
            "bank 1 of {name} is {size} B, {} B over its budget of {budget} B.\n\
             Bank 1 is frozen (ADR 0198): move the new code behind a bank-2 door\n\
             (ADR 0137; as SemDoor, FuzzDoor or the reverb's), leaving bank 1 a stub.\n\
             Only data a closed door needs (specs, disk codes, page tables, labels),\n\
             measured and listed in the feature's ADR, or another ADR 0198 exception\n\
             raises the line: edit tools/bank1-budget.txt, its comment naming that ADR.",
            size - budget
        );
        return Bank1::Breaks {
            why,
            mend: Mend::Raise,
        };
    }
    if size + GIVE_BACK < budget {
        let why = format!(
            "bank 1 of {name} is {size} B, {} B under its budget of {budget} B:\n\
             lower its line in tools/bank1-budget.txt to {size} so the room stays bank 2's\n\
             (`BANK1_LOWER=1 just check` lowers every set's line it builds).",
            budget - size
        );
        return Bank1::Breaks {
            why,
            mend: Mend::Lower,
        };
    }
    Bank1::Fits { budget }
}

/// Whether a `*_LOWER` variable is set to anything at all.
fn lowering(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|value| !value.is_empty())
}

/// A `*_RAISE` variable's note, if it is set.
fn raising(name: &str) -> Result<Option<RaiseNote>, String> {
    match std::env::var(name) {
        Ok(value) if !value.is_empty() => RaiseNote::parse(&value)
            .map(Some)
            .map_err(|error| format!("{name}: {error}")),
        _ => Ok(None),
    }
}

/// What a check may do to a broken line: `*_LOWER` and `*_RAISE`.
#[derive(Default)]
pub struct Mending {
    pub lower: bool,
    pub raise: Option<RaiseNote>,
}

impl Mending {
    fn from_env(bank: &str) -> Result<Self, String> {
        Ok(Self {
            lower: lowering(&format!("{bank}_LOWER")),
            raise: raising(&format!("{bank}_RAISE"))?,
        })
    }
}

fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|error| format!("{}: {error}", path.display()))
}

/// `SET FILE [BUDGET]`, the budget defaulting to `shipped`.
fn arguments<'arg>(args: &'arg [String], shipped: &str) -> Option<(&'arg str, &'arg str, PathBuf)> {
    match args {
        [set, file] => Some((set, file, repo::root().join("tools").join(shipped))),
        [set, file, budget] => Some((set, file, PathBuf::from(budget))),
        _ => None,
    }
}

/// `bank1-budget SET BIN [BUDGET]`: SET is the set's features as `just
/// check` builds it (`default` for none), BIN its bank-1 image
/// (`rust-objcopy -R .bank2`).
pub fn bank1_main(args: &[String]) -> Result<ExitCode, String> {
    bank1(args, &Mending::from_env("BANK1")?)
}

fn bank1(args: &[String], mending: &Mending) -> Result<ExitCode, String> {
    let Some((name, bin, path)) = arguments(args, "bank1-budget.txt") else {
        eprintln!("usage: chimera-tools bank1-budget SET BIN [BUDGET]");
        return Ok(ExitCode::from(2));
    };
    let text = read(&path)?;
    let budgets = load(&text)?;
    let size = std::fs::metadata(bin)
        .map_err(|error| format!("{bin}: {error}"))?
        .len();
    let old = budgets.get(name).copied().unwrap_or_default();
    match (judge_bank1(name, size, &budgets), &mending.raise) {
        (Bank1::Fits { budget }, _) => {
            println!("bank 1 of {name}: {size} B, budget {budget} B");
            Ok(ExitCode::SUCCESS)
        }
        (
            Bank1::Breaks {
                mend: Mend::Lower, ..
            },
            _,
        ) if mending.lower => {
            write(&path, &lower(&text, name, size))?;
            println!("bank 1 of {name}: {size} B, its line lowered from {old} B");
            Ok(ExitCode::SUCCESS)
        }
        (
            Bank1::Breaks {
                mend: Mend::Raise, ..
            },
            Some(note),
        ) => {
            write(&path, &raise(&text, name, old, size, note))?;
            println!(
                "bank 1 of {name}: {size} B, its line raised from {old} B under {}",
                note.adr
            );
            Ok(ExitCode::SUCCESS)
        }
        (Bank1::Breaks { why, .. }, _) => {
            eprintln!("{why}");
            Ok(ExitCode::FAILURE)
        }
    }
}

/// One of bank 2's regions: its end symbol, where it starts and its limit.
struct Region {
    name: &'static str,
    end_symbol: &'static str,
    start: u64,
    limit: u64,
    note: &'static str,
}

const REGIONS: [Region; 3] = [
    Region {
        name: "S0-S3",
        end_symbol: "__bank2_lo_end",
        start: 0x0810_0000,
        limit: 0x0818_0000,
        note: "",
    },
    Region {
        name: "S4-S5",
        end_symbol: "__bank2_s4_end",
        start: 0x0818_0400,
        limit: 0x081B_FFE0,
        note: "(1 KB slot, 32 B marker)",
    },
    Region {
        name: "S6-S7",
        end_symbol: "__bank2_s6_end",
        start: 0x081C_0400,
        limit: 0x081F_FFE0,
        note: "(1 KB slot, 32 B marker)",
    },
];

/// Bank 2's room: every region's bytes.
pub fn room() -> u64 {
    REGIONS
        .iter()
        .map(|region| region.limit - region.start)
        .sum()
}

/// What bank 2's use means for its set's line.
#[derive(Debug, PartialEq, Eq)]
pub enum Bank2 {
    Fits,
    Fails,
    /// Over its line, room still above the floor: only an ADR raises it to `used`.
    Over {
        used: u64,
    },
    /// Fails, but freed room only: the line may come down to `used`.
    Lower {
        used: u64,
    },
}

/// `rust-nm`'s symbols and their addresses.
fn symbols(nm: &str) -> Result<BTreeMap<&str, u64>, String> {
    let mut symbols = BTreeMap::new();
    for line in nm.lines() {
        if let [address, _, symbol] = line.split_whitespace().collect::<Vec<_>>().as_slice() {
            let address = u64::from_str_radix(address, 16)
                .map_err(|error| format!("rust-nm address {address}: {error}"))?;
            symbols.insert(*symbol, address);
        }
    }
    Ok(symbols)
}

/// Bank 2's bytes in use, from `rust-nm`'s output.
pub fn bank2_used(nm: &str) -> Result<u64, String> {
    let symbols = symbols(nm)?;
    let mut free = 0;
    for region in &REGIONS {
        let end = symbols
            .get(region.end_symbol)
            .ok_or_else(|| format!("{} missing from the ELF", region.end_symbol))?;
        free += region.limit.saturating_sub(*end);
    }
    Ok(room() - free)
}

/// The verdict and report for set `name` from `rust-nm`'s output.
pub fn bank2_run(name: &str, nm: &str, budget_text: &str) -> Result<(Bank2, String), String> {
    let symbols = symbols(nm)?;
    let (mut out, mut warn, mut free) = (Vec::new(), Vec::new(), 0);
    for region in &REGIONS {
        let Some(end) = symbols.get(region.end_symbol) else {
            return Ok((
                Bank2::Fails,
                format!("{} missing from the ELF", region.end_symbol),
            ));
        };
        let left = region.limit.saturating_sub(*end);
        free += left;
        out.push(
            format!("bank 2 {}   free = {left} B   {}", region.name, region.note)
                .trim_end()
                .to_owned(),
        );
        if left < FLOOR {
            warn.push(format!(
                "warning: bank 2 {} has {left} B free, under {FLOOR} B: new code goes to another region's groups before it fails to link",
                region.name
            ));
        }
    }
    let used = room() - free;
    let budgets = load(budget_text)?;
    let Some(&budget) = budgets.get(name) else {
        return Ok((
            Bank2::Fails,
            format!(
                "bank 2: no budget for {name}: add its line to tools/bank2-budget.txt (ADR 0272)"
            ),
        ));
    };
    out.push(format!(
        "bank 2 total   free = {free} B, used {used} B, budget {budget} B"
    ));
    out.extend(warn);
    let verdict = if free < FLOOR {
        out.push(format!(
            "bank 2 of {name} has {free} B free, under ADR 0251's {FLOOR} B floor"
        ));
        Bank2::Fails
    } else if used > budget + SLACK {
        out.push(format!("bank 2 of {name} uses {used} B, {} B over its budget of {budget} B: raise the line under an ADR", used - budget));
        Bank2::Over { used }
    } else if used + GIVE_BACK < budget {
        out.push(format!(
            "bank 2 of {name} uses {used} B, {} B under its budget: lower its line in tools/bank2-budget.txt to {used}",
            budget - used
        ));
        Bank2::Lower { used }
    } else {
        Bank2::Fits
    };
    Ok((verdict, out.join("\n")))
}

/// `rust-nm`'s output for `elf`, demangled if `demangle`.
pub fn rust_nm(elf: &str, demangle: bool) -> Result<String, String> {
    let mut command = Command::new("rust-nm");
    if demangle {
        command.arg("-C");
    }
    let done = command
        .arg(elf)
        .output()
        .map_err(|error| format!("rust-nm: {error}"))?;
    if !done.status.success() {
        return Err(format!(
            "rust-nm {elf} failed: {}",
            String::from_utf8_lossy(&done.stderr).trim()
        ));
    }
    String::from_utf8(done.stdout).map_err(|error| format!("rust-nm {elf}: {error}"))
}

/// `bank2-budget SET ELF [BUDGET]`.
pub fn bank2_main(args: &[String]) -> Result<ExitCode, String> {
    let Some((name, elf, path)) = arguments(args, "bank2-budget.txt") else {
        eprintln!("usage: chimera-tools bank2-budget SET ELF [BUDGET]");
        return Ok(ExitCode::from(2));
    };
    bank2(
        name,
        &rust_nm(elf, false)?,
        &path,
        &Mending::from_env("BANK2")?,
    )
}

fn bank2(name: &str, nm: &str, path: &Path, mending: &Mending) -> Result<ExitCode, String> {
    let text = read(path)?;
    let (verdict, out) = bank2_run(name, nm, &text)?;
    match (verdict, &mending.raise) {
        (Bank2::Fits, _) => {
            println!("{out}");
            Ok(ExitCode::SUCCESS)
        }
        (Bank2::Lower { used }, _) if mending.lower => {
            eprintln!("{out}");
            write(path, &lower(&text, name, used))?;
            println!("bank 2 of {name}: its line lowered to {used} B");
            Ok(ExitCode::SUCCESS)
        }
        (Bank2::Over { used }, Some(note)) => {
            eprintln!("{out}");
            let old = load(&text)?.get(name).copied().unwrap_or_default();
            write(path, &raise(&text, name, old, used, note))?;
            println!(
                "bank 2 of {name}: its line raised to {used} B under {}",
                note.adr
            );
            Ok(ExitCode::SUCCESS)
        }
        (Bank2::Lower { .. } | Bank2::Over { .. } | Bank2::Fails, _) => {
            eprintln!("{out}");
            Ok(ExitCode::FAILURE)
        }
    }
}

/// One set's row of `just bank-measure`: bank 1's size, line and delta,
/// and bank 2's where the set has a bank-2 line. `-` for a missing line.
pub fn bank_row(name: &str, bank1: u64, bank2: Option<u64>, lines: [&Budgets; 2]) -> String {
    let cell = |size: u64, line: Option<&u64>| match line {
        Some(&line) => format!(
            "{size:>7} line {line:>7} {:>+6}",
            i128::from(size) - i128::from(line)
        ),
        None => format!("{size:>7} line       -      -"),
    };
    let mut row = format!("{name:<24} bank 1 {}", cell(bank1, lines[0].get(name)));
    if let (Some(used), Some(line)) = (bank2, lines[1].get(name)) {
        row.push_str(&format!("   bank 2 {}", cell(used, Some(line))));
    }
    row
}

/// `bank-row SET BIN ELF`: the set's row against both budget files, never
/// failing on a line (the table is for raising or lowering them).
pub fn bank_row_main(args: &[String]) -> Result<ExitCode, String> {
    let [name, bin, elf] = args else {
        eprintln!("usage: chimera-tools bank-row SET BIN ELF");
        return Ok(ExitCode::from(2));
    };
    let tools = repo::root().join("tools");
    let bank1_lines = load(&read(&tools.join("bank1-budget.txt"))?)?;
    let bank2_lines = load(&read(&tools.join("bank2-budget.txt"))?)?;
    let size = std::fs::metadata(bin)
        .map_err(|error| format!("{bin}: {error}"))?
        .len();
    let used = if bank2_lines.contains_key(name.as_str()) {
        Some(bank2_used(&rust_nm(elf, false)?)?)
    } else {
        None
    };
    println!(
        "{}",
        bank_row(name, size, used, [&bank1_lines, &bank2_lines])
    );
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
#[path = "budgets_tests.rs"]
mod tests;
