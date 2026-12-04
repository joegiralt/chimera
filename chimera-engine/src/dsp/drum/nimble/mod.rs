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
    fn retarget(&mut self, p: &Typed, s: &Strike) {
        match (self, p) {
            (Voice::Resonator(v), Typed::Resonator(p)) => v.retarget(p, s),
            (Voice::Snare(v), Typed::Snare(p)) => v.retarget(p, s),
            (Voice::Hat(v), Typed::Hat(p)) => v.retarget(p, s),
            (Voice::Clap(v), Typed::Clap(p)) => v.retarget(p, s),
            (Voice::Resonator(_) | Voice::Snare(_) | Voice::Hat(_) | Voice::Clap(_), _) => {}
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

    fn render(&mut self, out: &mut Blk) {
        match self {
            Voice::Resonator(v) => v.render(out),
            Voice::Snare(v) => v.render(out),
            Voice::Hat(v) => v.render(out),
            Voice::Clap(v) => v.render(out),
        }
    }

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
pub fn render(n: &mut Nimble, out: &mut Blk) {
    if n.ringing == Ringing::Spent {
        out.fill(0.0);
        return;
    }
    match n.knobs.glide {
        Glide::Moving => {
            n.knobs.ease();
            let p = typed(n.knobs.machine, &n.knobs.at, n.strike.tonal);
            n.voice.retarget(&p, &n.strike);
        }
        Glide::Still => n.voice.land(),
    }
    n.voice.render(out);
    if n.voice.spent() && out.iter().all(|v| v.abs() < parts::FLOOR) {
        n.ringing = Ringing::Spent;
    }
}

/// The hit's pad published `machine` and `knobs`: its live edits.
#[inline(never)]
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
mod tests {
    extern crate std;

    use super::super::kernel::KernelState;
    use super::super::laws::resolve;
    use super::super::types::{HitSeed, KnobSet, NimbleMachine, SampleRate};
    use crate::Velocity;

    /// Each machine at its defaults, struck at 127: its peak (dBFS) and
    /// its length (ms) to its end.
    fn hit(n: NimbleMachine) -> (f32, usize) {
        let m = n.machine();
        let p = resolve(m, &KnobSet::defaults(m));
        let mut k = KernelState::strike(p, Velocity::MAX, HitSeed::new(7), SampleRate::HW);
        let (mut peak, mut blocks) = (0.0f32, 0);
        while !k.finished() && blocks < 3 * 750 {
            let mut b = [0.0; crate::hw::BLOCK_SIZE];
            k.render(&mut b);
            peak = b.iter().fold(peak, |a, v| a.max(v.abs()));
            blocks += 1;
        }
        (20.0 * peak.log10(), blocks * 64 / 48)
    }

    /// Every machine sounds near the prototype's level the owner heard
    /// and ends.
    #[test]
    fn each_machine_sounds_and_ends() {
        for n in NimbleMachine::ALL {
            let (db, ms) = hit(n);
            std::println!("{n:?}: {db:.1} dBFS, {ms} ms");
            assert!(db > -20.0 && db < 1.0, "{n:?} {db}");
            assert!(ms < 3000, "{n:?} rings on");
        }
    }
}
