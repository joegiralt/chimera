// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! A Part's knobs (ADR 0112, after 0107 and 0111): every Sound parameter
//! whose spec declares `Smoothing::Knobs` glides here, once a block, toward
//! its stored value before the Part's voices read it: a one-pole of the
//! param's τ on its 0..1 place (`ParamSpec::normalize`), so linear in its
//! `Scale` (CUTOFF in octaves). The FREQ and Q
//! columns' route amounts glide here too (ENV AMT, KEYBD, FM1–3, QM). A
//! voice adds its routes' offsets after, so an envelope, an LFO or a tap
//! keeps its snap.
//!
//! What changed reaches the audio as a `KnobDelta` (ADR 0115, 0116): the
//! UI side (`KnobPublisher`) diffs each Part's knobs at a publish and
//! sends each change as a move, from and to; the audio stores the target
//! and glides, and never reads the Sound for a knob. An FX, mix or ORBIT
//! edit sends none; a knob turn, one; a new Sound none (it lands).

use chimera_hal::BLOCK_SIZE;
use core::f32::consts::LOG2_E;

use crate::addr::{BlockRef, Blocks, ParamAddr};
use crate::block::{GlideMs, ParamSpec};
use crate::dsp::algo::engine::AlgoLive;
use crate::dsp::algo::math::exp2;
use crate::hw::Cost;
use crate::modulation::{FixedCol, MAX_MOD_SOURCES, ModState, SourceBits};
use crate::params::ParamSnapshot;
use crate::tracked::{Stamp, Tracked};

mod delta;

pub use delta::{KnobPublisher, KnobSet};

/// A param the knobs glide: where it is, its spec and its τ, and its read
/// plan: where its value lies in a `ParamSnapshot`, as what, and how it is
/// placed on 0..1, worked out at compile time, so a read on the audio
/// thread is a load and a multiply (no dispatch, no spec walk, no divide).
#[derive(Clone, Copy, Debug)]
pub struct Knob {
    pub addr: ParamAddr,
    pub spec: &'static ParamSpec,
    pub tau: GlideMs,
    /// Its field's offset in `base`'s settings, and its type.
    base: Base,
    at: u16,
    kind: Kind,
    /// Its place is `(v − lo) × k` (`k` = 1 / span); in octaves
    /// (`Kind::Octaves`), its spec's `normalize`.
    lo: f32,
    k: f32,
}

/// Whose bytes a knob's offset is in: the snapshot's, or one engine's
/// settings (ADR 0413), whose neutral another engine's Sound reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Base {
    Snapshot,
    Algo,
    Modal,
    Tape,
    Va,
}

/// How a knob's value is stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    F32,
    /// An `f32` placed in octaves (CUTOFF, the one): its spec's `normalize`.
    Octaves,
    U8,
    I8,
    /// An ALGO operator's FDBK: a byte of tenths, read in steps (`Fdbk`).
    Tenths,
}

impl Knob {
    /// Its 0..1 place in `p`: `spec.normalize(get)`, read straight from
    /// its field.
    #[inline]
    pub fn read(&self, p: &ParamSnapshot) -> f32 {
        self.place(self.value(p))
    }

    /// Its value in `p`, as `get` gives it (FDBK's in its tenths, which
    /// `place` takes): straight from its field.
    #[inline]
    pub fn value(&self, p: &ParamSnapshot) -> f32 {
        let base = match self.base {
            Base::Snapshot => core::ptr::from_ref(p).cast::<u8>(),
            Base::Algo => core::ptr::from_ref(p.algo()).cast::<u8>(),
            Base::Modal => core::ptr::from_ref(p.modal()).cast::<u8>(),
            Base::Tape => core::ptr::from_ref(p.tape()).cast::<u8>(),
            Base::Va => core::ptr::from_ref(p.va()).cast::<u8>(),
        };
        // SAFETY: `at` is `offset_of!` a field of `kind`'s type in
        // `base`'s struct (`plan`), and `base` points at one of that type,
        // so the read is in bounds, aligned for that type (the field's own
        // offset) and of an initialised value.
        unsafe {
            let f = base.add(self.at as usize);
            match self.kind {
                Kind::F32 | Kind::Octaves => f.cast::<f32>().read(),
                Kind::U8 => f32::from(f.read()),
                Kind::I8 => f32::from(f.cast::<i8>().read()),
                // `Fdbk` is its byte (`repr(transparent)`), read as stored:
                // `knobs` places it by its tenths.
                Kind::Tenths => f32::from(f.read()),
            }
        }
    }

