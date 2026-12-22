// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! TAPE's parameters (spec § 3), block `BlockRef::TapeEngine`: ids frozen
//! once written.

use super::oneshot::{Slice, SliceCode};
use super::read::Shape;
use super::stretch::units::{GrainLen, Length, Spray, StretchEnd};
use crate::block::{DiskCode, ParamId};

mod choices;
mod retired;
mod specs;

pub use choices::{Choice, Direction, Drift, KeyMode, Retrig, StretchType, Tron, Wow};
pub use retired::{RetiredMode, RetiredModel, translate_v1};
pub use specs::{TAPE_ENGINE_SPECS, drag_s};

/// How a note plays its source: the machines (spec § 2 Machines). Each
/// discriminant is its disk code. WALK is LOOP's code 0; ONESHOT (7),
/// PING-PONG (2), REVERSE (1) and TRON (6) are retired and load as WALK
/// (`translate_v1`, ADR 0203).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum TapeModel {
    Walk = 0,
    Transwave = 3,
    Scrub = 4,
    Stretch = 5,
}

impl TapeModel {
    /// Every model, in MODEL's order (`TapeMachine::ALL`).
    pub const ALL: [TapeModel; 4] = [
        TapeModel::Walk,
        TapeModel::Stretch,
        TapeModel::Scrub,
        TapeModel::Transwave,
    ];

    /// The model's place in `ALL`.
    pub fn index(self) -> u8 {
        match self {
            TapeModel::Walk => 0,
            TapeModel::Stretch => 1,
            TapeModel::Scrub => 2,
            TapeModel::Transwave => 3,
        }
    }
}

impl DiskCode for TapeModel {
    fn disk_code(self) -> u8 {
        self as u8
    }

    // WALK keeps LOOP's frozen ident.
    fn disk_ident(self) -> &'static str {
        match self {
            TapeModel::Walk => "LOOP",
            TapeModel::Transwave => "TRANSWAVE",
            TapeModel::Scrub => "SCRUB",
            TapeModel::Stretch => "STRETCH",
        }
    }

    fn from_disk_code(c: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.disk_code() == c)
    }
}

/// MODEL's value: a machine's place in `TapeMachine::ALL`, never its disk
/// code (`TapeModel`'s, ADR 0189).
///
/// ```compile_fail,E0308
/// use chimera_engine::block::DiskCode;
/// use chimera_engine::dsp::tape_engine::{TapeMachine, TapeModel};
/// let _ = TapeMachine::from_index(TapeModel::Transwave.disk_code());
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MachineIndex(pub u8);

/// What MODEL lists (ADR 0203): the machines are verbs. WALK holds what
/// ONE, LOOP, PING and TRON were, as DIRECTION and TRON.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TapeMachine {
    Walk,
    Stretch,
    Scrub,
    Wave,
}

impl TapeMachine {
    /// MODEL's screen order.
    pub const ALL: [TapeMachine; 4] = [
        TapeMachine::Walk,
        TapeMachine::Stretch,
        TapeMachine::Scrub,
        TapeMachine::Wave,
    ];

    pub const fn of(model: TapeModel) -> Self {
        match model {
            TapeModel::Walk => TapeMachine::Walk,
            TapeModel::Scrub => TapeMachine::Scrub,
            TapeModel::Stretch => TapeMachine::Stretch,
            TapeModel::Transwave => TapeMachine::Wave,
        }
    }

    pub const fn model(self) -> TapeModel {
        match self {
            TapeMachine::Walk => TapeModel::Walk,
            TapeMachine::Scrub => TapeModel::Scrub,
            TapeMachine::Stretch => TapeModel::Stretch,
            TapeMachine::Wave => TapeModel::Transwave,
        }
    }

    pub const fn index(self) -> u8 {
        self as u8
    }

    /// By MODEL's value; past the end, the last.
    pub fn from_index(v: MachineIndex) -> Self {
        Self::ALL[usize::from(v.0).min(Self::ALL.len() - 1)]
    }
}

impl Choice for TapeMachine {
    fn from_value(v: f32) -> Option<Self> {
        Self::ALL.get(usize::from(v as u8)).copied()
    }

    fn value(self) -> f32 {
        f32::from(self.index())
    }
}

/// How a note plays, the deck's path: WALK's DIRECTION and TRON split
/// into the paths ONE, LOOP, PING and TRON were, then the other machines.
/// TRON around a loop is LOOP's or PING's path with the tape's run-out
/// (`TapeEngineParams::tron`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    One,
    Loop,
    Ping,
    Tron,
    Scrub,
    Stretch,
    Wave,
}

