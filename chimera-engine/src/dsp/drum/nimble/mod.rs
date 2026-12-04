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
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.mod.new.63"))]
    fn new(p: &Typed, s: &Strike, seed: HitSeed) -> Voice {
        match p {
            Typed::Resonator(p) => Voice::Resonator(reson::Resonator::new(p, s, seed)),
            Typed::Snare(p) => Voice::Snare(snare::Snare::new(p, s, seed)),
            Typed::Hat(p) => Voice::Hat(hat::Hat::new(p, s, seed)),
            Typed::Clap(p) => Voice::Clap(clap::Clap::new(p, s, seed)),
        }
    }

    /// Its coefficients ramp to `p`'s over the next block; `p` is always
    /// its own kernel's (`typed` of its machine).
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_nimble.mod.retarget.76")
    )]
    fn retarget(&mut self, p: &Typed, s: &Strike) {
        match (self, p) {
            (Voice::Resonator(v), Typed::Resonator(p)) => v.retarget(p, s),
            (Voice::Snare(v), Typed::Snare(p)) => v.retarget(p, s),
            (Voice::Hat(v), Typed::Hat(p)) => v.retarget(p, s),
            (Voice::Clap(v), Typed::Clap(p)) => v.retarget(p, s),
            (Voice::Resonator(_) | Voice::Snare(_) | Voice::Hat(_) | Voice::Clap(_), _) => {}
        }
    }

    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.mod.land.86"))]
    /// Its coefficients now and their ramp's target: the tests'.
    #[cfg(test)]
    fn ramp(&self) -> (std::vec::Vec<f32>, std::vec::Vec<f32>) {
        fn both<'a>(
            (now, to): (impl Iterator<Item = f32>, impl Iterator<Item = f32>),
        ) -> (std::vec::Vec<f32>, std::vec::Vec<f32>) {
            (now.collect(), to.collect())
        }
        match self {
            Voice::Resonator(v) => both((v.ramp().0.values(), v.ramp().1.values())),
            Voice::Snare(v) => both((v.ramp().0.values(), v.ramp().1.values())),
            Voice::Hat(v) => both((v.ramp().0.values(), v.ramp().1.values())),
            Voice::Clap(v) => both((v.ramp().0.values(), v.ramp().1.values())),
        }
    }

    fn land(&mut self) {
        match self {
            Voice::Resonator(v) => v.land(),
            Voice::Snare(v) => v.land(),
            Voice::Hat(v) => v.land(),
            Voice::Clap(v) => v.land(),
        }
    }

    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_nimble.mod.render.95")
    )]
    fn render(&mut self, out: &mut Blk) {
        match self {
            Voice::Resonator(v) => v.render(out),
            Voice::Snare(v) => v.render(out),
            Voice::Hat(v) => v.render(out),
            Voice::Clap(v) => v.render(out),
        }
    }

    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_nimble.mod.spent.104")
    )]
    fn spent(&self) -> bool {
        match self {
            Voice::Resonator(v) => v.spent(),
            Voice::Snare(v) => v.spent(),
            Voice::Hat(v) => v.spent(),
            Voice::Clap(v) => v.spent(),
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
    k: f32,
}

impl Knobs {
    /// The pad's knobs `knobs` on `machine`: each changed one's law value
    /// is where its read glides. Another machine (a MACHINE turn on a
    /// ringing hit) moves nothing: the hit plays its own to its end.
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_nimble.mod.follow.144")
    )]
    fn follow(&mut self, machine: Machine, knobs: &KnobSet) {
        if machine.nimble() != Some(self.machine) {
            return;
        }
        let laws = spec(self.machine);
        for kn in Knob::ALL {
            let v = knobs.get(kn);
            if v != self.seen.get(kn)
                && let Some(ks) = laws.knob(kn)
            {
                self.to.set(kn, ks.law.at(v));
                self.glide = Glide::Moving;
            }
        }
        self.seen = *knobs;
    }

    /// A block of the glide: each read a step closer, landing exactly.
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_nimble.mod.ease.164")
    )]
    fn ease(&mut self) {
        let mut landed = true;
        for kn in Knob::ALL {
            let (at, to) = (self.at.get(kn), self.to.get(kn));
            let next = to + (at - to) * self.k;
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

/// `p` struck at `level` into `slot`, cutting what played.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_nimble.mod.strike.203")
)]
pub fn strike<'a>(
    slot: &'a mut MaybeUninit<Nimble>,
    p: &NimbleParams,
    level: Unit,
    seed: HitSeed,
    sr: SampleRate,
) -> &'a mut Nimble {
    let machine = p.machine();
    let strike = Strike {
        level,
        sr,
        tonal: Ratio::new(libm::exp2f(f32::from(p.pitch().get()) / 12.0)),
    };
    let voice = Voice::new(&typed(machine, p.reads(), strike.tonal), &strike, seed);
    slot.write(Nimble {
        ringing: Ringing::Sounding,
        voice,
        knobs: Knobs {
            machine,
            seen: *p.knobs(),
            at: *p.reads(),
            to: *p.reads(),
            glide: Glide::Still,
            k: coeff(GlideMs::KNOB, sr.get()),
        },
        strike,
    })
}

/// The hit's next block: a glide's step first, its coefficients ramping
/// across the block.
#[inline(never)]
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_nimble.mod.render.235")
)]
pub fn render(n: &mut Nimble, out: &mut Blk) {
    if n.ringing == Ringing::Spent {
        out.fill(0.0);
        return;
    }
    match n.knobs.glide {
        Glide::Moving => glide(n),
        Glide::Still => n.voice.land(),
    }
    n.voice.render(out);
    if n.voice.spent() && out.iter().all(|v| v.abs() < parts::FLOOR) {
        n.ringing = Ringing::Spent;
    }
}

/// A gliding block's step: the reads a step on, the kernel's coefficients
/// ramping to theirs. Per block, built for size (ADR 0267).
#[inline(never)]
#[optimize(size)]
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_nimble.mod.glide.254")
)]
fn glide(n: &mut Nimble) {
    n.knobs.ease();
    let p = typed(n.knobs.machine, &n.knobs.at, n.strike.tonal);
    n.voice.retarget(&p, &n.strike);
}

/// The hit's pad published `machine` and `knobs`: its live edits.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_nimble.mod.follow.263")
)]
pub fn follow(n: &mut Nimble, machine: Machine, knobs: &KnobSet) {
    n.knobs.follow(machine, knobs);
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
    pub fn spec(&self, n: NimbleMachine) -> &'static MachineSpec {
        (self.spec)(n)
    }

    #[inline(always)]
    pub fn strike<'a>(
        &self,
        slot: &'a mut MaybeUninit<Nimble>,
        p: &NimbleParams,
        level: Unit,
        seed: HitSeed,
        sr: SampleRate,
    ) -> &'a mut Nimble {
        (self.strike)(slot, p, level, seed, sr)
    }

    #[inline(always)]
    pub fn render(&self, n: &mut Nimble, out: &mut Blk) {
        (self.render)(n, out)
    }

    #[inline(always)]
    pub fn follow(&self, n: &mut Nimble, machine: Machine, knobs: &KnobSet) {
        (self.follow)(n, machine, knobs)
    }
}

#[cfg(test)]
mod tests;