    /// Value `v`'s 0..1 place, as `spec.normalize` places it.
    #[inline]
    pub fn place(&self, v: f32) -> f32 {
        if self.kind == Kind::Octaves {
            self.spec.normalize(v)
        } else {
            (v - self.lo) * self.k
        }
    }
}

/// Knob `a`'s field: whose it is, its offset there and its type. A knob
/// param it doesn't know fails to compile (`KNOBS` is built with it), and
/// `the_read_plan_reads_what_get_does` holds each against its block's
/// `get`.
const fn plan(a: ParamAddr) -> (Base, usize, Kind) {
    use crate::dsp::algo::params::{AlgoOpParams, AlgoParams};
    use crate::dsp::lfo::LfoParams;
    use crate::dsp::modal::ModalParams;
    use crate::dsp::tape_engine::TapeEngineParams as T;
    use crate::dsp::va::VaParams as V;
    use crate::dsp::voice_fx::params::VoiceFxParams as X;
    use crate::params::{EnvParams, FilterParams, OutParams, PitchParams};
    use core::mem::{offset_of, size_of};
    type P = ParamSnapshot;
    let id = a.param.0;
    let (base, at, kind) = match a.block {
        BlockRef::Modal => {
            let f = if id == ModalParams::STRUCTURE.0 {
                offset_of!(ModalParams, structure)
            } else if id == ModalParams::BRIGHT.0 {
                offset_of!(ModalParams, bright)
            } else if id == ModalParams::DAMP.0 {
                offset_of!(ModalParams, damp)
            } else if id == ModalParams::POS.0 {
                offset_of!(ModalParams, pos)
            } else if id == ModalParams::FORCE.0 {
                offset_of!(ModalParams, force)
            } else if id == ModalParams::SPEED.0 {
                offset_of!(ModalParams, speed)
            } else {
                panic!("a MODAL knob without a field")
            };
            (Base::Modal, f, Kind::F32)
        }
        BlockRef::Algo if id == AlgoParams::MORPH.0 => {
            (Base::Algo, offset_of!(AlgoParams, morph), Kind::U8)
        }
        BlockRef::Algo if id == AlgoParams::VOWEL.0 => {
            (Base::Algo, offset_of!(AlgoParams, vowel), Kind::U8)
        }
        BlockRef::AlgoOp(op) => {
            let (f, kind) = if id == AlgoOpParams::FINE.0 {
                (offset_of!(AlgoOpParams, fine), Kind::U8)
            } else if id == AlgoOpParams::DETUNE.0 {
                (offset_of!(AlgoOpParams, detune), Kind::I8)
            } else if id == AlgoOpParams::LEVEL.0 {
                (offset_of!(AlgoOpParams, level), Kind::U8)
            } else if id == AlgoOpParams::FEEDBACK.0 {
                (offset_of!(AlgoOpParams, feedback), Kind::Tenths)
            } else if id == AlgoOpParams::VELOCITY.0 {
                (offset_of!(AlgoOpParams, velocity), Kind::U8)
            } else if id == AlgoOpParams::FRMT.0 {
                (offset_of!(AlgoOpParams, frmt), Kind::U8)
            } else if id == AlgoOpParams::BW.0 {
                (offset_of!(AlgoOpParams, bw), Kind::U8)
            } else {
                panic!("an ALGO op knob without a field")
            };
            let op = offset_of!(AlgoParams, ops) + op.index() * size_of::<AlgoOpParams>();
            (Base::Algo, op + f, kind)
        }
        BlockRef::Filter => {
            let f = if id == FilterParams::CUTOFF.0 {
                offset_of!(FilterParams, cutoff)
            } else if id == FilterParams::RESONANCE.0 {
                offset_of!(FilterParams, resonance)
            } else if id == FilterParams::LEVEL.0 {
                offset_of!(FilterParams, level)
            } else if id == FilterParams::STAB.0 {
                offset_of!(FilterParams, stability)
            } else if id == FilterParams::FB.0 {
                offset_of!(FilterParams, fb)
            } else if id == FilterParams::MORPH.0 {
                offset_of!(FilterParams, morph)
            } else {
                panic!("a filter knob without a field")
            };
            (Base::Snapshot, offset_of!(P, filter) + f, Kind::F32)
        }
        BlockRef::VoiceFx => {
            let f = if id == X::P1.0 {
                offset_of!(X, pots)
            } else if id == X::P2.0 {
                offset_of!(X, pots) + size_of::<f32>()
            } else if id == X::P3.0 {
                offset_of!(X, pots) + 2 * size_of::<f32>()
            } else if id == X::MIX.0 {
                offset_of!(X, mix)
            } else {
                panic!("an FX knob without a field")
            };
            (Base::Snapshot, offset_of!(P, fx) + f, Kind::F32)
        }
        BlockRef::Env(s) => {
            let f = if id == EnvParams::SUSTAIN.0 {
                offset_of!(EnvParams, sustain)
            } else if id == EnvParams::SHAPE.0 {
                offset_of!(EnvParams, func.shape)
            } else {
                panic!("an ENV knob without a field")
            };
            let e = offset_of!(P, envelopes) + s.index() * size_of::<EnvParams>();
            (Base::Snapshot, e + f, Kind::F32)
        }
        BlockRef::Lfo(s) => {
            let f = if id == LfoParams::DEPTH.0 {
                offset_of!(LfoParams, depth)
            } else if id == LfoParams::OFFSET.0 {
                offset_of!(LfoParams, offset)
            } else if id == LfoParams::SHAPE_B.0 {
                offset_of!(LfoParams, func.shape)
            } else {
                panic!("an LFO knob without a field")
            };
            let l = offset_of!(P, lfos) + s.index() * size_of::<LfoParams>();
            (Base::Snapshot, l + f, Kind::F32)
        }
        BlockRef::Out => {
            let f = if id == OutParams::VOLUME.0 {
                offset_of!(OutParams, volume)
            } else if id == OutParams::PAN.0 {
                offset_of!(OutParams, pan)
            } else if id == OutParams::VCA.0 {
                offset_of!(OutParams, vca)
            } else if id == OutParams::VCA_VEL.0 {
                offset_of!(OutParams, vca_vel)
            } else if id >= OutParams::LPG.0 && id <= OutParams::STRIKE.0 {
                offset_of!(OutParams, gate) + (id - OutParams::LPG.0) as usize * size_of::<f32>()
            } else {
                panic!("an OUT knob without a field")
            };
            (Base::Snapshot, offset_of!(P, out) + f, Kind::F32)
        }
        BlockRef::Pitch if id == PitchParams::FINE.0 => {
            (Base::Snapshot, offset_of!(P, pitch.fine), Kind::F32)
        }
        BlockRef::TapeEngine => {
            let f = if id == T::POSITION.0 {
                offset_of!(T, position)
            } else if id == T::MOTION.0 {
                offset_of!(T, motion)
            } else if id == T::TAPE.0 {
                offset_of!(T, tape)
            } else if id == T::AGE.0 {
                offset_of!(T, age)
            } else if id == T::SIZE.0 {
                offset_of!(T, size)
            } else {
                panic!("a TAPE knob without a field")
            };
            (Base::Tape, f, Kind::F32)
        }
        BlockRef::Va => {
            let f = if id == V::WAVE1.0 {
                offset_of!(V, wave)
            } else if id == V::WAVE2.0 {
                offset_of!(V, wave) + size_of::<f32>()
            } else if id == V::AMOUNT.0 {
                offset_of!(V, amount)
            } else if id == V::SUB.0 {
                offset_of!(V, sub)
            } else if id == V::STAB.0 {
                offset_of!(V, stability)
            } else if id == V::FINE1.0 {
                offset_of!(V, fine)
            } else if id == V::FINE2.0 {
                offset_of!(V, fine) + size_of::<f32>()
            } else if id == V::SHAPE1.0 {
                offset_of!(V, shape)
            } else if id == V::SHAPE2.0 {
                offset_of!(V, shape) + size_of::<f32>()
            } else if id == V::NOISE.0 {
                offset_of!(V, noise)
            } else {
                panic!("a VA knob without a field")
            };
            (Base::Va, f, Kind::F32)
        }
        _ => panic!("a knob on a block without a read plan"),
    };
    (base, at, kind)
}

