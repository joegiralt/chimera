// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::P;
use crate::import::tape::convert::Pitch;
use chimera_core::block::{Block, ParamId};
use chimera_core::dsp::tape_engine::read::SourceView;
use chimera_core::dsp::tape_engine::stretch::HALF_SPEED;
use chimera_core::dsp::tape_engine::{
    Direction, FADE_HOLD, StretchType, TapeDeck, TapeMachine, TapeModel, Tron, Wow,
};
use chimera_hal::{BLOCK_SIZE, SAMPLE_RATE};
use std::mem::MaybeUninit;

/// Breakpoints `(seconds, param, value)`: each param linear between its
/// own, in time order, and held before the first and after the last. A
/// param the script never names stays neutral. It ends at its last
/// breakpoint. Then the seconds a fresh note-on comes, past the first (a
/// take: the head back at START, MODEL and TYPE latched again), and each
/// note's semitones over the render's, the first's first (none: 0).
pub struct Script(
    pub &'static [(f32, ParamId, f32)],
    pub &'static [f32],
    pub &'static [u8],
);

impl Script {
    pub fn secs(&self) -> f32 {
        self.0.iter().fold(0.0, |a, k| a.max(k.0))
    }

    fn at(&self, id: ParamId, t: f32) -> Option<f32> {
        let mut prev: Option<(f32, f32)> = None;
        for &(tk, _, v) in self.0.iter().filter(|k| k.1 == id) {
            if t < tk {
                return Some(match prev {
                    None => v,
                    Some((t0, v0)) => v0 + (v - v0) * (t - t0) / (tk - t0),
                });
            }
            prev = Some((tk, v));
        }
        prev.map(|(_, v)| v)
    }

    /// Every scripted param at `t`.
    pub fn apply(&self, p: &mut P, t: f32) {
        for &(_, id, _) in self.0 {
            if let Some(v) = self.at(id, t) {
                p.write(id, v);
            }
        }
    }
}

/// 2 s held at neutral; POSITION, then MOTION, then SIZE each swept
/// 0 → 1 → 0 over 3 s (SIZE glides from neutral 1 to 0 in the 250 ms
/// before its sweep, and back after); then TAPE and AGE glide to 0.5 and
/// hold 3 s.
static SWEEP: [(f32, ParamId, f32); 16] = [
    (2.0, P::POSITION, 0.0),
    (3.5, P::POSITION, 1.0),
    (5.0, P::POSITION, 0.0),
    (5.0, P::MOTION, 0.0),
    (6.5, P::MOTION, 1.0),
    (8.0, P::MOTION, 0.0),
    (7.75, P::SIZE, 1.0),
    (8.0, P::SIZE, 0.0),
    (9.5, P::SIZE, 1.0),
    (11.0, P::SIZE, 0.0),
    (11.25, P::SIZE, 1.0),
    (11.25, P::TAPE, 0.0),
    (11.5, P::TAPE, 0.5),
    (14.5, P::TAPE, 0.5),
    (11.25, P::AGE, 0.0),
    (11.5, P::AGE, 0.5),
];

/// What the page says the script does.
pub const SWEEP_LEGEND: &str = "0–2 s neutral · 2–5 s POSITION 0→1→0 · 5–8 s MOTION 0→1→0 · \
    8–11 s SIZE 0→1→0 · 11.5–14.5 s TAPE and AGE at 0.5";

/// SCRUB's: 2 s at neutral, where the tape stands still and is silent;
/// then the loop takes 0.3 of the window and runs at the note's speed
/// (MOTION 0.5) over 250 ms, as POSITION drags the finger 0 → 1 → 0; MOTION
/// runs 0.5 → −1 → 0.5, through a stop into reverse; SIZE and TAPE and AGE
/// as `SWEEP`'s.
static SCRUB_SWEEP: [(f32, ParamId, f32); 20] = [
    (2.0, P::POSITION, 0.0),
    (3.5, P::POSITION, 1.0),
    (5.0, P::POSITION, 0.0),
    (2.0, P::MOTION, 0.0),
    (2.25, P::MOTION, 0.5),
    (5.0, P::MOTION, 0.5),
    (6.5, P::MOTION, -1.0),
    (8.0, P::MOTION, 0.5),
    (2.0, P::SIZE, 1.0),
    (2.25, P::SIZE, 0.3),
    (7.75, P::SIZE, 0.3),
    (8.0, P::SIZE, 0.0),
    (9.5, P::SIZE, 1.0),
    (11.0, P::SIZE, 0.0),
    (11.25, P::SIZE, 0.3),
    (11.25, P::TAPE, 0.0),
    (11.5, P::TAPE, 0.5),
    (14.5, P::TAPE, 0.5),
    (11.25, P::AGE, 0.0),
    (11.5, P::AGE, 0.5),
];

