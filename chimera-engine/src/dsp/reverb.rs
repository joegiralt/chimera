// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The reverb's settings (reverb TYPEs spec § Parameters): one block of
//! semantic slots, read per TYPE. `knobs` maps them to what the engine
//! plays; the engines and the panel's value text share it.

use crate::part_eq::smart::Role;
use core::f32::consts::LOG2_10;

use crate::block::{Block, ParamId};
use crate::dsp::clampf;
use crate::dsp::halfband::RING_HZ;
use crate::dsp::rev::loop_engine::{Spread, TapCount};
use crate::dsp::rev::parts::lg2;
use crate::dsp::rev::sync::{
    DECAY_BEATS, Division, FoldState, GATE_LENGTH, HALL_PRE, REVERSE_LENGTH, ROOM_PRE, Tempo, fold,
    index_of, p_of,
};
use crate::dsp::ring::{self, RingControls, STAGES, size_step, stage_len};

mod rows;
mod specs;

pub use rows::{
    BLOOM, Burst, Diffused, Exp, GATE, HALL, PLATE_ZONE, REVERSE, ROOM, Ranges, TONE_OFF, TimeLaw,
    ToneOff, damp_hz, exp_law, in_plate_zone, lin, plate_pull, ranges,
};
pub use specs::{REVERB_SPECS, WASH_ROLE};

/// A reverb TYPE, in screen order (spec § The TYPE list). Its disk code
/// is `DiskCode`'s, never its place here. Zero bytes are QUAD.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum ReverbType {
    #[default]
    Quad,
    Room,
    Hall,
    Bloom,
    Gate,
    Reverse,
}

impl ReverbType {
    pub const ALL: [ReverbType; 6] = [
        ReverbType::Quad,
        ReverbType::Room,
        ReverbType::Hall,
        ReverbType::Bloom,
        ReverbType::Gate,
        ReverbType::Reverse,
    ];
    pub const NAMES: [&'static str; 6] = ["QUAD", "ROOM", "HALL", "BLOOM", "GATE", "REVERSE"];

    /// Its place on screen.
    pub fn index(self) -> usize {
        self as usize
    }

    /// The TYPE at screen place `v`, clamped; NaN is QUAD.
    pub fn at(v: f32) -> Self {
        Self::ALL[clampf(v, 0.0, 5.0) as usize]
    }
}

/// Which lengths follow the tempo (spec § Tempo sync). Zero bytes are OFF.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum RevSync {
    #[default]
    Off,
    /// PRE-DLY or LENGTH in note values.
    Time,
    /// As TIME, and HALL's and BLOOM's DECAY in beats.
    All,
}

