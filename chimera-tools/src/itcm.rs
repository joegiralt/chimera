// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! ITCM holds only its listed CPU-only residents (ADR 0266, 0286).
//!
//! Every symbol in `[__sitcm, __eitcm)` (read from the ELF) must be data
//! (`b`, `B`, `d`, `D`) named in tools/itcm-residents.txt; a weak, text or
//! any other kind fails. Absolute symbols (`A`, `a`: linker constants such
//! as `AXI_MARGIN`) are values, not storage, and are not judged. A listed
//! resident linked anywhere must be inside, and one whose owner is linked
//! must be there: `AUDIO` wherever `take_audio` is. A line of `rust-nm`
//! output this can't read fails too.

use crate::budgets::rust_nm;
use crate::repo;
use std::collections::{BTreeMap, BTreeSet};
use std::process::ExitCode;

const BOUNDS: [&str; 2] = ["__sitcm", "__eitcm"];

/// One resident's line: its type, how many, and the symbol whose linking
/// puts it in ITCM.
#[derive(Debug, PartialEq, Eq)]
pub struct Resident {
    pub type_name: String,
    pub count: u32,
    pub owner: Option<String>,
}

/// The residents file: `<symbol> | <type> | <count> [| <owner>]`.
pub fn load(text: &str) -> Result<BTreeMap<String, Resident>, String> {
    let mut out = BTreeMap::new();
    for (number, raw) in text.lines().enumerate().map(|(idx, raw)| (idx + 1, raw)) {
        let line = raw.split('#').next().unwrap_or_default().trim();
        if line.is_empty() {
            continue;
        }
        let fields: Vec<&str> = line.split('|').map(str::trim).collect();
        let count = fields
            .get(2)
            .filter(|count| count.bytes().all(|byte| byte.is_ascii_digit()))
            .and_then(|count| count.parse::<u32>().ok())
            .filter(|count| *count >= 1);
        let resident = match (fields.as_slice(), count) {
            ([symbol, type_name, _], Some(count)) | ([symbol, type_name, _, _], Some(count))
                if fields.iter().all(|field| !field.is_empty()) =>
            {
                Some((
                    (*symbol).to_owned(),
                    Resident {
                        type_name: (*type_name).to_owned(),
                        count,
                        owner: fields.get(3).map(|owner| (*owner).to_owned()),
                    },
                ))
            }
            _ => None,
        };
        let Some((symbol, resident)) = resident else {
            return Err(format!(
                "line {number}: want `<symbol> | <type> | <count> [| <owner>]`: {raw:?}"
            ));
        };
        if out.insert(symbol, resident).is_some() {
            return Err(format!("line {number}: {} twice", fields[0]));
        }
    }
    Ok(out)
}

/// A symbol's kind, as `rust-nm` letters it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Kind(char);

impl Kind {
    fn is_data(self) -> bool {
        matches!(self.0, 'b' | 'B' | 'd' | 'D')
    }

    fn is_absolute(self) -> bool {
        matches!(self.0, 'A' | 'a')
    }

    /// Undefined, weak undefined: printed with no address.
    fn is_undefined(self) -> bool {
        matches!(self.0, 'U' | 'w' | 'v')
    }
}

struct Symbol<'nm> {
    address: u64,
    kind: Kind,
    name: &'nm str,
}

/// Each defined symbol in `rust-nm -C` output; an error on a line that is
/// neither that nor an undefined one.
fn symbols(nm: &str) -> Result<Vec<Symbol<'_>>, String> {
    let mut out = Vec::new();
    for (number, raw) in nm.lines().enumerate().map(|(idx, raw)| (idx + 1, raw)) {
        if raw.trim().is_empty() {
            continue;
        }
        let fields = split_three(raw);
        let single = |text: &str| {
            let mut chars = text.chars();
            chars.next().filter(|_| chars.next().is_none()).map(Kind)
        };
        match fields.as_slice() {
            [address, kind, name] => {
                if let (Some(kind), Ok(address)) = (single(kind), u64::from_str_radix(address, 16))
                {
                    out.push(Symbol {
                        address,
                        kind,
                        name,
                    });
                    continue;
                }
            }
            [kind, _] if single(kind).is_some_and(Kind::is_undefined) => continue,
            _ => {}
        }
        return Err(format!("nm line {number}: unreadable: {raw:?}"));
    }
    Ok(out)
}

