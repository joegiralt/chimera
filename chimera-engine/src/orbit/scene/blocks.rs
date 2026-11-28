// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::chords::{Bars, ChordRing, ScaleKind, Segs};
use super::super::clock::Bpm;
use super::super::euclid::{Fill, Steps};
use super::super::mutate::register_note;
use super::super::ring::{NoteMode, Octave, Range, SnapTo};
use super::super::rng::{Pct, Rng};
use super::super::walk::{Pool, Walk};
use super::super::{MAX_POOL, MAX_SEGS};
use super::specs::{CHORD_SPECS, MAX_STEPS, RING_SPECS, TEMPO_SPECS, index_of};
use super::{SceneRing, Target, Touched};
use crate::Velocity;
use crate::block::{Block, DiskCode, ParamId, ParamSpec, apply_code};
use crate::dsp::modulator::pick;
use crate::project::PartId;
use chimera_theory::{Interval, Key, Note, PitchClass, Scale};

/// `n` moved `by` semitones, folded back an octave at a time into 0..=127.
fn fold(n: Note, by: i16) -> Note {
    let mut x = n.get() as i16 + by;
    while x > 127 {
        x -= 12;
    }
    while x < 0 {
        x += 12;
    }
    Note::new(x as u8).unwrap_or(n)
}

impl SceneRing {
    pub const STEPS: ParamId = ParamId(0);
    pub const HITS: ParamId = ParamId(1);
    pub const ROTATE: ParamId = ParamId(2);
    pub const CHANCE: ParamId = ParamId(3);
    pub const MUTATE: ParamId = ParamId(4);
    pub const MUTE: ParamId = ParamId(5);
    pub const GATE: ParamId = ParamId(6);
    pub const VEL: ParamId = ParamId(7);
    pub const ACCENT: ParamId = ParamId(8);
    pub const OCTAVE: ParamId = ParamId(9);
    pub const RANGE: ParamId = ParamId(10);
    pub const SNAP: ParamId = ParamId(11);
    pub const MODE: ParamId = ParamId(12);
    pub const WALK: ParamId = ParamId(13);
    pub const TARGET: ParamId = ParamId(14);

    /// A new STEPS, HITS or ROTATE: the hits re-laid, the player told.
    fn refill(&mut self, fill: Fill) {
        if fill != self.ring.fill() {
            self.ring = self.ring.with_fill(fill);
            self.touched = self.touched.with(Touched::RHYTHM);
        }
    }

    /// The notes changed under the player: it takes them, drift and all.
    fn renoted(&mut self) {
        self.touched = self.touched.with(Touched::NOTES);
    }

    /// What NOTES shows as chips and NOTE edits: the pool's notes, or a
    /// STEP ring's steps.
    pub fn chips(&self) -> usize {
        match self.ring.mode {
            NoteMode::Pool => self.ring.pool.len(),
            NoteMode::Step => self.ring.fill().steps().get() as usize,
        }
    }

    /// Chip `i`'s note.
    pub fn chip(&self, i: usize) -> Note {
        match self.ring.mode {
            NoteMode::Pool => self.ring.pool.get(i),
            NoteMode::Step => self.ring.notes[i % MAX_STEPS],
        }
    }

    /// Chip `i` set to `to`; where it is after, as the pool re-sorts.
    pub fn set_chip(&mut self, i: usize, to: Note) -> usize {
        if self.chip(i) == to {
            return i;
        }
        self.renoted();
        let r = &mut self.ring;
        match r.mode {
            NoteMode::Pool => {
                r.pool = r.pool.with(i, to);
                r.pool.notes().iter().position(|&n| n == to).unwrap_or(i)
            }
            NoteMode::Step => {
                r.notes[i % MAX_STEPS] = to;
                i
            }
        }
    }

