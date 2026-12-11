// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! loop-count (tools/test_loop_count.py's cases).

use super::*;
use std::num::NonZeroI64;

/// Nine lines: the header, 2 before the loop, 6 in it (one `vdiv`), 1 after.
const DIS: &str = "08000100 <chimera::probe_fn>:
 8000100:      \tpush\t{r7, lr}
 8000102:      \tmovs\tr2, #0x40
 8000104:      \tvldmia\tr0!, {s0}
 8000108:      \tvmul.f32\ts0, s0, s1
 800010c:      \tvdiv.f32\ts0, s0, s2
 8000110:      \tvstmia\tr1!, {s0}
 8000114:      \tsubs\tr2, #0x1
 8000116:      \tbne\t0x8000104 <chimera::probe_fn+0x4> @ imm = #-0x16
";

fn counted(disasm: &str, symbol: &str) -> Counts {
    count(disasm, symbol).expect("the function counts")
}

fn sizes(counts: &Counts) -> Vec<u64> {
    counts.loops.iter().map(|each| each.loop_instr).collect()
}

#[test]
fn counts_a_known_loop() {
    let counts = counted(
        &format!("{DIS} 8000118:      \tpop\t{{r7, pc}}\n"),
        "probe_fn",
    );
    let first = counts.first();
    assert_eq!(
        (
            first.loop_instr,
            first.vdiv,
            first.vsqrt,
            counts.block_instr
        ),
        (6, 1, 0, 3),
        "{counts:?}"
    );
    // 6 × 1.606 + 12 = 21.6, rounded up to 25.
    assert_eq!(cycles(Ratio::whole(6), Ratio::whole(1)), 25, "cycles");
}

#[test]
fn two_loops_innermost_each() {
    let disasm = format!(
        "{DIS} 8000118:      \tvldmia\tr0!, {{s0}}\n 800011c:      \tvsqrt.f32\ts0, s0\n 8000120:      \tsubs\tr2, #0x1\n 8000122:      \tbne\t0x8000118 <chimera::probe_fn+0x18>\n 8000124:      \tpop\t{{r7, pc}}\n"
    );
    let counts = counted(&disasm, "probe_fn");
    assert_eq!(sizes(&counts), [6, 4], "{counts:?}");
    assert_eq!(counts.loops[1].vsqrt, 1, "{counts:?}");
    assert_eq!(counts.block_instr, 3, "{counts:?}");
}

#[test]
fn a_loop_with_two_back_edges_is_one_loop() {
    // The rotated shape LLVM gives `saturate`: a skippable tail, then a
    // second back-edge. Fast path 5 (the `bls` taken), slow path 7.
    let disasm = "08000100 <sat_probe>:
 8000100:      \tvldmia\tr0!, {s0}
 8000104:      \tsubs\tr2, #0x1
 8000106:      \tbeq\t0x8000120 <sat_probe+0x20>
 8000108:      \tvabs.f32\ts1, s0
 800010c:      \tbls.w\t0x8000100 <sat_probe>
 8000110:      \tvminnm.f32\ts0, s0, s2
 8000114:      \tb\t0x8000100 <sat_probe>
 8000120:      \tbx\tlr
 8000124: 00 c0 b7 46  \t.word\t0x46b7c000
";
    let counts = counted(disasm, "sat_probe");
    let first = counts.first();
    assert_eq!(counts.loops.len(), 1, "{counts:?}");
    assert_eq!(
        (first.loop_instr, first.fast, first.slow),
        (7, 5, 7),
        "{counts:?}"
    );
    assert_eq!(counts.block_instr, 1, "not the `.word`");
}

#[test]
fn a_divide_outside_the_loop_is_per_block() {
    let counts = counted(
        &DIS.replace("movs\tr2, #0x40", "vdiv.f32\ts1, s1, s2"),
        "probe_fn",
    );
    assert_eq!(
        (counts.first().vdiv, counts.block_div),
        (1, 1),
        "{counts:?}"
    );
}

