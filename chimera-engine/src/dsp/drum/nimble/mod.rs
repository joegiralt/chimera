// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! NIMBLE (ADR 0381): DRUM's cheap line, seven machines on five kernels,
//! clean-room ports of the drum-lines prototypes the owner heard
//! (2026-12-04) and COWBELL (ADR 0386), each credited in its kernel. Bank 2's (`bank2.x` globs
//! this module): bank 1 reaches it only through `NimbleDoor`, and closed
//! a NIMBLE pad plays nothing.
//!
//! Unlike slice 1's machines, a NIMBLE hit's knobs are live (ADR 0381): a
//! publish of its pad's knobs glides each one it changed to its new law
//! value at the KNOB coefficient a block, and every coefficient the
//! kernel works out from them ramps a sample across the block, so a turn,
//! a CC or MIDI MAP move never zippers.

#[cfg(test)]
extern crate std;

mod clap;
mod cowbell;
mod hat;
mod parts;
mod reson;
mod snare;
mod specs;

use core::mem::MaybeUninit;

pub use specs::spec;

use self::parts::Ramp;
use self::specs::{Typed, typed};
use super::kernel::Blk;
use super::laws::{Law, MachineSpec, NimbleParams, NimbleReads};
use super::types::{HitSeed, Knob, KnobSet, KnobValue, Machine, NimbleMachine, Ratio, SampleRate};
use crate::block::GlideMs;
use crate::dsp::Unit;
use crate::dsp::knobs::coeff;

/// Whether a NIMBLE hit still sounds: bank 1 reads it (`KernelState::
/// finished`) without a door call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ringing {
    Sounding,
    /// Under −80 dB for good: its envelopes spent and its last block quiet.
    Spent,
}

/// What every coefficient is worked out with: the hit's level (its pad's
/// VEL law), its rate and TONAL's pitch factor, fixed at the strike.
#[derive(Clone, Copy, Debug)]
pub(super) struct Strike {
    pub level: Unit,
    pub sr: SampleRate,
    pub tonal: Ratio,
}

/// A kernel's state.
enum Voice {
    Resonator(reson::Resonator),
    Snare(snare::Snare),
    Hat(hat::Hat),
    Clap(clap::Clap),
    Cowbell(cowbell::Cowbell),
}

impl Voice {
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.mod.new"))]
    fn new(params: &Typed, strike: &Strike, seed: HitSeed) -> Voice {
        match params {
            Typed::Resonator(params) => {
                Voice::Resonator(reson::Resonator::new(params, strike, seed))
            }
            Typed::Snare(params) => Voice::Snare(snare::Snare::new(params, strike, seed)),
            Typed::Hat(params) => Voice::Hat(hat::Hat::new(params, strike, seed)),
            Typed::Clap(params) => Voice::Clap(clap::Clap::new(params, strike, seed)),
            Typed::Cowbell(params) => Voice::Cowbell(cowbell::Cowbell::new(params, strike)),
        }
    }

    /// Its coefficients ramp to `params`'s over the next block; `params` is always
    /// its own kernel's (`typed` of its machine).
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_nimble.mod.retarget")
    )]
    fn retarget(&mut self, params: &Typed, strike: &Strike) {
        match (self, params) {
            (Voice::Resonator(kernel), Typed::Resonator(params)) => kernel.retarget(params, strike),
            (Voice::Snare(kernel), Typed::Snare(params)) => kernel.retarget(params, strike),
            (Voice::Hat(kernel), Typed::Hat(params)) => kernel.retarget(params, strike),
            (Voice::Clap(kernel), Typed::Clap(params)) => kernel.retarget(params, strike),
            (Voice::Cowbell(kernel), Typed::Cowbell(params)) => kernel.retarget(params, strike),
            (
                Voice::Resonator(_)
                | Voice::Snare(_)
                | Voice::Hat(_)
                | Voice::Clap(_)
                | Voice::Cowbell(_),
                _,
            ) => {}
        }
    }

    /// Its coefficients now, their step a sample and their target: the
    /// tests'.
    #[cfg(test)]
    fn ramp(&self) -> [std::vec::Vec<f32>; 3] {
        match self {
            Voice::Resonator(kernel) => kernel.ramp(),
            Voice::Snare(kernel) => kernel.ramp(),
            Voice::Hat(kernel) => kernel.ramp(),
            Voice::Clap(kernel) => kernel.ramp(),
            Voice::Cowbell(kernel) => kernel.ramp(),
        }
    }

    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.mod.land"))]
    fn land(&mut self) {
        match self {
            Voice::Resonator(kernel) => kernel.land(),
            Voice::Snare(kernel) => kernel.land(),
            Voice::Hat(kernel) => kernel.land(),
            Voice::Clap(kernel) => kernel.land(),
            Voice::Cowbell(kernel) => kernel.land(),
        }
    }

    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.mod.render"))]
    fn render(&mut self, out: &mut Blk) {
        match self {
            Voice::Resonator(kernel) => kernel.render(out),
            Voice::Snare(kernel) => kernel.render(out),
            Voice::Hat(kernel) => kernel.render(out),
            Voice::Clap(kernel) => kernel.render(out),
            Voice::Cowbell(kernel) => kernel.render(out),
        }
    }

    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.mod.spent"))]
    fn spent(&self) -> bool {
        match self {
            Voice::Resonator(kernel) => kernel.spent(),
            Voice::Snare(kernel) => kernel.spent(),
            Voice::Hat(kernel) => kernel.spent(),
            Voice::Clap(kernel) => kernel.spent(),
            Voice::Cowbell(kernel) => kernel.spent(),
        }
    }
}