impl RevSync {
    pub const ALL: [RevSync; 3] = [RevSync::Off, RevSync::Time, RevSync::All];
    pub const NAMES: [&'static str; 3] = ["OFF", "TIME", "ALL"];

    pub fn at(v: f32) -> Self {
        Self::ALL[clampf(v, 0.0, 2.0) as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReverbParams {
    pub kind: ReverbType,
    /// How long it lasts: QUAD TIME, DECAY, TAIL, REGEN.
    pub time: f32,
    /// In-loop damping: DAMP.
    pub damping: f32,
    /// How big or long: SIZE, LENGTH, SWELL.
    pub size: f32,
    /// Return level.
    pub mix: f32,
    /// Input brightness (BLOOM: the in-loop damper).
    pub tone: f32,
    /// DIFFUSE, DENSITY.
    pub diffuse: f32,
    /// PRE-DLY.
    pub predelay: f32,
    /// The burst's curve: GATE SHAPE, REVERSE CURVE.
    pub shape: f32,
    /// The random wander's depth (§ SMEAR).
    pub smear: f32,
    /// The wander's speed.
    pub rate: f32,
    pub sync: RevSync,
    /// The return's SMART EQ role (ADR 0296): it yields as a Part of this
    /// role would, and never makes a Part yield. In the struct's padding.
    pub role: Role,
    /// HALL's DENSITY: its taps a side, 3 → 8.
    pub density: f32,
    /// REV › DUCK's AMOUNT (ADR 0295), 0..1: how far the return goes down
    /// under its own input; 0 none.
    pub duck: f32,
    /// REV › DUCK's RELEASE, 0..1 on GLIDE TIME's law (1 ms – 2 s): how
    /// fast it comes back.
    pub duck_release: f32,
}

impl ReverbParams {
    pub const DEFAULT: Self = Self {
        kind: ReverbType::Quad,
        time: 0.5,
        damping: 0.3,
        size: 0.5,
        mix: 1.0,
        tone: 0.3,
        diffuse: 0.4,
        predelay: 0.0,
        shape: 0.2,
        smear: 0.0,
        rate: RATE_DEFAULT,
        sync: RevSync::Off,
        role: WASH_ROLE,
        density: DENSITY_DEFAULT,
        duck: 0.0,
        duck_release: DUCK_RELEASE_DEFAULT,
    };
}

/// RELEASE's default: 96/128 on GLIDE TIME's law, about 300 ms (ADR 0295).
pub const DUCK_RELEASE_DEFAULT: f32 = 96.0 / 128.0;

impl Default for ReverbParams {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// DENSITY where a Sound or a TYPE sets none: a Sound saved before
/// DENSITY loads with this, HALL's starting taps (program 23's, 4.04 a
/// side).
pub const DENSITY_DEFAULT: f32 = 0.207298;

/// RATE where a Sound or a TYPE sets none: 0.95 Hz on every TYPE's
/// 0.1 → 2 Hz law (ADR 0121), where SMEAR's motion reads as a chorus.
pub const RATE_DEFAULT: f32 = 0.75;

/// The slots a TYPE change writes, in `KnobMemory`'s order.
const KNOB_SLOTS: [ParamId; 10] = [
    ReverbParams::TIME,
    ReverbParams::DAMPING,
    ReverbParams::SIZE,
    ReverbParams::TONE,
    ReverbParams::DIFFUSE,
    ReverbParams::PREDELAY,
    ReverbParams::SHAPE,
    ReverbParams::SMEAR,
    ReverbParams::RATE,
    ReverbParams::DENSITY,
];

/// Each TYPE's starting knobs (spec § Each TYPE's knobs), by `KNOB_SLOTS`,
/// in screen order. QUAD writes only TIME, DAMP, SIZE, SMEAR and RATE.
/// ROOM's are MidiVerb II program 5's (Medium Bright .6), HALL's program
/// 23's (Large Bright 1.45, a fit that holds a step off), each exactly the
/// program with SMEAR 0 (ADR 0095), BLOOM's program 45's (Bloom 1), SMEAR
/// 0; GATE's program 35's (Fast Gate 150), REVERSE's program 40's (Reverse
/// 400), SMEAR 0 as the unit's; each fitted on the Rust render.
#[rustfmt::skip]
const START: [[f32; 10]; 6] = [
    [0.5, 0.3, 0.5, 0.3, 0.4, 0.0, 0.2, 0.0, RATE_DEFAULT, DENSITY_DEFAULT],
    [0.718, 0.426, 0.644, 0.0, 0.0, 0.085, 0.634, 0.0, RATE_DEFAULT, DENSITY_DEFAULT],
    [0.300266, 0.626335, 0.921878, 0.012, 0.383327, 0.058513, 0.878866, 0.0, RATE_DEFAULT, DENSITY_DEFAULT],
    [0.948, 0.3, 0.705, 0.578, 0.165, 0.132, 0.2, 0.0, RATE_DEFAULT, DENSITY_DEFAULT],
    [0.633, 1.0, 0.585, 0.383, 0.341, 0.116, 0.742, 0.0, RATE_DEFAULT, DENSITY_DEFAULT],
    [0.0, 0.3, 0.692, 0.136, 0.899, 0.593, 0.601, 0.0, RATE_DEFAULT, DENSITY_DEFAULT],
];

/// Whether `t` writes `KNOB_SLOTS[i]` on a TYPE change.
fn writes(t: ReverbType, i: usize) -> bool {
    t != ReverbType::Quad || matches!(i, 0 | 1 | 2 | 7 | 8)
}

/// Each TYPE's last knobs, in RAM only (spec § A TYPE change loads that
/// TYPE's knobs): a slot is `round(p · 65 534) + 1`, and 0 in a TYPE's
/// first slot marks it not yet visited, so zero bytes are a clear memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KnobMemory {
    slots: [[u16; 10]; 6],
}

const _: () = assert!(core::mem::size_of::<KnobMemory>() == 120);

const KNOB_ONE: f32 = 65_534.0;

impl KnobMemory {
    pub const fn new() -> Self {
        Self {
            slots: [[0; 10]; 6],
        }
    }

    /// Keep `p`'s knobs as its TYPE's.
    pub fn store(&mut self, p: &ReverbParams) {
        let slots = &mut self.slots[p.kind.index()];
        for (s, &id) in slots.iter_mut().zip(&KNOB_SLOTS) {
            *s = (unit(p.get(id)) * KNOB_ONE + 1.5) as u16;
        }
    }

    /// `t`'s knobs as last left; `None` before `t` was left.
    pub fn recall(&self, t: ReverbType) -> Option<[f32; 10]> {
        let s = &self.slots[t.index()];
        (s[0] != 0).then(|| s.map(|v| (v - 1) as f32 / KNOB_ONE))
    }

    /// Forget every TYPE: a project load.
    pub fn clear(&mut self) {
        *self = Self::new();
    }
}

impl Default for KnobMemory {
    fn default() -> Self {
        Self::new()
    }
}

/// `p` in 0..=1; NaN reads 0.
fn unit(p: f32) -> f32 {
    clampf(p, 0.0, 1.0)
}

/// QUAD's ring runs at 24 kHz on the chip: its table's samples, in ms.
const RING_MS: f32 = 1000.0 / RING_HZ;

/// What the engine plays, from the knobs (spec § Each TYPE's knobs):
/// QUAD's laws, or the TYPE's `Ranges` row (HALL's through its plate
/// zone).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EngineKnobs {
    /// SIZE or LENGTH: the loop's round trip, or the burst, ms.
    pub length_ms: f32,
    /// TIME as RT60, s: QUAD's and TAIL's; REVERSE's from REGEN at its
    /// LENGTH (0 without regen).
    pub rt60_s: f32,
    /// The in-loop damper, Hz.
    pub damp_hz: f32,
    /// SMEAR's depth D, ms, as it plays: SMEAR × `smear_full_ms`.
    pub smear_ms: f32,
    /// D at SMEAR 1, ms: the engine scales it by SMEAR's ease.
    pub smear_full_ms: f32,
    pub rate_hz: f32,
    /// TONE: the input one-pole's corner, Hz.
    pub tone_hz: f32,
    /// GATE's TAIL gain scale, `min(1, p/0.05)`: 0 is the fast gate.
    pub tail: f32,
    /// REVERSE's feedback per pass, 0 → 0.8.
    pub regen: f32,
    /// DENSITY as taps, 6 → 12.
    pub taps: f32,
    /// DIFFUSE's diffuser and stage-allpass g; DENSITY's pre-diffuser g.
    pub diffuse_g: f32,
    /// PRE-DLY, ms; REVERSE's ONSET.
    pub predelay_ms: f32,
    /// The burst's curve end to end, dB: GATE falls (≤ 0), REVERSE rises.
    pub shape_db: f32,
    /// HALL's SPREAD: the diffuser's scale.
    pub spread: Spread,
    /// HALL's DENSITY: taps a side.
    pub density: TapCount,
    /// Which burst a BURST engine plays.
    pub burst: Burst,
    /// GATE's diffused share against its dry tap sum, 0..=1 (REVERSE: 1).
    pub wet: f32,
}

/// `p`'s knobs as the engine plays them at `tempo`: its TYPE's row, its
/// synced times in note values (`fold` held across calls), else QUAD's
/// laws as `dsp::ring` runs them (ADR 0028), on the chip's 24 kHz ring.
pub fn knobs(p: &ReverbParams, tempo: Tempo, fold: &mut FoldState) -> EngineKnobs {
    let Some(r) = ranges(p.kind) else {
        return quad_knobs(p);
    };
    let q = plate_pull(p);
    let mut k = row_knobs(r, &q);
    let s = synced(p);
    match s.time {
        Some((id, list)) => {
            let ms = synced_ms(r, id, list, q.get(id), tempo, fold);
            if id == ReverbParams::SIZE {
                k.length_ms = ms;
                if k.regen > 0.0 {
                    k.rt60_s = regen_rt60(ms, k.regen);
                }
            } else {
                k.predelay_ms = ms;
            }
        }
        None => *fold = FoldState::default(),
    }
    if s.beats
        && let TimeLaw::Decay { rt60_s } = r.time
    {
        k.rt60_s = beats_s(rt60_s, q.time, tempo);
    }
    k
}

/// What `p.sync` puts in note values under `p.kind` (spec § Tempo sync):
/// the slot and its divisions, and whether DECAY is in beats. QUAD takes
/// none; ROOM reads ALL as TIME. BLOOM takes HALL's lists.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Synced {
    pub time: Option<(ParamId, &'static [Division])>,
    pub beats: bool,
}

/// Without ORBIT there is no clock to follow (private #367): SYNC plays
/// OFF, whatever is stored, and the panel shows no SYNC.
pub fn synced(p: &ReverbParams) -> Synced {
    use ReverbParams as P;
    let sync = if cfg!(feature = "orbit") {
        p.sync
    } else {
        RevSync::Off
    };
    let time = match p.kind {
        ReverbType::Room => (P::PREDELAY, ROOM_PRE),
        ReverbType::Hall | ReverbType::Bloom => (P::PREDELAY, HALL_PRE),
        ReverbType::Gate => (P::SIZE, GATE_LENGTH),
        ReverbType::Reverse => (P::SIZE, REVERSE_LENGTH),
        ReverbType::Quad => {
            return Synced {
                time: None,
                beats: false,
            };
        }
    };
    Synced {
        time: (sync != RevSync::Off).then_some(time),
        beats: sync == RevSync::All && matches!(p.kind, ReverbType::Hall | ReverbType::Bloom),
    }
}

/// Slot `id`'s ms range on row `r`: LENGTH's or PRE-DLY's.
fn ms_range(r: &Ranges, id: ParamId) -> (f32, f32) {
    if id == ReverbParams::SIZE {
        (r.length_ms.lo, exp_law(r.length_ms, 1.0))
    } else {
        r.predelay_ms
    }
}

/// Slot `id` at `v` as a division at `tempo`, folded into its range.
#[inline(never)]
fn synced_ms(
    r: &Ranges,
    id: ParamId,
    list: &[Division],
    v: f32,
    tempo: Tempo,
    st: &mut FoldState,
) -> f32 {
    let (lo, hi) = ms_range(r, id);
    fold(list[index_of(v, list.len())].ms(tempo), lo, hi, st)
}

/// Slot `id` at `v` unsynced, ms.
fn free_ms(r: &Ranges, id: ParamId, v: f32) -> f32 {
    if id == ReverbParams::SIZE {
        exp_law(r.length_ms, v)
    } else {
        lin(r.predelay_ms, v)
    }
}

/// The stored value whose unsynced ms is `ms`.
fn free_p(r: &Ranges, id: ParamId, ms: f32) -> f32 {
    if id == ReverbParams::SIZE {
        exp_inv(r.length_ms, ms)
    } else {
        let (lo, hi) = r.predelay_ms;
        unit((ms - lo) / (hi - lo))
    }
}

/// `exp_law`'s inverse: the p at which `e` reads `x`.
fn exp_inv(e: Exp, x: f32) -> f32 {
    unit(lg2(x / e.lo) / e.log2_ratio)
}

/// DECAY at `v` in beats at `tempo`, s, clamped to the row's seconds (a
/// decay has no grid to stay on).
fn beats_s(e: Exp, v: f32, tempo: Tempo) -> f32 {
    let b = DECAY_BEATS[index_of(v, DECAY_BEATS.len())] as f32;
    clampf(b * tempo.beat_ms() * 1e-3, e.lo, exp_law(e, 1.0))
}

/// The entry of `n` whose value `at(i)` is nearest `x`; the first on a tie.
fn nearest(n: usize, x: f32, at: impl Fn(usize) -> f32) -> usize {
    (0..n)
        .min_by(|&a, &b| (at(a) - x).abs().total_cmp(&(at(b) - x).abs()))
        .unwrap_or(0)
}

/// −60 dB at 20·log10 `g` a pass of `length_ms`.
fn regen_rt60(length_ms: f32, g: f32) -> f32 {
    length_ms * 1e-3 * -3.0 * LOG2_10 / lg2(g)
}

fn quad_knobs(p: &ReverbParams) -> EngineKnobs {
    let c = p.controls().sanitised();
    let step = size_step(c.size);
    let trip: u32 = (0..STAGES).map(|k| stage_len(step, k) as u32).sum();
    let length_ms = trip as f32 * RING_MS;
    EngineKnobs {
        length_ms,
        rt60_s: ring::rt60(c.time, step, RING_HZ),
        damp_hz: damp_hz(c.damp),
        // `ring::smear_depth`'s law, on the trip already summed.
        smear_ms: unit(p.smear) * ring::SMEAR_SHARE * length_ms,
        smear_full_ms: ring::SMEAR_SHARE * length_ms,
        rate_hz: ring::smear_hz(p.rate),
        ..EngineKnobs::default()
    }
}

/// One row's laws.
fn row_knobs(r: &Ranges, p: &ReverbParams) -> EngineKnobs {
    let length_ms = if r.length_lin {
        lin((r.length_ms.lo, r.length_ms.hi), p.size)
    } else {
        exp_law(r.length_ms, p.size)
    };
    let (rt60_s, tail, regen) = match r.time {
        TimeLaw::Decay { rt60_s } => (exp_law(rt60_s, p.time), 0.0, 0.0),
        TimeLaw::Tail { rt60_s, fade } => (
            exp_law(rt60_s, p.time),
            clampf(unit(p.time) / fade, 0.0, 1.0),
            0.0,
        ),
        TimeLaw::Regen { max } => {
            let g = max * unit(p.time);
            // −60 dB at 20·log10 g a pass.
            let rt = if g > 0.0 {
                regen_rt60(length_ms, g)
            } else {
                0.0
            };
            (rt, 0.0, g)
        }
    };
    // Scaled to the cap, not cut at it: the whole travel means something.
    let smear_full_ms = r.smear_ms.min(r.smear_cap * length_ms);
    EngineKnobs {
        length_ms,
        rt60_s,
        smear_ms: unit(p.smear) * smear_full_ms,
        smear_full_ms,
        rate_hz: exp_law(r.rate_hz, p.rate),
        tone_hz: r.tone_at(p.tone),
        tail,
        regen,
        taps: lin(r.taps, p.diffuse),
        diffuse_g: lin(r.diffuse_g, p.diffuse),
        predelay_ms: lin(r.predelay_ms, p.predelay),
        shape_db: lin(r.shape_db, p.shape),
        spread: Spread::from_unit(p.shape),
        density: TapCount::from_unit(p.density),
        burst: r.burst,
        wet: r.diffused.share(p.diffuse),
        damp_hz: exp_law(r.damp_hz, p.damping),
    }
}

impl ReverbParams {
    /// Off when the mix is below audibility: the return fades out, the ring
    /// runs on (ADR 0061).
    pub fn is_on(&self) -> bool {
        self.mix >= 0.001
    }

    // ParamId(0) was TYPE and ParamId(5) GRIT: retired, never reused
    // (ADR 0009, reverb TYPEs spec § GRIT is retired).
    pub const TIME: ParamId = ParamId(1);
    pub const DAMPING: ParamId = ParamId(2);
    pub const SIZE: ParamId = ParamId(3);
    pub const MIX: ParamId = ParamId(4);
    pub const TYPE: ParamId = ParamId(6);
    pub const TONE: ParamId = ParamId(7);
    pub const DIFFUSE: ParamId = ParamId(8);
    pub const PREDELAY: ParamId = ParamId(9);
    pub const SHAPE: ParamId = ParamId(10);
    pub const SMEAR: ParamId = ParamId(11);
    pub const RATE: ParamId = ParamId(12);
    pub const SYNC: ParamId = ParamId(13);
    pub const DENSITY: ParamId = ParamId(14);
    /// REV › DUCK (ADR 0295).
    pub const DUCK: ParamId = ParamId(15);
    pub const DUCK_RELEASE: ParamId = ParamId(16);
    /// 15 and 16 are REV › DUCK's (ADR 0295).
    pub const ROLE: ParamId = ParamId(17);

    /// What the ring reads.
    pub fn controls(&self) -> RingControls {
        RingControls {
            time: self.time,
            damp: self.damping,
            size: self.size,
        }
    }

    /// TYPE `t` with its knobs: `mem`'s if `t` was left before, else its
    /// starting ones. MIX and SYNC stay: the player's level and clock.
    pub fn with_type(self, t: ReverbType, mem: &KnobMemory) -> Self {
        let knobs = mem.recall(t).unwrap_or(START[t.index()]);
        let mut p = Self { kind: t, ..self };
        for (i, &id) in KNOB_SLOTS.iter().enumerate() {
            if writes(t, i) {
                p.write(id, knobs[i]);
            }
        }
        p
    }

    /// SYNC `s`, its slots converted so the sound stays close (spec §
    /// Toggling SYNC): into note values, the division nearest what plays
    /// at `tempo`; out of them, the value whose ms is the division that
    /// played. ROOM takes ALL as TIME. Decode and CC writes store SYNC
    /// alone.
    pub fn with_sync(self, s: RevSync, tempo: Tempo) -> Self {
        let s = if self.kind == ReverbType::Room && s == RevSync::All {
            RevSync::Time
        } else {
            s
        };
        let mut p = Self { sync: s, ..self };
        let Some(r) = ranges(self.kind) else {
            return p;
        };
        let (from, to) = (synced(&self), synced(&p));
        match (from.time, to.time) {
            (None, Some((id, list))) => {
                let ms = free_ms(r, id, self.get(id));
                let at = |i| synced_ms(r, id, list, p_of(i, list.len()), tempo, &mut FoldState(0));
                p.write(id, p_of(nearest(list.len(), ms, at), list.len()));
            }
            (Some((id, list)), None) => {
                let ms = synced_ms(r, id, list, self.get(id), tempo, &mut FoldState(0));
                p.write(id, free_p(r, id, ms));
            }
            _ => {}
        }
        if let TimeLaw::Decay { rt60_s } = r.time {
            let n = DECAY_BEATS.len();
            match (from.beats, to.beats) {
                (false, true) => {
                    let s = exp_law(rt60_s, self.time);
                    p.time = p_of(nearest(n, s, |i| beats_s(rt60_s, p_of(i, n), tempo)), n);
                }
                (true, false) => p.time = exp_inv(rt60_s, beats_s(rt60_s, self.time, tempo)),
                _ => {}
            }
        }
        p
    }
}
