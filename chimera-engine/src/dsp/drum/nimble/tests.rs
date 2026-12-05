// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! NIMBLE's kernels (ADR 0381): the settings the owner heard play as the
//! prototypes did, every knob changes the sound and moves a ringing hit,
//! and a live edit glides its reads and ramps every coefficient a sample.

extern crate std;

use core::mem::MaybeUninit;
use std::vec::Vec;

use super::super::laws::{KernelParams, KnobReads, NimbleParams, resolve, resolve_reads};
use super::super::types::{HitSeed, Knob, KnobSet, KnobValue, Machine, NimbleMachine, SampleRate};
use super::{Glide, Nimble, Ringing, follow, render, spec, strike};
use crate::dsp::Unit;
use crate::hw::BLOCK_SIZE;
use chimera_midi::value::U7;

type Blk = [f32; BLOCK_SIZE];

fn knobs(values: [u8; 8]) -> KnobSet {
    KnobSet::new(values.map(|x| KnobValue::new(U7::new(x).expect("0..=127"))))
}

fn params(machine: NimbleMachine, set: &KnobSet) -> NimbleParams {
    let KernelParams::Nimble(params) = resolve(machine.machine(), set) else {
        panic!("{machine:?} resolved to another kernel");
    };
    params
}

fn hit_of(params: &NimbleParams) -> Nimble {
    let mut slot = MaybeUninit::uninit();
    strike(
        &mut slot,
        params,
        Unit::ONE,
        HitSeed::new(7),
        SampleRate::HW,
    );
    // SAFETY: `strike` writes the whole `Nimble`.
    unsafe { slot.assume_init() }
}

fn hit(machine: NimbleMachine, set: &KnobSet) -> Nimble {
    hit_of(&params(machine, set))
}

/// `n` to its end, at most `seconds`.
fn play(hit: &mut Nimble, seconds: f32) -> Vec<f32> {
    let mut out = Vec::new();
    while hit.ringing == Ringing::Sounding && (out.len() as f32) < seconds * 48_000.0 {
        let mut block: Blk = [0.0; BLOCK_SIZE];
        render(hit, &mut block);
        out.extend_from_slice(&block);
    }
    out
}

fn db(x: f32) -> f32 {
    20.0 * libm::log10f(x.max(1e-12))
}

/// Peak and RMS (dB) and the time (ms) its 5 ms RMS stays within 40 dB of
/// its loudest: the drum-lines probe's measures.
fn shape(x: &[f32]) -> (f32, f32, usize) {
    let peak = x.iter().fold(0.0f32, |most, v| most.max(v.abs()));
    let rms = libm::sqrtf(x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32);
    let win: Vec<f32> = x
        .chunks(240)
        .map(|chunk| libm::sqrtf(chunk.iter().map(|v| v * v).sum::<f32>() / chunk.len() as f32))
        .collect();
    let top = win.iter().fold(0.0f32, |most, &v| most.max(v));
    let last = win
        .iter()
        .rposition(|&window| window > top * 0.01)
        .unwrap_or(0);
    (db(peak), db(rms), last * 5)
}

// ---------------------------------------------------------------------
// The prototypes the owner heard (drum-lines, 2026-12-04), as they ran:
// 48 kHz, knobs 0..1, the same expressions in the same order.

mod proto {
    extern crate std;

    use core::f32::consts::{PI, TAU};
    const FS: f32 = 48_000.0;