impl Way {
    pub const ALL: [Way; 7] = [
        Way::One,
        Way::Loop,
        Way::Ping,
        Way::Tron,
        Way::Scrub,
        Way::Stretch,
        Way::Wave,
    ];

    pub const fn of(m: TapeMachine, d: Direction, tron: Tron) -> Way {
        match (m, d, tron) {
            (TapeMachine::Walk, Direction::Forward | Direction::Reverse, Tron::Off) => Way::One,
            (TapeMachine::Walk, Direction::Forward | Direction::Reverse, Tron::On) => Way::Tron,
            (TapeMachine::Walk, Direction::Loop, _) => Way::Loop,
            (TapeMachine::Walk, Direction::Ping, _) => Way::Ping,
            (TapeMachine::Scrub, ..) => Way::Scrub,
            (TapeMachine::Stretch, ..) => Way::Stretch,
            (TapeMachine::Wave, ..) => Way::Wave,
        }
    }

    /// The machine, DIRECTION and TRON that play `self`: ONE and TRON
    /// FORWARD, off WALK LOOP and TRON off (the neutral's).
    pub const fn parts(self) -> (TapeMachine, Direction, Tron) {
        let d = match self {
            Way::One | Way::Tron => Direction::Forward,
            Way::Ping => Direction::Ping,
            _ => Direction::Loop,
        };
        let t = if matches!(self, Way::Tron) {
            Tron::On
        } else {
            Tron::Off
        };
        (self.machine(), d, t)
    }

    pub const fn machine(self) -> TapeMachine {
        match self {
            Way::One | Way::Loop | Way::Ping | Way::Tron => TapeMachine::Walk,
            Way::Scrub => TapeMachine::Scrub,
            Way::Stretch => TapeMachine::Stretch,
            Way::Wave => TapeMachine::Wave,
        }
    }

    /// Order is direction: END before START plays reversed. PING and the
    /// others take the sorted window.
    pub const fn ordered(self) -> bool {
        match self {
            Way::One | Way::Loop | Way::Tron | Way::Stretch => true,
            Way::Ping | Way::Scrub | Way::Wave => false,
        }
    }
}

/// The sources a note takes: its path, and TRON's tape on it (on ONE's
/// path, LOOP's or PING's). Built from the machine, DIRECTION and TRON
/// together, so TRON around a loop is never read as plain LOOP (private
/// #760).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Takes {
    way: Way,
    tron: Tron,
}

impl Takes {
    /// TRANSWAVE's.
    pub const WAVE: Takes = Takes::of(TapeMachine::Wave, Direction::Forward, Tron::Off);

    /// TRON runs on WALK alone.
    pub const fn of(machine: TapeMachine, direction: Direction, tron: Tron) -> Takes {
        let tron = match (machine, tron) {
            (TapeMachine::Walk, Tron::On) => Tron::On,
            (TapeMachine::Walk, Tron::Off)
            | (TapeMachine::Scrub | TapeMachine::Stretch | TapeMachine::Wave, _) => Tron::Off,
        };
        Takes {
            way: Way::of(machine, direction, tron),
            tron,
        }
    }

    pub const fn way(self) -> Way {
        self.way
    }

    /// Plays a source of `shape`: WAVE a wave table alone, TRON no zone set
    /// on any path (per-key zones are the streamed TRON's, spec § 8), the
    /// rest any.
    pub fn plays(self, shape: Shape) -> bool {
        match (self.way, shape) {
            (Way::Wave, _) => shape == Shape::Transwave,
            (_, Shape::ZoneSet) => self.tron == Tron::Off,
            (Way::One | Way::Loop | Way::Ping | Way::Tron | Way::Scrub | Way::Stretch, _) => true,
        }
    }

    /// Some shape it doesn't play (`plays`).
    #[inline(always)]
    pub fn picky(self) -> bool {
        !(self.plays(Shape::Plain) && self.plays(Shape::Transwave) && self.plays(Shape::ZoneSet))
    }
}

/// FADE's last step: note-off is ignored and a ONE note plays to END.
pub const FADE_HOLD: f32 = 1.0;

/// FADE's default in `d`: FORWARD and REVERSE hold (a drum one-shot), the
/// loops release over 32 ms.
pub const fn fade_default(d: Direction) -> f32 {
    if d.once() { FADE_HOLD } else { 0.3 }
}

/// `p` holds: WALK once through, TRON off, FADE at HOLD. Nothing else has
/// the step: TRON's pad always lifts.
pub fn hold(p: &TapeEngineParams) -> bool {
    p.way() == Way::One && p.drag >= FADE_HOLD
}