    /// CLEAR up: one note, OCTAVE's C; a STEP ring every step at it.
    pub fn clear(&mut self) {
        self.renoted();
        let r = &mut self.ring;
        let c = r.octave.low();
        match r.mode {
            NoteMode::Pool => r.pool = Pool::one(c),
            NoteMode::Step => r.notes = [c; MAX_STEPS],
        }
    }

    /// CLEAR down: a full pool, or every step, of notes of `key` in the
    /// ring's register (`register_note`, as MUTATE draws them).
    pub fn scatter(&mut self, key: &Key, rng: &mut Rng) {
        self.renoted();
        let r = &mut self.ring;
        match r.mode {
            NoteMode::Pool => {
                let pool: [Note; MAX_POOL] = core::array::from_fn(|_| register_note(r, key, rng));
                r.pool = Pool::new(&pool).unwrap_or(r.pool);
            }
            NoteMode::Step => {
                for i in 0..MAX_STEPS {
                    r.notes[i] = register_note(r, key, rng);
                }
            }
        }
    }

    /// Notes played in: a POOL ring's pool, sorted; a STEP ring's hits
    /// in the order played, each rest after a hit at its note (the steps
    /// before the first, the last hit's). OCTAVE becomes the lowest's, the
    /// notes left where they were played.
    pub fn take(&mut self, played: &[Note]) {
        let Some(&low) = played.iter().min() else {
            return;
        };
        self.renoted();
        let r = &mut self.ring;
        r.octave = Octave::of(low);
        match r.mode {
            NoteMode::Pool => r.pool = Pool::new(played).unwrap_or(r.pool),
            NoteMode::Step => {
                let mask = r.hits_mask();
                let at = |k: usize| played[k % played.len()];
                let mut note = at((mask.hits() as usize).saturating_sub(1));
                let steps = mask.steps().get() as usize;
                for (i, n) in r.notes[..steps].iter_mut().enumerate() {
                    if let Some(k) = mask.hit_index(i) {
                        note = at(k);
                    }
                    *n = note;
                }
            }
        }
    }

    /// A new OCTAVE: the stored notes and pool move with it, whole octaves.
    fn transpose(&mut self, to: Octave) {
        let r = &mut self.ring;
        if to == r.octave {
            return;
        }
        let by = 12 * (to.get() as i16 - r.octave.get() as i16);
        r.octave = to;
        for n in &mut r.notes {
            *n = fold(*n, by);
        }
        let len = r.pool.len();
        let mut moved = [r.pool.get(0); MAX_POOL];
        for (m, n) in moved.iter_mut().zip(r.pool.notes()) {
            *m = fold(*n, by);
        }
        r.pool = Pool::new(&moved[..len]).unwrap_or(r.pool);
        self.renoted();
    }
}

/// RANGE, SNAP, MODE and WALK, the ring's enum params: `$m!(Type, field)`
/// for the one `$id` names, `None` for any other. One list for `get`,
/// `write` and the disk code's three.
macro_rules! ring_enum {
    ($id:expr, $m:ident) => {
        match $id {
            SceneRing::RANGE => Some($m!(Range, range)),
            SceneRing::SNAP => Some($m!(SnapTo, snap)),
            SceneRing::MODE => Some($m!(NoteMode, mode)),
            SceneRing::WALK => Some($m!(Walk, walk)),
            _ => None,
        }
    };
}