    fn expo(knob: f32, lo: f32, hi: f32) -> f32 {
        lo * libm::powf(hi / lo, knob)
    }
    fn t60(time: f32) -> f32 {
        libm::expf(-6.907_755 / (time.max(1e-4) * FS))
    }
    fn tau(time: f32) -> f32 {
        libm::expf(-1.0 / (time.max(1e-5) * FS))
    }
    fn noise(state: &mut u32) -> f32 {
        *state ^= *state << 13;
        *state ^= *state >> 17;
        *state ^= *state << 5;
        f32::from_bits(0x4000_0000 | (*state >> 9)) - 3.0
    }
    fn soft(x: f32) -> f32 {
        let x = crate::dsp::clampf(x, -1.5, 1.5);
        x - x * x * x * (4.0 / 27.0)
    }
    fn rot(hz: f32) -> f32 {
        2.0 * libm::sinf(PI * hz / FS)
    }
    struct Ring(f32, f32, f32);
    impl Ring {
        fn new(decay: f32) -> Ring {
            Ring(0.0, 1.0, t60(decay))
        }
        fn tick(&mut self, rotation: f32) -> f32 {
            self.0 += rotation * self.1;
            self.1 -= rotation * self.0;
            self.0 *= self.2;
            self.1 *= self.2;
            self.0
        }
    }
    struct Svf([f32; 5]);
    impl Svf {
        fn new(hz: f32, res: f32) -> Svf {
            let gain = libm::tanf(PI * hz.min(0.45 * FS) / FS);
            let damping = 1.0 / res;
            let a1 = 1.0 / (1.0 + gain * (gain + damping));
            Svf([a1, gain * a1, gain * gain * a1, 0.0, 0.0])
        }
        fn band(&mut self, x: f32) -> f32 {
            let [a1, a2, a3, ic1, ic2] = self.0;
            let v3 = x - ic2;
            let v1 = a1 * ic1 + a2 * v3;
            let v2 = ic2 + a2 * ic1 + a3 * v3;
            self.0[3] = 2.0 * v1 - ic1;
            self.0[4] = 2.0 * v2 - ic2;
            v1
        }
    }
    struct Hp1(f32, f32, f32);
    impl Hp1 {
        fn new(hz: f32) -> Hp1 {
            Hp1(libm::expf(-TAU * hz / FS), 0.0, 0.0)
        }
        fn tick(&mut self, x: f32) -> f32 {
            self.2 = self.0 * (self.2 + x - self.1);
            self.1 = x;
            self.2
        }
    }

    /// `NimbleKick`, `samples` of it.
    pub fn kick(knobs: [f32; 6], samples: usize) -> std::vec::Vec<f32> {
        let f0 = expo(knobs[0], 30.0, 120.0);
        let top = f0 * libm::exp2f(4.0 * knobs[2]);
        let mut ring = Ring::new(expo(knobs[1], 0.08, 2.5));
        let (e0, de) = (rot(f0), rot(top) - rot(f0));
        let (mut penv, kp) = (1.0, tau(expo(knobs[3], 0.004, 0.12)));
        let (mut click, kc) = (0.6 * knobs[4], t60(0.004));
        let (mut lp, mut seed, drive) = (0.0, 7u32, 1.0 + 3.0 * knobs[5]);
        (0..samples)
            .map(|_| {
                let rotation = e0 + de * penv;
                penv *= kp;
                let body = ring.tick(rotation);
                let white = noise(&mut seed);
                lp += 0.35 * (white - lp);
                let x = body + lp * click;
                click *= kc;
                0.85 * soft(drive * x)
            })
            .collect()
    }

    /// `NimbleSnare`.
    pub fn snare(knobs: [f32; 6], samples: usize) -> std::vec::Vec<f32> {
        let f0 = expo(knobs[0], 120.0, 320.0);
        let body = expo(knobs[1], 0.05, 0.5);
        let (mut lo, mut hi) = (Ring::new(body), Ring::new(0.6 * body));
        let (e_lo, e_hi, de) = (rot(f0), rot(1.83 * f0), rot(1.5 * f0) - rot(f0));
        let (mut penv, kp) = (1.0, tau(0.008));
        let (bal, mut snap, ks) = (knobs[5], 0.9 * knobs[2], t60(expo(knobs[3], 0.05, 0.6)));
        let mut hp = Hp1::new(expo(knobs[4], 400.0, 4000.0));
        let (mut lp, lp_a, mut seed) = (0.0, 1.0 - libm::expf(-TAU * 9000.0 / FS), 7u32);
        (0..samples)
            .map(|_| {
                let bend = de * penv;
                penv *= kp;
                let lower = lo.tick(e_lo + bend);
                let upper = hi.tick(e_hi + 1.83 * bend);
                let white = noise(&mut seed);
                lp += lp_a * (white - lp);
                let wires = hp.tick(lp) * snap;
                snap *= ks;
                0.95 * soft(0.8 * (lower + bal * (upper - lower)) + wires)
            })
            .collect()
    }

