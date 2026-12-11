// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Worst-case stack depth from a firmware disassembly (ADR 0025).
//!
//! ```text
//! { llvm-objdump -d --mcpu=cortex-m7 -C <elf>; llvm-objdump -s -j .rodata -j .data -j .bank2 <elf>; } \
//!     | chimera-tools stack-depth <stack bytes>
//! ```
//!
//! Each function's frame is every `push`/`vpush` and `sub sp, #imm` in it
//! (an overestimate where a prologue is duplicated). Depth is the frame
//! plus the deepest direct call (`bl`); a tail call (`b`/`b.w` to another
//! function's start) runs after the frame is popped, so it counts alone. A
//! call back into the chain (recursion) counts 0 and is named. Indirect
//! calls (`blx rN`) are each charged the deepest function whose address
//! the image holds (in `.word` literals but a `tbb`/`tbh`'s table,
//! `movw`/`movt` pairs, or the data sections' words when the `-s` dump
//! follows the disassembly, less any word inside a disassembled function:
//! `.bank2` holds the door's table, ADR 0137, among bank 2's code, whose
//! instruction bytes are not pointers): any pointer's target is one of
//! them. Pointer calls are assumed to nest at most `POINTER_NEST` deep, and
//! a recursive direct call to run once (the sorts' and `core::str`'s).
//!
//! The thread (`main`) and each interrupt entry (`ISRS`) are summed, each
//! interrupt with its FPU exception frame, as if all nest at once; the
//! interrupts of one priority (`ONE_LEVEL`) never nest each other, so that
//! level is charged its deepest. Exit 1 if that passes `stack bytes` less
//! `MARGIN`, or a root (but `OPTIONAL`) is missing, or if the audio
//! interrupt reaches, by direct or tail calls, code of a small-profile
//! crate (`SMALL`, ADR 0108): a name holding one, its own function or a
//! generic instantiated with its types.

mod parse;
mod walk;

pub use parse::{Func, Image, parse};
pub use walk::{Charges, Graph};

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::process::ExitCode;