/// What the page says SCRUB's script does.
pub const SCRUB_LEGEND: &str = "0–2 s neutral (the tape stands still: silent) · 2–2.25 s to \
    SIZE 0.3, MOTION 0.5 (the note's speed) · 2–5 s POSITION (the finger) 0→1→0 · 5–8 s \
    MOTION 0.5→−1→0.5 · 8–11 s SIZE 0→1→0 · 11.5–14.5 s TAPE and AGE at 0.5";

/// TRANSWAVE's: 2 s on frame 0; POSITION scans the table 0 → 1 → 0;
/// then at POSITION ½ MOTION runs the scan up to 0.5 (4 Hz) and back, the
/// triangle half the table either way (SIZE ½); SIZE then widens it 0 → 1
/// → 0 under MOTION 0.25 (2 Hz); TAPE and AGE as `SWEEP`'s.
static WAVE_SWEEP: [(f32, ParamId, f32); 21] = [
    (2.0, P::POSITION, 0.0),
    (3.5, P::POSITION, 1.0),
    (4.75, P::POSITION, 0.5),
    (5.0, P::MOTION, 0.0),
    (6.5, P::MOTION, 0.5),
    (7.75, P::MOTION, 0.25),
    (4.75, P::SIZE, 1.0),
    (5.0, P::SIZE, 0.5),
    (7.75, P::SIZE, 0.5),
    (8.0, P::SIZE, 0.0),
    (9.5, P::SIZE, 1.0),
    (11.0, P::SIZE, 0.0),
    (11.0, P::MOTION, 0.25),
    (11.25, P::MOTION, 0.0),
    (11.25, P::SIZE, 1.0),
    (11.25, P::POSITION, 0.5),
    (11.25, P::TAPE, 0.0),
    (11.5, P::TAPE, 0.5),
    (14.5, P::TAPE, 0.5),
    (11.25, P::AGE, 0.0),
    (11.5, P::AGE, 0.5),
];

/// STRETCH's SIZE for a D-TIME of 60 ms: `log(6) / log(25)`.
const D_TIME_60: f32 = 0.556_641;

/// STRETCH's: 2 s frozen at START (MOTION 0) at D-TIME 250 ms; then the
/// same passage from START, a fresh take each, at 0.5×, 1× and 2× its time
/// (MOTION `HALF_SPEED`, 0.5, 1), pitch fixed, D-TIME 60 ms; then at 0.5× again at
/// D-TIME 10 ms (metallic) and 250 ms (tremolo).
static STRETCH_SWEEP: [(f32, ParamId, f32); 12] = [
    (1.99, P::MOTION, 0.0),
    (2.0, P::MOTION, HALF_SPEED),
    (4.99, P::MOTION, HALF_SPEED),
    (5.0, P::MOTION, 0.5),
    (7.99, P::MOTION, 0.5),
    (8.0, P::MOTION, 1.0),
    (10.99, P::MOTION, 1.0),
    (11.0, P::MOTION, HALF_SPEED),
    (14.5, P::MOTION, HALF_SPEED),
    (1.99, P::SIZE, 1.0),
    (2.0, P::SIZE, D_TIME_60),
    (10.99, P::SIZE, D_TIME_60),
];

/// STRETCH's SIZE after 11 s: D-TIME 10 ms, then 250 ms from 12.75 s.
static STRETCH_SIZE_TAIL: [(f32, ParamId, f32); 4] = [
    (11.0, P::SIZE, 0.0),
    (12.74, P::SIZE, 0.0),
    (12.75, P::SIZE, 1.0),
    (14.5, P::SIZE, 1.0),
];

/// STRETCH's takes.
static STRETCH_TAKES: [f32; 5] = [2.0, 5.0, 8.0, 11.0, 12.75];

/// STRETCH's breakpoints, whole.
static STRETCH_KEYS: [(f32, ParamId, f32); 16] = {
    let mut k = [(0.0, P::SIZE, 0.0); 16];
    let mut i = 0;
    while i < 12 {
        k[i] = STRETCH_SWEEP[i];
        i += 1;
    }
    while i < 16 {
        k[i] = STRETCH_SIZE_TAIL[i - 12];
        i += 1;
    }
    k
};

/// What the page says STRETCH's script does.
pub const STRETCH_LEGEND: &str = "Each take from START, pitch fixed · 0–2 s frozen (MOTION 0), \
    D-TIME 250 ms · 2–5 s 0.5× time · 5–8 s 1× · 8–11 s 2× (D-TIME 60 ms) · 11–12.75 s 0.5× \
    at D-TIME 10 ms (metallic) · 12.75–14.5 s 0.5× at 250 ms (tremolo)";