/// Every param a Sound declares `Smoothing::Knobs`, in `BlockRef::ALL`'s
/// order: the registry is the list, nothing is wired by hand.
pub static KNOBS: [Knob; KNOB_COUNT] = knobs();
pub const KNOB_COUNT: usize = count();

const fn count() -> usize {
    let (mut n, mut b) = (0, 0);
    while b < BlockRef::ALL.len() {
        let r = BlockRef::ALL[b];
        let specs = r.specs();
        let mut i = 0;
        while r.in_sound() && i < specs.len() {
            if specs[i].motion().knob().is_some() {
                n += 1;
            }
            i += 1;
        }
        b += 1;
    }
    n
}

const fn knobs() -> [Knob; KNOB_COUNT] {
    let first = &crate::params::FILTER_SPECS[0];
    let mut t = [Knob {
        addr: ParamAddr::new(BlockRef::Filter, first.id),
        spec: first,
        tau: GlideMs::KNOB,
        base: Base::Snapshot,
        at: 0,
        kind: Kind::F32,
        lo: 0.0,
        k: 0.0,
    }; KNOB_COUNT];
    let (mut n, mut b) = (0, 0);
    while b < BlockRef::ALL.len() {
        let r = BlockRef::ALL[b];
        let specs = r.specs();
        let mut i = 0;
        while r.in_sound() && i < specs.len() {
            if let Some(tau) = specs[i].motion().knob() {
                // `Knobs` keeps a coefficient for each of these two.
                assert!(tau.ms() == GlideMs::KNOB.ms() || tau.ms() == GlideMs::STAGE.ms());
                let (addr, spec) = (ParamAddr::new(r, specs[i].id), &specs[i]);
                let (base, at, kind) = match plan(addr) {
                    (base, at, Kind::F32) if matches!(spec.scale, crate::block::Scale::Octaves) => {
                        (base, at, Kind::Octaves)
                    }
                    planned => planned,
                };
                assert!(at <= u16::MAX as usize);
                // The field's units to the spec's: FDBK's byte is tenths.
                let per = match kind {
                    Kind::Tenths => crate::dsp::algo::params::Fdbk::PER_STEP as f32,
                    Kind::F32 | Kind::Octaves | Kind::U8 | Kind::I8 => 1.0,
                };
                let span = (spec.max - spec.min) * per;
                t[n] = Knob {
                    addr,
                    spec,
                    tau,
                    base,
                    at: at as u16,
                    kind,
                    lo: spec.min * per,
                    k: if span == 0.0 { 0.0 } else { 1.0 / span },
                };
                n += 1;
            }
            i += 1;
        }
        b += 1;
    }
    t
}

