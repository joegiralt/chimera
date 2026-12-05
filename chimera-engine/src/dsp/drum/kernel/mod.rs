// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! DRUM's kernels (ADR 0265): a hit's sound from its kernel params. No-std,
//! no-alloc ports of the host prototypes (chimera-utils `drums/machines.rs`),
//! the same expressions in the same order so they null against them, built
//! from the engine's own parts as the prototypes are (`drums/parts.rs`):
//! VA's NOISE and oscillator, the filter's CLEAN, the FX slot's SOFT and
//! FOLD.

mod burst;
mod metal;
mod plain;
mod tone;

pub use burst::Burst;
pub use metal::Metal;
pub use plain::Plain;
pub use tone::Tone;

use core::mem::MaybeUninit;

use crate::Velocity;
use crate::dsp::fast_sin_turns;
use crate::dsp::filter::{Clean, FilterKind, FilterMode, FilterMods};
use crate::dsp::modal::ModalEngine;
use crate::dsp::va::noise::{Noise, NoiseKind};
use crate::dsp::va::osc::{MAX_INC, Morph, VarOsc, inc_at};
use crate::dsp::voice_fx::soft;
use crate::dsp::{Unit, clampf};
use crate::hw::BLOCK_SIZE;
use crate::in_place::in_place_enum;
use crate::params::FilterParams;

use super::laws::{KernelParams, MetalParams, NimbleParams, PlainParams, Sweep, resolve};
use super::nimble::Nimble;
use super::types::{DrumHit, Gain, HitSeed, Hz, KernelBill, PulsePace, SampleRate, Seconds, Semis};

pub(super) type Blk = [f32; BLOCK_SIZE];

in_place_enum! {
    /// A hit's kernel state, in place in its voice: never boxed, never
    /// built by value and moved in (a METAL bank is 2 KB, and a strike runs
    /// on ORBIT's door's stack). Idle until the voice's first hit.
    #[expect(
        clippy::large_enum_variant,
        reason = "one kernel per voice, built in place: boxing needs a heap"
    )]
    pub enum KernelState {
        Idle(Idle) => rebuild_idle, init_idle;
        Tone(Tone) => rebuild_tone, init_tone;
        Metal(Metal) => rebuild_metal, init_metal;
        Burst(Burst) => rebuild_burst, init_burst;
        Plain(Plain) => rebuild_plain, init_plain;
        Nimble(Nimble) => rebuild_nimble, init_nimble;
    }
}

/// No hit yet: silent, finished.
pub struct Idle;

// A hit plays in a voice slot, which MODAL's engine sizes.
const _: () = assert!(size_of::<KernelState>() <= size_of::<ModalEngine>());

impl KernelState {
    /// Idle, in place.
    pub fn init_in_place(slot: &mut MaybeUninit<Self>) -> &mut Self {
        // SAFETY: `Idle` has no fields.
        unsafe { Self::init_idle(slot, |s| s.write(Idle)) }
    }

    /// A hit of `p` at `vel` (its level `vel` / 127), by value through
    /// the stack: tests and the null test. A voice strikes in place
    /// (`strike_in_place`).
    pub fn strike(p: KernelParams, vel: Velocity, seed: HitSeed, sr: SampleRate) -> KernelState {
        // SAFETY: `init_in_place` writes the whole slot.
        let mut k = unsafe { crate::in_place::by_value(Self::init_in_place) };
        k.strike_in_place(p, Unit::new(vel.unit()), seed, sr);
        k
    }

    /// A hit of `p` at `level` (the pad's VEL law, ADR 0269), cutting
    /// what played.
    #[inline(never)]
    #[optimize(size)]
    pub fn strike_in_place(&mut self, p: KernelParams, level: Unit, seed: HitSeed, sr: SampleRate) {
        let h = Hit { level, seed, sr };
        // SAFETY: each machine's `init_in_place` writes every field.
        unsafe {
            match p {
                KernelParams::Tone(p) => self.rebuild_tone(|s| Tone::init_in_place(s, p, h)),
                KernelParams::Metal(p) => self.rebuild_metal(|s| Metal::init_in_place(s, p, h)),
                KernelParams::Burst(p) => self.rebuild_burst(|s| s.write(Burst::new(p, h))),
                KernelParams::Plain(p) => self.rebuild_plain(|s| s.write(Plain::new(p, h))),
                KernelParams::Nimble(params) => self.strike_nimble(&params, h),
            }
        }
    }