impl Block for SceneRing {
    fn specs(&self) -> &'static [ParamSpec] {
        &RING_SPECS
    }

    #[inline(never)]
    fn get(&self, id: ParamId) -> f32 {
        let r = &self.ring;
        macro_rules! at {
            ($t:ident, $f:ident) => {
                index_of(&$t::ALL, &r.$f)
            };
        }
        if let Some(v) = ring_enum!(id, at) {
            return v;
        }
        let f = r.fill();
        match id {
            Self::STEPS => (f.steps().get() - 1) as f32,
            Self::HITS => f.hits() as f32,
            Self::ROTATE => f.rotate() as f32,
            Self::CHANCE => r.chance.get() as f32,
            Self::MUTATE => r.mutate.get() as f32,
            Self::MUTE => r.mute as u8 as f32,
            Self::GATE => r.gate.get() as f32,
            Self::VEL => r.velocity.get() as f32,
            Self::ACCENT => r.accent() as f32,
            Self::OCTAVE => r.octave.get() as f32,
            Self::TARGET => self.target.part().index() as f32,
            _ => 0.0,
        }
    }

    #[inline(never)]
    fn write(&mut self, id: ParamId, v: f32) {
        let r = &mut self.ring;
        macro_rules! put {
            ($t:ident, $f:ident) => {
                r.$f = pick(&$t::ALL, v)
            };
        }
        if ring_enum!(id, put).is_some() {
            return;
        }
        let i = v as u8;
        let f = self.ring.fill();
        let r = &mut self.ring;
        match id {
            Self::STEPS => {
                self.refill(f.with_steps(Steps::new(i.saturating_add(1)).unwrap_or(Steps::MAX)))
            }
            Self::HITS => {
                if let Some(fill) = Fill::new(f.steps(), i.min(f.steps().get()), f.rotate()) {
                    self.refill(fill);
                }
            }
            // `Fill::new` takes ROTATE mod STEPS.
            Self::ROTATE => {
                if let Some(fill) = Fill::new(f.steps(), f.hits(), i) {
                    self.refill(fill);
                }
            }
            Self::CHANCE => r.chance = Pct::clamped(i),
            Self::MUTATE => r.mutate = Pct::clamped(i),
            Self::MUTE => r.mute = i != 0,
            Self::GATE => r.gate = Pct::clamped(i),
            Self::VEL => r.velocity = Velocity::new(i.clamp(1, 127)).unwrap_or(Velocity::MAX),
            Self::ACCENT => *r = r.with_accent(i.min(super::MAX_STEPS)),
            Self::OCTAVE => {
                if let Some(o) = Octave::new(i.min(8)) {
                    self.transpose(o);
                }
            }
            Self::TARGET => self.target = Target::Part(pick(&PartId::ALL, v)),
            _ => {}
        }
    }

    /// ROTATE wraps both ways at the ring's STEPS; the rest step and clamp
    /// as their specs say.
    fn nudge(&mut self, id: ParamId, delta: i8) {
        let Some(s) = self.spec(id) else { return };
        if id == Self::ROTATE {
            let f = self.ring.fill();
            let to = (f.rotate() as i16 + delta as i16).rem_euclid(f.steps().get() as i16);
            self.write(id, to as f32);
        } else {
            self.write(id, s.nudged(self.get(id), delta));
        }
    }

    fn enum_code(&self, id: ParamId) -> Option<u8> {
        let r = &self.ring;
        macro_rules! code {
            ($t:ident, $f:ident) => {
                r.$f.disk_code()
            };
        }
        ring_enum!(id, code)
    }

    fn enum_ident(&self, id: ParamId) -> Option<&'static str> {
        let r = &self.ring;
        macro_rules! ident {
            ($t:ident, $f:ident) => {
                r.$f.disk_ident()
            };
        }
        ring_enum!(id, ident)
    }

    fn set_enum_code(&mut self, id: ParamId, code: u8) -> bool {
        let r = &mut self.ring;
        macro_rules! set {
            ($t:ident, $f:ident) => {
                apply_code($t::from_disk_code(code), |x| r.$f = x)
            };
        }
        ring_enum!(id, set).unwrap_or(false)
    }
}

impl ChordRing {
    pub const KEY: ParamId = ParamId(0);
    pub const SCALE: ParamId = ParamId(1);
    pub const BARS: ParamId = ParamId(2);
    pub const SEGS: ParamId = ParamId(3);
}

