// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Static loop counts for the filter probes (spec § Cost, ADR 0056).
//!
//! Disassembles the ELF (`llvm-objdump -d -C --mcpu=cortex-m7`), finds the
//! one function whose name holds the substring, and counts each innermost
//! loop: a head's backward branches' span, head to last back-edge, that
//! holds no other. A loop with an `if` in it (the filter's `saturate`) also
//! gets its fast and slow paths round, the instructions one sample runs
//! with every `if` skipped or taken. LLVM unrolls some loops, so each
//! loop's stride (samples a time round) is read from its induction
//! register: a byte offset stepped up by `K` and compared with an immediate
//! `#I` runs `K` samples a time round if `I` ≤ 64 (a sample index), else
//! `K/4` (a byte offset over `f32`s); one counted down by `subs rN, #K`
//! from `#I` runs `64·K/I`. With neither, the stride is unknown and the
//! counts are a time round. Every instruction outside the loops is
//! `block_instr` (per-block work, which the bill divides by 64).
//! Literal-pool words are not counted. Prints each loop's instructions,
//! `vdiv`s, `vsqrt`s and cycles:
//! `ceil5(instr × 1.46 × 1.1 + 12 × (vdiv + vsqrt))`.

use crate::ratio::Ratio;
use regex::Regex;
use std::collections::BTreeMap;
use std::num::NonZeroU64;
use std::process::{Command, ExitCode};
use std::sync::LazyLock;

fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("a fixed pattern")
}

static HEAD: LazyLock<Regex> = LazyLock::new(|| pattern(r"^[0-9a-f]+ <(.*)>:$"));
static INSN: LazyLock<Regex> = LazyLock::new(|| pattern(r"^\s*([0-9a-f]+):\s+(\S+)\s*(.*)$"));
static DATA: LazyLock<Regex> = LazyLock::new(|| pattern(r"\s\.(?:word|short|byte|long)\b"));
static TARGET: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^(?:[rR]\d+,\s*)?(?:0x)?([0-9a-f]+)\b"));
static CALL: LazyLock<Regex> = LazyLock::new(|| pattern(r"^blx?(?:\.w)?$"));
static BRANCH: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"^(?:b(eq|ne|cs|hs|cc|lo|mi|pl|vs|vc|hi|ls|ge|lt|gt|le)?|cbn?z)(?:\.[wn])?$")
});
static MOV: LazyLock<Regex> = LazyLock::new(|| pattern(r"^(r\d+|lr|ip),\s*#(0x[0-9a-f]+|\d+)$"));
static REGISTER: LazyLock<Regex> = LazyLock::new(|| pattern(r"^(?:r\d+|lr|ip)$"));

/// Callees off the hot path: the envelope's stage change runs once a
/// stage. A back-edge span that only calls these is its out-of-line path,
/// not a loop; its instructions count per block.
const COLD: [&str; 1] = ["OpEnv>::stage_end"];

/// One disassembled instruction: address, mnemonic, operands.
#[derive(Clone, Debug)]
pub struct Insn {
    pub addr: u64,
    pub op: String,
    pub args: String,
}

/// A direct branch: where to, and whether it may fall through.
struct Branch {
    target: u64,
    conditional: bool,
}

fn branch(insn: &Insn) -> Option<Branch> {
    let found = BRANCH.captures(&insn.op)?;
    let target = TARGET.captures(&insn.args)?.get(1)?;
    Some(Branch {
        target: u64::from_str_radix(target.as_str(), 16).ok()?,
        conditional: insn.op.starts_with("cb") || found.get(1).is_some(),
    })
}

/// Leaves the function or jumps by table: no path round goes on.
fn ends(insn: &Insn) -> bool {
    let first = insn.args.split(',').next().unwrap_or_default();
    let op = insn.op.as_str();
    op.starts_with("bx")
        || op.starts_with("tbb")
        || op.starts_with("tbh")
        || (op.starts_with("pop") && insn.args.contains("pc"))
        || ((op.starts_with("ldr") || op.starts_with("mov")) && first.trim() == "pc")
}

/// An immediate as objdump prints it: `0x…` hex or decimal.
fn immediate(text: &str) -> Option<i64> {
    text.strip_prefix("0x").map_or_else(
        || text.parse().ok(),
        |hex| i64::from_str_radix(hex, 16).ok(),
    )
}

