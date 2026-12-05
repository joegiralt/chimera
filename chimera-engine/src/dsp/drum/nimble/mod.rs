// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! NIMBLE (ADR 0381): DRUM's cheap line, six machines on four kernels,
//! clean-room ports of the drum-lines prototypes the owner heard
//! (2026-12-04), each credited in its kernel. Bank 2's (`bank2.x` globs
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
mod hat;
mod parts;
mod reson;
mod snare;
mod specs;

use core::mem::MaybeUninit;

pub use specs::spec;

use self::specs::{Typed, typed};
use super::kernel::Blk;
use super::laws::{MachineSpec, NimbleParams, NimbleReads};
use super::types::{HitSeed, Knob, KnobSet, Machine, NimbleMachine, Ratio, SampleRate};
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
            (Voice::Resonator(_) | Voice::Snare(_) | Voice::Hat(_) | Voice::Clap(_), _) => {}
        }
    }

    /// Its coefficients now and their ramp's target: the tests'.
    #[cfg(test)]
    fn ramp(&self) -> (std::vec::Vec<f32>, std::vec::Vec<f32>) {
        fn both(
            (now, to): (impl Iterator<Item = f32>, impl Iterator<Item = f32>),
        ) -> (std::vec::Vec<f32>, std::vec::Vec<f32>) {
            (now.collect(), to.collect())
        }
        match self {
            Voice::Resonator(kernel) => both((kernel.ramp().0.values(), kernel.ramp().1.values())),
            Voice::Snare(kernel) => both((kernel.ramp().0.values(), kernel.ramp().1.values())),
            Voice::Hat(kernel) => both((kernel.ramp().0.values(), kernel.ramp().1.values())),
            Voice::Clap(kernel) => both((kernel.ramp().0.values(), kernel.ramp().1.values())),
        }
    }

    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.mod.land"))]
    fn land(&mut self) {
        match self {
            Voice::Resonator(kernel) => kernel.land(),
            Voice::Snare(kernel) => kernel.land(),
            Voice::Hat(kernel) => kernel.land(),
            Voice::Clap(kernel) => kernel.land(),
        }
    }

    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.mod.render"))]
    fn render(&mut self, out: &mut Blk) {
        match self {
            Voice::Resonator(kernel) => kernel.render(out),
            Voice::Snare(kernel) => kernel.render(out),
            Voice::Hat(kernel) => kernel.render(out),
            Voice::Clap(kernel) => kernel.render(out),
        }
    }

    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.mod.spent"))]
    fn spent(&self) -> bool {
        match self {
            Voice::Resonator(kernel) => kernel.spent(),
            Voice::Snare(kernel) => kernel.spent(),
            Voice::Hat(kernel) => kernel.spent(),
            Voice::Clap(kernel) => kernel.spent(),
        }
    }
}

/// Whether a hit's knob reads glide toward a live edit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Glide {
    Still,
    Moving,
}

/// Closer than this share of its target, a read lands on it.
const LAND: f32 = 1e-5;

/// A hit's knobs as they follow its pad (ADR 0381).
struct Knobs {
    machine: NimbleMachine,
    /// The pad's knobs as last seen: an edit moves only the knobs it
    /// changes, so VARIETY's draw stays on the rest.
    seen: KnobSet,
    /// The reads now, and where they glide.
    at: NimbleReads,
    to: NimbleReads,
    glide: Glide,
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
        let laws = spec(self.machine);
        for kn in Knob::ALL {
            let value = knobs.get(kn);
            if value != self.seen.get(kn)
                && let Some(ks) = laws.knob(kn)
            {
                self.to.set(kn, ks.law.at(value));
                self.glide = Glide::Moving;
            }
        }
        self.seen = *knobs;
    }

    /// A block of the glide: each read a step closer, landing exactly.
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.mod.ease"))]
    fn ease(&mut self) {
        let mut landed = true;
        for kn in Knob::ALL {
            let (at, to) = (self.at.get(kn), self.to.get(kn));
            let next = to + (at - to) * self.coef;
            if (next - to).abs() <= LAND * to.abs() + f32::MIN_POSITIVE {
                self.at.set(kn, to);
            } else {
                self.at.set(kn, next);
                landed = false;
            }
        }
        if landed {
            self.glide = Glide::Still;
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
            glide: Glide::Still,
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
        Glide::Moving => glide(hit),
        Glide::Still => hit.voice.land(),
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
