// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! stack-depth (tools/test_stack_depth.py's cases).

use super::walk::Walk;
use super::*;

const DIS: &str = "
08000000 <main>:
 8000000:      \tpush\t{r4, r5, r6, r7, lr}
 8000002:      \tsub.w\tsp, sp, #0x100
 8000006:      \tbl\t0x8000100 <leaf>        @ imm = #0xf8
 800000a:      \tbl\t0x8000200 <deep>        @ imm = #0x1f4
 800000e:      \tbl\t0x8000800 <<chimera_core::dsp::voice::Voice>::render> @ imm = #0x7f2
 8000012:      \tb\t0x8000006 <main+0x6>    @ imm = #-0x10

08000100 <leaf>:
 8000100:      \tpush\t{r7, lr}
 8000102:      \tpop\t{r7, pc}

08000200 <deep>:
 8000200:      \tpush.w\t{r4, r5, r6, r7, r8, r9, r10, r11, lr}
 8000204:      \tvpush\t{d8, d9, d10, d11, d12, d13, d14, d15}
 8000208:      \tsubw\tsp, sp, #0x800
 800020c:      \tbl\t0x8000200 <deep>        @ imm = #-0xc
 8000210:      \tb.w\t0x8000300 <tail>        @ imm = #0xec

08000300 <tail>:
 8000300:      \tsub\tsp, #0x2000

08000400 <DMA1_STR0>:
 8000400:      \tpush\t{r7, lr}
 8000402:      \tb.w\t0x8000100 <leaf>        @ imm = #-0x302

08000500 <USART1>:
 8000500:      \tpush\t{r7, lr}

08000600 <SysTick>:
 8000600:      \tpush\t{r7, lr}

08000700 <HardFault>:
 8000700:      \tpush\t{r7, lr}

08000780 <DMA2_STR0>:
 8000780:      \tpush\t{r7, lr}

08000800 <<chimera_core::dsp::voice::Voice>::render>:
 8000800:      \tpush\t{r4, lr}
 8000802:      \tsub\tsp, #0x40
 8000804:      \tblx\tr3
 8000806:      \tmovw\tr0, #0x901
 800080a:      \tmovt\tr0, #0x800
 800080e:      \tldr\tr1, [pc, #0x0]
 8000810: 01 0a 00 08  \t.word\t0x08000a01

08000900 <by_movw>:
 8000900:      \tsub\tsp, #0x30

08000a00 <by_word>:
 8000a00:      \tsub\tsp, #0x10

08000b00 <by_data>:
 8000b00:      \tsub\tsp, #0x500
 8000b02:      \tblx\tr2

Contents of section .rodata:
 8000c00 010b0008 00000000                    ........
";

const RENDER: &str = "<chimera_core::dsp::voice::Voice>::render";

fn image() -> Image {
    parse(DIS.lines())
}

fn plain(funcs: &BTreeMap<String, Func>, root: &str, charge: u64) -> Walk {
    depth(funcs, root, charge, &BTreeMap::new(), &[])
}

/// `check`'s verdict and report.
fn checked(img: &Image, stack: u64) -> (bool, String) {
    let mut out = Vec::new();
    let fits = check(img, stack, &mut out).expect("writes to memory");
    (fits, String::from_utf8_lossy(&out).into_owned())
}

fn charge_of(img: &Image, direct_only: &[&str]) -> (u64, String) {
    let mut out = Vec::new();
    let charge = pointer_charge(img, &Graph::new(&img.funcs), direct_only, &mut out)
        .expect("writes to memory");
    (charge, String::from_utf8_lossy(&out).into_owned())
}

fn func<'img>(img: &'img mut Image, name: &str) -> &'img mut Func {
    img.funcs
        .get_mut(name)
        .expect("the function is in the image")
}

fn add(img: &mut Image, name: &str, frame: u64, pointer_calls: u64) {
    img.funcs
        .insert(name.to_owned(), Func::leaf(frame, &[], pointer_calls));
}