/// What the page says TRANSWAVE's script does.
pub const WAVE_LEGEND: &str = "16 frames cut from the source · 0–2 s frame 0 · 2–4.75 s \
    POSITION scans 0→1→½ · 5–7.75 s MOTION 0→0.5→0.25 (a 4 Hz scan, SIZE ½) · 8–11 s SIZE \
    0→1→0 at 2 Hz · 11.5–14.5 s TAPE and AGE at 0.5";

/// The macro script `model` is heard under, and what the page says of it.
pub fn script(model: TapeModel) -> Script {
    match model {
        TapeModel::Scrub => Script(&SCRUB_SWEEP, &[], &[]),
        TapeModel::Transwave => Script(&WAVE_SWEEP, &[], &[]),
        TapeModel::Stretch => Script(&STRETCH_KEYS, &STRETCH_TAKES, &[]),
        TapeModel::Walk => Script(&SWEEP, &[], &[]),
    }
}

pub fn legend(model: TapeModel) -> &'static str {
    match model {
        TapeModel::Scrub => SCRUB_LEGEND,
        TapeModel::Transwave => WAVE_LEGEND,
        TapeModel::Stretch => STRETCH_LEGEND,
        TapeModel::Walk => SWEEP_LEGEND,
    }
}

/// ONESHOT's: the whole window once; then a take every 0.5 s, SLICE's knob
/// stepping slices 1 → 16 (the note fixed); from 10 s the whole window
/// with END before START, a take a second, TAPE and AGE at 0.5 from 11.5 s.
static ONESHOT_KEYS: [(f32, ParamId, f32); 15] = [
    (2.0, P::SLICE, 0.0),
    (2.25, P::SLICE, 2.0),
    (9.75, P::SLICE, 17.0),
    (9.99, P::SLICE, 17.0),
    (10.0, P::SLICE, 0.0),
    (9.99, P::START, 0.0),
    (10.0, P::START, 1.0),
    (9.99, P::END, 1.0),
    (10.0, P::END, 0.0),
    (11.25, P::TAPE, 0.0),
    (11.5, P::TAPE, 0.5),
    (14.5, P::TAPE, 0.5),
    (11.25, P::AGE, 0.0),
    (11.5, P::AGE, 0.5),
    (14.5, P::AGE, 0.5),
];

static ONESHOT_TAKES: [f32; 20] = [
    2.5, 3.0, 3.5, 4.0, 4.5, 5.0, 5.5, 6.0, 6.5, 7.0, 7.5, 8.0, 8.5, 9.0, 9.5, 10.0, 11.0, 12.0,
    13.0, 14.0,
];

/// ONESHOT at SLICE NOTE: 16 notes from C4, 0.5 s apart, each its slice
/// at ROOT's pitch.
static ONESHOT_NOTE_KEYS: [(f32, ParamId, f32); 1] = [(8.0, P::TAPE, 0.0)];
static ONESHOT_NOTE_TAKES: [f32; 15] = [
    0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 3.5, 4.0, 4.5, 5.0, 5.5, 6.0, 6.5, 7.0, 7.5,
];
static ONESHOT_NOTE_NOTES: [u8; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];

/// TRON's: held 10 s at ROOT, then 10 s an octave up; LENGTH 8 s, so the
/// tape runs out (or END comes) before each key's 10 s.
static TRON_KEYS: [(f32, ParamId, f32); 1] = [(20.0, P::TAPE, 0.0)];

/// How a machine is heard besides its plain script (spec § 2 Machines):
/// END before START, WOW WARBLE, WALK's other MODEs (LOOP is Plain),
/// SLICE NOTE.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Plain,
    Reversed,
    Warble,
    One,
    Ping,
    SliceNote,
    /// WALK FORWARD with TRON on (ADR 0203).
    Tron,
}

