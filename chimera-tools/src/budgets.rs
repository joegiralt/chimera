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
use regex::Regex;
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

/// What a bank 1 size means for its set's line.
#[derive(Debug, PartialEq, Eq)]
pub enum Bank1 {
    Fits {
        budget: u64,
    },
    /// Why not, and whether the line may come down to the size.
    Breaks {
        why: String,
        lowerable: bool,
    },
}

/// The verdict on `size` B for set `name`.
pub fn judge_bank1(name: &str, size: u64, budgets: &Budgets) -> Bank1 {
    let Some(&budget) = budgets.get(name) else {
        return Bank1::Breaks {
            why: format!(
                "bank 1: no budget for {name}: add its line to tools/bank1-budget.txt (ADR 0198)"
            ),
            lowerable: false,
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
            lowerable: false,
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
            lowerable: true,
        };
    }
    Bank1::Fits { budget }
}

/// Whether a `*_LOWER` variable is set to anything at all.
fn lowering(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|value| !value.is_empty())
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
    bank1(args, lowering("BANK1_LOWER"))
}

fn bank1(args: &[String], lower_allowed: bool) -> Result<ExitCode, String> {
    let Some((name, bin, path)) = arguments(args, "bank1-budget.txt") else {
        eprintln!("usage: chimera-tools bank1-budget SET BIN [BUDGET]");
        return Ok(ExitCode::from(2));
    };
    let text = read(&path)?;
    let budgets = load(&text)?;
    let size = std::fs::metadata(bin)
        .map_err(|error| format!("{bin}: {error}"))?
        .len();
    match judge_bank1(name, size, &budgets) {
        Bank1::Fits { budget } => {
            println!("bank 1 of {name}: {size} B, budget {budget} B");
            Ok(ExitCode::SUCCESS)
        }
        Bank1::Breaks {
            lowerable: true, ..
        } if lower_allowed => {
            write(&path, &lower(&text, name, size))?;
            println!(
                "bank 1 of {name}: {size} B, its line lowered from {} B",
                budgets.get(name).copied().unwrap_or_default()
            );
            Ok(ExitCode::SUCCESS)
        }
        Bank1::Breaks { why, .. } => {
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
    /// Fails, but freed room only: the line may come down to `used`.
    Lower {
        used: u64,
    },
}

/// The verdict and report for set `name` from `rust-nm`'s output.
pub fn bank2_run(name: &str, nm: &str, budget_text: &str) -> Result<(Bank2, String), String> {
    let mut symbols = BTreeMap::new();
    for line in nm.lines() {
        if let [address, _, symbol] = line.split_whitespace().collect::<Vec<_>>().as_slice() {
            let address = u64::from_str_radix(address, 16)
                .map_err(|error| format!("rust-nm address {address}: {error}"))?;
            symbols.insert(*symbol, address);
        }
    }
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
        Bank2::Fails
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
    let text = read(&path)?;
    let (verdict, out) = bank2_run(name, &rust_nm(elf, false)?, &text)?;
    match verdict {
        Bank2::Fits => {
            println!("{out}");
            Ok(ExitCode::SUCCESS)
        }
        Bank2::Lower { used } if lowering("BANK2_LOWER") => {
            eprintln!("{out}");
            write(&path, &lower(&text, name, used))?;
            println!("bank 2 of {name}: its line lowered to {used} B");
            Ok(ExitCode::SUCCESS)
        }
        Bank2::Lower { .. } | Bank2::Fails => {
            eprintln!("{out}");
            Ok(ExitCode::FAILURE)
        }
    }
}

#[cfg(test)]
#[path = "budgets_tests.rs"]
mod tests;