    /// A NIMBLE hit through bank 2's door (ADR 0381); closed, Idle: the
    /// pad plays nothing.
    ///
    /// # Safety
    /// As `strike_in_place`'s rebuilds: the door's `strike` writes every
    /// field.
    #[inline(always)]
    unsafe fn strike_nimble(&mut self, params: &NimbleParams, hit: Hit) {
        let Hit { level, seed, sr } = hit;
        #[cfg(feature = "bank2")]
        let open = crate::bank2::DOOR_CELL
            .with(|door| {
                // SAFETY: the door's `strike` writes the whole `Nimble`.
                unsafe {
                    self.rebuild_nimble(|slot| door.nimble.strike(slot, params, level, seed, sr));
                }
            })
            .is_some();
        #[cfg(not(feature = "bank2"))]
        let open = {
            // SAFETY: `nimble::strike` writes the whole `Nimble`.
            unsafe {
                self.rebuild_nimble(|slot| super::nimble::strike(slot, params, level, seed, sr));
            }
            true
        };
        if !open {
            // SAFETY: `Idle` has no fields.
            unsafe { self.rebuild_idle(|slot| slot.write(Idle)) };
        }
    }

    /// Its pad published `pad`: a NIMBLE hit's knobs follow its edits
    /// (ADR 0381); the other kernels' stay latched (ADR 0269).
    #[inline(always)]
    pub fn follow(&mut self, pad: &super::types::Pad) {
        let (KernelState::Nimble(nimble), super::types::PadMachine::Machine(machine)) =
            (self, pad.machine())
        else {
            return;
        };
        // Closed, nothing follows: the hit plays as struck.
        #[cfg(feature = "bank2")]
        let _: Option<()> =
            crate::bank2::DOOR_CELL.with(|door| door.nimble.follow(nimble, machine, pad.knobs()));
        #[cfg(not(feature = "bank2"))]
        super::nimble::follow(nimble, machine, pad.knobs());
    }

    /// The hit's next block.
    #[inline(never)]
    pub fn render(&mut self, out: &mut Blk) {
        self.render_with::<false>(out);
    }

    /// `render` with METAL's squares and PLAIN IMPULSE's pulse a sample at
    /// a time, as they played before their block render: the null test's
    /// reference.
    #[cfg(any(test, feature = "test-support"))]
    pub fn render_ticked(&mut self, out: &mut Blk) {
        self.render_with::<true>(out);
    }

    #[inline(always)]
    fn render_with<const TICKED: bool>(&mut self, out: &mut Blk) {
        match self {
            KernelState::Idle(_) => out.fill(0.0),
            KernelState::Tone(k) => k.render(out),
            KernelState::Metal(k) => k.render::<TICKED>(out),
            KernelState::Burst(k) => k.render(out),
            KernelState::Plain(k) => k.render::<TICKED>(out),
            KernelState::Nimble(nimble) => render_nimble(nimble, out),
        }
        for o in out.iter_mut() {
            *o = ceiling(*o);
        }
    }

    /// How its next block renders its pulses (`Pulse::sweep`, ADR 0287),
    /// erring high: a sweep still above `octaves`' skip is swept, and a
    /// pulse whose width floors at the block's first (highest) pitch is
    /// floored. Kernels without pulses run none.
    pub fn pace(&self) -> PulsePace {
        match self {
            KernelState::Idle(_)
            | KernelState::Tone(_)
            | KernelState::Burst(_)
            | KernelState::Nimble(_) => PulsePace::Runs,
            KernelState::Metal(k) => k.pace(),
            KernelState::Plain(k) => k.pace(),
        }
    }

    /// The hit has fallen under −80 dB for good: its envelopes are spent
    /// and its last block was quiet.
    pub fn finished(&self) -> bool {
        match self {
            KernelState::Idle(_) => true,
            KernelState::Tone(k) => k.finished(),
            KernelState::Metal(k) => k.finished(),
            KernelState::Burst(k) => k.finished(),
            KernelState::Plain(k) => k.finished(),
            KernelState::Nimble(nimble) => nimble.finished(),
        }
    }
}