    /// `NimbleHat`.
    pub fn hat(knobs: [f32; 6], samples: usize) -> std::vec::Vec<f32> {
        const RATIOS: [f32; 6] = [1.0, 1.4827, 1.8003, 2.5460, 2.6303, 3.8968];
        let f0 = expo(knobs[0], 150.0, 450.0);
        let inc = RATIOS.map(|ratio| (f0 * ratio / FS * (2.0 * crate::dsp::TWO_POW_31)) as u32);
        let mut ph = [
            0,
            0x3000_0000,
            0x7000_0000,
            0x1000_0000,
            0x9000_0000,
            0x5000_0000u32,
        ];
        let mut bp = Svf::new(expo(knobs[2], 5000.0, 11000.0), 1.4);
        let mut hp = Hp1::new(expo(knobs[5], 3000.0, 9000.0));
        let (mut env, ke, nz, mut seed) =
            (1.0, t60(expo(knobs[1], 0.02, 1.2)), 0.5 * knobs[4], 7u32);
        (0..samples)
            .map(|_| {
                let mut sum = 0i32;
                for square in 0..6 {
                    ph[square] = ph[square].wrapping_add(inc[square]);
                    sum += (ph[square] >> 31) as i32;
                }
                let x = (sum as f32 - 3.0) * (1.0 / 3.0) + nz * noise(&mut seed);
                let sample = 1.5 * env * hp.tick(bp.band(x));
                env *= ke;
                sample
            })
            .collect()
    }

    /// `NimbleClap`.
    pub fn clap(knobs: [f32; 6], samples: usize) -> std::vec::Vec<f32> {
        let mut bp = Svf::new(expo(knobs[0], 700.0, 2500.0), expo(knobs[5], 1.0, 4.0));
        let gap = (expo(knobs[3], 0.005, 0.02) * FS) as u32;
        let claps = 2 + (knobs[2] * 4.99) as u32;
        let (mut burst, kb, mut tail, kt) = (1.0, tau(0.0035), 0.0, t60(expo(knobs[1], 0.1, 0.9)));
        let (last, mut seed) = (gap * (claps - 1), 7u32);
        (0..samples as u32)
            .map(|at| {
                if at <= last && at % gap == 0 {
                    burst = 1.0;
                    if at == last {
                        tail = knobs[4];
                    }
                }
                let sample = 1.1 * bp.band(noise(&mut seed)) * (burst + tail);
                burst *= kb;
                tail *= kt;
                sample
            })
            .collect()
    }
}

/// The prototype's knobs, 0..127, as it read them.
fn unit(values: [u8; 6]) -> [f32; 6] {
    values.map(|x| f32::from(x) / 127.0)
}