/// One knob's change at a publish: where its place was and where it goes
/// (ADR 0116), exactly as the read plan places them. `from == to` lands it
/// there (a jog, which moves itself).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct KnobMove {
    knob: u8,
    from: f32,
    to: f32,
}

/// A move's `knob` for the FREQ and Q route columns: read them again.
const ROUTES: u8 = u8::MAX;

/// Moves a delta remembers. A block that missed more lands every knob on
/// its stored value, as a new Sound does: a publish of more changes than
/// this at once, which only a bulk write makes, does the same. Six: a
/// delta of 80 B in each of `AudioShared`'s three slots a Part.
pub const MOVES: usize = 6;

/// What changed in a Part's knobs (ADR 0115, 0116): its last `MOVES`
/// moves, counted, and the stamp of the Sound they lead to. Only
/// `KnobPublisher` makes a non-empty one: the one way a knob change
/// reaches the audio, which then reads no knob.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct KnobDelta {
    count: u32,
    moves: [KnobMove; MOVES],
    of: Stamp,
}

/// How the knobs move this block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pace {
    /// Glide, at this sample rate.
    Glide(u32),
    /// Land on the stored values: an offline render that drives a knob
    /// block by block (the factory tapes' MORPH sweep) plays it exactly.
    Land,
}

/// `tau`'s place in `Knobs::k`.
fn tau_ix(tau: GlideMs) -> usize {
    usize::from(tau == GlideMs::STAGE)
}

/// The one-pole's coefficient once a block at `tau`.
pub fn coeff(tau: GlideMs, sample_rate: u32) -> f32 {
    exp2(-LOG2_E * BLOCK_SIZE as f32 / (tau.secs() * sample_rate as f32))
}