/// A NIMBLE hit's block through bank 2's door; closed, silence, and the
/// hit ends.
#[inline(always)]
fn render_nimble(nimble: &mut Nimble, out: &mut Blk) {
    #[cfg(feature = "bank2")]
    if crate::bank2::DOOR_CELL
        .with(|door| door.nimble.render(nimble, out))
        .is_none()
    {
        // Closed while it rang (an install's erase): it ends here, so no
        // voice holds and bills it to the reboot.
        nimble.ringing = super::nimble::Ringing::Spent;
        out.fill(0.0);
    }
    #[cfg(not(feature = "bank2"))]
    super::nimble::render(nimble, out);
}

/// Above +3.5 dBFS a hit bends toward +6 dBFS and never reaches it (C1 at
/// the knee): the prototypes' loudest corners (HAT's NOISE at full, +7 dBFS)
/// stay under the bound, and every quieter sample passes untouched.
#[inline(always)]
fn ceiling(x: f32) -> f32 {
    const KNEE: f32 = 1.5;
    const ROOM: f32 = 0.5;
    let a = x.abs();
    if a <= KNEE {
        x
    } else {
        let o = a - KNEE;
        (KNEE + o / (1.0 + o / ROOM)).copysign(x)
    }
}

impl DrumHit {
    /// Its kernel params: its pad's knobs through its machine's laws,
    /// moved by its TONAL pitch. Strike setup, built for size (ADR 0267):
    /// one copy for the strike and the bill.
    #[inline(never)]
    #[optimize(size)]
    pub fn kernel_params(&self) -> KernelParams {
        let pad = self.params();
        resolve(self.machine(), pad.knobs()).transposed(self.pitch())
    }

    /// What it bills struck at `sr` (ADR 0287): its machine at its first
    /// block's pulse pace (`KernelParams::pace`). Strike setup, built for
    /// size (ADR 0267).
    #[inline(never)]
    #[optimize(size)]
    pub fn bill(&self, sr: SampleRate) -> KernelBill {
        KernelBill::of(self.machine(), self.kernel_params().pace(sr))
    }
}

impl KernelParams {
    /// `KernelState::pace` of its hit struck at `sr`, before its first
    /// block: each sweep's fall starts at 1.
    pub fn pace(&self, sr: SampleRate) -> PulsePace {
        match self {
            KernelParams::Metal(MetalParams::Cowbell(p)) => {
                let sweep = sweeping(Octaves::of_unit(p.bump), Unit::ONE);
                PulsePace::of(sweep == SweepState::Moving, false)
            }
            KernelParams::Plain(PlainParams::Impulse { body, width, .. }) => {
                let oct = Octaves::of_semis(body.depth);
                let sweep = sweeping(oct, Unit::ONE);
                let inc = pulse_inc(oct.head(body.pitch.get(), Unit::ONE, sweep), sr);
                PulsePace::of(sweep == SweepState::Moving, floored(inc, *width))
            }
            KernelParams::Metal(MetalParams::Bank(_) | MetalParams::Jingle(_))
            | KernelParams::Plain(PlainParams::Sine { .. } | PlainParams::Noise(_))
            | KernelParams::Tone(_)
            | KernelParams::Burst(_)
            | KernelParams::Nimble(_) => PulsePace::Runs,
        }
    }
}

/// `VarOsc::inc_for` at `sr` with no oscillator (`prepare`'s 1 / rate).
fn pulse_inc(hz: f32, sr: SampleRate) -> f32 {
    inc_at(hz, 1.0 / sr.hz())
}

/// A sweep's depth in octaves, never below 0: its pitch factor,
/// 2^(depth × its fall), only falls toward 1, so a block's first sample
/// is its highest (`head`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Octaves(f32);

impl Octaves {
    /// SWEEP's semitones, a fall from above; a depth under 0 (no law
    /// gives one) sweeps nothing.
    pub fn of_semis(s: Semis) -> Octaves {
        Octaves((s.get() / 12.0).max(0.0))
    }