/// `rN, #I` or `rN, rN, #I` (the same register twice): the register and
/// the immediate.
fn register_immediate(args: &str) -> Option<(&str, i64)> {
    let (register, rest) = args.split_once(',')?;
    if !REGISTER.is_match(register) {
        return None;
    }
    let rest = rest.trim_start();
    let rest = rest
        .strip_prefix(register)
        .and_then(|after| after.strip_prefix(','))
        .map_or(rest, str::trim_start);
    let digits = rest.strip_prefix('#')?;
    let valid = digits.strip_prefix("0x").map_or_else(
        || !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()),
        |hex| {
            !hex.is_empty()
                && hex
                    .bytes()
                    .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        },
    );
    if !valid {
        return None;
    }
    Some((register, immediate(digits)?))
}

/// The one function whose name holds `symbol`: its name and body.
fn function(disasm: &str, symbol: &str) -> Result<(String, Vec<Insn>), String> {
    let mut found: Vec<(String, Vec<Insn>)> = Vec::new();
    let mut open = false;
    for line in disasm.lines() {
        if let Some(head) = HEAD.captures(line.trim()) {
            let name = head.get(1).map_or("", |name| name.as_str());
            open = name.contains(symbol);
            if open {
                found.push((name.to_owned(), Vec::new()));
            }
            continue;
        }
        let Some(body) = found.last_mut().filter(|_| open) else {
            continue;
        };
        if let Some(insn) = INSN.captures(line).filter(|_| !DATA.is_match(line)) {
            let text = |idx: usize| insn.get(idx).map_or("", |part| part.as_str()).to_owned();
            let addr =
                u64::from_str_radix(&text(1), 16).map_err(|error| format!("{line}: {error}"))?;
            body.1.push(Insn {
                addr,
                op: text(2),
                args: text(3),
            });
        }
    }
    if found.len() != 1 {
        let names: Vec<&str> = found.iter().map(|(name, _)| name.as_str()).collect();
        let names = if names.is_empty() {
            "none".to_owned()
        } else {
            names.join(", ")
        };
        return Err(format!("'{symbol}': want one function, found {names}"));
    }
    found
        .pop()
        .ok_or_else(|| format!("'{symbol}': want one function, found none"))
}

/// The instructions from `head` to `edge`, both in.
fn span(body: &[Insn], head: u64, edge: u64) -> Vec<Insn> {
    body.iter()
        .filter(|insn| (head..=edge).contains(&insn.addr))
        .cloned()
        .collect()
}

/// Each innermost loop as (head, last back-edge): a head's back-edges are
/// one loop, LLVM's rotated `if`s give it several.
fn loops(body: &[Insn]) -> Vec<(u64, u64)> {
    let (Some(first), Some(last)) = (body.first(), body.last()) else {
        return Vec::new();
    };
    let mut edges: BTreeMap<u64, u64> = BTreeMap::new();
    for insn in body {
        if let Some(jump) = branch(insn).filter(|jump| {
            first.addr <= jump.target && jump.target < insn.addr && insn.addr <= last.addr
        }) {
            let edge = edges.entry(jump.target).or_insert(insn.addr);
            *edge = (*edge).max(insn.addr);
        }
    }
    let spans: Vec<(u64, u64)> = edges
        .into_iter()
        .filter(|span| goes_round(body, *span))
        .collect();
    spans
        .iter()
        .filter(|outer| {
            !spans
                .iter()
                .any(|inner| inner != *outer && outer.0 <= inner.0 && inner.1 <= outer.1)
        })
        .copied()
        .collect()
}

/// Whether `span` is a loop: some path from its head comes round, and it
/// calls more than `COLD`. Not one: an outer loop's tail entered from
/// outside the span (the head's every path leaves), or a cold call's
/// out-of-line path back into a loop; their instructions are per block.
fn goes_round(body: &[Insn], (head, edge): (u64, u64)) -> bool {
    let ins = span(body, head, edge);
    let called: Vec<&str> = ins
        .iter()
        .filter(|insn| CALL.is_match(&insn.op))
        .map(|insn| insn.args.as_str())
        .collect();
    if !called.is_empty()
        && called
            .iter()
            .all(|args| COLD.iter().any(|cold| args.contains(cold)))
    {
        return false;
    }
    paths(&ins, head).is_some()
}

