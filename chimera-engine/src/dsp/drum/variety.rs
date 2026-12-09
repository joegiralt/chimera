// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! VARIETY (ADR 0372): each hit draws once, at its strike, a small offset
//! on its machine's character cells, after each knob's law and before
//! its machine works out its params (`KnobReads`), so cells derived from
//! a knob move with it. The kernel takes the moved params; nothing more
//! happens a sample. Bank 2's (`bank2.x` globs this module): bank 1
//! reaches it only through `AdmitDoor::vary`, and closed plays each hit
//! as set.

use super::laws::{KnobReads, Law, ValFmt, resolve_reads, spec};
use super::types::{DrumHit, Gain, HitSeed, HitVariety, Knob, Machine, SampleRate, VariedHit};
use crate::dsp::clampf;

/// How a cell moves, by its bound at pad VARIETY 127 and KIT 100 %.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Move {
    /// Cents: a Hz knob scales, a semitone knob adds.
    Cents(f32),
    /// Semitones added.
    Semis(f32),
    /// A share of the value: a time or a rate scales by 1 ± it.
    Scale(f32),
    /// A share of the knob's travel, added.
    Travel(f32),
}

/// One varied cell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cell {
    pub knob: Knob,
    pub by: Move,
    /// Moves with the hit (the table's F): a harder
    /// hit takes it up with the level.
    pub with_hit: bool,
}

/// A machine's row of the ranges table.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    /// The most a hit's level gain drops, dB: the gain's most is the set
    /// level; a hard draw's F cells may lift the peak (ADR 0372 decision 5).
    pub level_db: f32,
    /// PITCH's cell: never on a TONAL note.
    pub pitch: Option<Cell>,
    /// In place, not a slice: a slice's constant is anonymous, and lands
    /// in bank 1 past `bank2.x`'s glob.
    pub cells: [Option<Cell>; MAX_CELLS],
}

/// The most cells a row moves besides pitch.
pub const MAX_CELLS: usize = 7;

/// The hit's share in an F cell's draw; the cell's own draw is the rest.
const HIT_SHARE: f32 = 0.7;

const fn cell(knob: Knob, by: Move) -> Cell {
    Cell {
        knob,
        by,
        with_hit: false,
    }
}

const fn hit(knob: Knob, by: Move) -> Cell {
    Cell {
        knob,
        by,
        with_hit: true,
    }
}

/// `list`'s cell `nth`, if it has one.
const fn nth(list: &[Cell], nth_cell: usize) -> Option<Cell> {
    match (list, nth_cell) {
        ([first, ..], 0) => Some(*first),
        ([_, rest @ ..], more) => nth(rest, more - 1),
        ([], _) => None,
    }
}

/// `list` in a row's place.
const fn cells(list: &[Cell]) -> [Option<Cell>; MAX_CELLS] {
    [
        nth(list, 0),
        nth(list, 1),
        nth(list, 2),
        nth(list, 3),
        nth(list, 4),
        nth(list, 5),
        nth(list, 6),
    ]
}

const fn pitch(cents: f32) -> Option<Cell> {
    Some(cell(Knob::A, Move::Cents(cents)))
}

use Knob::{A, B, C, D, E, F, G, H};
use Move::{Cents, Scale, Semis, Travel};