/// `raw` split at whitespace at most twice, as Python's `split(maxsplit=2)`.
fn split_three(raw: &str) -> Vec<&str> {
    let mut fields = Vec::new();
    let mut rest = raw.trim_start();
    while !rest.is_empty() {
        if fields.len() == 2 {
            fields.push(rest);
            break;
        }
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        fields.push(&rest[..end]);
        rest = rest[end..].trim_start();
    }
    fields
}

/// What is wrong with the ELF's ITCM, one line a fault; empty if nothing.
pub fn judge(nm: &str, residents: &BTreeMap<String, Resident>) -> Vec<String> {
    let syms = match symbols(nm) {
        Ok(syms) => syms,
        Err(error) => return vec![error],
    };
    let at: BTreeMap<&str, u64> = syms
        .iter()
        .filter(|sym| BOUNDS.contains(&sym.name))
        .map(|sym| (sym.name, sym.address))
        .collect();
    let (Some(&low), Some(&high)) = (at.get("__sitcm"), at.get("__eitcm")) else {
        return BOUNDS
            .iter()
            .filter(|bound| !at.contains_key(*bound))
            .map(|bound| format!("no {bound} in the ELF: is itcm.x linked?"))
            .collect();
    };
    let (mut bad, mut inside, mut outside) = (Vec::new(), BTreeSet::new(), BTreeSet::new());
    for sym in &syms {
        if BOUNDS.contains(&sym.name) || sym.kind.is_absolute() {
            continue;
        }
        if !(low..high).contains(&sym.address) {
            if residents.contains_key(sym.name) {
                outside.insert(sym.name);
            }
            continue;
        }
        if !sym.kind.is_data() {
            bad.push(format!(
                "{:08x} {} {}: not data, in ITCM's state (ADR 0286)",
                sym.address, sym.kind.0, sym.name
            ));
        } else if !residents.contains_key(sym.name) {
            bad.push(format!(
                "{:08x} {} {}: in ITCM but not in tools/itcm-residents.txt (ADR 0286)",
                sym.address, sym.kind.0, sym.name
            ));
        } else {
            inside.insert(sym.name);
        }
    }
    let linked: BTreeSet<&str> = syms.iter().map(|sym| sym.name).collect();
    for (name, resident) in residents {
        if outside.contains(name.as_str()) {
            bad.push(format!("{name}: linked outside ITCM (ADR 0286)"));
        } else if let Some(owner) = resident
            .owner
            .as_deref()
            .filter(|owner| linked.contains(owner) && !inside.contains(name.as_str()))
        {
            bad.push(format!(
                "{name}: not in ITCM, though {owner} is linked (ADR 0286)"
            ));
        }
    }
    bad
}

/// `check-itcm ELF`.
pub fn main(args: &[String]) -> Result<ExitCode, String> {
    let [elf] = args else {
        eprintln!("usage: chimera-tools check-itcm ELF");
        return Ok(ExitCode::from(2));
    };
    let path = repo::root().join("tools/itcm-residents.txt");
    let text =
        std::fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    let bad = judge(&rust_nm(elf, true)?, &load(&text)?);
    if bad.is_empty() {
        println!("{elf}: ITCM holds only listed residents");
        return Ok(ExitCode::SUCCESS);
    }
    eprintln!("{elf}: ITCM:\n{}", bad.join("\n"));
    Ok(ExitCode::FAILURE)
}

#[cfg(test)]
#[path = "itcm_tests.rs"]
mod tests;