/// The columns whose route amounts glide: FREQ and Q.
const COLS: [FixedCol; 2] = [FixedCol::Freq, FixedCol::Q];

/// Closer than this to its target place, a knob lands on it: 1e-5 of a
/// span, 1e-4 octave of CUTOFF (0.12 c).
const LAND: f32 = 1e-5;

/// Closer than this to its target, the bend lands: a hundredth of a cent.
const BEND_LAND: f32 = 1e-4;

/// Which moving paths a Part's gliding knobs feed (`Knobs::gliding`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Gliding {
    pub filter: bool,
    pub fx: bool,
    /// An ALGO operator's LEVEL: the sines' credit waits for it (ADR
    /// 0404).
    pub levels: bool,
}

impl Gliding {
    /// Knob `knob` moves: the paths it feeds.
    #[inline(always)]
    fn feed(&mut self, knob: usize) {
        use crate::params::FilterParams;
        let (block, param) = (KNOBS[knob].addr.block, KNOBS[knob].addr.param);
        self.filter |= block == BlockRef::Filter
            && (param == FilterParams::CUTOFF || param == FilterParams::RESONANCE);
        self.fx |= block == BlockRef::VoiceFx;
        self.levels |= matches!(block, BlockRef::AlgoOp(_))
            && param == crate::dsp::algo::params::AlgoOpParams::LEVEL;
    }
}

/// A Part's knobs on their way to the stored values, as its voices play
/// them this block. A knob not moving plays its stored value; one moving
/// glides from where it was toward its target, both from the publisher's
/// moves (ADR 0116), so the audio reads no knob. `UNPRIMED`, nothing
/// moves. The fields a settled block reads come first.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct Knobs {
    /// Something moves, or the route columns wait to be read: a settled
    /// Part has neither, and a block of it is three compares (`ease`).
    busy: bool,
    /// The last delta count taken, and the stamps of what it led to: a
    /// value written past the publisher (a test's, the bench's) has
    /// another, and is read whole.
    seen: u32,
    stamps: (Stamp, Stamp),
    moving: KnobSet,
    /// The knobs whose place `v` holds: a value read past the publisher
    /// glides from it. A new Sound clears it.
    known: KnobSet,
    /// The route columns are read (`routes` holds them); until then the
    /// stored amounts play.
    routes_read: bool,
    routes_moving: bool,
    /// The sources whose FREQ or Q amount in `routes` isn't 0.
    routes_bits: SourceBits,
    /// Each of `KNOBS` as its 0..1 place, and where it goes.
    v: [f32; KNOB_COUNT],
    t: [f32; KNOB_COUNT],
    /// The FREQ and Q columns' amounts by source, as `amount / 127`.
    routes: [[f32; MAX_MOD_SOURCES]; 2],
    /// Moves taken and knobs read past the publisher, wrapping: for the
    /// tests.
    reads: u32,
    /// The sample rate and the KNOB and STAGE coefficients at it: worked
    /// out once, not an `exp2` a knob a block.
    k: (u32, [f32; 2]),
    /// The pitch bend now, semitones: the wheel's reach, glided (not a
    /// knob of the Sound).
    bend: f32,
    /// The WHEEL, PRESSURE and TIMBRE sources now, 0..1: the Part's
    /// channel's mod wheel, channel pressure and CC 74, glided.
    expr: [f32; 3],
}

impl Knobs {
    /// What a sounding Part's knobs cost each block, cycles a sample,
    /// billed once a Part on one of its voices (ADR 0112, 0116): a move
    /// taken and two knobs gliding, ~325 cycles a block on the M7 (host
    /// 23 rdtsc, × 14.3, the unit's measured ratio for this path at
    /// bbd63cd7): 5.1, rounded up.
    pub const COST: Cost = Cost(6);

    /// Every Part's settled knobs each block, reserved once beside the bus
    /// (ADR 0116): six Parts' three compares and the loop, ~860 cycles a
    /// block on the M7 (host 60 rdtsc × 14.3): 13.4, rounded up. With
    /// `COST`, the 20 cycles a sample ADR 0040's costliest six leave beside
    /// the master tape. A bulk write (six knobs on every Part in a block,
    /// up to ~7k) runs in the headroom, as a setting's ease does (ADR
    /// 0061); more than `MOVES` lands.
    pub const RESERVE: Cost = Cost(14);