impl Block for ChordRing {
    fn specs(&self) -> &'static [ParamSpec] {
        &CHORD_SPECS
    }

    #[inline(never)]
    fn get(&self, id: ParamId) -> f32 {
        match id {
            Self::KEY => index_of(&PitchClass::ALL, &self.tonic),
            Self::SCALE => index_of(&ScaleKind::ALL, &self.scale),
            Self::BARS => (self.bars.get() - 1) as f32,
            Self::SEGS => (self.segs.get() - 1) as f32,
            _ => 0.0,
        }
    }

    #[inline(never)]
    fn write(&mut self, id: ParamId, v: f32) {
        let n = (v as u8).saturating_add(1);
        match id {
            Self::KEY => self.tonic = pick(&PitchClass::ALL, v),
            Self::SCALE => {
                let to = pick(&ScaleKind::ALL, v);
                // A fresh CUSTOM set starts as the scale picked before it;
                // a set no named scale is, the user's own, stays.
                if to == ScaleKind::Custom
                    && self.scale != ScaleKind::Custom
                    && Scale::ALL.contains(&self.custom)
                {
                    self.custom = self.scale.scale(self.custom);
                }
                self.scale = to;
            }
            Self::BARS => self.bars = Bars::new(n.min(Bars::MAX)).unwrap_or(Bars::ONE),
            Self::SEGS => self.segs = Segs::new(n.min(MAX_SEGS as u8)).unwrap_or(Segs::ONE),
            _ => {}
        }
    }

    fn enum_code(&self, id: ParamId) -> Option<u8> {
        match id {
            Self::KEY => Some(self.tonic.disk_code()),
            Self::SCALE => Some(self.scale.disk_code()),
            _ => None,
        }
    }

    fn enum_ident(&self, id: ParamId) -> Option<&'static str> {
        match id {
            Self::KEY => Some(self.tonic.disk_ident()),
            Self::SCALE => Some(self.scale.disk_ident()),
            _ => None,
        }
    }

    fn set_enum_code(&mut self, id: ParamId, code: u8) -> bool {
        match id {
            Self::KEY => apply_code(PitchClass::from_disk_code(code), |p| self.tonic = p),
            Self::SCALE => apply_code(ScaleKind::from_disk_code(code), |k| self.scale = k),
            _ => false,
        }
    }
}

impl Bpm {
    pub const BPM: ParamId = ParamId(0);
}

/// The song's tempo as a block (`BlockRef::Tempo`).
impl Block for Bpm {
    fn specs(&self) -> &'static [ParamSpec] {
        &TEMPO_SPECS
    }

    #[inline(never)]
    fn get(&self, id: ParamId) -> f32 {
        match id {
            Self::BPM => Bpm::get(*self) as f32,
            _ => 0.0,
        }
    }

    #[inline(never)]
    fn write(&mut self, id: ParamId, v: f32) {
        if id == Self::BPM {
            *self = Bpm::clamped(v as u16);
        }
    }
}

/// The CUSTOM set as an `OrbitScale` record: scene, then the set as `u16`
/// LE, bit n the note n semitones above the root.
pub fn encode_scale(scene: u8, s: Scale) -> [u8; 3] {
    let bits = (0..12).fold(0u16, |m, i| m | (s.contains(Interval::ALL[i]) as u16) << i);
    let [lo, hi] = bits.to_le_bytes();
    [scene, lo, hi]
}

/// An `OrbitScale` payload: the root is set whatever the file says, and
/// bits past the 12 are dropped.
pub fn decode_scale(p: &[u8]) -> Option<(u8, Scale)> {
    let &[scene, lo, hi] = p else { return None };
    let bits = u16::from_le_bytes([lo, hi]);
    let mut set = [Interval::UNISON; 12];
    let mut n = 0;
    for (i, &iv) in Interval::ALL.iter().enumerate() {
        if bits >> i & 1 == 1 {
            set[n] = iv;
            n += 1;
        }
    }
    Some((scene, Scale::custom(&set[..n])))
}