#[test]
fn nested_loops_give_the_inner_one() {
    let disasm = "08000100 <nest>:
 8000100:      \tmovs\tr3, #0x4
 8000102:      \tmovs\tr2, #0x10
 8000104:      \tvadd.f32\ts0, s0, s1
 8000108:      \tsubs\tr2, #0x1
 800010a:      \tbne\t0x8000104 <nest+0x4>
 800010c:      \tsubs\tr3, #0x1
 800010e:      \tbne\t0x8000102 <nest+0x2>
 8000110:      \tbx\tlr
";
    let counts = counted(disasm, "nest");
    assert_eq!(
        counts
            .loops
            .iter()
            .map(|each| each.head)
            .collect::<Vec<_>>(),
        [0x0800_0104],
        "{counts:?}"
    );
    assert_eq!(counts.first().loop_instr, 3, "{counts:?}");
}

#[test]
fn a_pc_write_ends_a_path() {
    // `pop {pc}` leaves the loop: the only path round is the one past it.
    let disasm = "08000100 <ret>:
 8000100:      \tvadd.f32\ts0, s0, s1
 8000104:      \tcmp\tr2, #0x0
 8000106:      \tbne\t0x800010e <ret+0xe>
 8000108:      \tpop\t{r7, pc}
 800010a:      \tnop
 800010c:      \tnop
 800010e:      \tsubs\tr2, #0x1
 8000110:      \tb\t0x8000100 <ret>
";
    let first = counted(disasm, "ret").first();
    assert_eq!((first.fast, first.slow), (5, 5), "pop");
    for op in ["bx\tlr", "ldr\tpc, [sp], #4", "tbb\t[pc, r2]"] {
        let first = counted(&disasm.replace("pop\t{r7, pc}", op), "ret").first();
        assert_eq!((first.fast, first.slow), (5, 5), "{op}");
    }
}

#[test]
fn a_call_in_a_loop_fails() {
    let disasm = DIS.replace("vmul.f32\ts0, s0, s1", "bl\t0x8000400 <libm::tanf>");
    assert!(
        count(&disasm, "probe_fn").is_err_and(|error| error.contains("a call in the loop")),
        "a call"
    );
}

#[test]
fn a_cold_call_is_off_the_hot_loop() {
    // The envelope's stage change: out of line after the loop, back into
    // its middle. That span is dropped; its instructions are per block.
    let disasm = DIS.replace(
        " 8000116:      \tbne\t0x8000104 <chimera::probe_fn+0x4> @ imm = #-0x16\n",
        " 8000116:      \tbne\t0x8000104 <chimera::probe_fn+0x4> @ imm = #-0x16\n 8000118:      \tb\t0x8000124 <chimera::probe_fn+0x24>\n 800011a:      \tbl\t0x8000400 <<chimera_engine::dsp::algo::env::OpEnv>::stage_end>\n 800011e:      \tb\t0x8000108 <chimera::probe_fn+0x8>\n",
    ) + " 8000124:      \tpop\t{r7, pc}\n";
    let counts = counted(&disasm, "probe_fn");
    assert_eq!(sizes(&counts), [6], "{counts:?}");
    assert_eq!(counts.block_instr, 3 + 3, "{counts:?}");
}

#[test]
fn a_back_edge_with_no_way_round_is_not_a_loop() {
    // Entered past its head from outside; from the head every path leaves
    // backwards: an outer loop's tail, not an inner loop.
    let disasm = format!(
        "{DIS} 8000118:      \tldr\tr0, [sp]\n 800011a:      \tb\t0x8000100 <chimera::probe_fn>\n 800011c:      \tnop\n 8000120:      \tcmp\tr1, r2\n 8000122:      \tbhs\t0x8000118 <chimera::probe_fn+0x18>\n 8000124:      \tpop\t{{r7, pc}}\n"
    );
    assert_eq!(
        sizes(&counted(&disasm, "probe_fn")),
        [6],
        "the inner loop only"
    );
}