    pub const UNPRIMED: Self = Self {
        busy: true,
        seen: 0,
        stamps: (Stamp::NONE, Stamp::NONE),
        moving: KnobSet::EMPTY,
        known: KnobSet::EMPTY,
        routes_read: false,
        routes_moving: false,
        routes_bits: 0,
        v: [0.0; KNOB_COUNT],
        t: [0.0; KNOB_COUNT],
        routes: [[0.0; MAX_MOD_SOURCES]; 2],
        reads: 0,
        k: (0, [0.0; 2]),
        bend: 0.0,
        expr: [0.0; 3],
    };

    /// The pitch bend now, in semitones, added to every voice's pitch.
    #[inline]
    pub fn bend(&self) -> f32 {
        self.bend
    }

    /// One block of the bend toward `to` semitones at the KNOB coefficient
    /// `k`, or landed with none; within `BEND_LAND` it lands.
    pub fn ease_bend(&mut self, to: f32, k: Option<f32>) {
        match k {
            Some(k) => {
                glide(&mut self.bend, to, k, BEND_LAND);
            }
            None => self.bend = to,
        }
    }

    /// The WHEEL source now, 0..1.
    #[inline]
    pub fn wheel(&self) -> f32 {
        self.expr[0]
    }

    /// The channel's PRESSURE now, 0..1.
    #[inline]
    pub fn press(&self) -> f32 {
        self.expr[1]
    }

    /// The channel's TIMBRE (CC 74) now, 0..1.
    #[inline]
    pub fn timbre(&self) -> f32 {
        self.expr[2]
    }

    /// One block of WHEEL, PRESSURE and TIMBRE toward `to`, as `ease_bend`.
    pub fn ease_expr(&mut self, to: [f32; 3], k: Option<f32>) {
        for (v, t) in self.expr.iter_mut().zip(to) {
            ease_expr(v, t, k);
        }
    }

    /// A new Sound (its Part's `loads` moved): every knob lands on its
    /// stored value, at once.
    pub fn land(&mut self) {
        (self.moving, self.known) = (KnobSet::EMPTY, KnobSet::EMPTY);
        (self.routes_read, self.busy) = (false, true);
    }

    /// Nothing moves.
    pub fn settled(&self) -> bool {
        self.moving.is_empty() && !self.routes_moving
    }

    /// The per-voice paths the gliding knobs put on their moving loops, for
    /// the bill: a glide runs them every block until it lands, where a
    /// step ran them once.
    #[inline]
    pub fn gliding(&self) -> Gliding {
        if self.moving.is_empty() {
            return Gliding::default();
        }
        self.gliding_of_moving()
    }

    #[inline(never)]
    fn gliding_of_moving(&self) -> Gliding {
        let mut g = Gliding::default();
        for i in self.moving.iter() {
            g.feed(i);
        }
        g
    }

    /// Moves taken and knobs read so far, wrapping: for the tests.
    pub fn reads(&self) -> u32 {
        self.reads
    }

    /// Settled, with nothing new from `d` or written past it: a block of
    /// it does nothing.
    pub fn quiet(
        &self,
        (p, m): (&Tracked<ParamSnapshot>, &Tracked<ModState>),
        d: &KnobDelta,
    ) -> bool {
        !self.busy && d.count == self.seen && (p.stamp(), m.stamp()) == self.stamps
    }

    /// The paths the moves `ease` has not taken yet will feed: each knob
    /// about to leave where it plays. None while `delta` and the stamps are
    /// as seen. Inlined into its one caller, bank 2's.
    #[inline(always)]
    pub fn pending(
        &self,
        (params, mods): (&Tracked<ParamSnapshot>, &Tracked<ModState>),
        delta: &KnobDelta,
    ) -> Gliding {
        let mut feeds = Gliding::default();
        let stamps = (params.stamp(), mods.stamp());
        if delta.count == self.seen && stamps == self.stamps {
            return feeds;
        }
        // As `ease` will take them: the delta's moves, or past the
        // publisher every knob read again. Past the window all land.
        if stamps == (delta.of, delta.of) {
            for mv in delta.since(self.seen).into_iter().flatten() {
                let knob = usize::from(mv.knob);
                if knob < KNOB_COUNT && mv.from.to_bits() != mv.to.to_bits() {
                    feeds.feed(knob);
                }
            }
        } else {
            let knobs = KNOBS.iter().zip(&self.v).enumerate();
            for (index, (knob, at)) in knobs {
                if self.known.has(index) && knob.read(params).to_bits() != at.to_bits() {
                    feeds.feed(index);
                }
            }
        }
        feeds
    }

