// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// One case's timeline, in blocks. A single note (C4) is held and
/// released, then a chord (C3 E3 G3 C4) is held and released and its tail
/// rendered until every voice is free or `bound` passes. A jump case moves
/// the parameter to `to` and back mid-attack, mid-chord and in the tail;
/// a static case's DC is judged from 0.3 s after each note-on, over the
/// held rest (`DC_FROM`).
#[derive(Clone, Copy, Debug)]
pub struct Timing {
    pub hold: usize,
    pub gap: usize,
    pub bound: usize,
}

pub const FAST: Timing = Timing {
    hold: 450,
    gap: 120,
    bound: 1500,
};
pub const THOROUGH: Timing = Timing {
    hold: 450,
    gap: 150,
    bound: 3000,
};

/// A hold for a DC re-check, 3.2 s: the held rest, 2.9 s, spans a whole
/// beat of the slowest pair a Sound makes (VA's +6 cents at C3, 2.2 s), so
/// a sub-Hz beat averages out as it does for the ear. A real offset stays.
pub const BEAT_HOLD: Timing = Timing {
    hold: 2400,
    gap: 120,
    bound: 150,
};

/// 3 dB: the most a held rest's level may change, first third to last, for
/// its long-window DC to stand in for the short one's.
pub const STEADY_MAX: f32 = 1.41;

/// A case's DC where `short` read over `DC_MAX`: a sub-Hz beat, which a
/// `BEAT_HOLD` re-run averages out, or an offset. The re-run's DC counts
/// only where the signal held steady across it (a decaying one dilutes a
/// real offset with its own tail) and, being a mean, only if it is lower.
pub fn beat_checked(short: &Run, long: &Run) -> [f32; DAC_PAIRS] {
    core::array::from_fn(|k| {
        if long.steady[k] <= STEADY_MAX {
            long.dc[k].min(short.dc[k])
        } else {
            short.dc[k]
        }
    })
}

pub const CHORD: [u8; 4] = [48, 52, 55, 60];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Move {
    Static(f32),
    Jump { from: f32, to: f32 },
}

impl Timing {
    pub fn a_off(&self) -> usize {
        self.hold
    }
    pub fn b_on(&self) -> usize {
        self.hold + self.gap
    }
    pub fn b_off(&self) -> usize {
        self.b_on() + self.hold
    }
    /// The jumps' blocks and values, `(block, to_max)`: within each note's
    /// first 0.3 s (`DC_FROM`), so the held rest is static.
    pub fn jumps(&self) -> [(usize, bool); 4] {
        [
            (DC_FROM / 3, true),
            (2 * DC_FROM / 3, false),
            (self.b_on() + DC_FROM / 2, true),
            (self.b_off() + 60, false),
        ]
    }
}