#[test]
fn an_unrolled_loop_has_its_stride() {
    // Four samples a time round: a byte offset stepped by 16, compared
    // with 0x100.
    let disasm = "08000100 <unrolled>:
 8000100:      \tadds\tr3, r1, r2
 8000102:      \tvldr\ts0, [r3]
 8000106:      \tvmul.f32\ts0, s0, s1
 800010a:      \tvstr\ts0, [r3]
 800010e:      \tadds\tr2, #0x10
 8000110:      \tcmp.w\tr2, #0x100
 8000114:      \tbne\t0x8000100 <unrolled>
 8000116:      \tbx\tlr
";
    let stride = |text: &str| {
        counted(text, "unrolled")
            .first()
            .stride
            .map(NonZeroU64::get)
    };
    let first = counted(disasm, "unrolled").first();
    assert_eq!(
        (first.loop_instr, first.stride.map(NonZeroU64::get)),
        (7, Some(4)),
        "bytes by 16"
    );
    // `add.w lr, lr, #0x40` against `cmp.w lr, #0x100`: 16 a time.
    let wide = disasm
        .replace("adds\tr2, #0x10", "add.w\tlr, lr, #0x40")
        .replace("cmp.w\tr2", "cmp.w\tlr");
    assert_eq!(stride(&wide), Some(16), "lr by 0x40");
    // A step that isn't whole `f32`s isn't a stride.
    assert_eq!(
        stride(&disasm.replace("adds\tr2, #0x10", "adds\tr2, #0x6")),
        None,
        "odd"
    );
    // A sample index stepped by 4 to 0x40: samples, not bytes.
    let index = disasm
        .replace("adds\tr2, #0x10", "adds\tr2, #0x4")
        .replace("#0x100", "#0x40");
    assert_eq!(stride(&index), Some(4), "an index");
    // Bytes by 0x10 to 0xf0, the last round peeled: still 4 a time.
    assert_eq!(
        stride(&disasm.replace("#0x100", "#0xf0")),
        Some(4),
        "peeled"
    );
    // Compared with a register (an end pointer): unknown.
    assert_eq!(
        stride(&disasm.replace("cmp.w\tr2, #0x100", "cmp\tr2, r4")),
        None,
        "an end pointer"
    );
}

#[test]
fn a_count_down_loop_has_its_stride() {
    // DIS counts samples down from 0x40 by 1: one a time round.
    assert_eq!(
        counted(DIS, "probe_fn").first().stride.map(NonZeroU64::get),
        Some(1),
        "samples"
    );
    // Bytes down from 0x100 by 0x10: four a time round.
    let bytes = DIS
        .replace("movs\tr2, #0x40", "mov.w\tr2, #0x100")
        .replace("subs\tr2, #0x1", "subs\tr2, #0x10");
    assert_eq!(
        counted(&bytes, "probe_fn")
            .first()
            .stride
            .map(NonZeroU64::get),
        Some(4),
        "bytes"
    );
}

#[test]
fn the_counter_is_the_last_subs() {
    // `TapShape::apply`'s shape: a `subs` on a float's bits mid-loop, the
    // counter's `subs.w` by 2 from 0x40 last, before the back-edge.
    let disasm = DIS.replace("movs\tr2, #0x40", "mov.w\tr12, #0x40").replace(
        "subs\tr2, #0x1",
        "subs\tr0, #0x40\n 8000115:      \tsubs.w\tr12, r12, #0x2",
    );
    assert_eq!(
        counted(&disasm, "probe_fn")
            .first()
            .stride
            .map(NonZeroU64::get),
        Some(2),
        "r12 by 2"
    );
}

#[test]
fn an_unknown_stride_says_so() {
    // A register-to-register compare: no immediate to read.
    assert_eq!(
        counted(&DIS.replace("subs\tr2, #0x1", "cmp\tr2, r3"), "probe_fn")
            .first()
            .stride
            .map(NonZeroU64::get),
        None,
        "a register"
    );
    // A count-down whose start isn't an immediate.
    assert_eq!(
        counted(&DIS.replace("movs\tr2, #0x40", "ldr\tr2, [r0]"), "probe_fn")
            .first()
            .stride
            .map(NonZeroU64::get),
        None,
        "a load"
    );
}

#[test]
fn cycles_land_on_fives() {
    assert_eq!(cycles(Ratio::whole(0), Ratio::whole(0)), 0, "none");
    // Per-block work over 64: 41 + 96/64 = 42.5 → 68.3 + 24 = 92.3.
    assert_eq!(
        cycles(
            Ratio::whole(41) + Ratio::new(96, NonZeroI64::new(64).expect("nonzero")),
            Ratio::whole(2)
        ),
        95,
        "a block's share"
    );
    assert_eq!(
        cycles(Ratio::whole(50), Ratio::whole(2)),
        105,
        "80.3 + 24 = 104.3"
    );
}

#[test]
fn a_zero_step_is_no_stride() {
    assert_eq!(
        counted(&DIS.replace("subs\tr2, #0x1", "subs\tr2, #0x0"), "probe_fn")
            .first()
            .stride,
        None,
        "zero"
    );
}