    /// One block: `d`'s moves since the last taken, each knob's target set
    /// and (moving from where it was) glided toward, or landed while the
    /// Part is silent (`pace` `None`); then what moves glides on.
    pub fn ease(
        &mut self,
        (p, m): (&Tracked<ParamSnapshot>, &Tracked<ModState>),
        d: &KnobDelta,
        pace: Option<Pace>,
    ) {
        let stamps = (p.stamp(), m.stamp());
        if !self.busy && d.count == self.seen && stamps == self.stamps {
            return;
        }
        if let Some(Pace::Glide(sr)) = pace
            && self.k.0 != sr
        {
            self.k = (sr, [coeff(GlideMs::KNOB, sr), coeff(GlideMs::STAGE, sr)]);
        }
        let k = matches!(pace, Some(Pace::Glide(_))).then_some(self.k.1);
        let mut routes = !self.routes_read;
        if stamps == (d.of, d.of) {
            match d.since(self.seen) {
                Some(moves) => {
                    for mv in moves {
                        routes |= mv.knob == ROUTES;
                        self.take(mv, k);
                    }
                }
                // More than the window: every knob lands.
                None => (self.moving, routes) = (KnobSet::EMPTY, true),
            }
        } else if stamps != self.stamps {
            // Written past the publisher (a test's, the bench's; never the
            // shells'): it names no knob, so each is read.
            for i in 0..KNOB_COUNT {
                self.reread(i, p, k);
            }
            routes = true;
        }
        (self.seen, self.stamps) = (d.count, stamps);
        for i in self.moving.iter() {
            let t = self.t[i];
            let k = k.filter(|_| !p.moves_itself(KNOBS[i].addr));
            self.moving.put(i, step(&mut self.v[i], t, k, KNOBS[i].tau));
        }
        if routes || self.routes_moving {
            let k = k.filter(|_| self.routes_read).map_or(0.0, |k| k[0]);
            (self.routes_moving, self.routes_bits) = (false, 0);
            for (v, col) in self.routes.iter_mut().zip(COLS) {
                let (moving, bits) = glide_column(v, m, col, k);
                self.routes_moving |= moving;
                self.routes_bits |= bits;
            }
            self.routes_read = true;
        }
        self.busy = !self.moving.is_empty() || self.routes_moving;
    }

    /// Move `mv` taken: its knob's target set; it glides from where it
    /// was (still moving) or from `from`, or lands with no `k` or when
    /// `from == to`.
    fn take(&mut self, mv: KnobMove, k: Option<[f32; 2]>) {
        let i = usize::from(mv.knob);
        if i >= KNOB_COUNT {
            return;
        }
        let (from, to) = (mv.from, mv.to);
        if k.is_none() || from.to_bits() == to.to_bits() {
            (self.v[i], self.t[i]) = (to, to);
            self.moving.put(i, false);
        } else {
            if !self.moving.has(i) {
                self.v[i] = from;
            }
            self.t[i] = to;
            self.moving.put(i, true);
        }
        self.known.put(i, true);
        self.reads = self.reads.wrapping_add(1);
    }

    /// Knob `i` read from `p`, written past the publisher: it glides from
    /// where it was to there, if its place is known and it differs, else
    /// lands.
    #[inline(never)]
    fn reread(&mut self, i: usize, p: &ParamSnapshot, k: Option<[f32; 2]>) {
        let t = KNOBS[i].read(p);
        self.t[i] = t;
        let glides = k.is_some()
            && self.known.has(i)
            && (self.moving.has(i) || self.v[i].to_bits() != t.to_bits());
        if !glides {
            self.v[i] = t;
        }
        self.moving.put(i, glides);
        self.known.put(i, true);
        self.reads = self.reads.wrapping_add(1);
    }