/// The settings the owner heard play as the prototypes did: the same
/// peak and RMS within 0.5 dB and the same length within 10 %. The knobs
/// whose range runs past the prototype's sit where its value was.
#[test]
fn the_heard_settings_play_as_the_prototypes() {
    type Proto = fn([f32; 6], usize) -> Vec<f32>;
    type Case = (&'static str, NimbleMachine, [u8; 8], Proto, [u8; 6]);
    let cases: [Case; 6] = [
        (
            "BD 808",
            NimbleMachine::Bd,
            [40, 70, 20, 30, 25, 10, 77, 45],
            proto::kick,
            [40, 70, 20, 30, 25, 10],
        ),
        (
            "BD 909",
            NimbleMachine::Bd,
            [55, 45, 70, 25, 60, 40, 77, 45],
            proto::kick,
            [55, 45, 70, 25, 60, 40],
        ),
        (
            "SD",
            NimbleMachine::Sd,
            NimbleMachine::Sd.defaults(),
            proto::snare,
            [50, 45, 60, 50, 35, 40],
        ),
        (
            "HAT closed",
            NimbleMachine::Hat,
            [64, 20, 94, 64, 20, 96, 47, 0],
            proto::hat,
            [64, 20, 100, 0, 20, 70],
        ),
        (
            "HAT open",
            NimbleMachine::Hat,
            [64, 80, 94, 64, 20, 96, 47, 0],
            proto::hat,
            [64, 80, 100, 0, 20, 70],
        ),
        (
            "CLAP",
            NimbleMachine::Clap,
            NimbleMachine::Clap.defaults(),
            proto::clap,
            [60, 50, 60, 50, 70, 40],
        ),
    ];
    for (name, machine, ours, proto, theirs) in cases {
        let got = play(&mut hit(machine, &knobs(ours)), 3.0);
        let want = proto(unit(theirs), got.len());
        let (ours_shape, theirs_shape) = (shape(&got), shape(&want));
        std::println!("{name}: ours {ours_shape:?}, the prototype's {theirs_shape:?}");
        assert!(
            (ours_shape.0 - theirs_shape.0).abs() < 0.5,
            "{name} peak {ours_shape:?} {theirs_shape:?}"
        );
        assert!(
            (ours_shape.1 - theirs_shape.1).abs() < 0.5,
            "{name} RMS {ours_shape:?} {theirs_shape:?}"
        );
        let (ours_ms, theirs_ms) = (ours_shape.2 as f32, theirs_shape.2 as f32);
        assert!(
            (ours_ms - theirs_ms).abs() <= 0.1 * theirs_ms + 10.0,
            "{name} length {ours_shape:?} {theirs_shape:?}"
        );
    }
}

/// Every machine at its defaults sounds and rings out.
#[test]
fn each_machine_sounds_and_ends() {
    for machine in NimbleMachine::ALL {
        let x = play(
            &mut hit(machine, &KnobSet::defaults(machine.machine())),
            4.0,
        );
        let (peak, _, ms) = shape(&x);
        std::println!("{machine:?}: {peak:.1} dBFS, {ms} ms");
        assert!(peak > -20.0 && peak < 1.0, "{machine:?} {peak}");
        assert!(x.len() < 4 * 48_000, "{machine:?} rings on");
    }
}

/// `set` with knob `k` moved 40 away from its default, toward the far end.
fn moved(machine: NimbleMachine, knob: Knob) -> KnobSet {
    let mut set = KnobSet::defaults(machine.machine());
    let at = set.get(knob).get().get();
    let to = if at < 64 { at + 40 } else { at - 40 };
    set.set(knob, KnobValue::new(U7::new(to).expect("0..=127")));
    set
}

fn knobs_of(machine: NimbleMachine) -> impl Iterator<Item = Knob> {
    Knob::ALL
        .into_iter()
        .filter(move |&knob| spec(machine).knob(knob).is_some())
}

fn differ(left: &[f32], right: &[f32]) -> f32 {
    let longest = left.len().max(right.len());
    (0..longest)
        .map(|at| {
            (left.get(at).copied().unwrap_or(0.0) - right.get(at).copied().unwrap_or(0.0)).abs()
        })
        .fold(0.0, f32::max)
}

/// Every knob of every machine changes its hit.
#[test]
fn every_knob_changes_the_sound() {
    for machine in NimbleMachine::ALL {
        let base = play(
            &mut hit(machine, &KnobSet::defaults(machine.machine())),
            3.0,
        );
        for knob in knobs_of(machine) {
            let x = play(&mut hit(machine, &moved(machine, knob)), 3.0);
            assert!(
                differ(&base, &x) > 1e-3,
                "{machine:?} {knob:?} changes nothing"
            );
        }
    }
}

/// Every knob moves a ringing hit: turned a block in (BD's 4 ms click is
/// spent by 5 ms, so its CLICK moves it a little: the KNOB glide is 30
/// ms), the rest of the hit is not the hit left alone.
#[test]
fn every_knob_moves_a_ringing_hit() {
    for machine in NimbleMachine::ALL {
        let set = KnobSet::defaults(machine.machine());
        let mut alone = hit(machine, &set);
        let still = play(&mut alone, 1.0);
        for knob in knobs_of(machine) {
            let mut struck = hit(machine, &set);
            let mut x = Vec::new();
            for block in 0..still.len() / BLOCK_SIZE {
                if block == 1 {
                    follow(&mut struck, machine.machine(), &moved(machine, knob));
                }
                let mut out: Blk = [0.0; BLOCK_SIZE];
                render(&mut struck, &mut out);
                x.extend_from_slice(&out);
            }
            assert!(
                differ(&still, &x) > 1e-6,
                "{machine:?} {knob:?} is not live: {}",
                differ(&still, &x)
            );
        }
    }
}

/// A live edit, every knob turned at once: each block the kernel's
/// coefficients ramp a sample from where they were to where the glide
/// has reached, landing on it by the block's end; the glide only closes
/// on the knobs' law values, and lands on them exactly. A kernel that
/// stepped a coefficient at the block, or never moved it, fails.
#[test]
fn a_live_edit_ramps_every_coefficient_a_sample() {
    for machine in NimbleMachine::ALL {
        let mut struck = hit(machine, &KnobSet::defaults(machine.machine()));
        let far = knobs([100, 110, 90, 100, 100, 90, 100, 100]);
        let mut block: Blk = [0.0; BLOCK_SIZE];
        render(&mut struck, &mut block);
        follow(&mut struck, machine.machine(), &far);
        let to = params(machine, &far);
        let (mut was, _) = struck.voice.ramp();
        let mut moved_any = false;
        for count in 0..400 {
            if struck.ringing == Ringing::Spent {
                break;
            }
            let gap_before: Vec<f32> = (0..8)
                .map(|at| {
                    (struck.knobs.at.get(Knob::ALL[at]) - to.reads().get(Knob::ALL[at])).abs()
                })
                .collect();
            render(&mut struck, &mut block);
            let (now, target) = struck.voice.ramp();
            for (at, (&now_value, &target_value)) in now.iter().zip(&target).enumerate() {
                assert!(
                    (now_value - target_value).abs() <= 1e-4 * target_value.abs() + 1e-6,
                    "{machine:?} block {count} coefficient {at}: {now_value} short of {target_value}"
                );
            }
            moved_any |= now != was;
            was = now;
            for (at, before) in gap_before.into_iter().enumerate() {
                let kn = Knob::ALL[at];
                let after = (struck.knobs.at.get(kn) - to.reads().get(kn)).abs();
                assert!(after <= before, "{machine:?} {kn:?} glides away");
            }
        }
        assert!(moved_any, "{machine:?} never moved");
        if struck.ringing == Ringing::Sounding {
            assert_eq!(
                struck.knobs.glide,
                Glide::Still,
                "{machine:?} still gliding"
            );
            assert_eq!(
                struck.knobs.at,
                *to.reads(),
                "{machine:?} short of the laws"
            );
        }
    }
}

/// A publish of another machine on the pad (a MACHINE turn while it
/// rings) moves nothing: the hit plays its own to its end.
#[test]
fn another_machine_moves_nothing() {
    let set = KnobSet::defaults(Machine::NimbleBd);
    let mut alone = hit(NimbleMachine::Bd, &set);
    let mut turned = hit(NimbleMachine::Bd, &set);
    follow(&mut turned, Machine::NimbleSd, &knobs([127; 8]));
    assert_eq!(turned.knobs.glide, Glide::Still);
    assert_eq!(play(&mut alone, 1.0), play(&mut turned, 1.0));
}

/// VARIETY's draw stays on every knob a live edit doesn't change.
#[test]
fn an_edit_keeps_the_draw_on_the_other_knobs() {
    let machine = Machine::NimbleBd;
    let set = KnobSet::defaults(machine);
    let mut reads = KnobReads::of(machine, &set);
    let drawn = reads.law_of(Knob::B) * 1.1;
    reads.set(Knob::B, drawn, None);
    let KernelParams::Nimble(params) = resolve_reads(machine, &set, reads) else {
        panic!("a NIMBLE machine");
    };
    let mut hit = hit_of(&params);
    let mut edit = set;
    edit.set(Knob::A, KnobValue::new(U7::new(90).expect("0..=127")));
    follow(&mut hit, machine, &edit);
    let _: Vec<f32> = play(&mut hit, 0.5);
    assert_eq!(hit.knobs.to.get(Knob::B), drawn);
    assert_eq!(
        hit.knobs.to.get(Knob::A),
        spec(NimbleMachine::Bd)
            .knob(Knob::A)
            .map(|knob| knob.law.at(edit.get(Knob::A)))
            .unwrap_or(0.0)
    );
}