    /// BUMP's 0..1: up to an octave.
    pub fn of_unit(u: Unit) -> Octaves {
        Octaves(u.get())
    }

    /// The pitch at a block's first sample, `f0` × 2^(depth × `fall`),
    /// `octaves`' first factor; `f0` when the sweep is spent (its factors
    /// are 1).
    pub fn head(self, f0: f32, fall: Unit, sweep: SweepState) -> f32 {
        match sweep {
            SweepState::Moving => f0 * libm::exp2f(self.0 * fall.get()),
            SweepState::Spent => f0,
        }
    }
}

/// Whether a sweep still moves its pitch (`sweeping`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SweepState {
    Moving,
    /// Under `octaves`' exp2f skip: its factors are exactly 1.
    Spent,
}

/// What every kernel takes at the strike.
#[derive(Clone, Copy)]
pub(super) struct Hit {
    /// The output's scale, 0..1: slice 1's `vel` / 127.
    pub level: Unit,
    pub seed: HitSeed,
    pub sr: SampleRate,
}

/// −80 dB.
pub(super) const FLOOR: f32 = 1e-4;

/// A block whose peak is under −80 dB.
pub(super) fn quiet(b: &Blk) -> bool {
    b.iter().all(|v| v.abs() < FLOOR)
}

/// The per-sample factor that falls 60 dB in `t60` seconds.
pub(super) fn per_sample(t60: Seconds, sr: SampleRate) -> f32 {
    libm::expf(-6.907_755 / (t60.get().max(1e-4) * sr.hz()))
}

/// An exponential fall from 1: the machines' decays and sweeps.
#[derive(Clone, Copy)]
pub(super) struct Decay {
    pub v: f32,
    k: f32,
}

impl Decay {
    #[inline(never)]
    pub fn t60(t: Seconds, sr: SampleRate) -> Decay {
        Decay {
            v: 1.0,
            k: per_sample(t, sr),
        }
    }

    /// Falls to 1/e in `tau`.
    #[inline(never)]
    pub fn tau(tau: Seconds, sr: SampleRate) -> Decay {
        Decay {
            v: 1.0,
            k: libm::expf(-1.0 / (tau.get().max(1e-5) * sr.hz())),
        }
    }

    #[inline]
    pub fn next(&mut self) -> f32 {
        let v = self.v;
        self.v *= self.k;
        v
    }

    pub fn spent(&self) -> bool {
        self.v < FLOOR
    }

    /// Where it is, 1 falling to 0.
    pub fn fall(&self) -> Unit {
        Unit::new(self.v)
    }
}

/// The prototypes' LCG: particle draws and clap jitter.
#[derive(Clone, Copy)]
pub(super) struct Lcg(u32);

impl Lcg {
    /// The hit's seed, salted per use as the prototypes salt it.
    pub fn new(seed: HitSeed, salt: u32) -> Lcg {
        Lcg(seed.get() ^ salt)
    }

    pub fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 as i32) as f32 / crate::dsp::TWO_POW_31
    }

    /// 0..1.
    pub fn unit(&mut self) -> f32 {
        0.5 * (self.next() + 1.0)
    }
}

/// `Noise::add`'s white lane gain that brings its RMS to about 0.5.
const HISS_NORM: f32 = 5.0;

/// VA's NOISE, white, about ±1.
#[derive(Clone, Copy)]
pub(super) struct Hiss(Noise);

impl Hiss {
    #[inline(never)]
    pub fn new(seed: HitSeed) -> Hiss {
        Hiss(Noise::new(seed.get() | 1))
    }

    /// A block into `b`.
    #[inline(never)]
    pub fn block(&mut self, b: &mut Blk) {
        *b = [0.0; BLOCK_SIZE];
        self.0
            .add(b, NoiseKind::White, (HISS_NORM, 0.0), (1.0, 0.0, 0.0), 0.0);
    }
}

/// The filter's CLEAN at a mode, cutoff and RES fixed at the strike.
pub(super) struct Svf {
    c: Clean,
    p: FilterParams,
    sr: SampleRate,
}