/// The ranges table, in `Machine::ALL`'s order: starting values, set by
/// ear on the A/B renders.
static ROWS: [Row; Machine::ALL.len()] = [
    // TONE KICK
    Row {
        level_db: 2.0,
        pitch: pitch(15.0),
        cells: cells(&[
            cell(B, Scale(0.12)),
            hit(C, Semis(3.0)),
            cell(D, Scale(0.15)),
            hit(E, Travel(0.12)),
            hit(F, Travel(0.08)),
        ]),
    },
    // TONE SNARE
    Row {
        level_db: 2.5,
        pitch: pitch(20.0),
        cells: cells(&[
            cell(B, Scale(0.12)),
            hit(F, Cents(150.0)),
            hit(C, Semis(2.0)),
            hit(D, Travel(0.15)),
            cell(E, Scale(0.20)),
            hit(H, Travel(0.05)),
        ]),
    },
    // TONE TOM
    Row {
        level_db: 2.0,
        pitch: pitch(15.0),
        cells: cells(&[
            cell(B, Scale(0.12)),
            hit(C, Semis(2.0)),
            cell(D, Scale(0.15)),
            hit(E, Travel(0.10)),
            cell(F, Travel(0.08)),
        ]),
    },
    // TONE CLAP: SPREAD is the flam.
    Row {
        level_db: 2.5,
        pitch: None,
        cells: cells(&[
            cell(B, Scale(0.15)),
            hit(A, Cents(200.0)),
            cell(D, Scale(0.25)),
            cell(E, Travel(0.08)),
            cell(F, Travel(0.08)),
            hit(G, Travel(0.15)),
        ]),
    },
    // TONE COWBELL: never BUMP, which bills (ADR 0287).
    Row {
        level_db: 2.0,
        pitch: pitch(8.0),
        cells: cells(&[
            cell(B, Scale(0.10)),
            hit(D, Cents(150.0)),
            cell(E, Travel(0.05)),
            hit(F, Travel(0.05)),
            cell(G, Travel(0.06)),
        ]),
    },
    // TONE CYMBAL
    Row {
        level_db: 2.0,
        pitch: pitch(10.0),
        cells: cells(&[
            cell(B, Scale(0.15)),
            hit(C, Cents(200.0)),
            cell(D, Travel(0.05)),
            cell(E, Travel(0.05)),
            cell(F, Travel(0.10)),
            hit(G, Travel(0.10)),
        ]),
    },
    // METAL HAT
    Row {
        level_db: 3.0,
        pitch: pitch(20.0),
        cells: cells(&[
            cell(B, Scale(0.20)),
            hit(C, Cents(250.0)),
            cell(E, Travel(0.05)),
            hit(F, Travel(0.10)),
            cell(G, Travel(0.10)),
        ]),
    },
    // METAL JINGLE
    Row {
        level_db: 2.5,
        pitch: pitch(10.0),
        cells: cells(&[
            cell(B, Scale(0.15)),
            hit(E, Cents(150.0)),
            cell(C, Scale(0.20)),
            cell(D, Travel(0.10)),
            hit(G, Travel(0.12)),
            cell(H, Travel(0.05)),
        ]),
    },
    // BODY SHAKER
    Row {
        level_db: 3.0,
        pitch: None,
        cells: cells(&[
            cell(B, Scale(0.15)),
            hit(D, Cents(200.0)),
            cell(A, Scale(0.20)),
            cell(C, Scale(0.15)),
            cell(E, Travel(0.12)),
            cell(F, Travel(0.05)),
            hit(G, Travel(0.10)),
        ]),
    },
    // PLAIN SINE
    Row {
        level_db: 2.0,
        pitch: pitch(10.0),
        cells: cells(&[
            cell(B, Scale(0.12)),
            hit(C, Semis(2.0)),
            cell(D, Scale(0.15)),
        ]),
    },
    // PLAIN NOISE
    Row {
        level_db: 2.5,
        pitch: None,
        cells: cells(&[cell(A, Scale(0.15)), hit(B, Travel(0.06))]),
    },
    // PLAIN IMPULSE: never SWEEP, SWEEP TIME or WIDTH, which bill.
    Row {
        level_db: 2.0,
        pitch: pitch(10.0),
        cells: cells(&[cell(B, Scale(0.12))]),
    },
    // NIMBLE BD (ADR 0381): TONE KICK's cells on its knobs.
    Row {
        level_db: 2.0,
        pitch: pitch(15.0),
        cells: cells(&[
            cell(B, Scale(0.12)),
            hit(C, Semis(3.0)),
            cell(D, Scale(0.15)),
            hit(E, Travel(0.12)),
            hit(F, Travel(0.08)),
            hit(G, Cents(200.0)),
        ]),
    },
    // NIMBLE TOM: TONE TOM's cells, each drawn on its own: with the hit,
    // SWEEP, CLICK and DRIVE lift its peak past the set level's 0.5 dB.
    Row {
        level_db: 2.0,
        pitch: pitch(15.0),
        cells: cells(&[
            cell(B, Scale(0.12)),
            cell(C, Semis(2.0)),
            cell(D, Scale(0.15)),
            cell(E, Travel(0.10)),
            cell(F, Travel(0.08)),
        ]),
    },
    // NIMBLE RIM: a stick's place on the rim.
    Row {
        level_db: 2.5,
        pitch: pitch(25.0),
        cells: cells(&[
            cell(B, Scale(0.15)),
            hit(E, Travel(0.12)),
            hit(F, Travel(0.06)),
            hit(G, Cents(250.0)),
        ]),
    },
    // NIMBLE SD: TONE SNARE's, the wires' colour with the hit.
    Row {
        level_db: 2.5,
        pitch: pitch(20.0),
        cells: cells(&[
            cell(B, Scale(0.12)),
            hit(C, Travel(0.12)),
            cell(D, Scale(0.20)),
            hit(E, Cents(150.0)),
            cell(F, Travel(0.06)),
            hit(G, Semis(1.5)),
            hit(H, Cents(150.0)),
        ]),
    },
    // NIMBLE HAT: METAL HAT's.
    Row {
        level_db: 3.0,
        pitch: pitch(20.0),
        cells: cells(&[
            cell(B, Scale(0.20)),
            hit(C, Cents(250.0)),
            cell(E, Travel(0.05)),
            hit(F, Cents(200.0)),
        ]),
    },
    // NIMBLE CLAP: TONE CLAP's, SPREAD the flam.
    Row {
        level_db: 2.5,
        pitch: None,
        cells: cells(&[
            cell(B, Scale(0.15)),
            hit(A, Cents(200.0)),
            cell(D, Scale(0.25)),
            cell(E, Travel(0.08)),
            hit(G, Scale(0.20)),
        ]),
    },
    // NIMBLE COWBELL: TONE COWBELL's, its two stages' lengths and the
    // tail's level; never SPREAD, the bell's interval.
    Row {
        level_db: 2.0,
        pitch: pitch(8.0),
        cells: cells(&[
            cell(B, Scale(0.10)),
            cell(C, Scale(0.15)),
            cell(D, Travel(0.05)),
            hit(E, Cents(100.0)),
            cell(F, Travel(0.05)),
        ]),
    },
];