/// Fewest and most instructions from `head` round to a back-edge: the
/// loop's paths, each `if` taken or skipped. `ins` is the span in order.
fn paths(ins: &[Insn], head: u64) -> Option<(u64, u64)> {
    let at: BTreeMap<u64, usize> = ins
        .iter()
        .enumerate()
        .map(|(idx, insn)| (insn.addr, idx))
        .collect();
    let mut best: Vec<Option<(u64, u64)>> = vec![None; ins.len()];
    for idx in (0..ins.len()).rev() {
        let jump = branch(&ins[idx]);
        let falls = !ends(&ins[idx]) && jump.as_ref().is_none_or(|jump| jump.conditional);
        let mut ways: Vec<(u64, u64)> = Vec::new();
        let mut step = |next: Option<usize>| {
            if let Some((fewest, most)) = next.and_then(|next| best.get(next).copied().flatten()) {
                ways.push((1 + fewest, 1 + most));
            }
        };
        if falls {
            step(Some(idx + 1));
        }
        if let Some(jump) = &jump {
            if jump.target == head {
                ways.push((1, 1));
            } else {
                step(at.get(&jump.target).copied());
            }
        }
        best[idx] = ways
            .iter()
            .map(|way| way.0)
            .min()
            .zip(ways.iter().map(|way| way.1).max());
    }
    best.first().copied().flatten()
}

/// Registers in first-seen order, each with its latest value: Python's
/// dict, whose key keeps its place when its value changes.
#[derive(Default)]
struct Seen<Value>(Vec<(String, Value)>);

impl<Value> Seen<Value> {
    fn set(&mut self, register: &str, value: Value) {
        match self.0.iter_mut().find(|(seen, _)| seen == register) {
            Some(entry) => entry.1 = value,
            None => self.0.push((register.to_owned(), value)),
        }
    }

    fn get(&self, register: &str) -> Option<&Value> {
        self.0
            .iter()
            .find(|(seen, _)| seen == register)
            .map(|(_, value)| value)
    }
}

/// Samples a time round, or None if unknown. A register the loop adds an
/// immediate `K` to and compares with an immediate `I` counts up to the
/// block's end: a sample index if `I` ≤ 64 (`K` a time round), else a byte
/// offset over `f32`s (`K/4`). `I` may stop a step or two short of the end
/// (LLVM peels the last rounds), so the stride is never `I`'s quotient. A
/// register compared with a register (an end pointer) is unknown. One it
/// counts down with the last flag-setting `subs` round by `K` and nothing
/// compares, from the last `mov` of an immediate `I` before the loop
/// (`before`), runs `I/K` times round a block: `64·K/I`.
fn stride(ins: &[Insn], before: &[Insn]) -> Option<NonZeroU64> {
    raw_stride(ins, before).and_then(|step| u64::try_from(step).ok().and_then(NonZeroU64::new))
}

/// The stride as the code reads it: zero or negative is no stride.
fn raw_stride(ins: &[Insn], before: &[Insn]) -> Option<i64> {
    let (mut adds, mut subs, mut cmps) = (
        Seen::default(),
        Seen::default(),
        Seen::<Option<i64>>::default(),
    );
    for insn in ins {
        let base = insn.op.split('.').next().unwrap_or_default();
        let found = register_immediate(&insn.args);
        if base == "cmp" {
            cmps.set(
                insn.args.split(',').next().unwrap_or_default().trim(),
                found.map(|(_, value)| value),
            );
        }
        let Some((register, value)) = found else {
            continue;
        };
        match base {
            "adds" | "add" => adds.set(register, value),
            "subs" => subs.set(register, value),
            _ => {}
        }
    }
    let up: Vec<(i64, Option<i64>)> = adds
        .0
        .iter()
        .filter_map(|(register, step)| cmps.get(register).map(|to| (*step, *to)))
        .collect();
    if let [(step, to)] = up.as_slice() {
        let to = (*to)?;
        return if to <= 64 {
            Some(*step)
        } else if step % 4 == 0 {
            Some(step / 4)
        } else {
            None
        };
    }
    // The counter is the last `subs` round: its flags take the back-edge
    // (an earlier one may be a float's bits, e.g. `exp2_poly`'s exponent).
    let (register, step) = subs
        .0
        .iter()
        .rev()
        .find(|(register, _)| cmps.get(register).is_none())?;
    for insn in before.iter().rev() {
        let is_mov = matches!(insn.op.split('.').next(), Some("mov" | "movs" | "movw"));
        if let Some(found) = MOV.captures(&insn.args).filter(|_| is_mov)
            && found
                .get(1)
                .is_some_and(|written| written.as_str() == register)
        {
            let from = immediate(found.get(2).map_or("", |value| value.as_str()))?;
            return (from != 0 && (64 * step) % from == 0).then(|| 64 * step / from);
        }
        if insn.args.split(',').next().unwrap_or_default().trim() == register {
            return None; // written some other way: unknown
        }
    }
    None
}