impl Svf {
    #[inline(never)]
    pub fn new(mode: FilterMode, hz: Hz, res: Unit, sr: SampleRate) -> Svf {
        let mut p = FilterParams::default();
        p.set_kind(FilterKind::Svf);
        // Every mode a kernel names is CLEAN's.
        p.set_mode(mode);
        p.cutoff = clampf(hz.get(), 20.0, 20_000.0);
        p.resonance = res.get();
        Svf {
            c: Clean::new(),
            p,
            sr,
        }
    }

    pub fn run(&mut self, b: &mut Blk) {
        self.c.process(b, &self.p, self.sr.get(), &FilterMods::NONE);
    }
}

/// VA's oscillator at its pulse end: SHAPE 0 the square.
pub(super) struct Pulse {
    o: VarOsc,
    m: Morph,
}

impl Pulse {
    #[inline(never)]
    pub fn new(width: Unit, sr: SampleRate) -> Pulse {
        let mut o = VarOsc::NEW;
        o.prepare(sr.hz());
        Pulse {
            o,
            m: Morph {
                wave: Unit::ONE,
                shape: width,
            },
        }
    }

    #[inline]
    pub fn tick(&mut self, hz: f32) -> f32 {
        let inc = self.o.inc_for(hz);
        self.o.tick_pulse(inc, self.m.shape)
    }

    /// A block at `f0` × `m` a sample: `tick`'s samples, bit for bit, at
    /// one SHAPE fill a block (`VarOsc::tick_pulses`). `TICKED` plays it a
    /// `tick` at a time (the null test's reference).
    #[inline(never)]
    pub fn sweep<const TICKED: bool>(&mut self, f0: f32, m: &Blk, out: &mut Blk) {
        if TICKED {
            for (o, &m) in out.iter_mut().zip(m) {
                *o = self.tick(f0 * m);
            }
        } else if let Some(inc) = self.steady(f0, m) {
            self.o.block_pulse(inc, self.m.shape, out);
        } else {
            self.o.tick_pulses(f0, m, self.m.shape, out);
        }
    }

    /// The block's `inc` when every `m` is exactly 1 (no sweep, or one
    /// spent) and its width is not floored (`Shaped::fill`): a square run's
    /// (`block_pulse`), bit for bit.
    #[inline(always)]
    fn steady(&self, f0: f32, m: &Blk) -> Option<f32> {
        let inc = self.o.inc_for(f0);
        (m.iter().all(|&x| x == 1.0) && !floored(inc, self.m.shape)).then_some(inc)
    }

    /// Its width floors at `f0`: `sweep` renders it a sample at a time,
    /// swept or not.
    pub(super) fn floored(&self, f0: f32) -> bool {
        floored(self.o.inc_for(f0), self.m.shape)
    }

    /// Its pace at `f0` under a sweep of `oct` whose fall is at `d`: the
    /// sweep moving, and its width floored at the block's first (highest:
    /// a sweep only falls) pitch.
    pub(super) fn pace(&self, f0: f32, oct: Octaves, d: &Decay) -> PulsePace {
        let sweep = sweeping(oct, d.fall());
        PulsePace::of(
            sweep == SweepState::Moving,
            self.floored(oct.head(f0, d.fall(), sweep)),
        )
    }
}

/// A pulse of `width` floors at `inc` (`Shaped::fill`): its width,
/// ½ − 0.45 × `width`, is under `inc`.
#[inline(always)]
fn floored(inc: f32, width: Unit) -> bool {
    inc > 0.5 - 0.45 * width.get()
}

/// `Pulse` at SHAPE 0: its width, ½, is above any `inc` (`MAX_INC`), so
/// never floored, and it alone renders a held pitch a block at a time
/// (`add`).
pub(super) struct Square(Pulse);

const _: () = assert!(MAX_INC < 0.5);

impl Square {
    #[inline(never)]
    pub fn new(sr: SampleRate) -> Square {
        Square(Pulse::new(Unit::ZERO, sr))
    }