const _: () = assert!(ROWS.len() == Machine::ALL.len(), "a row for every machine");

/// `machine`'s row; a machine without one draws nothing.
pub fn row_of(machine: Machine) -> Option<&'static Row> {
    ROWS.iter()
        .zip(Machine::ALL)
        .find_map(|(row, of)| (of == machine).then_some(row))
}

/// The draw's numbers: the hit's seed on a stream salted for VARIETY, so
/// the Part's seed sequence and every hit's noise stay as they were.
struct Stream {
    seed: u32,
    at: u32,
}

/// VARIETY's salt on a hit's seed.
const SALT: u32 = 0x5641_5259;

impl Stream {
    fn new(seed: HitSeed) -> Stream {
        Stream {
            seed: seed.get() ^ SALT,
            at: 0,
        }
    }

    /// 0..1, the next of the stream: a 32-bit integer hash (lowbias32,
    /// C. Wellons) of the seed and the draw's place.
    fn unit(&mut self) -> f32 {
        self.at = self.at.wrapping_add(1);
        let mut bits = self.seed.wrapping_add(self.at.wrapping_mul(0x9E37_79B9));
        bits ^= bits >> 16_u32;
        bits = bits.wrapping_mul(0x7FEB_352D);
        bits ^= bits >> 15_u32;
        bits = bits.wrapping_mul(0x846C_A68B);
        bits ^= bits >> 16_u32;
        // Its top 23 bits as a mantissa over 1.0: 1..2, less 1.
        f32::from_bits(0x3F80_0000 | bits >> 9_u32) - 1.0
    }

    /// Triangular over −1..1: most hits near the set value, outliers rare.
    fn tri(&mut self) -> f32 {
        self.unit() - self.unit()
    }
}

/// A hit's draw: each cell's place in −1..=1 of its bound (pitch's apart),
/// and its level's 0..=1 of the row's drop.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Draw {
    pub pitch: f32,
    pub cells: [f32; MAX_CELLS],
    pub level: f32,
}