/// Within this share of its target (an exponential law) or of its law's
/// span (any other), a glide stops slowing: it steps on at the pace it
/// had there and lands, so its last step is never bigger than the one
/// before it. A linear law's full-span jump lands in about 180 blocks
/// (0.25 s), an exponential one turned down its whole hundredfold in
/// about 260.
const LAND: f32 = 1e-3;

/// A knob's law as a publish reads it (`Knobs::follow`): an exponential
/// law as `lo · 2^(k · octaves)`, its octaves taken once at the strike
/// (`exp2f` a turned knob where `Law::at`'s `powf` costs four times as
/// much, the same value within a few ulps); every other law as
/// `Law::at`.
#[derive(Clone, Copy, Debug)]
enum Curve {
    /// The machine has no such knob.
    Absent,
    Expo {
        lo: f32,
        octaves: f32,
    },
    Law(Law),
}

impl Curve {
    fn of(law: Law) -> Curve {
        match law {
            Law::Expo { lo, hi } => Curve::Expo {
                lo,
                octaves: libm::log2f(hi / lo),
            },
            Law::Lin { .. } | Law::Held { .. } | Law::Steps(_) => Curve::Law(law),
        }
    }

    /// How near `read` a glide to it stops slowing (`LAND`).
    fn near(self, read: f32) -> f32 {
        match self {
            Curve::Absent => 0.0,
            Curve::Expo { .. } => LAND * read.abs(),
            Curve::Law(law) => LAND * span(law),
        }
    }

    /// The knob at `value` through its law; `None` where it is absent.
    fn at(self, value: KnobValue) -> Option<f32> {
        match self {
            Curve::Absent => None,
            Curve::Expo { lo, octaves } => Some(lo * libm::exp2f(value.unit().get() * octaves)),
            Curve::Law(law) => Some(law.at(value)),
        }
    }
}

/// Each knob's `Curve` on `machine`.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.mod.curves"))]
fn curves(machine: NimbleMachine) -> [Curve; 8] {
    let laws = spec(machine);
    let mut curves = [Curve::Absent; 8];
    for (kn, curve) in Knob::ALL.into_iter().zip(&mut curves) {
        if let Some(knob) = laws.knob(kn) {
            *curve = Curve::of(knob.law);
        }
    }
    curves
}

/// A law's span, its ends' distance.
#[inline(always)]
fn span(law: Law) -> f32 {
    match law {
        Law::Lin { lo, hi } | Law::Expo { lo, hi } | Law::Held { lo, hi, .. } => (hi - lo).abs(),
        Law::Steps(steps) => match (steps.first(), steps.last()) {
            (Some(first), Some(last)) => (last - first).abs(),
            (Some(_) | None, None) | (None, Some(_)) => 0.0,
        },
    }
}

/// A hit's knobs as they follow its pad (ADR 0381).
struct Knobs {
    machine: NimbleMachine,
    /// The pad's knobs as last seen: an edit moves only the knobs it
    /// changes, so VARIETY's draw stays on the rest.
    seen: KnobSet,
    /// The reads now, and where they glide.
    at: NimbleReads,
    to: NimbleReads,
    /// How near its target each glide stops slowing, and each knob's law
    /// as a publish reads it.
    near: NimbleReads,
    curves: [Curve; 8],
    glide: Ramp,
    /// The KNOB coefficient a block at the hit's rate.
    coef: f32,
}

impl Knobs {
    /// The pad's knobs `knobs` on `machine`: each changed one's law value
    /// is where its read glides. Another machine (a MACHINE turn on a
    /// ringing hit) moves nothing: the hit plays its own to its end.
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.mod.follow"))]
    fn follow(&mut self, machine: Machine, knobs: &KnobSet) {
        if machine.nimble() != Some(self.machine) {
            return;
        }
        for (kn, curve) in Knob::ALL.into_iter().zip(self.curves) {
            let value = knobs.get(kn);
            if value != self.seen.get(kn)
                && let Some(read) = curve.at(value)
            {
                self.to.set(kn, read);
                self.near.set(kn, curve.near(read));
                self.glide = Ramp::Moving;
            }
        }
        self.seen = *knobs;
    }