    /// A block at a steady `hz`, added to `acc`: `Pulse::tick`'s samples,
    /// bit for bit, as one run (`VarOsc::block_pulse`), rendered into the
    /// caller's `scratch` (overwritten, so it needs no clearing). `TICKED`
    /// plays it a `tick` at a time (the null test's reference).
    #[inline(never)]
    pub fn add<const TICKED: bool>(&mut self, hz: f32, acc: &mut Blk, scratch: &mut Blk) {
        let p = &mut self.0;
        if TICKED {
            scratch.fill_with(|| p.tick(hz));
        } else {
            let inc = p.o.inc_for(hz);
            p.o.block_pulse(inc, p.m.shape, scratch);
        }
        for (a, v) in acc.iter_mut().zip(scratch.iter()) {
            *a += v;
        }
    }
}

/// A swept sine: from `f0` × 2^`oct` down to `f0`, the sweep to 1/e in
/// its tau.
pub(super) struct Swept {
    pub ph: f32,
    f0: f32,
    oct: Octaves,
    sw: Decay,
    sr: SampleRate,
}

impl Swept {
    #[inline(never)]
    pub fn new(f0: Hz, depth: Semis, tau: Seconds, sr: SampleRate) -> Swept {
        Swept {
            ph: 0.0,
            f0: f0.get(),
            oct: Octaves::of_semis(depth),
            sw: Decay::tau(tau, sr),
            sr,
        }
    }

    /// The sweep a law resolved.
    pub fn of(s: Sweep, sr: SampleRate) -> Swept {
        Swept::new(s.pitch, s.depth, s.time, sr)
    }

    /// A block of the sine into `v`, and its phase after each sample into
    /// `ph` if given: one loop for every kernel.
    #[inline(never)]
    pub fn block(&mut self, v: &mut Blk, mut ph: Option<&mut Blk>) {
        // The pitch factors first, each read back where its sample goes.
        octaves(&mut self.sw, self.oct, v);
        for (i, v) in v.iter_mut().enumerate() {
            let f = self.f0 * *v;
            self.ph += f / self.sr.hz();
            if self.ph >= 1.0 {
                self.ph -= libm::floorf(self.ph);
            }
            *v = fast_sin_turns(self.ph);
            if let Some(ph) = ph.as_deref_mut() {
                ph[i] = self.ph;
            }
        }
    }
}

/// Under this many octaves libm's `exp2f` is exactly 1: 2^-26.
const EXP2_ONE: f32 = 1.0 / 67_108_864.0;

/// A sweep of `oct` whose fall is at `fall` still moves its pitch:
/// `octaves` calls `exp2f` for it.
#[inline(always)]
pub(super) fn sweeping(oct: Octaves, fall: Unit) -> SweepState {
    if (oct.0 * fall.get()).abs() >= EXP2_ONE {
        SweepState::Moving
    } else {
        SweepState::Spent
    }
}

/// 2^(`oct` × each of `d`'s next block of values) into `m`: a sweep's
/// pitch factor, its one `exp2f` for every kernel. A recurrence:
/// private issue #952
#[inline(never)]
pub(super) fn octaves(d: &mut Decay, oct: Octaves, m: &mut Blk) {
    // under 2^-26 octaves libm's exp2f is exactly 1 and a decay only
    // falls: a spent (or zero) sweep is 1s without the calls
    if sweeping(oct, d.fall()) == SweepState::Spent {
        for m in m.iter_mut() {
            d.next();
            *m = 1.0;
        }
        return;
    }
    for m in m.iter_mut() {
        *m = libm::exp2f(oct.0 * d.next());
    }
}

/// Noise through a filter under an envelope: clicks, snaps, wires.
pub(super) struct NoiseLayer {
    hiss: Hiss,
    env: Decay,
    f: Svf,
    pub level: Gain,
}

impl NoiseLayer {
    #[inline(never)]
    pub fn new(
        seed: HitSeed,
        t60: Seconds,
        mode: FilterMode,
        hz: Hz,
        res: Unit,
        level: Gain,
        sr: SampleRate,
    ) -> NoiseLayer {
        NoiseLayer {
            hiss: Hiss::new(seed),
            env: Decay::t60(t60, sr),
            f: Svf::new(mode, hz, res, sr),
            level,
        }
    }

    /// A block into `b`.
    #[inline(never)]
    pub fn block(&mut self, b: &mut Blk) {
        self.hiss.block(b);
        for s in b.iter_mut() {
            *s *= self.env.next() * self.level.get();
        }
        self.f.run(b);
    }