impl Way {
    /// The ways `m` is rendered.
    pub fn of(m: TapeModel) -> &'static [Way] {
        match m {
            TapeModel::Walk => &[
                Way::Plain,
                Way::Reversed,
                Way::Warble,
                Way::One,
                Way::SliceNote,
                Way::Ping,
                Way::Tron,
            ],
            TapeModel::Stretch => &[Way::Plain, Way::Reversed],
            _ => &[Way::Plain],
        }
    }

    /// Added to a row's slug and title.
    pub fn slug(self) -> &'static str {
        match self {
            Way::Plain => "",
            Way::Reversed => "-rev",
            Way::Warble => "-warble",
            Way::One => "-one",
            Way::Ping => "-ping",
            Way::SliceNote => "-note",
            Way::Tron => "-tron",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Way::Plain => "",
            Way::Reversed => " · END before START",
            Way::Warble => " · WOW WARBLE, TAPE 0.5 from 11.5 s",
            Way::One => " · FORWARD, FADE HOLD",
            Way::Ping => " · PING-PONG",
            Way::SliceNote => " · FORWARD, SLICE NOTE, 16 notes from C4",
            Way::Tron => " · FORWARD, TRON ON",
        }
    }

    /// `model`'s params before the script: END before START swaps the
    /// window (REVERSE's renders, private #369), WARBLE in place of the capstan,
    /// SLICE NOTE.
    pub fn base(self, model: TapeModel, kind: StretchType) -> P {
        let p = P {
            machine: TapeMachine::of(model),
            kind,
            ..P::default()
        };
        match self {
            Way::Plain => p,
            Way::Reversed => P {
                start: 1.0,
                end: 0.0,
                ..p
            },
            Way::Warble => P {
                wow: Wow::Warble,
                ..p
            },
            Way::One => P {
                direction: Direction::Forward,
                drag: FADE_HOLD,
                ..p
            },
            Way::Ping => P {
                direction: Direction::Ping,
                ..p
            },
            Way::Tron => P {
                direction: Direction::Forward,
                tron: Tron::On,
                drag: 0.3,
                ..p
            },
            Way::SliceNote => P {
                direction: Direction::Forward,
                drag: FADE_HOLD,
                slice: chimera_core::dsp::tape_engine::SliceCode::NOTE,
                ..p
            },
        }
    }

    pub fn script(self, model: TapeModel) -> Script {
        match self {
            Way::One => Script(&ONESHOT_KEYS, &ONESHOT_TAKES, &[]),
            Way::SliceNote => Script(&ONESHOT_NOTE_KEYS, &ONESHOT_NOTE_TAKES, &ONESHOT_NOTE_NOTES),
            Way::Tron => Script(&TRON_KEYS, &[10.0], &[0, 12]),
            _ => script(model),
        }
    }

    /// The note it plays on: SLICE NOTE's start at C4, slice 1.
    pub fn note(self, root: u8) -> u8 {
        if self == Way::SliceNote { 60 } else { root }
    }
}

/// `held` played by `model` (TYPE `kind`) on `note` under `s`, from a
/// fresh engine: the engine's own output, 48 kHz. Before each take the
/// output fades out over `RELEASE` samples, as a VCA letting go would, and
/// the take is a fresh note on the idle voice (`hold`, then `note_on`).
/// Panics on a `held` with no source in it.
pub fn render(base: P, held: &[u8], pitch: Pitch, note: u8, s: &Script) -> Vec<f32> {
    let v = SourceView::new(held).expect("a held source");
    let mut p = base;
    let key = |k: usize| {
        note.saturating_add(s.2.get(k).copied().unwrap_or(0))
            .min(127)
    };
    if let Pitch::Pitched { period, root_cents } = pitch {
        (p.root, p.period) = (f32::from(root_cents), period);
    }
    s.apply(&mut p, 0.0);
    let mut slot = MaybeUninit::uninit();
    let e = TapeDeck::init_in_place(&mut slot);
    e.hold();
    e.note_on(key(0), &p, &v, SAMPLE_RATE);
    let mut take = 0;
    let blocks = (s.secs() * SAMPLE_RATE as f32) as usize / BLOCK_SIZE;
    let mut out = Vec::with_capacity(blocks * BLOCK_SIZE);
    let mut blk = [0.0; BLOCK_SIZE];
    let at = |b: usize| (b * BLOCK_SIZE) as f32 / SAMPLE_RATE as f32;
    for b in 0..blocks {
        s.apply(&mut p, at(b));
        if b > 0 && s.1.iter().any(|&t| at(b - 1) < t && t <= at(b)) {
            let n0 = out.len();
            for (i, y) in out[n0.saturating_sub(RELEASE)..].iter_mut().enumerate() {
                *y *= 1.0 - (i + 1) as f32 / RELEASE as f32;
            }
            e.hold();
            take += 1;
            e.note_on(key(take), &p, &v, SAMPLE_RATE);
        }
        e.render(&mut blk, &p, &v, SAMPLE_RATE);
        out.extend_from_slice(&blk);
    }
    out
}

/// A take's release: 10 ms.
const RELEASE: usize = 480;

/// The samples `render` starts a fresh note at under `s`: 0, and each
/// take's block.
pub fn take_starts(s: &Script) -> Vec<usize> {
    let at = |b: usize| (b * BLOCK_SIZE) as f32 / SAMPLE_RATE as f32;
    let blocks = (s.secs() * SAMPLE_RATE as f32) as usize / BLOCK_SIZE;
    let mut v = vec![0];
    v.extend(
        (1..blocks)
            .filter(|&b| s.1.iter().any(|&t| at(b - 1) < t && t <= at(b)))
            .map(|b| b * BLOCK_SIZE),
    );
    v
}