/// SLICE NOTE: a ONE note plays at ROOT, whatever its key.
pub fn at_root(p: &TapeEngineParams) -> bool {
    p.way() == Way::One && p.slice_in_play().by_note()
}

/// A note on `p` plays at ROOT whatever its key: WALK under SLICE NOTE
/// (`at_root`), or SCRUB at KEY POSITION, where the key places the finger
/// (ADR 0205).
pub fn plays_at_root(p: &TapeEngineParams) -> bool {
    match p.machine {
        TapeMachine::Walk => at_root(p),
        TapeMachine::Scrub => p.key == KeyMode::Position,
        TapeMachine::Stretch | TapeMachine::Wave => false,
    }
}

/// The machines that seek: none streams (slice 1 § 2.7). WALK reads
/// forward unless it plays reversed or bounces.
///
/// ```compile_fail,E0599
/// use chimera_engine::dsp::tape_engine::params::{NeedsRam, Seeks};
/// let _ = NeedsRam::Machine(Seeks::Play);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seeks {
    Scrub,
    Stretch,
    Wave,
}

/// Why a streamed source can't play `p` (slice 1 § 2.3): streams read
/// forward only until slice 5, and the other machines seek.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NeedsRam {
    Ping,
    /// REVERSE, or END before START.
    Reverse,
    Machine(Seeks),
}

/// `p` plays its window backward: REVERSE with END after START, or
/// FORWARD or LOOP with END before it (private #369).
pub fn backward(p: &TapeEngineParams) -> bool {
    (p.direction == Direction::Reverse) != (p.end < p.start)
}

/// `None`: WALK read forward, TRON or not. TRON's note is ONE's path, one
/// head forward to END, so it streams as ONE does (private #698).
pub fn needs_ram(p: &TapeEngineParams) -> Option<NeedsRam> {
    match p.machine {
        TapeMachine::Walk if p.direction == Direction::Ping => Some(NeedsRam::Ping),
        TapeMachine::Walk if backward(p) => Some(NeedsRam::Reverse),
        TapeMachine::Walk => None,
        TapeMachine::Scrub => Some(NeedsRam::Machine(Seeks::Scrub)),
        TapeMachine::Stretch => Some(NeedsRam::Machine(Seeks::Stretch)),
        TapeMachine::Wave => Some(NeedsRam::Machine(Seeks::Wave)),
    }
}

/// A note on `p`'s Part cuts its other notes: WALK once through at
/// RETRIG CUT, TRON off.
pub fn cuts(p: &TapeEngineParams) -> bool {
    p.way() == Way::One && p.retrig == Retrig::Cut
}

/// MODEL's names, by `TapeMachine::index`: each machine's page name, as
/// STRETCH and TRANSWAVE overrun a cell's bar.
pub const MODEL_NAMES: [&str; 4] = ["WALK", "STRCH", "SCRUB", "WAVE"];

/// The machines' names in full, by `TapeMachine::index`: the model page's
/// header.
pub const MACHINE_NAMES: [&str; 4] = ["WALK", "STRETCH", "SCRUB", "WAVE"];

/// DIRECTION's names, by its value: in full where they fit a cell,
/// FORWARD and PING-PONG don't (full-word labels rule).
pub const DIRECTION_NAMES: [&str; 4] = ["FWD", "REVERSE", "LOOP", "PING"];

/// SLICE's names, by its value.
pub const SLICE_NAMES: [&str; 18] = [
    "OFF", "NOTE", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15",
    "16",
];

/// The source is not a param: it is the Sound's `SourceRef` record. START,
/// END, POSITION and SIZE are fractions; the window is `[START, END]` of the
/// source, END kept ≥ START + 2 ms where it plays (`heads::window_end`).
///
/// TRON is WALK's, not a machine (ADR 0203):
/// ```compile_fail,E0599
/// use chimera_engine::dsp::tape_engine::TapeMachine;
/// let _ = TapeMachine::Tron;
/// ```
#[derive(Clone, Copy, PartialEq)]
pub struct TapeEngineParams {
    /// MODEL.
    pub machine: TapeMachine,
    /// WALK's DIRECTION (`MODE` on disk) and TRON: kept off WALK.
    pub direction: Direction,
    pub tron: Tron,
    pub start: f32,
    pub end: f32,
    pub position: f32,
    /// −1 to +1, 0 still.
    pub motion: f32,
    pub tape: f32,
    pub age: f32,
    pub size: f32,
    /// 0 to ½ of the loop.
    pub xfade: f32,
    /// SCRUB's inertia, WALK's and TRON's FADE: `drag_s`.
    pub drag: f32,
    pub kind: StretchType,
    /// The source's root, MIDI cents (6 000 = C4), copied at pick.
    pub root: f32,
    /// The source's period, frames, copied at pick; 0 unpitched.
    pub period: f32,
    /// ONESHOT's SLICE: retired, kept at OFF.
    pub slice: SliceCode,
    pub wow: Wow,
    /// ONE's RETRIG.
    pub retrig: Retrig,
    /// WALK's DRIFT: how far POSITION can step at each note, 0 to the
    /// whole window (`drift::step`).
    pub drift: Drift,
    /// SCRUB's KEY.
    pub key: KeyMode,
    /// STRETCH's LENGTH, GRAIN, SPRAY and END (ids 22–25, ADR 0204), as
    /// the knobs and the codec hold them. The DSP reads them typed
    /// (`length`, `grain`, `spray`, `end_mode`), each held in its range.
    pub stretch: StretchKnobs,
}