pub const ISRS: [&str; 6] = [
    "DMA1_STR0",
    "USART1",
    "OTG_FS",
    "DMA2_STR0",
    "SysTick",
    "HardFault",
];
/// A build without MIDI DIN has no USART1, one without `midi-usb` no
/// OTG_FS; the rest are always there (the card's DMA2_STR0 in every build
/// but the SD probe, which has no check).
const OPTIONAL: [&str; 2] = ["USART1", "OTG_FS"];
/// Interrupts at one priority: they never nest each other (MIDI's, ADR
/// 0217 and the USB MIDI spec § 5).
const ONE_LEVEL: [&[&str]; 1] = [&["USART1", "OTG_FS"]];
/// What `Reset` calls; its own frame is a few words.
const THREAD: &str = "main";
/// An exception's stacked frame with the FPU's lazy state: 26 words, aligned.
pub const EXC_FRAME: u64 = 104;
pub const MARGIN: u64 = 2048;
/// The small-profile crates (ADR 0108): built for size, so off the audio
/// and MIDI interrupts' paths. Calls through a pointer are not followed: a
/// target can't be told from the disassembly (the audio tree has two, a
/// `dyn Block` and `TapShape`'s, both into `chimera_engine` today), so the
/// check holds for direct and tail calls only. A small crate's generic
/// compiled in the binary still carries its own path: it passes only while
/// it is inlined.
const FAST_ROOTS: [&str; 2] = ["DMA1_STR0", "USART1"];
const SMALL: [&str; 2] = ["chimera_board", "chimera_core"];
const ROOTS: [&str; 11] = [
    "Reset",
    "__stext",
    "main",
    "DefaultHandler",
    "DefaultHandler_",
    "DMA1_STR0",
    "USART1",
    "OTG_FS",
    "DMA2_STR0",
    "SysTick",
    "HardFault",
];
/// Pointer calls nest at most this deep: a dyn body (a `Store` write's)
/// calling a dyn sink calling `core::fmt`'s writer. An assumption, not a
/// proof: the firmware formats only flat values, and no dyn call recurses.
pub const POINTER_NEST: usize = 3;
/// A root whose pointer calls are door entries (ADR 0175) whose targets
/// are known: charged the deepest target's depth, not every address-taken
/// function's. More pointer calls in such a root than named entries, or a
/// named entry missing while the root makes a pointer call, fail the
/// check. The card interrupt's shim calls `IrqState::step` through the
/// board's slot; the DIN interrupt calls MIDI's `feed` and `idle` through
/// bank 2's door (ADR 0217). USB's one poll calls bank 2's through the
/// board's slot, and USB MIDI's descriptor shim the writer its class holds.
pub const DOOR_CALLS: [(&str, &[&str]); 6] = [
    ("DMA2_STR0", &["<chimera_board::card_dma::IrqState>::step"]),
    (
        "USART1",
        &[
            "<chimera_engine::midi_in::DinPipe>::door_feed",
            "<chimera_engine::midi_in::DinPipe>::door_idle",
        ],
    ),
    (
        "<chimera_board::usb::UsbCore>::poll_all",
        &["chimera_board::usb_midi::door::poll"],
    ),
    // `midi_in::feed`'s door call, if out of line.
    (
        "<chimera_engine::bank2::DoorCell>::with::<(), chimera_engine::midi_in::feed::{closure#0}>",
        &["<chimera_engine::midi_in::DinPipe>::door_feed"],
    ),
    (
        "<chimera_board::usb_midi::MidiClass as usb_device::class::UsbClass<synopsys_usb_otg::bus::UsbBus<chimera_board::usb::Otg2>>>::get_configuration_descriptors",
        &["chimera_board::usb_midi::door::descriptors"],
    ),
    (
        "<chimera_board::usb_midi::MidiClass as usb_device::class::UsbClass<synopsys_usb_otg::bus::UsbBus<chimera_board::usb::Otg2>>>::get_string",
        &["chimera_midi::usb_class::jack_name"],
    ),
];
/// The USB device's poll calls its classes through `dyn UsbClass`: each
/// such pointer call is charged the deepest class method linked (a name
/// holding `CLASS`), not every address-taken function. No class method
/// linked while the poll makes a pointer call fails the check.
const CLASS_CALLS: [&str; 1] = [
    "<usb_device::device::UsbDevice<synopsys_usb_otg::bus::UsbBus<chimera_board::usb::Otg2>>>::poll",
];
const CLASS: &str = " as usb_device::class::UsbClass<";
/// A door entry that only its named callers reach (ADR 0194), its address
/// held by the door's table alone: out of the address-taken set, so no
/// other pointer call is charged it; each caller's pointer calls are
/// charged the deeper of it and the usual charge. The bench's entry, read
/// from its slot in `main`'s `bench`, which the link inlines into `synth`.
/// With the entry linked but no named caller making a pointer call, the
/// check fails: the call moved where it would go uncharged.
pub const DOOR_ONLY: [(&str, &[&str]); 1] = [(
    "chimera_stm32::bench::enter",
    &["chimera_board::synth", "chimera_stm32::bench"],
)];
/// Functions only ever called directly, never through a pointer, whose
/// address a plain data word has matched by chance: a `BlockDef`'s packed
/// bytes read 0x08050401 when the link put bank 2's install at 0x08050400
/// (bug batch F's merge). Out of the address-taken set by name prefix (the
/// generic instance's full name follows). Grep the code before adding one:
/// its address must never be taken. A name list is the ceiling: each link
/// may collide anew. The real fix counts only words in relocated
/// function-pointer tables or sections, not any data word that happens to
/// match (private #1088).
pub const DIRECT_ONLY: [&str; 1] = ["chimera_board::bank2::boot_install::<"];

/// `name` cut to `limit` chars, an ellipsis last.
pub fn short(name: &str, limit: usize) -> String {
    if name.chars().count() <= limit {
        name.to_owned()
    } else {
        name.chars().take(limit - 1).chain(['…']).collect()
    }
}