/// `row`'s draw from `seed` (ADR 0372): one shared "how hard" draw moves
/// the level and the F cells together, each with a small draw of its own;
/// every other cell draws on its own.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_drum.variety.draw"))]
pub fn draw(row: &Row, seed: HitSeed) -> Draw {
    let mut stream = Stream::new(seed);
    let hard = stream.tri();
    let with_hit = |stream: &mut Stream| HIT_SHARE * hard + (1.0 - HIT_SHARE) * stream.tri();
    let pitch = stream.tri();
    let mut cells = [0.0; MAX_CELLS];
    for (cell, place) in row.cells.iter().flatten().zip(&mut cells) {
        *place = if cell.with_hit {
            with_hit(&mut stream)
        } else {
            stream.tri()
        };
    }
    // Hardest at 0 dB, softest at the row's drop.
    let level = (1.0 - with_hit(&mut stream)) / 2.0;
    Draw {
        pitch,
        cells,
        level,
    }
}

/// `law`'s two ends, as set at 0 and 127; `None` for steps (a count is
/// never varied).
fn ends(law: Law) -> Option<(f32, f32)> {
    match law {
        Law::Lin { lo, hi } | Law::Expo { lo, hi } | Law::Held { lo, hi, .. } => Some((lo, hi)),
        Law::Steps(_) => None,
    }
}

/// `cell`'s knob on `machine` moved `by` its bound (draw × scale), held to
/// the knob's range; a linear law's raw read follows it.
#[optimize(size)]
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_drum.variety.shift"))]
fn shift(machine: Machine, reads: &mut KnobReads, cell: &Cell, by: f32) {
    let Some(knob) = spec(machine).and_then(|s| s.knob(cell.knob)) else {
        return;
    };
    let Some((lo, hi)) = ends(knob.law) else {
        return;
    };
    let was = reads.law_of(cell.knob);
    let moved = match cell.by {
        Move::Cents(cents) if knob.fmt == ValFmt::Hz => was * libm::exp2f(cents * by / 1200.0),
        Move::Cents(cents) => was + cents * by / 100.0,
        Move::Semis(semis) => was + semis * by,
        Move::Scale(share) => was * (1.0 + share * by),
        Move::Travel(share) => was + share * by * (hi - lo),
    };
    let mut held = clampf(moved, lo.min(hi), lo.max(hi));
    if let Law::Held { top, .. } = knob.law {
        held = held.min(top);
    }
    let raw =
        matches!(knob.law, Law::Lin { .. } | Law::Held { .. }).then(|| (held - lo) / (hi - lo));
    reads.set(cell.knob, held, raw);
}

/// A hit's knob reads as drawn at `seed`, and its level's
/// drop in dB; `None` at VARIETY 0.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_drum.variety.drawn_reads")
)]
pub fn drawn_reads(hit: &DrumHit, seed: HitSeed) -> Option<(KnobReads, f32)> {
    let variety: HitVariety = hit.variety();
    if variety.is_none() {
        return None;
    }
    let machine = hit.machine();
    let row = row_of(machine)?;
    let scale = variety.scale();
    let drawn = draw(row, seed);
    let mut reads = KnobReads::of(machine, hit.params().knobs());
    if let Some(pitch) = row.pitch.as_ref().filter(|_| variety.pitch()) {
        shift(machine, &mut reads, pitch, drawn.pitch * scale);
    }
    for (cell, place) in row.cells.iter().flatten().zip(drawn.cells) {
        shift(machine, &mut reads, cell, place * scale);
    }
    let drop_db = scale * row.level_db * drawn.level;
    Some((reads, drop_db))
}

/// `hit`'s params and level as struck at `seed`; `None` at VARIETY 0: the
/// hit as set, bit for bit.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_drum.variety.vary"))]
pub fn vary(hit: &DrumHit, seed: HitSeed, sr: SampleRate) -> Option<VariedHit> {
    let (reads, drop_db) = drawn_reads(hit, seed)?;
    let machine = hit.machine();
    let pad = hit.params();
    let mut params = resolve_reads(machine, pad.knobs(), reads).transposed(hit.pitch());
    // IMPULSE's pitch may move its pulses' pace, which bills (ADR 0287):
    // such a hit keeps its knobs.
    if machine == Machine::PlainImpulse {
        let as_set = hit.kernel_params();
        if params.pace(sr) != as_set.pace(sr) {
            params = as_set;
        }
    }
    Some(VariedHit {
        params,
        gain: Gain::new(libm::exp2f(-drop_db / DB_PER_OCTAVE)),
    })
}

/// 20·log10(2): dB a doubling.
const DB_PER_OCTAVE: f32 = 6.020_6;