/// As the disk has it: MODEL's model and MODE (`neutral_v1.txt` pins it).
impl core::fmt::Debug for TapeEngineParams {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("TapeEngineParams")
            .field("model", &self.model())
            .field("mode", &self.direction)
            .field("start", &self.start)
            .field("end", &self.end)
            .field("position", &self.position)
            .field("motion", &self.motion)
            .field("tape", &self.tape)
            .field("age", &self.age)
            .field("size", &self.size)
            .field("xfade", &self.xfade)
            .field("drag", &self.drag)
            .field("kind", &self.kind)
            .field("root", &self.root)
            .field("period", &self.period)
            .field("slice", &self.slice)
            .field("wow", &self.wow)
            .field("retrig", &self.retrig)
            .field("tron", &self.tron)
            .field("drift", &self.drift)
            .field("key", &self.key)
            // As the array it was: `neutral_v1.txt` pins this text.
            .field("stretch", &{
                let k = self.stretch;
                [k.length, k.grain, k.spray, k.finish]
            })
            .finish()
    }
}

/// Neutral (`Sound::neutral(Tape)`, a format contract): the whole source
/// looped with a folded 10 % crossfade.
impl Default for TapeEngineParams {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl TapeEngineParams {
    /// The default; another engine's Sound reads it (ADR 0413).
    pub const DEFAULT: Self = Self {
        machine: TapeMachine::Walk,
        direction: Direction::Loop,
        tron: Tron::Off,
        start: 0.0,
        end: 1.0,
        position: 0.0,
        motion: 0.0,
        tape: 0.0,
        age: 0.0,
        size: 1.0,
        xfade: 0.1,
        drag: 0.3,
        kind: StretchType::Mono,
        root: 6_000.0,
        period: 0.0,
        slice: SliceCode::OFF,
        wow: Wow::Capstan,
        retrig: Retrig::Stack,
        drift: Drift::OFF,
        key: KeyMode::Position,
        stretch: STRETCH_DEFAULTS,
    };

    pub const fn machine(&self) -> TapeMachine {
        self.machine
    }

    pub fn set_machine(&mut self, m: TapeMachine) {
        self.machine = m;
    }

    pub const fn model(&self) -> TapeModel {
        self.machine.model()
    }

    /// `w`'s machine, DIRECTION and TRON (`Way::parts`).
    pub fn set_way(&mut self, w: Way) {
        (self.machine, self.direction, self.tron) = w.parts();
    }

    /// `self` on `w` (`set_way`).
    pub const fn with_way(self, w: Way) -> Self {
        let (machine, direction, tron) = w.parts();
        Self {
            machine,
            direction,
            tron,
            ..self
        }
    }

    /// The deck's path for this machine, DIRECTION and TRON.
    pub const fn way(&self) -> Way {
        Way::of(self.machine, self.direction, self.tron)
    }

    /// The sources its notes take (`Takes`).
    pub const fn takes(&self) -> Takes {
        Takes::of(self.machine, self.direction, self.tron)
    }

    /// The SLICE a note plays: OFF while SLICE is on hold (ADR 0199, on
    /// `tape-slice`, private #748). No cell sets it, so a value an old file or a
    /// MODEL turn left would be a state the player can't see or change:
    /// every reader asks here, and none hears it. The code stays for the
    /// codec.
    pub const fn slice_in_play(&self) -> Slice {
        Slice::Off
    }

    /// WALK with TRON on: the tape runs out and the pad lifts at key up.
    pub fn tron_on(&self) -> bool {
        self.machine == TapeMachine::Walk && self.tron == Tron::On
    }

