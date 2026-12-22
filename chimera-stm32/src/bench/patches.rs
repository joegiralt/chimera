// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Each Algo row plays six distinct waves; voices sit an octave apart so
/// each reads its own mips (a D-cache worst case).
pub(super) const WAVES: [WaveId; OPS] = [
    WaveId::W2,
    WaveId::SAW,
    WaveId::SQR,
    WaveId::P25,
    WaveId::TRI,
    WaveId::W7,
];
pub(super) const COARSE: [u8; OPS] = [4, 8, 10, 13, 16, 19];

/// Label, patch, lowest note and note spacing of each row; the report solves
/// `AlgoEngine::cost`'s terms from them.
pub(super) type Row = (&'static str, fn() -> ParamSnapshot, u8, u8);
/// `ParamSnapshot::for_engine`, once: inlined, each bench row carried
/// its own copy.
#[inline(never)]
pub(super) fn snapshot(e: EngineType) -> ParamSnapshot {
    ParamSnapshot::for_engine(e)
}

#[unsafe(link_section = ".bank2.rodata.bench")]
pub(super) static PATCHES: [Row; ROWS] = [
    ("MODAL", || snapshot(EngineType::Modal), 48, 5),
    ("FLOOR", || algo(AlgoId::A1, 0, 0), 36, 12),
    ("1 OP", || algo(AlgoId::A1, 0b1, 0), 36, 12),
    // Operators 1, 3 and 5: none can pair, so each runs alone.
    ("ALT", || algo(AlgoId::A1, 0b1_0101, 0), 36, 12),
    ("6 OP", || algo(AlgoId::A1, ALL, 0), 36, 12),
    ("CHAIN", || algo(AlgoId::A17, ALL, 0), 36, 12),
    ("CHN FB", || algo(AlgoId::A17, ALL, 7), 36, 12),
    ("WC", || algo_pair(AlgoId::A14, AlgoId::A22), 36, 12),
    ("A16+17", a16_a17, 36, 12),
    // LADDER − 1 OP: LADDER's steady bill over CLEAN LP4 (ADR 0104).
    ("LADDER", ladder_op, 36, 12),
];

/// The VA screen's rows, a row a MODE: each at BLEND 1 (the operator all in),
/// SYNC's and SOFT SYNC's slave a fifth up, FM's and PHASE's modulator at
/// unison, LOOPFM's WAVE at its default (2/3). A new MODE appends its row.
pub(super) const VA_ROWS: usize = 11;
#[unsafe(link_section = ".bank2.rodata.bench")]
pub(super) static VA: [Row; VA_ROWS] = [
    ("MIX", || va(VaMode::Mix), 36, 12),
    ("SYNC", || va(VaMode::Sync), 36, 12),
    ("RING", || va(VaMode::Ring), 36, 12),
    ("XOR", || va(VaMode::Xor), 36, 12),
    ("BITS", || va(VaMode::Bits), 36, 12),
    ("FM", || va(VaMode::Fm), 36, 12),
    ("AM", || va(VaMode::Am), 36, 12),
    ("MAX", || va(VaMode::Max), 36, 12),
    ("LOOPFM", || va(VaMode::LoopFm), 36, 12),
    ("SOFT", || va(VaMode::SoftSync), 36, 12),
    ("PHASE", || va(VaMode::Phase), 36, 12),
];

/// VA MIX by its note: twelve voices a semitone apart from each low, on
/// the saw and off WAVE's anchors (ROUTING's `VA OFF`).
pub(super) const VA_NOTE_ROWS: usize = 6;
#[unsafe(link_section = ".bank2.rodata.bench")]
pub(super) static VA_NOTE: [Row; VA_NOTE_ROWS] = [
    ("N24", || va(VaMode::Mix), 24, 1),
    ("N48", || va(VaMode::Mix), 48, 1),
    ("N72", || va(VaMode::Mix), 72, 1),
    ("N96", || va(VaMode::Mix), 96, 1),
    ("N108", || va(VaMode::Mix), 108, 1),
    ("N116", || va(VaMode::Mix), 116, 1),
];
#[unsafe(link_section = ".bank2.rodata.bench")]
pub(super) static VA_OFF_NOTE: [Row; VA_NOTE_ROWS] = [
    ("OFF24", va_off, 24, 1),
    ("OFF48", va_off, 48, 1),
    ("OFF72", va_off, 72, 1),
    ("OFF96", va_off, 96, 1),
    ("OFF108", va_off, 108, 1),
    ("OFF116", va_off, 116, 1),
];

/// Each other MODE by its note, off WAVE's anchors as `VA_OFF_NOTE`:
/// twelve voices a semitone apart from each of `VA_MODE_LOWS`.
pub(super) const VA_MODE_ROWS: usize = 10;
pub(super) const VA_MODE_LOWS: [u8; 5] = [48, 72, 96, 108, 116];

fn va_off_mode(mode: VaMode) -> ParamSnapshot {
    let mut patch = va(mode);
    patch.va_mut().expect("a VA Sound").wave = [VA_OFF_WAVE; 2];
    patch
}

#[unsafe(link_section = ".bank2.rodata.bench")]
pub(super) static VA_MODE_48: [Row; VA_MODE_ROWS] = [
    ("SYNC", || va_off_mode(VaMode::Sync), 48, 1),
    ("RING", || va_off_mode(VaMode::Ring), 48, 1),
    ("XOR", || va_off_mode(VaMode::Xor), 48, 1),
    ("BITS", || va_off_mode(VaMode::Bits), 48, 1),
    ("FM", || va_off_mode(VaMode::Fm), 48, 1),
    ("AM", || va_off_mode(VaMode::Am), 48, 1),
    ("MAX", || va_off_mode(VaMode::Max), 48, 1),
    ("LOOPFM", || va_off_mode(VaMode::LoopFm), 48, 1),
    ("SOFT", || va_off_mode(VaMode::SoftSync), 48, 1),
    ("PHASE", || va_off_mode(VaMode::Phase), 48, 1),
];
#[unsafe(link_section = ".bank2.rodata.bench")]
pub(super) static VA_MODE_72: [Row; VA_MODE_ROWS] = [
    ("SYNC", || va_off_mode(VaMode::Sync), 72, 1),
    ("RING", || va_off_mode(VaMode::Ring), 72, 1),
    ("XOR", || va_off_mode(VaMode::Xor), 72, 1),
    ("BITS", || va_off_mode(VaMode::Bits), 72, 1),
    ("FM", || va_off_mode(VaMode::Fm), 72, 1),
    ("AM", || va_off_mode(VaMode::Am), 72, 1),
    ("MAX", || va_off_mode(VaMode::Max), 72, 1),
    ("LOOPFM", || va_off_mode(VaMode::LoopFm), 72, 1),
    ("SOFT", || va_off_mode(VaMode::SoftSync), 72, 1),
    ("PHASE", || va_off_mode(VaMode::Phase), 72, 1),
];
#[unsafe(link_section = ".bank2.rodata.bench")]
pub(super) static VA_MODE_96: [Row; VA_MODE_ROWS] = [
    ("SYNC", || va_off_mode(VaMode::Sync), 96, 1),
    ("RING", || va_off_mode(VaMode::Ring), 96, 1),
    ("XOR", || va_off_mode(VaMode::Xor), 96, 1),
    ("BITS", || va_off_mode(VaMode::Bits), 96, 1),
    ("FM", || va_off_mode(VaMode::Fm), 96, 1),
    ("AM", || va_off_mode(VaMode::Am), 96, 1),
    ("MAX", || va_off_mode(VaMode::Max), 96, 1),
    ("LOOPFM", || va_off_mode(VaMode::LoopFm), 96, 1),
    ("SOFT", || va_off_mode(VaMode::SoftSync), 96, 1),
    ("PHASE", || va_off_mode(VaMode::Phase), 96, 1),
];
#[unsafe(link_section = ".bank2.rodata.bench")]
pub(super) static VA_MODE_108: [Row; VA_MODE_ROWS] = [
    ("SYNC", || va_off_mode(VaMode::Sync), 108, 1),
    ("RING", || va_off_mode(VaMode::Ring), 108, 1),
    ("XOR", || va_off_mode(VaMode::Xor), 108, 1),
    ("BITS", || va_off_mode(VaMode::Bits), 108, 1),
    ("FM", || va_off_mode(VaMode::Fm), 108, 1),
    ("AM", || va_off_mode(VaMode::Am), 108, 1),
    ("MAX", || va_off_mode(VaMode::Max), 108, 1),
    ("LOOPFM", || va_off_mode(VaMode::LoopFm), 108, 1),
    ("SOFT", || va_off_mode(VaMode::SoftSync), 108, 1),
    ("PHASE", || va_off_mode(VaMode::Phase), 108, 1),
];
#[unsafe(link_section = ".bank2.rodata.bench")]
pub(super) static VA_MODE_116: [Row; VA_MODE_ROWS] = [
    ("SYNC", || va_off_mode(VaMode::Sync), 116, 1),
    ("RING", || va_off_mode(VaMode::Ring), 116, 1),
    ("XOR", || va_off_mode(VaMode::Xor), 116, 1),
    ("BITS", || va_off_mode(VaMode::Bits), 116, 1),
    ("FM", || va_off_mode(VaMode::Fm), 116, 1),
    ("AM", || va_off_mode(VaMode::Am), 116, 1),
    ("MAX", || va_off_mode(VaMode::Max), 116, 1),
    ("LOOPFM", || va_off_mode(VaMode::LoopFm), 116, 1),
    ("SOFT", || va_off_mode(VaMode::SoftSync), 116, 1),
    ("PHASE", || va_off_mode(VaMode::Phase), 116, 1),
];

/// MIX off WAVE's anchors: both oscillators run their pair.
fn va_off() -> ParamSnapshot {
    let mut patch = va(VaMode::Mix);
    patch.va_mut().expect("a VA Sound").wave = [VA_OFF_WAVE; 2];
    patch
}

#[inline(never)]
pub(super) fn va(mode: VaMode) -> ParamSnapshot {
    let mut p = snapshot(EngineType::Va);
    p.va_mut().expect("a VA Sound").mode = mode;
    p.va_mut().expect("a VA Sound").amount = 1.0;
    match mode {
        VaMode::Sync | VaMode::SoftSync => p.va_mut().expect("a VA Sound").coarse[1] = 7,
        VaMode::Fm | VaMode::Phase => p.va_mut().expect("a VA Sound").coarse[1] = 0,
        _ => {}
    }
    p
}

/// 1 OP through LADDER LP4.
pub(super) fn ladder_op() -> ParamSnapshot {
    let mut p = algo(AlgoId::A1, 0b1, 0);
    p.filter.set_kind(FilterKind::Ladder);
    p
}

/// The FORMANT screen's rows (ADR 0131): each term's case at 1..8 voices,
/// notes C2 up in tenths (to A♯7: the terms cover grain clocks to C8).
pub(super) const FORMANT_ROWS: usize = 6;
#[unsafe(link_section = ".bank2.rodata.bench")]
pub(super) static FORMANT: [RoutingRow; FORMANT_ROWS] = [
    // One FRMT on A1, BW 0: the spans at SKIRT 0 and at SKIRT 3.
    ("FRMT0", |p| *p.params = frmt(0), STILL),
    ("FRMT3", |p| *p.params = frmt(3), STILL),
    // FRMT3 under a full ratio-1 sine (T1's 2 → 1): the moving loop.
    ("FRMT PM", |p| *p.params = frmt_pm(), STILL),
    (
        "NOIS",
        |p| *p.params = kinds(AlgoId::A1, AlgoId::A1, [N, T, T, T, T, T], 0b1, 0),
        STILL,
    ),
    // The costliest patch the budget admits (`frmt_max` in cost_test):
    // T1 ∪ A16, a linked FRMT on 2, the unlinked one on 6, two NOIS.
    (
        "FRMT MAX",
        |p| *p.params = kinds(AlgoId::T1, AlgoId::A16, [N, F, T, N, T, F], ALL, 1),
        STILL,
    ),
    ("CHOIR", choir, STILL),
];
pub(super) const F: OpKind = OpKind::Formant;
pub(super) const N: OpKind = OpKind::Noise;
pub(super) const T: OpKind = OpKind::Table(WaveId::W1);

/// `k` on `a` ∪ `b` at MORPH 64, as `algo` lights and feeds them; formant
/// and noise bands at ratio 1, so each voice's grain clock is its note.
#[inline(never)]
pub(super) fn kinds(
    a: AlgoId,
    b: AlgoId,
    k: [OpKind; OPS],
    lit: u8,
    feedback: u8,
) -> ParamSnapshot {
    let mut p = algo(a, lit, feedback);
    for (o, k) in p.algo_mut().expect("an ALGO Sound").ops.iter_mut().zip(k) {
        if k.is_formant() {
            o.coarse = AlgoOpParams::DEFAULT.coarse;
        }
    }
    *p.algo_mut().expect("an ALGO Sound") = AlgoParams::new(a, b, 64, Kinds::new(k), p.algo().ops);
    p
}

/// One FRMT on A1 at SKIRT `skirt`, BW 0.
pub(super) fn frmt(skirt: u8) -> ParamSnapshot {
    let mut p = kinds(AlgoId::A1, AlgoId::A1, [F, T, T, T, T, T], 0b1, 0);
    (
        p.algo_mut().expect("an ALGO Sound").ops[0].skirt,
        p.algo_mut().expect("an ALGO Sound").ops[0].bw,
    ) = (skirt, 0);
    p
}

/// FRMT3 on T1, operator 2 a sine at ratio 1 and LEVEL 99 into it.
pub(super) fn frmt_pm() -> ParamSnapshot {
    let mut p = kinds(AlgoId::T1, AlgoId::T1, [F, T, T, T, T, T], 0b11, 0);
    (
        p.algo_mut().expect("an ALGO Sound").ops[0].skirt,
        p.algo_mut().expect("an ALGO Sound").ops[0].bw,
    ) = (3, 0);
    p.algo_mut().expect("an ALGO Sound").ops[1].coarse = AlgoOpParams::DEFAULT.coarse;
    p
}

/// The CHOIR demo Sound, its VOWEL route in.
#[cfg(feature = "bench-algo")]
pub(super) fn choir(p: &mut PartAudio) {
    let s = demo_sound(Demo::Choir);
    (*p.params, *p.mod_state) = (s.params, s.mod_state);
}
#[cfg(not(feature = "bench-algo"))]
pub(super) fn choir(_: &mut PartAudio) {}