    pub fn spent(&self) -> bool {
        self.env.v * self.level.get() < FLOOR
    }
}

/// The FX slot's SOFT at `drive`, its TONE ½ and unity LEVEL.
pub(super) fn drive(x: f32, d: f32) -> f32 {
    soft::curve(x, [d, 0.5, soft::UNITY_LEVEL])
}

#[cfg(test)]
mod tests {
    use chimera_midi::value::U7;

    use super::super::laws::resolve;
    use super::super::types::{
        ChokeGroup, DrumHit, HitSeed, KernelBill, Knob, KnobSet, KnobValue, Machine, Pad, PadId,
        Pan, SampleRate, Transpose,
    };
    use super::{EXP2_ONE, KernelState};
    use crate::Velocity;
    use crate::dsp::tape_engine::params::Retrig;

    /// ADR 0287: a hit's bill at its strike (`DrumHit::bill`, from its
    /// params) is the struck kernel's (`KernelState::pace`), for every
    /// machine at its defaults, all knobs 0, all 127 and each knob at 1,
    /// across TONAL's reach.
    #[test]
    fn a_strikes_bill_is_its_kernels() {
        let at = |v: u8| KnobValue::new(U7::new(v).expect("0..=127"));
        let sr = SampleRate::HW;
        let vel = Velocity::MAX;
        for m in Machine::ALL {
            let mut sets = [KnobSet::defaults(m); 11];
            sets[1] = KnobSet::new([at(0); 8]);
            sets[2] = KnobSet::new([at(127); 8]);
            for (s, kn) in sets[3..].iter_mut().zip(Knob::ALL) {
                s.set(kn, at(1));
            }
            for (i, knobs) in sets.iter().enumerate() {
                for by in [-60, 0, 12, 67] {
                    let pitch = Transpose::new(by).expect("a transpose");
                    let pad = Pad::new(
                        m,
                        *knobs,
                        U7::MAX,
                        Pan::CENTRE,
                        ChokeGroup::Off,
                        Retrig::Cut,
                    );
                    let hit = DrumHit::new(PadId::ALL[0], pad, pitch).expect("a machine");
                    let p = resolve(m, knobs).transposed(pitch);
                    assert_eq!(hit.kernel_params(), p);
                    let k = KernelState::strike(p, vel, HitSeed::new(1), sr);
                    assert_eq!(
                        hit.bill(sr),
                        KernelBill::of(m, k.pace()),
                        "{m:?} set {i} at {by}"
                    );
                }
            }
        }
    }

    /// A sweep only falls, so a block's first sample is its highest pitch
    /// (`Octaves::head`, the floor's check): a negative depth, which no law
    /// gives, sweeps nothing rather than rising past the head.
    #[test]
    fn a_negative_depth_sweeps_nothing() {
        use super::super::types::{Seconds, Semis};
        use super::{Decay, Octaves, SweepState, octaves, sweeping};
        use crate::dsp::Unit;
        let down = Octaves::of_semis(Semis::new(-24.0));
        assert_eq!(down, Octaves::of_semis(Semis::new(0.0)));
        assert_eq!(sweeping(down, Unit::ONE), SweepState::Spent);
        assert_eq!(down.head(1000.0, Unit::ONE, SweepState::Moving), 1000.0);
        let up = Octaves::of_semis(Semis::new(24.0));
        assert_eq!(sweeping(up, Unit::ONE), SweepState::Moving);
        assert_eq!(up.head(1000.0, Unit::ONE, SweepState::Moving), 4000.0);
        let mut d = Decay::tau(Seconds::new(0.006), SampleRate::HW);
        let mut m = [0.0; crate::hw::BLOCK_SIZE];
        octaves(&mut d, up, &mut m);
        assert!(m.windows(2).all(|w| w[1] <= w[0]), "it only falls");
    }

    /// `octaves`' skip leans on libm: under `EXP2_ONE` its `exp2f` is 1.
    #[test]
    fn exp2f_is_one_under_its_threshold() {
        let under = f32::from_bits(EXP2_ONE.to_bits() - 1);
        for x in [0.0, -0.0, under, -under] {
            assert_eq!(libm::exp2f(x), 1.0, "{x:e}");
        }
    }
}