#[cfg(test)]
/// The deepest chain from `root` of `funcs`, pointer calls charged
/// `charge`, door roots their entries.
pub fn depth(
    funcs: &BTreeMap<String, Func>,
    root: &str,
    charge: u64,
    doors: &BTreeMap<String, Vec<String>>,
    only: &[(&'static str, &'static [&'static str])],
) -> walk::Walk {
    Graph::new(funcs).depth(
        root,
        &Charges {
            charge,
            doors,
            only,
        },
    )
}

/// What one pointer call may cost: the deepest function whose address the
/// image holds (Thumb bit set), with its own pointer calls charged one
/// level less, `POINTER_NEST` levels in all (the innermost charged 0). A
/// fixed point doesn't exist: address-taken functions make pointer calls
/// themselves (a `Store` body calling a sink), so the nesting is the
/// stated assumption.
pub fn pointer_charge(
    img: &Image,
    graph: &Graph<'_>,
    direct_only: &[&str],
    out: &mut impl Write,
) -> std::io::Result<u64> {
    let taken: Vec<&str> = img
        .starts
        .iter()
        .filter(|(name, start)| {
            img.words.contains(&(**start | 1))
                && !ROOTS.contains(&name.as_str())
                && !DOOR_ONLY.iter().any(|(entry, _)| entry == name)
                && !direct_only.iter().any(|prefix| name.starts_with(prefix))
        })
        .map(|(name, _)| name.as_str())
        .collect();
    let no_doors = BTreeMap::new();
    let (mut charge, mut deepest) = (0, "-");
    for _ in 0..POINTER_NEST {
        let charges = Charges {
            charge,
            doors: &no_doors,
            only: &DOOR_ONLY,
        };
        (charge, deepest) = taken
            .iter()
            .map(|name| (graph.depth(name, &charges).bytes, *name))
            .max()
            .unwrap_or((0, "-"));
    }
    writeln!(
        out,
        "pointers   {charge:6} B  each, {POINTER_NEST} deep, over {} address-taken functions; deepest {}",
        taken.len(),
        short(deepest, 90)
    )?;
    Ok(charge)
}

/// The functions `FAST_ROOTS` reach by direct and tail calls whose names
/// hold a small-profile crate's, sorted.
pub fn small_reached(funcs: &BTreeMap<String, Func>) -> Vec<String> {
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut todo: Vec<&str> = FAST_ROOTS.to_vec();
    while let Some(name) = todo.pop() {
        let Some(func) = funcs.get(name) else {
            continue;
        };
        if seen.insert(name) {
            todo.extend(func.calls.iter().chain(&func.tails).map(String::as_str));
        }
    }
    seen.into_iter()
        .filter(|name| SMALL.iter().any(|krate| name.contains(krate)))
        .map(str::to_owned)
        .collect()
}

fn pointer_calls(funcs: &BTreeMap<String, Func>, name: &str) -> u64 {
    funcs.get(name).map_or(0, |func| func.pointer_calls)
}

/// Whether every root is found and the nested sum fits, the report to `out`.
pub fn check(img: &Image, stack_bytes: u64, out: &mut impl Write) -> std::io::Result<bool> {
    check_with(img, stack_bytes, &DIRECT_ONLY, out)
}

/// `check` with `direct_only` as the direct-only prefixes.
pub fn check_with(
    img: &Image,
    stack_bytes: u64,
    direct_only: &[&str],
    out: &mut impl Write,
) -> std::io::Result<bool> {
    let funcs = &img.funcs;
    let graph = Graph::new(funcs);
    let charge = pointer_charge(img, &graph, direct_only, out)?;
    let (mut ok, mut total) = (true, 0);
    let mut doors: BTreeMap<String, Vec<String>> = DOOR_CALLS
        .iter()
        .map(|(root, entries)| {
            (
                (*root).to_owned(),
                entries.iter().map(|entry| (*entry).to_owned()).collect(),
            )
        })
        .collect();
    let classes: Vec<String> = funcs
        .keys()
        .filter(|name| name.contains(CLASS))
        .cloned()
        .collect();
    for poll in CLASS_CALLS {
        if pointer_calls(funcs, poll) > 0 {
            if classes.is_empty() {
                writeln!(
                    out,
                    "stack-depth: {} calls through a pointer, but no class method is linked",
                    short(poll, 90)
                )?;
                ok = false;
            }
            doors.insert(poll.to_owned(), classes.clone());
        }
    }
    let mut deepest: BTreeMap<usize, u64> = BTreeMap::new();
    for (idx, root) in std::iter::once(THREAD).chain(ISRS).enumerate() {
        if !funcs.contains_key(root) {
            if !OPTIONAL.contains(&root) {
                writeln!(out, "stack-depth: no {root} in the disassembly")?;
                ok = false;
            }
            continue;
        }
        let walk = graph.depth(
            root,
            &Charges {
                charge,
                doors: &doors,
                only: &DOOR_ONLY,
            },
        );
        let bytes = walk.bytes + if idx > 0 { EXC_FRAME } else { 0 };
        match ONE_LEVEL.iter().position(|level| level.contains(&root)) {
            None => total += bytes,
            Some(level) => {
                let before = deepest.get(&level).copied().unwrap_or(0);
                if bytes > before {
                    total += bytes - before;
                    deepest.insert(level, bytes);
                }
            }
        }
        let shown: Vec<String> = walk
            .chain
            .iter()
            .take(6)
            .map(|step| short(step, 60))
            .collect();
        let more = if walk.chain.len() > 6 { " > …" } else { "" };
        writeln!(out, "{root:<10} {bytes:6} B  {}{more}", shown.join(" > "))?;
        if !walk.cut.is_empty() {
            let mut cut: Vec<String> = walk.cut.iter().map(|name| short(name, 60)).collect();
            cut.sort();
            writeln!(out, "           recursion cut at: {}", cut.join(", "))?;
        }
        if !walk.indirect.is_empty() {
            writeln!(
                out,
                "           {} functions call through a pointer, each charged above",
                walk.indirect.len()
            )?;
        }
    }
    for (root, entries) in DOOR_CALLS {
        let calls = pointer_calls(funcs, root);
        if funcs.contains_key(root) && calls > entries.len() as u64 {
            writeln!(
                out,
                "stack-depth: {root} has {calls} pointer calls, its door's {} only",
                entries.len()
            )?;
            ok = false;
        }
        // A renamed or dropped entry would charge the pointer call the
        // usual charge in silence: every named one must be linked.
        if calls > 0 {
            for entry in entries.iter().filter(|entry| !funcs.contains_key(**entry)) {
                writeln!(
                    out,
                    "stack-depth: {root}'s door entry {} is not in the disassembly",
                    short(entry, 90)
                )?;
                ok = false;
            }
        }
    }
    for (entry, callers) in DOOR_ONLY {
        if funcs.contains_key(entry)
            && !callers
                .iter()
                .any(|caller| pointer_calls(funcs, caller) > 0)
        {
            writeln!(
                out,
                "stack-depth: no pointer call in {} enters {entry}",
                callers.join(" or ")
            )?;
            ok = false;
        }
    }
    for name in small_reached(funcs) {
        writeln!(
            out,
            "stack-depth: an audio or MIDI interrupt reaches {}, built for size",
            short(&name, 90)
        )?;
        ok = false;
    }
    let limit = stack_bytes.saturating_sub(MARGIN);
    writeln!(
        out,
        "nested     {total:6} B of {stack_bytes} ({limit} less a {MARGIN} B margin)"
    )?;
    if total > limit {
        writeln!(
            out,
            "stack-depth: the thread and every interrupt nested pass the stack"
        )?;
        ok = false;
    }
    Ok(ok)
}

/// A count as Python's `int(text, 0)` reads it: decimal, `0x`, `0o` or `0b`.
fn integer(text: &str) -> Option<u64> {
    let text = text.trim().replace('_', "");
    let lower = text.to_lowercase();
    match lower.get(..2) {
        Some("0x") => u64::from_str_radix(&lower[2..], 16).ok(),
        Some("0o") => u64::from_str_radix(&lower[2..], 8).ok(),
        Some("0b") => u64::from_str_radix(&lower[2..], 2).ok(),
        _ => lower.parse().ok(),
    }
}

/// `stack-depth STACK_BYTES`, the disassembly on stdin.
pub fn main(args: &[String]) -> Result<ExitCode, String> {
    let [bytes] = args else {
        eprintln!(
            "usage: {{ llvm-objdump -d --mcpu=cortex-m7 -C ELF; llvm-objdump -s -j .rodata -j .data -j .bank2 ELF; }} | chimera-tools stack-depth STACK_BYTES"
        );
        return Ok(ExitCode::from(2));
    };
    let stack_bytes =
        integer(bytes).ok_or_else(|| format!("stack bytes: not a number: {bytes}"))?;
    let mut text = String::new();
    std::io::stdin()
        .read_to_string(&mut text)
        .map_err(|error| format!("stdin: {error}"))?;
    let img = parse(text.lines());
    let fits = check(&img, stack_bytes, &mut std::io::stdout().lock())
        .map_err(|error| format!("stdout: {error}"))?;
    Ok(if fits {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

#[cfg(test)]
mod tests;