    /// The knobs still on their way written over `p`'s stored values, or
    /// `live`'s for ALGO's (its bytes can't hold a value between steps).
    /// The rest are where they landed: stored, bit for bit.
    pub fn apply(&self, p: &mut ParamSnapshot, live: &mut AlgoLive) {
        for i in self.moving.iter() {
            let (a, v) = (KNOBS[i].addr, KNOBS[i].spec.denormalize(self.v[i]));
            if !live.set(a, v)
                && let Some(mut b) = p.block_mut(a.block)
            {
                b.write(a.param, v);
            }
        }
    }

    /// The sources whose FREQ or Q amount still plays here, gliding out
    /// after its route went (ADR 0373); none until the columns are read.
    #[inline(always)]
    pub fn routes_read_bits(&self) -> SourceBits {
        if self.routes_read {
            self.routes_bits
        } else {
            0
        }
    }

    /// Fixed column `c`'s offset from the sources `v`: FREQ and Q by the
    /// eased amounts, VCA and FOLD (and all, unread) by `m`'s.
    #[inline(never)]
    pub fn fixed_sum(&self, m: &ModState, c: FixedCol, v: &[f32; MAX_MOD_SOURCES]) -> f32 {
        match COLS
            .iter()
            .position(|&x| x == c)
            .filter(|_| self.routes_read)
        {
            Some(i) => self.routes[i]
                .iter()
                .zip(v)
                .filter(|(a, _)| **a != 0.0)
                .map(|(a, x)| a * x)
                .sum(),
            None => m.fixed_sum(c, v),
        }
    }

    /// Knob `addr`'s 0..1 place this block, and whether it is still on its
    /// way: for the tests. A knob not moving plays its stored value; its
    /// place is the last it was told.
    pub fn place(&self, addr: ParamAddr) -> Option<(f32, bool)> {
        let i = KNOBS.iter().position(|k| k.addr == addr)?;
        Some((self.v[i], self.moving.has(i)))
    }
}

/// `v` one block toward `t` at `k` (the KNOB and STAGE coefficients, by
/// `tau`), or landed with none; whether it still moves.
fn step(v: &mut f32, t: f32, k: Option<[f32; 2]>, tau: GlideMs) -> bool {
    match k {
        None => {
            *v = t;
            false
        }
        Some(k) => !glide(v, t, k[tau_ix(tau)], LAND),
    }
}

/// Column `col`'s amounts one block toward `m`'s; whether any still moves.
/// Out of line, called once a column.
#[inline(never)]
fn glide_column(
    v: &mut [f32; MAX_MOD_SOURCES],
    m: &ModState,
    col: FixedCol,
    k: f32,
) -> (bool, SourceBits) {
    // `m`'s sources only: one loop, not eight copies; a source it lacks
    // routes nothing.
    // Rolled: ten rows unrolled cost bank 1 (ADR 0236).
    let n = m.num_sources();
    let (mut moving, mut bits) = (false, 0);
    for (s, v) in v
        .iter_mut()
        .enumerate()
        .take(core::hint::black_box(MAX_MOD_SOURCES))
    {
        if s < n {
            // `amount_scale`'s value: the same IEEE divide.
            let t = f32::from(m.fixed_amount(s, col).max(-127)) / 127.0;
            moving |= !glide(v, t, k, LAND);
            if *v != 0.0 {
                bits |= 1 << s;
            }
        } else {
            *v = 0.0;
        }
    }
    (moving, bits)
}

/// One block of an expression source (WHEEL, PRESSURE, a voice's own
/// pressure) toward `t` at the KNOB coefficient `k`, or landed with none.
#[inline]
pub(crate) fn ease_expr(v: &mut f32, t: f32, k: Option<f32>) {
    match k {
        Some(k) => {
            glide(v, t, k, LAND);
        }
        None => *v = t,
    }
}

/// `v`, a 0..1 place, one block toward `t` at the KNOB coefficient `k`,
/// as a knob glides; whether it landed.
#[inline]
pub(crate) fn glide_knob(v: &mut f32, t: f32, k: f32) -> bool {
    glide(v, t, k, LAND)
}

/// `v` one block of the one-pole toward `t`, landing within `land`;
/// whether it landed. A NaN lands too, so a bad target never sticks once
/// it is fixed.
fn glide(v: &mut f32, t: f32, k: f32, land: f32) -> bool {
    let d = k * (*v - t);
    *v = if d.abs() < land || d.is_nan() {
        t
    } else {
        t + d
    };
    v.to_bits() == t.to_bits()
}

#[cfg(test)]
mod tests;