/// Samples a block.
const BLOCK: NonZeroU64 = NonZeroU64::new(64).expect("64 is nonzero");

/// One innermost loop's counts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loop {
    pub head: u64,
    pub loop_instr: u64,
    pub fast: u64,
    pub slow: u64,
    pub vdiv: u64,
    pub vsqrt: u64,
    /// Samples a time round; None if unknown.
    pub stride: Option<NonZeroU64>,
}

/// A function's counts: each innermost loop in address order, and the
/// per-block work outside them.
#[derive(Debug)]
pub struct Counts {
    pub name: String,
    pub loops: Vec<Loop>,
    pub block_instr: u64,
    pub block_div: u64,
}

impl Counts {
    #[cfg(test)]
    /// The first loop's counts, or an empty loop's (stride 1) if none.
    pub fn first(&self) -> Loop {
        self.loops.first().cloned().unwrap_or(Loop {
            head: 0,
            loop_instr: 0,
            fast: 0,
            slow: 0,
            vdiv: 0,
            vsqrt: 0,
            stride: Some(NonZeroU64::MIN),
        })
    }
}

fn count_of(ops: &[&str], prefix: &str) -> u64 {
    ops.iter().filter(|op| op.starts_with(prefix)).count() as u64
}

/// The counts of `symbol`'s function in `disasm`. Fails if a loop calls
/// out (`bl`, `blx`): the callee's cost wouldn't be counted.
pub fn count(disasm: &str, symbol: &str) -> Result<Counts, String> {
    let (name, body) = function(disasm, symbol)?;
    let spans = loops(&body);
    let mut found = Vec::new();
    for (head, edge) in &spans {
        let ins = span(&body, *head, *edge);
        let calls: Vec<String> = ins
            .iter()
            .filter(|insn| CALL.is_match(&insn.op))
            .map(|insn| format!("{:#x}", insn.addr))
            .collect();
        if !calls.is_empty() {
            return Err(format!(
                "{name}: a call in the loop at {} (its cost isn't counted)",
                calls.join(", ")
            ));
        }
        let ops: Vec<&str> = ins.iter().map(|insn| insn.op.as_str()).collect();
        let (fast, slow) = paths(&ins, *head).unwrap_or_default();
        let before: Vec<Insn> = body
            .iter()
            .filter(|insn| insn.addr < *head)
            .cloned()
            .collect();
        found.push(Loop {
            head: *head,
            loop_instr: ops.len() as u64,
            fast,
            slow,
            vdiv: count_of(&ops, "vdiv"),
            vsqrt: count_of(&ops, "vsqrt"),
            stride: stride(&ins, &before),
        });
    }
    let in_loop: u64 = found.iter().map(|each| each.loop_instr).sum();
    let looped = |addr: u64| {
        spans
            .iter()
            .any(|(head, edge)| (*head..=*edge).contains(&addr))
    };
    let block_div = body
        .iter()
        .filter(|insn| {
            !looped(insn.addr) && (insn.op.starts_with("vdiv") || insn.op.starts_with("vsqrt"))
        })
        .count() as u64;
    Ok(Counts {
        name,
        loops: found,
        block_instr: body.len() as u64 - in_loop,
        block_div,
    })
}

const FIVE_THOUSAND: NonZeroU64 = NonZeroU64::new(5000).expect("5000 is nonzero");

/// `instr × 1.46 × 1.1 + 12 × divs`, rounded up to 5, exact.
pub fn cycles(instr: Ratio, divs: Ratio) -> i64 {
    let milli = instr.scaled(1606) + divs.scaled(12000);
    (milli / FIVE_THOUSAND).ceil() * 5
}

