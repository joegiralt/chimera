// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! PRISM's rows (PRISM plan Task 9): a voice by its tones' kinds, a loop's
//! period build alone, and an out-of-line settings read (ADR 0413).

use super::*;
use chimera_engine::addr::Tone;
use chimera_engine::dsp::prism::params::{ToneParams, Wave, settings};
use chimera_engine::dsp::prism::svf::FilterMode as ToneFilter;
use chimera_engine::dsp::prism::tone::Tone as ToneRun;

/// WAVE codes (`PRISM_WAVES`).
const SAW: u8 = 9;
const SSAW: u8 = 15;
const RING: u8 = 16;
const AH: u8 = 19;
const GLASS: u8 = 21;
const TINE: u8 = 22;
const CHIFF: u8 = 23;
const WOOD: u8 = 24;
const NOISE: u8 = 25;

/// A PRISM row: label, patch and its warm blocks. A loop row warms past
/// its voices' builds (each in its note's first block, the starts paced by
/// them, `budget::LOOP_BUILD`); a strike row keeps the short warm, so its
/// 120–150 ms strike rings to the window's end.
type PrismRow = (&'static str, fn() -> ParamSnapshot, u32);

const PRISM_ROWS: usize = 10;
const LOOP_WARM: u32 = WARM_BLOCKS + 4 * MAX_VOICES as u32;

/// `waves` on tones A.. through a low-pass at 2 kHz, the rest off.
#[inline(never)]
fn tones(waves: &[u8]) -> ParamSnapshot {
    let mut sound = snapshot(EngineType::Prism);
    let prism = sound.prism_mut().expect("a PRISM Sound");
    for tone in Tone::ALL {
        let wave = waves
            .get(tone.index())
            .and_then(|&code| Wave::from_code(code));
        *prism.tone_mut(tone) = match wave {
            Some(wave) => ToneParams {
                on: true,
                wave,
                filter: ToneFilter::Lp,
                cutoff: 2_000.0,
                reso: 30,
                ..ToneParams::DEFAULT
            },
            None => ToneParams::DEFAULT,
        };
    }
    sound
}

#[unsafe(link_section = ".bank2.rodata.bench")]
static PRISM: [PrismRow; PRISM_ROWS] = [
    ("SAW LP", || tones(&[SAW]), WARM_BLOCKS),
    ("LOOP AH", || tones(&[AH]), LOOP_WARM),
    ("NOISE", || tones(&[NOISE]), WARM_BLOCKS),
    ("GLASS", || tones(&[GLASS]), WARM_BLOCKS),
    ("TINE", || tones(&[TINE]), WARM_BLOCKS),
    ("CHIFF", || tones(&[CHIFF]), WARM_BLOCKS),
    ("WOOD", || tones(&[WOOD]), WARM_BLOCKS),
    ("4 SAW", || tones(&[SAW; 4]), WARM_BLOCKS),
    ("4 LOOP", || tones(&[AH, RING, AH, RING]), LOOP_WARM),
    ("4 BELL", || tones(&[GLASS, RING, SAW, SSAW]), LOOP_WARM),
];

/// The PRISM screens: each row at 0 to `MAX_VOICES` voices, then a build
/// and a settings read.
#[cfg(feature = "bench-prism")]
#[inline(never)]
pub(super) fn prism_pages(rig: &mut Rig<'_>, rec: &mut Recorder<'_>, clocks: Clocks) {
    rec.clear();
    let mut line = FmtBuf::new();
    rec.heading("PRISM");
    for (idx, &(label, patch, warm)) in PRISM.iter().enumerate() {
        let mut counts = Counts::default();
        for voices in 0..=MAX_VOICES {
            let setup = |shared: &mut AudioShared| *shared.parts[0].params = black_box(patch());
            counts.add(
                voices,
                rig.time_warm(&setup, &|_, _| {}, voices, (36, 12), warm),
            );
        }
        voice_row(rec, &mut line, 46 + idx as i32 * ROW_H, label, &counts);
    }
    rec.flush();
    hold(clocks);
    rec.clear();
    rec.heading("PRISM BUILD");
    let block = clocks.cpu_hz / (SAMPLE_RATE / BLOCK_SIZE as u32);
    let mut y = 46;
    for (label, code, note) in [
        ("AH N36", AH, 36),
        ("AH N60", AH, 60),
        ("AH N96", AH, 96),
        ("RING N36", RING, 36),
    ] {
        let cycles = time_build(code, note);
        line.clear();
        let _ = write!(line, "{label} {cycles} CYC/{block}");
        rec.line(Face::Value, line.as_str(), (4, y));
        y += ROW_H;
    }
    let (called, hoisted) = time_reads();
    line.clear();
    let _ = write!(line, "ALGO() {called} HOIST {hoisted} /1K");
    rec.line(Face::Value, line.as_str(), (4, y));
    rec.flush();
    hold(clocks);
}

/// Cycles of one loop's period build (`Tone::build`) for WAVE `code` at
/// `note`, as a voice's block runs it: the mean of `ROUNDS`, a `begin`
/// before each (untimed).
#[inline(never)]
fn time_build(code: u8, note: u8) -> u32 {
    let sound = tones(&[code]);
    let plays = settings(&sound, Tone::A);
    let mut tone = ToneRun::new();
    let mut cycles = 0u32;
    for round in 0..ROUNDS {
        tone.begin(black_box(&plays), note, 1.0, round | 1);
        let start = DWT::cycle_count();
        black_box(&mut tone).build(black_box(&plays));
        cycles = cycles.wrapping_add(DWT::cycle_count().wrapping_sub(start));
    }
    cycles / ROUNDS
}

const READS: u32 = 1_000;

/// Cycles of `READS` reads of ALGO's settings: each through the
/// out-of-line accessor (ADR 0413), and the same loop with the read
/// hoisted, as an inlined one would cost at most.
#[inline(never)]
fn time_reads() -> (u32, u32) {
    let sound = snapshot(EngineType::Algo);
    let start = DWT::cycle_count();
    for _ in 0..READS {
        black_box(black_box(&sound).algo());
    }
    let called = DWT::cycle_count().wrapping_sub(start);
    let algo = sound.algo();
    let start = DWT::cycle_count();
    for _ in 0..READS {
        black_box(black_box(algo));
    }
    (called, DWT::cycle_count().wrapping_sub(start))
}