    pub const MODEL: ParamId = ParamId(0);
    pub const START: ParamId = ParamId(1);
    pub const END: ParamId = ParamId(2);
    pub const POSITION: ParamId = ParamId(3);
    pub const MOTION: ParamId = ParamId(4);
    pub const TAPE: ParamId = ParamId(5);
    pub const AGE: ParamId = ParamId(6);
    pub const SIZE: ParamId = ParamId(7);
    pub const XFADE: ParamId = ParamId(8);
    pub const DRAG: ParamId = ParamId(9);
    pub const TYPE: ParamId = ParamId(10);
    pub const ROOT: ParamId = ParamId(11);
    pub const PERIOD: ParamId = ParamId(12);
    pub const SLICE: ParamId = ParamId(13);
    pub const WOW: ParamId = ParamId(14);
    pub const MODE: ParamId = ParamId(15);
    pub const RETRIG: ParamId = ParamId(16);
    // 17 and 18 are SLICE's (ADR 0199, on the `tape-slice` branch, private #748).
    pub const TRON: ParamId = ParamId(19);
    pub const DRIFT: ParamId = ParamId(20);
    /// SCRUB's KEY (ADR 0205).
    pub const KEY: ParamId = ParamId(21);
    // STRETCH GRAIN's (ADR 0204).
    pub const LENGTH: ParamId = ParamId(22);
    pub const GRAIN: ParamId = ParamId(23);
    pub const SPRAY: ParamId = ParamId(24);
    pub const FINISH: ParamId = ParamId(25);

    /// STRETCH's LENGTH, 0.25 to 8 s.
    #[inline(always)]
    pub fn length(&self) -> Length {
        Length::of_knob(self.stretch.length)
    }

    /// STRETCH's GRAIN, 30 to 250 ms.
    #[inline(always)]
    pub fn grain(&self) -> GrainLen {
        GrainLen::of_knob(self.stretch.grain)
    }

    /// STRETCH's SPRAY.
    #[inline(always)]
    pub fn spray(&self) -> Spray {
        Spray::of_knob(self.stretch.spray)
    }

    /// STRETCH's END: HOLD or STOP.
    #[inline(always)]
    pub fn end_mode(&self) -> StretchEnd {
        StretchEnd::of_knob(self.stretch.finish)
    }
}

/// STRETCH's four knobs (ids 22–25, ADR 0204) as the knobs and the codec
/// hold them, 0..1 each: a field a knob, not an array indexed by id.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StretchKnobs {
    /// LENGTH (22): 0.25 · 32^x s.
    pub length: f32,
    /// GRAIN (23): 30 · (250/30)^x ms.
    pub grain: f32,
    /// SPRAY (24): its share.
    pub spray: f32,
    /// END (25): HOLD or STOP, a stepped real.
    pub finish: f32,
}

/// LENGTH 2 s, GRAIN 80 ms, SPRAY 40 %, END HOLD: each on the knob's grid.
pub const STRETCH_DEFAULTS: StretchKnobs = StretchKnobs {
    length: 77.0 / 128.0,
    grain: 59.0 / 128.0,
    spray: 51.0 / 128.0,
    finish: 0.0,
};

/// Whether `m` reads `id`: the one table for cells, dimming and the audio
/// test, from the machines' (`machine::MACHINES`). START, END, TAPE, AGE
/// and WOW read on every machine; ROOT and PERIOD have no cell. DIRECTION
/// (MODE) is WALK's cell.
pub fn reads(m: TapeMachine, id: ParamId) -> bool {
    type P = TapeEngineParams;
    match id {
        P::MODEL | P::START | P::END | P::TAPE | P::AGE | P::WOW | P::ROOT | P::PERIOD => true,
        _ => super::machine::cell_of(m, id).is_some(),
    }
}

/// Whether `m` moves `id` by a motion of its own the knobs would only
/// blur: SCRUB's POSITION is its jog, which the UI steps with DRAG's
/// momentum (ADR 0112). The Part's knobs hand it on at once.
pub fn jogs(m: TapeMachine, id: ParamId) -> bool {
    m == TapeMachine::Scrub && id == TapeEngineParams::POSITION
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::block::Block;

    #[test]
    fn drag_runs_10_to_500_ms() {
        assert!((drag_s(0.0) - 0.01).abs() < 1e-7);
        assert!((drag_s(1.0) - 0.5).abs() < 1e-5);
    }

    #[test]
    fn specs_default_to_neutral() {
        let p = TapeEngineParams::default();
        for s in &TAPE_ENGINE_SPECS {
            assert_eq!(p.get(s.id), s.default, "{}", s.label);
        }
    }
}