/// llvm-objdump: on the path (as itself or rust-objdump), else the
/// toolchain's llvm-tools.
fn objdump() -> Result<String, String> {
    for tool in ["llvm-objdump", "rust-objdump"] {
        if Command::new(tool)
            .arg("--version")
            .output()
            .is_ok_and(|done| done.status.success())
        {
            return Ok(tool.to_owned());
        }
    }
    let sysroot = Command::new("rustc")
        .args(["--print", "sysroot"])
        .output()
        .map_err(|error| format!("rustc: {error}"))?;
    let lib =
        std::path::Path::new(String::from_utf8_lossy(&sysroot.stdout).trim()).join("lib/rustlib");
    let hosts = std::fs::read_dir(&lib).map_err(|error| format!("{}: {error}", lib.display()))?;
    let mut found: Vec<std::path::PathBuf> = hosts
        .filter_map(Result::ok)
        .map(|host| host.path().join("bin/llvm-objdump"))
        .filter(|tool| tool.is_file())
        .collect();
    found.sort();
    found
        .first()
        .map(|tool| tool.to_string_lossy().into_owned())
        .ok_or_else(|| "no llvm-objdump: rustup component add llvm-tools".to_owned())
}

/// The report `main` prints for `counts`.
pub fn report(counts: &Counts) -> Vec<String> {
    let mut out = vec![counts.name.clone()];
    for each in &counts.loops {
        let divs = Ratio::from(each.vdiv + each.vsqrt);
        let total = each.vdiv + each.vsqrt;
        out.push(format!(
            "  loop @{:#x}: {} instr, {} vdiv, {} vsqrt; cycles = ceil5(instr·1.606 + 12·{total}) = {}",
            each.head,
            each.loop_instr,
            each.vdiv,
            each.vsqrt,
            cycles(Ratio::from(each.loop_instr), divs)
        ));
        if each.fast != each.slow {
            out.push(format!(
                "    paths: fast {} instr = {}, slow {} instr = {}",
                each.fast,
                cycles(Ratio::from(each.fast), divs),
                each.slow,
                cycles(Ratio::from(each.slow), divs)
            ));
        }
        match each.stride {
            None => {
                out.push("    stride unknown: counts are a time round, not a sample".to_owned())
            }
            Some(stride) if stride.get() > 1 => {
                let (fast, slow) = (
                    Ratio::from(each.fast) / stride,
                    Ratio::from(each.slow) / stride,
                );
                let paths = if each.fast == each.slow {
                    fast.decimal(2)
                } else {
                    format!("fast {}, slow {}", fast.decimal(2), slow.decimal(2))
                };
                out.push(format!(
                    "    unrolled {stride} ×: a sample {paths} instr, {} vdiv/vsqrt",
                    (divs / stride).decimal(2)
                ));
            }
            Some(_) => {}
        }
    }
    let (block, block_div) = (
        Ratio::from(counts.block_instr) / BLOCK,
        Ratio::from(counts.block_div) / BLOCK,
    );
    out.push(format!(
        "  block: {} instr, {} vdiv/vsqrt (over 64: {} instr, {} div a sample)",
        counts.block_instr,
        counts.block_div,
        block.decimal(2),
        block_div.decimal(3)
    ));
    for each in &counts.loops {
        let stride = each.stride.unwrap_or(NonZeroU64::MIN);
        let divs = Ratio::from(each.vdiv + each.vsqrt) / stride + block_div;
        let paths = if each.fast == each.slow {
            vec![each.loop_instr]
        } else {
            vec![each.fast, each.slow]
        };
        let figures: Vec<String> = paths
            .iter()
            .map(|path| {
                let per = Ratio::from(*path) / stride;
                format!(
                    "{} + {} = {}",
                    per.decimal(2),
                    block.decimal(2),
                    cycles(per + block, divs)
                )
            })
            .collect();
        let per = if each.stride.is_some() {
            "a sample"
        } else {
            "a time round (stride unknown)"
        };
        out.push(format!(
            "  loop @{:#x} {per}, with the block: {}",
            each.head,
            figures.join(", ")
        ));
    }
    out
}

/// `loop-count ELF SYMBOL-SUBSTRING`.
pub fn main(args: &[String]) -> Result<ExitCode, String> {
    let [elf, symbol] = args else {
        eprintln!("usage: chimera-tools loop-count ELF SYMBOL-SUBSTRING");
        return Ok(ExitCode::FAILURE);
    };
    let done = Command::new(objdump()?)
        .args(["-d", "-C", "--no-show-raw-insn", "--mcpu=cortex-m7", elf])
        .output()
        .map_err(|error| format!("llvm-objdump: {error}"))?;
    if !done.status.success() {
        return Err(format!(
            "llvm-objdump {elf} failed: {}",
            String::from_utf8_lossy(&done.stderr).trim()
        ));
    }
    let counts = count(&String::from_utf8_lossy(&done.stdout), symbol)?;
    for line in report(&counts) {
        println!("{line}");
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
#[path = "loop_count_tests.rs"]
mod tests;