/// Everything one case measured.
#[derive(Clone, Debug)]
pub struct Run {
    pub finite: bool,
    pub peak: [f32; DAC_PAIRS],
    pub pre_peak: [f32; DAC_PAIRS],
    /// Held RMS, single note then chord, per pair.
    pub held: [[f32; DAC_PAIRS]; 2],
    pub dc: [f32; DAC_PAIRS],
    /// Per pair, the held rest's level change between its first and last
    /// third, over both notes: the larger of the two RMS over the smaller.
    pub steady: [f32; DAC_PAIRS],
    /// `(event label, pair, ratio)`.
    pub clicks: Vec<(&'static str, usize, f32)>,
    /// Blocks after the chord's release until every voice is free.
    pub freed: Option<usize>,
    /// Bus RMS, the tail's first and last 0.2 s: a stuck voice holds level.
    pub tail: (f32, f32),
    pub bill_max: u32,
    pub over_blocks: usize,
    /// Each block billed over the budget: `(block, excess, busy voices)`.
    pub over: Vec<(usize, u32, u8)>,
    /// The blocks the param jumped on.
    pub jumps: Vec<usize>,
    pub budget: u32,
    pub refused: u32,
    pub voice_cost: u32,
    pub most_busy: u8,
}

/// Plays the case: `p` at `mv`'s value(s) on `bench`.
pub fn play(bench: &mut Bench, p: Option<&Param>, mv: Move, t: Timing) -> Run {
    let (start, to) = match mv {
        Move::Static(v) => (v, None),
        Move::Jump { from, to } => (from, Some(to)),
    };
    if let Some(p) = p {
        bench.set(p, start);
    }
    let mut tape = Tape::default();
    let mut events: Vec<(usize, &'static str)> = Vec::new();
    let end = t.b_off() + t.bound;
    for b in 0..end {
        let note = bench.patch.note();
        if b == 0 {
            bench.note(note, Some(Velocity::DEFAULT));
        }
        if b == t.a_off() {
            bench.note(note, None);
            events.push((b, "note-off"));
        }
        if b == t.b_on() {
            for n in CHORD {
                bench.note(MidiNote::new(n).unwrap(), Some(Velocity::DEFAULT));
            }
        }
        if b == t.b_off() {
            for n in CHORD {
                bench.note(MidiNote::new(n).unwrap(), None);
            }
            events.push((b, "chord-off"));
        }
        if let (Some(p), Some(to)) = (p, to) {
            for (i, &(j, up)) in t.jumps().iter().enumerate() {
                if b == j {
                    bench.set(p, if up { to } else { start });
                    events.push((j, ["jump A↑", "jump A↓", "jump B↑", "jump tail↓"][i]));
                }
            }
        }
        bench.render(&mut tape);
        // The tail: done once every voice is free and a jump has had its say.
        if b > t.b_off() + 120
            && bench.all_free()
            && tape.busy.iter().rev().take(40).all(|&x| x == 0)
        {
            break;
        }
    }
    // Each time the last voice frees: a step there is a click at the end.
    for b in 1..tape.blocks() {
        if tape.busy[b - 1] > 0 && tape.busy[b] == 0 {
            events.push((b, "voice freed"));
        }
    }
    let pairs = |f: &dyn Fn(usize) -> f32| core::array::from_fn(f);
    let mut clicks = Vec::new();
    let mut edges: Vec<usize> = events.iter().map(|e| e.0).chain([0, t.b_on()]).collect();
    edges.sort_unstable();
    for &(e, label) in &events {
        // After a jump or a note-off the sound goes on: its steady state
        // there counts too (a slow release keeps the waveform's own edges).
        let after = label != "voice freed";
        if e + if after { 60 } else { 4 } >= tape.blocks() || e < 42 {
            continue;
        }
        let prev = edges.iter().rev().find(|&&x| x < e).copied().unwrap_or(0);
        let next = edges
            .iter()
            .find(|&&x| x > e)
            .copied()
            .unwrap_or(usize::MAX);
        // A voice freed within another event's transient window is that
        // event's, judged there. One freed as the next note starts would
        // hear that note's onset as its transient.
        if !after && (e <= prev + 4 || next <= e + 4) {
            continue;
        }
        for k in 0..DAC_PAIRS {
            if let Some(r) = tape.click(k, e, (prev, next), after) {
                clicks.push((label, k, r));
            }
        }
    }
    let tail_at = t.b_off();
    let fifth = BPS / 5;
    let bus_rms = |a: usize, b: usize| {
        let n = tape.bus.len();
        super::rms(&tape.bus[(a * BLOCK_SIZE).min(n)..(b * BLOCK_SIZE).min(n)])
    };
    let last = tape.blocks();
    Run {
        finite: tape.finite(),
        peak: pairs(&|k| tape.peak(k)),
        pre_peak: tape.pre_peak,
        held: [
            pairs(&|k| tape.rms(k, 8, t.a_off())),
            pairs(&|k| tape.rms(k, t.b_on() + 8, t.b_off())),
        ],
        dc: pairs(&|k| {
            tape.dc(k, DC_FROM, t.a_off())
                .max(tape.dc(k, t.b_on() + DC_FROM, t.b_off()))
        }),
        steady: pairs(&|k| {
            let third = |a: usize, b: usize| {
                let w = (b - a) / 3;
                let (x, y) = (tape.rms(k, a, a + w), tape.rms(k, b - w, b));
                if x.min(y) > 0.0 {
                    x.max(y) / x.min(y)
                } else {
                    f32::INFINITY
                }
            };
            third(DC_FROM, t.a_off()).max(third(t.b_on() + DC_FROM, t.b_off()))
        }),
        clicks,
        freed: tape.freed(tail_at),
        tail: (
            bus_rms(tail_at, tail_at + fifth),
            bus_rms(last.saturating_sub(fifth), last),
        ),
        bill_max: tape.bill.iter().copied().max().unwrap_or(0),
        over_blocks: tape.bill.iter().filter(|&&b| b > tape.budget).count(),
        over: (tape.bill.iter().enumerate())
            .filter(|&(_, &bill)| bill > tape.budget)
            .map(|(block, &bill)| {
                let busy = tape.busy.get(block).copied().unwrap_or(0);
                (block, bill - tape.budget, busy)
            })
            .collect(),
        jumps: (events.iter())
            .filter(|(_, label)| label.starts_with("jump"))
            .map(|&(block, _)| block)
            .collect(),
        budget: tape.budget,
        refused: tape.refused,
        voice_cost: tape.voice_cost,
        most_busy: tape.busy.iter().copied().max().unwrap_or(0),
    }
}