fn names(list: &[&str]) -> BTreeSet<String> {
    list.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn frames_count_pushes_vpushes_and_subs() {
    let img = image();
    assert_eq!(img.funcs["main"].frame, 20 + 0x100, "main");
    assert_eq!(img.funcs["deep"].frame, 36 + 64 + 0x800, "deep");
    assert_eq!(img.funcs["tail"].frame, 0x2000, "tail");
}

#[test]
fn a_nested_demangled_name_is_one_call() {
    let img = image();
    assert!(
        img.funcs["main"].calls.contains(RENDER),
        "render is one call"
    );
    assert!(
        img.funcs[RENDER].pointer_calls > 0,
        "render calls a pointer"
    );
    assert!(
        !img.funcs["main"].tails.contains("main+0x6"),
        "a branch inside main"
    );
}

#[test]
fn pointer_targets_are_the_address_taken() {
    let img = image();
    let taken: BTreeSet<String> = img
        .starts
        .iter()
        .filter(|(_, start)| img.words.contains(&(**start | 1)))
        .map(|(name, _)| name.clone())
        .collect();
    assert_eq!(
        taken,
        names(&["by_data", "by_movw", "by_word"]),
        "the three"
    );
}

#[test]
fn a_pointer_call_costs_the_deepest_target_nested() {
    let img = image();
    let (charge, _) = charge_of(&img, &DIRECT_ONLY);
    // by_data (0x500) calls a pointer itself: each level adds 0x500.
    assert_eq!(charge, POINTER_NEST as u64 * 0x500, "nested");
    assert_eq!(
        plain(&img.funcs, RENDER, charge).bytes,
        8 + 0x40 + charge,
        "render's"
    );
}

#[test]
fn a_direct_only_function_a_data_word_matches_is_not_a_target() {
    // `by_data`'s address is in .rodata, as a BlockDef's packed bytes once
    // matched bank 2's install: named direct-only, it is no target.
    let (charge, out) = charge_of(&image(), &["by_data"]);
    assert!(!out.contains("by_data"), "{out}");
    assert!(charge < 0x500, "{charge}");
}

#[test]
fn nested_frames_sum_and_a_tail_call_replaces() {
    let img = image();
    let walk = plain(&img.funcs, "main", 0);
    // deep's own frame and its tail call's are never live together: the
    // tail's 8 KB wins, on top of main's.
    assert_eq!(walk.bytes, 20 + 0x100 + 0x2000, "{walk:?}");
    assert_eq!(walk.chain[..2], ["main", "tail"], "{walk:?}");
    assert_eq!(walk.cut, names(&["deep"]), "deep calls itself");
    assert_eq!(
        plain(&img.funcs, "DMA1_STR0", 0).bytes,
        8,
        "a tail call to leaf"
    );
}

#[test]
fn the_roots_sum_with_exception_frames() {
    let img = image();
    let (fits, out) = checked(&img, 64 * 1024);
    assert!(fits, "{out}");
    let want = 20 + 0x100 + 0x2000 + 5 * (8 + EXC_FRAME);
    assert!(out.contains(&format!("nested     {want:6} B")), "{out}");
    assert!(!checked(&img, want + MARGIN - 1).0, "one byte short");
}

#[test]
fn dma2_str0_counts() {
    // The card interrupt nests like the others: its frame and its
    // exception frame are in the sum, and a build without it fails.
    let mut img = image();
    let (fits, out) = checked(&img, 64 * 1024);
    assert!(fits, "{out}");
    assert!(
        out.contains(&format!("DMA2_STR0  {:6} B", 8 + EXC_FRAME)),
        "{out}"
    );
    img.funcs.remove("DMA2_STR0");
    let (fits, out) = checked(&img, 1 << 20);
    assert!(!fits && out.contains("no DMA2_STR0"), "{out}");
}

#[test]
fn a_door_call_costs_its_known_target() {
    // DMA2_STR0's one pointer call is the board's door entry: charged its
    // target's depth, not every address-taken function's.
    let mut img = image();
    func(&mut img, "DMA2_STR0").pointer_calls = 1;
    let step = "<chimera_board::card_dma::IrqState>::step";
    add(&mut img, step, 0x60, 0);
    let doors = BTreeMap::from([("DMA2_STR0".to_owned(), vec![step.to_owned()])]);
    assert_eq!(
        depth(&img.funcs, "DMA2_STR0", 0x9999, &doors, &[]).bytes,
        8 + 0x60,
        "the door's target"
    );
    assert_eq!(
        plain(&img.funcs, "DMA2_STR0", 0x9999).bytes,
        8 + 0x9999,
        "no door"
    );
    img.funcs.remove(step);
    assert_eq!(
        depth(&img.funcs, "DMA2_STR0", 0x9999, &doors, &[]).bytes,
        8 + 0x9999,
        "target gone"
    );
}

#[test]
fn a_door_only_entry_is_charged_at_its_callers_alone() {
    // The bench's entry: its caller's pointer calls cost the deeper of it
    // and the charge; it is no address-taken function's charge.
    let mut img = image();
    func(&mut img, "DMA2_STR0").pointer_calls = 1;
    add(&mut img, "chimera_stm32::bench::enter", 0x500, 0);
    let only: [(&str, &[&str]); 1] = [("chimera_stm32::bench::enter", &["DMA2_STR0"])];
    let none = BTreeMap::new();
    assert_eq!(
        depth(&img.funcs, "DMA2_STR0", 0x10, &none, &only).bytes,
        8 + 0x500,
        "the entry"
    );
    assert_eq!(
        depth(&img.funcs, "DMA2_STR0", 0x9999, &none, &only).bytes,
        8 + 0x9999,
        "the charge"
    );
    assert_eq!(
        plain(&img.funcs, "DMA2_STR0", 0x10).bytes,
        8 + 0x10,
        "no entry"
    );
}

#[test]
fn a_door_only_entry_with_no_caller_fails() {
    let mut img = image();
    add(&mut img, "chimera_stm32::bench::enter", 0x500, 0);
    let (fits, out) = checked(&img, 1 << 20);
    assert!(
        !fits && out.contains("enters chimera_stm32::bench::enter"),
        "{out}"
    );
    add(&mut img, "chimera_board::synth", 0x10, 1);
    assert!(checked(&img, 1 << 20).0, "a caller");
}

#[test]
fn a_door_root_with_two_pointer_calls_fails() {
    let mut img = image();
    add(
        &mut img,
        "<chimera_board::card_dma::IrqState>::step",
        0x60,
        0,
    );
    func(&mut img, "DMA2_STR0").pointer_calls = 1;
    assert!(checked(&img, 1 << 20).0, "one");
    func(&mut img, "DMA2_STR0").pointer_calls = 2;
    let (fits, out) = checked(&img, 1 << 20);
    assert!(
        !fits && out.contains("DMA2_STR0 has 2 pointer calls"),
        "{out}"
    );
}

#[test]
fn the_din_root_may_make_its_two_door_calls() {
    let mut img = image();
    let entries = DOOR_CALLS
        .iter()
        .find(|(root, _)| *root == "USART1")
        .map(|(_, entries)| *entries)
        .unwrap_or_default();
    for entry in entries {
        add(&mut img, entry, 0x10, 0);
    }
    func(&mut img, "USART1").pointer_calls = 2;
    assert!(checked(&img, 1 << 20).0, "two");
    func(&mut img, "USART1").pointer_calls = 3;
    let (fits, out) = checked(&img, 1 << 20);
    assert!(!fits && out.contains("USART1 has 3 pointer calls"), "{out}");
}

#[test]
fn a_door_entry_missing_from_the_binary_fails() {
    let mut img = image();
    let (feed, idle) = (
        "<chimera_engine::midi_in::DinPipe>::door_feed",
        "<chimera_engine::midi_in::DinPipe>::door_idle",
    );
    func(&mut img, "USART1").pointer_calls = 2;
    add(&mut img, feed, 0x10, 0);
    let (fits, out) = checked(&img, 1 << 20);
    assert!(!fits, "{out}");
    assert!(
        out.contains(&format!("door entry {} is not", short(idle, 90))),
        "{out}"
    );
    assert!(
        !out.contains(&format!("door entry {}", short(feed, 90))),
        "{out}"
    );
    add(&mut img, idle, 0x10, 0);
    assert!(checked(&img, 1 << 20).0, "both linked");
    // No pointer call, no door to name: the entries may be absent.
    func(&mut img, "USART1").pointer_calls = 0;
    img.funcs.remove(feed);
    img.funcs.remove(idle);
    assert!(checked(&img, 1 << 20).0, "no pointer call");
}

#[test]
fn a_missing_root_fails_but_midi_may_be_absent() {
    let mut img = image();
    img.funcs.remove("USART1");
    assert!(checked(&img, 1 << 20).0, "no MIDI DIN");
    img.funcs.remove("DMA1_STR0");
    let (fits, out) = checked(&img, 1 << 20);
    assert!(!fits && out.contains("no DMA1_STR0"), "{out}");
}

#[test]
fn the_audio_interrupt_reaches_no_small_profile_code() {
    let mut img = image();
    assert_eq!(small_reached(&img.funcs), Vec::<String>::new(), "none");
    let probe = "chimera_board::probe::stack_used";
    img.funcs
        .insert("leaf".to_owned(), Func::leaf(8, &[probe], 0));
    add(&mut img, probe, 0, 0);
    assert_eq!(small_reached(&img.funcs), [probe], "the probe");
    let (fits, out) = checked(&img, 1 << 20);
    assert!(!fits && out.contains(&format!("reaches {probe}")), "{out}");
}

#[test]
fn a_conditional_branch_to_a_start_is_a_tail_call() {
    let img = parse(
        "08000000 <f>:\n 8000000:      \tbne.w\t0x8000100 <g>        @ imm = #0xfc\n 8000004:      \tbeq\t0x8000002 <f+0x2>\n\n08000100 <g>:\n 8000100:      \tbx\tlr\n".lines(),
    );
    assert_eq!(img.funcs["f"].tails, names(&["g"]), "g");
}

#[test]
fn a_tbb_table_is_no_pointer() {
    // `tbb`'s byte offsets disassemble as `.word`s: one that reads as a
    // function's address is not a pointer to it (bench-routing, ADR 0142).
    let img = parse(
        "08000000 <f>:
 8000000:      \ttbb\t[pc, r5]
 8000004: 01 01 00 08  \t.word\t0x08000101
 8000008:      \tmovs\tr2, #0xa
 800000a:      \tldr\tr1, [pc, #0x0]
 800000c: 01 02 00 08  \t.word\t0x08000201

08000100 <g>:
 8000100:      \tbx\tlr

08000200 <h>:
 8000200:      \tbx\tlr
"
        .lines(),
    );
    assert!(!img.words.contains(&0x0800_0101), "the table's word");
    assert!(
        img.words.contains(&0x0800_0201),
        "a literal after the table still counts"
    );
}

#[test]
fn instruction_bytes_in_a_dumped_section_are_no_pointer() {
    // Bank 2's code shares `.bank2` with the door's table, so `-s` dumps
    // its instructions as words: `movw r8, #0x1004` (41 f2 04 08) reads as
    // `synth`'s address (bench-algo,master-tape, ADR 0278). A word inside a
    // disassembled function is no pointer; one outside (the table) still is.
    let img = parse(
        "0804f240 <synth>:\n 804f240:      \tsub\tsp, #0x800\n\n08100000 <bench>:\n 8100000:      \tmovw\tr8, #0x1004\n 8100004:      \tbx\tlr\n\n08100100 <g>:\n 8100100:      \tsub\tsp, #0x10\n\nContents of section .bank2:\n 8100000 41f20408 70470000                    A...pG..\n 8100200 01011008                             ....\n"
            .lines(),
    );
    assert!(!img.words.contains(&0x0804_F241), "an instruction's bytes");
    assert!(
        img.words.contains(&0x0810_0101),
        "the table's word still counts"
    );
    assert_eq!(charge_of(&img, &DIRECT_ONLY).0, 0x10, "g alone");
}

/// main calls both of a cycle: `light` (16 B) and `heavy` (256 B), heavy
/// also a 4 KB leaf. Whichever main enters first, the worst is
/// light > heavy > leaf (#582).
fn cycle(light: &str, heavy: &str) -> BTreeMap<String, Func> {
    BTreeMap::from([
        ("main".to_owned(), Func::leaf(8, &[light, heavy], 0)),
        (light.to_owned(), Func::leaf(16, &[heavy], 0)),
        (heavy.to_owned(), Func::leaf(256, &[light, "leaf"], 0)),
        ("leaf".to_owned(), Func::leaf(0x1000, &[], 0)),
    ])
}

#[test]
fn a_cycle_costs_its_longest_simple_path_in_any_order() {
    for (light, heavy) in [("a", "b"), ("b", "a")] {
        let walk = plain(&cycle(light, heavy), "main", 0);
        assert_eq!(walk.bytes, 8 + 16 + 256 + 0x1000, "light {light}");
        assert_eq!(walk.chain, ["main", light, heavy, "leaf"], "light {light}");
        assert_eq!(walk.cut, names(&["a", "b"]), "both entries' back edges");
    }
}

#[test]
fn one_answer_every_run() {
    // The Python tool's hash seeds: the walk's order never moves the answer.
    let cycle = "08000180 <ping>:\n 8000180:      \tsub\tsp, #0x10\n 8000182:      \tbl\t0x80001c0 <pong>\n\n080001c0 <pong>:\n 80001c0:      \tsub\tsp, #0x200\n 80001c2:      \tbl\t0x8000180 <ping>\n 80001c4:      \tbl\t0x8000300 <tail>\n\n";
    let calls = " 8000100:      \tbl\t0x8000180 <ping>\n 8000100:      \tbl\t0x80001c0 <pong>\n";
    let disasm = DIS
        .replace("08000100 <leaf>:\n", &format!("08000100 <leaf>:\n{calls}"))
        .replace("Contents of", &format!("{cycle}Contents of"));
    let runs: BTreeSet<(bool, String)> = (0..3)
        .map(|_| checked(&parse(disasm.lines()), 65536))
        .collect();
    assert_eq!(runs.len(), 1, "{runs:?}");
    let want = format!(
        "{:<10} {:6} B  main > leaf > ping > pong > tail",
        "main",
        20 + 0x100 + 8 + 0x10 + 0x200 + 0x2000
    );
    assert!(runs.iter().all(|(_, out)| out.contains(&want)), "{runs:?}");
}