    /// A block of the glide: each read a step closer, landing exactly on
    /// its target at the pace it had `near` it, so it lands without a
    /// step.
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.mod.ease"))]
    fn ease(&mut self) {
        let mut landed = true;
        for kn in Knob::ALL {
            let (at, to) = (self.at.get(kn), self.to.get(kn));
            let left = to - at;
            let pace = left.abs().max(self.near.get(kn)) * (1.0 - self.coef);
            if left.abs() <= pace {
                self.at.set(kn, to);
            } else {
                self.at.set(kn, at + pace.copysign(left));
                landed = false;
            }
        }
        if landed {
            self.glide = Ramp::Still;
        }
    }
}

/// A NIMBLE hit, in place in its voice's kernel slot.
pub struct Nimble {
    /// Read by bank 1 with no door call.
    pub(super) ringing: Ringing,
    voice: Voice,
    knobs: Knobs,
    strike: Strike,
}

impl Nimble {
    /// Whether it has rung out: a field, so bank 1 reads it without a
    /// call into bank 2.
    #[inline(always)]
    pub(super) fn finished(&self) -> bool {
        self.ringing == Ringing::Spent
    }
}

/// `params` struck at `level` into `slot`, cutting what played.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.mod.strike"))]
pub fn strike<'a>(
    slot: &'a mut MaybeUninit<Nimble>,
    params: &NimbleParams,
    level: Unit,
    seed: HitSeed,
    sr: SampleRate,
) -> &'a mut Nimble {
    let machine = params.machine();
    let strike = Strike {
        level,
        sr,
        tonal: Ratio::new(libm::exp2f(f32::from(params.pitch().get()) / 12.0)),
    };
    let voice = Voice::new(&typed(machine, params.reads(), strike.tonal), &strike, seed);
    slot.write(Nimble {
        ringing: Ringing::Sounding,
        voice,
        knobs: Knobs {
            machine,
            seen: *params.knobs(),
            at: *params.reads(),
            to: *params.reads(),
            near: NimbleReads::new([0.0; 8]),
            curves: curves(machine),
            glide: Ramp::Still,
            coef: coeff(GlideMs::KNOB, sr.get()),
        },
        strike,
    })
}

/// The hit's next block: a glide's step first, its coefficients ramping
/// across the block.
#[inline(never)]
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.mod.render"))]
pub fn render(hit: &mut Nimble, out: &mut Blk) {
    if hit.ringing == Ringing::Spent {
        out.fill(0.0);
        return;
    }
    match hit.knobs.glide {
        Ramp::Moving => glide(hit),
        Ramp::Still => hit.voice.land(),
    }
    hit.voice.render(out);
    if hit.voice.spent() && out.iter().all(|x| x.abs() < parts::FLOOR) {
        hit.ringing = Ringing::Spent;
    }
}

/// A gliding block's step: the reads a step on, the kernel's coefficients
/// ramping to theirs. Per block, built for size (ADR 0267).
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.mod.glide"))]
fn glide(hit: &mut Nimble) {
    hit.knobs.ease();
    let params = typed(hit.knobs.machine, &hit.knobs.at, hit.strike.tonal);
    hit.voice.retarget(&params, &hit.strike);
}

/// The hit's pad published `machine` and `knobs`: its live edits.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.mod.follow"))]
pub fn follow(hit: &mut Nimble, machine: Machine, knobs: &KnobSet) {
    hit.knobs.follow(machine, knobs);
}

/// What bank 1 may call of NIMBLE (ADR 0381): bank 2's with `bank2`.
#[repr(C)]
pub struct NimbleDoor {
    spec: fn(NimbleMachine) -> &'static MachineSpec,
    strike: for<'a> fn(
        &'a mut MaybeUninit<Nimble>,
        &NimbleParams,
        Unit,
        HitSeed,
        SampleRate,
    ) -> &'a mut Nimble,
    render: fn(&mut Nimble, &mut Blk),
    follow: fn(&mut Nimble, Machine, &KnobSet),
}

impl NimbleDoor {
    pub const DOOR: NimbleDoor = NimbleDoor {
        spec,
        strike,
        render,
        follow,
    };

    #[inline(always)]
    pub fn spec(&self, hit: NimbleMachine) -> &'static MachineSpec {
        (self.spec)(hit)
    }

    #[inline(always)]
    pub fn strike<'a>(
        &self,
        slot: &'a mut MaybeUninit<Nimble>,
        params: &NimbleParams,
        level: Unit,
        seed: HitSeed,
        sr: SampleRate,
    ) -> &'a mut Nimble {
        (self.strike)(slot, params, level, seed, sr)
    }

    #[inline(always)]
    pub fn render(&self, hit: &mut Nimble, out: &mut Blk) {
        (self.render)(hit, out)
    }

    #[inline(always)]
    pub fn follow(&self, hit: &mut Nimble, machine: Machine, knobs: &KnobSet) {
        (self.follow)(hit, machine, knobs)
    }
}

#[cfg(test)]
mod tests;
