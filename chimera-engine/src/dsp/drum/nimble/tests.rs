// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! NIMBLE's kernels (ADR 0381): the settings the owner heard play as the
//! prototypes did, every knob changes the sound and moves a ringing hit,
//! and a live edit glides its reads and ramps every coefficient a sample.

extern crate std;

use core::mem::MaybeUninit;
use std::vec::Vec;

use super::super::laws::{KernelParams, KnobReads, NimbleParams, resolve, resolve_reads};
use super::super::types::{
    HitSeed, Knob, KnobSet, KnobValue, Machine, NimbleMachine, Ratio, SampleRate,
};
use super::parts::Ramp;
use super::specs::{Typed, typed};
use super::{Nimble, Ringing, follow, render, spec, strike};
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

    /// `NimbleKick`'s settings, worked out: the prototype's laws on its
    /// knobs (`of_knobs`), or any other values (a null against ours).
    pub struct Kick {
        pub f0: f32,
        pub top: f32,
        pub decay: f32,
        pub sweep_time: f32,
        pub click: f32,
        pub click_lp: f32,
        pub click_t60: f32,
        pub drive: f32,
    }

    impl Kick {
        pub fn of_knobs(knobs: [f32; 6]) -> Kick {
            let f0 = expo(knobs[0], 30.0, 120.0);
            Kick {
                f0,
                top: f0 * libm::exp2f(4.0 * knobs[2]),
                decay: expo(knobs[1], 0.08, 2.5),
                sweep_time: expo(knobs[3], 0.004, 0.12),
                click: 0.6 * knobs[4],
                click_lp: 0.35,
                click_t60: 0.004,
                drive: 1.0 + 3.0 * knobs[5],
            }
        }
    }

    /// `NimbleKick`, `samples` of it.
    pub fn kick(knobs: [f32; 6], samples: usize) -> std::vec::Vec<f32> {
        kick_with(&Kick::of_knobs(knobs), samples)
    }

    pub fn kick_with(set: &Kick, samples: usize) -> std::vec::Vec<f32> {
        let mut ring = Ring::new(set.decay);
        let (e0, de) = (rot(set.f0), rot(set.top) - rot(set.f0));
        let (mut penv, kp) = (1.0, tau(set.sweep_time));
        let (mut click, kc) = (set.click, t60(set.click_t60));
        let (mut lp, mut seed) = (0.0, 7u32);
        (0..samples)
            .map(|_| {
                let rotation = e0 + de * penv;
                penv *= kp;
                let body = ring.tick(rotation);
                let white = noise(&mut seed);
                lp += set.click_lp * (white - lp);
                let x = body + lp * click;
                click *= kc;
                0.85 * soft(set.drive * x)
            })
            .collect()
    }

    /// `NimbleSnare`'s settings: the heads at 1 : 1.83, the upper's decay
    /// 0.6 of the lower's, bent down a fifth over 8 ms, the wires' low-pass
    /// at 9 kHz, unless set.
    pub struct Snare {
        pub f0: f32,
        pub decay: f32,
        pub snap: f32,
        pub snap_decay: f32,
        pub tone: f32,
        pub balance: f32,
        pub bend: f32,
        pub low_pass: f32,
    }

    impl Snare {
        pub fn of_knobs(knobs: [f32; 6]) -> Snare {
            Snare {
                f0: expo(knobs[0], 120.0, 320.0),
                decay: expo(knobs[1], 0.05, 0.5),
                snap: 0.9 * knobs[2],
                snap_decay: expo(knobs[3], 0.05, 0.6),
                tone: expo(knobs[4], 400.0, 4000.0),
                balance: knobs[5],
                bend: 1.5,
                low_pass: 9000.0,
            }
        }
    }

    /// `NimbleSnare`.
    pub fn snare(knobs: [f32; 6], samples: usize) -> std::vec::Vec<f32> {
        snare_with(&Snare::of_knobs(knobs), samples)
    }

    pub fn snare_with(set: &Snare, samples: usize) -> std::vec::Vec<f32> {
        let f0 = set.f0;
        let (mut lo, mut hi) = (Ring::new(set.decay), Ring::new(0.6 * set.decay));
        let (e_lo, e_hi, de) = (rot(f0), rot(1.83 * f0), rot(set.bend * f0) - rot(f0));
        let (mut penv, kp) = (1.0, tau(0.008));
        let (bal, mut snap, ks) = (set.balance, set.snap, t60(set.snap_decay));
        let mut hp = Hp1::new(set.tone);
        let (mut lp, lp_a, mut seed) = (0.0, 1.0 - libm::expf(-TAU * set.low_pass / FS), 7u32);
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

    /// `NimbleHat`'s settings: its squares' increments (a whole turn
    /// 2^32), band-pass, Q, high-pass, decay and noise.
    pub struct Hat {
        pub inc: [u32; 6],
        pub tone: f32,
        pub res: f32,
        pub high_pass: f32,
        pub decay: f32,
        pub noise: f32,
    }

    /// The six squares over the lowest: the TR-808's.
    pub const RATIOS: [f32; 6] = [1.0, 1.4827, 1.8003, 2.5460, 2.6303, 3.8968];

    impl Hat {
        pub fn of_knobs(knobs: [f32; 6]) -> Hat {
            let f0 = expo(knobs[0], 150.0, 450.0);
            Hat {
                inc: RATIOS.map(|ratio| (f0 * ratio / FS * (2.0 * crate::dsp::TWO_POW_31)) as u32),
                tone: expo(knobs[2], 5000.0, 11000.0),
                res: 1.4,
                high_pass: expo(knobs[5], 3000.0, 9000.0),
                decay: expo(knobs[1], 0.02, 1.2),
                noise: 0.5 * knobs[4],
            }
        }
    }

    /// `NimbleHat`.
    pub fn hat(knobs: [f32; 6], samples: usize) -> std::vec::Vec<f32> {
        hat_with(&Hat::of_knobs(knobs), samples)
    }

    pub fn hat_with(set: &Hat, samples: usize) -> std::vec::Vec<f32> {
        let inc = set.inc;
        let mut ph = [
            0,
            0x3000_0000,
            0x7000_0000,
            0x1000_0000,
            0x9000_0000,
            0x5000_0000u32,
        ];
        let mut bp = Svf::new(set.tone, set.res);
        let mut hp = Hp1::new(set.high_pass);
        let (mut env, ke, nz, mut seed) = (1.0, t60(set.decay), set.noise, 7u32);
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

    /// `NimbleClap`'s settings: each clap's fall to 1/e in 3.5 ms unless
    /// set.
    pub struct Clap {
        pub tone: f32,
        pub res: f32,
        pub gap: u32,
        pub claps: u32,
        pub burst: f32,
        pub decay: f32,
        pub tail: f32,
    }

    impl Clap {
        pub fn of_knobs(knobs: [f32; 6]) -> Clap {
            Clap {
                tone: expo(knobs[0], 700.0, 2500.0),
                res: expo(knobs[5], 1.0, 4.0),
                gap: (expo(knobs[3], 0.005, 0.02) * FS) as u32,
                claps: 2 + (knobs[2] * 4.99) as u32,
                burst: 0.0035,
                decay: expo(knobs[1], 0.1, 0.9),
                tail: knobs[4],
            }
        }
    }

    /// `NimbleClap`.
    pub fn clap(knobs: [f32; 6], samples: usize) -> std::vec::Vec<f32> {
        clap_with(&Clap::of_knobs(knobs), samples)
    }

    pub fn clap_with(set: &Clap, samples: usize) -> std::vec::Vec<f32> {
        let mut bp = Svf::new(set.tone, set.res);
        let (mut burst, kb, mut tail, kt) = (1.0, tau(set.burst), 0.0, t60(set.decay));
        let (last, mut seed) = (set.gap * (set.claps - 1), 7u32);
        (0..samples as u32)
            .map(|at| {
                if at <= last && at % set.gap == 0 {
                    burst = 1.0;
                    if at == last {
                        tail = set.tail;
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
    crate::bank2::DOOR_CELL.open_host_if_linked();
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
    crate::bank2::DOOR_CELL.open_host_if_linked();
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
    crate::bank2::DOOR_CELL.open_host_if_linked();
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
    crate::bank2::DOOR_CELL.open_host_if_linked();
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
/// coefficients (HAT's squares' increments among them) ramp a sample from
/// where they were to where the glide has reached, landing on it by the
/// block's end; the glide only closes on the knobs' law values. A kernel
/// that snapped a coefficient at the block, stepped it once a block, or
/// never moved it, fails.
#[test]
fn a_live_edit_ramps_every_coefficient_a_sample() {
    crate::bank2::DOOR_CELL.open_host_if_linked();
    let near = |got: f32, want: f32, scale: f32| (got - want).abs() <= 1e-4 * scale + 1e-6;
    for machine in NimbleMachine::ALL {
        let mut struck = hit(machine, &KnobSet::defaults(machine.machine()));
        let far = knobs([100, 110, 90, 100, 100, 90, 100, 100]);
        let mut block: Blk = [0.0; BLOCK_SIZE];
        render(&mut struck, &mut block);
        follow(&mut struck, machine.machine(), &far);
        let to = params(machine, &far);
        let mut moved_any = false;
        for count in 0..400 {
            if struck.ringing == Ringing::Spent {
                break;
            }
            let gap_before: Vec<f32> = Knob::ALL
                .iter()
                .map(|&kn| (struck.knobs.at.get(kn) - to.reads().get(kn)).abs())
                .collect();
            let [before, _, _] = struck.voice.ramp();
            render(&mut struck, &mut block);
            let [now, step, target] = struck.voice.ramp();
            let rows = before.iter().zip(&now).zip(&step).zip(&target).enumerate();
            for (at, (((&from, &landed), &per_sample), &goal)) in rows {
                let scale = goal.abs().max(from.abs());
                assert!(
                    near(landed, goal, scale),
                    "{machine:?} block {count} coefficient {at}: {landed} short of {goal}"
                );
                assert!(
                    near(from + 64.0 * per_sample, goal, scale),
                    "{machine:?} block {count} coefficient {at}: {from} + 64 × {per_sample} is not {goal}"
                );
                moved_any |= from != goal;
            }
            for (kn, before) in Knob::ALL.into_iter().zip(gap_before) {
                let after = (struck.knobs.at.get(kn) - to.reads().get(kn)).abs();
                assert!(after <= before, "{machine:?} {kn:?} glides away");
            }
        }
        assert!(moved_any, "{machine:?} never moved");
    }
}

/// A glide lands on its knobs' law values exactly within its time: a
/// full-span jump of every knob, and each knob turned down to a law value
/// of 0 (BD's CLICK, TOM's SWEEP, CLAP's TAIL, HAT's NOISE, …), lands in
/// 280 blocks (`LAND`'s 180 for a linear law's full span, 260 for an
/// exponential law down its whole hundredfold, and a margin), so no hit
/// glides, and bills its moving path, for its life.
#[test]
fn a_glide_lands_within_its_time() {
    crate::bank2::DOOR_CELL.open_host_if_linked();
    const BLOCKS: usize = 280;
    for machine in NimbleMachine::ALL {
        let defaults = KnobSet::defaults(machine.machine());
        let mut edits: Vec<(std::string::String, KnobSet)> = Vec::new();
        for end in [0, 127] {
            edits.push((std::format!("every knob to {end}"), knobs([end; 8])));
        }
        for kn in knobs_of(machine) {
            let mut zero = defaults;
            zero.set(kn, KnobValue::ZERO);
            edits.push((std::format!("{kn:?} to 0"), zero));
        }
        for (name, edit) in edits {
            let mut struck = hit(machine, &defaults);
            follow(&mut struck, machine.machine(), &edit);
            let want = params(machine, &edit);
            let mut blocks = 0;
            while struck.knobs.glide == Ramp::Moving && blocks <= BLOCKS {
                struck.knobs.ease();
                blocks += 1;
            }
            assert_eq!(
                struck.knobs.glide,
                Ramp::Still,
                "{machine:?} {name}: still gliding"
            );
            // On the law's value within a few ulps: a publish reads an
            // exponential law by `exp2f` (`Curve`), a strike by `powf`.
            for kn in Knob::ALL {
                let (at, law) = (struck.knobs.at.get(kn), want.reads().get(kn));
                assert!(
                    (at - law).abs() <= 1e-5 * law.abs(),
                    "{machine:?} {name} {kn:?}: landed on {at}, the law reads {law}"
                );
            }
            std::println!("{machine:?} {name}: landed in {blocks} blocks");
        }
    }
}

/// An exponential knob turned down its whole span never steps as it
/// lands: its last block's step is no bigger than the one before it, on
/// the pitches and filters most heard (a snap within a share of the span
/// jumped 16–40 cents, about 22 times the step before, in the last
/// block).
#[test]
fn an_exponential_glide_lands_without_a_step() {
    crate::bank2::DOOR_CELL.open_host_if_linked();
    let turns = [
        (NimbleMachine::Tom, Knob::A),
        (NimbleMachine::Rim, Knob::A),
        (NimbleMachine::Sd, Knob::H),
        (NimbleMachine::Hat, Knob::F),
        (NimbleMachine::Bd, Knob::G),
    ];
    for (machine, kn) in turns {
        let mut top = KnobSet::defaults(machine.machine());
        top.set(kn, KnobValue::new(U7::MAX));
        let mut bottom = top;
        bottom.set(kn, KnobValue::ZERO);
        let mut struck = hit(machine, &top);
        follow(&mut struck, machine.machine(), &bottom);
        let mut steps: Vec<f32> = Vec::new();
        while struck.knobs.glide == Ramp::Moving {
            let before = struck.knobs.at.get(kn);
            struck.knobs.ease();
            steps.push(before - struck.knobs.at.get(kn));
        }
        let [.., previous, last] = steps[..] else {
            panic!("{machine:?} {kn:?} landed at once");
        };
        assert!(
            last <= previous,
            "{machine:?} {kn:?}: the last step {last}, {previous} before it"
        );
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
    assert_eq!(turned.knobs.glide, Ramp::Still);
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
    let law = spec(NimbleMachine::Bd)
        .knob(Knob::A)
        .map(|knob| knob.law.at(edit.get(Knob::A)))
        .unwrap_or(0.0);
    let to = hit.knobs.to.get(Knob::A);
    assert!(
        (to - law).abs() <= 1e-5 * law,
        "PITCH glides to {to}, its law reads {law}"
    );
}

/// `machine` at `set`'s typed params, as its kernel works them out.
fn typed_at(machine: NimbleMachine, set: &KnobSet) -> Typed {
    typed(machine, params(machine, set).reads(), Ratio::new(1.0))
}

/// The largest sample difference, in dB under `want`'s peak.
fn null_db(got: &[f32], want: &[f32]) -> f32 {
    let peak = want.iter().fold(0.0f32, |most, x| most.max(x.abs()));
    db(differ(got, want) / peak)
}

/// The kernels are the prototypes the owner heard, sample for sample: BD
/// (808 and 909), SD and CLAP null against the prototypes' own code run
/// at the values our laws give, under −90 dB of the peak. A changed
/// constant (SD's heads at 1 : 1.83, the upper's decay 0.6 of the
/// lower's, a gain, a fall) fails it.
#[test]
fn the_kernels_null_against_the_prototypes() {
    crate::bank2::DOOR_CELL.open_host_if_linked();
    let sr = SampleRate::HW;
    let bd_808 = knobs([40, 70, 20, 30, 25, 10, 77, 45]);
    let bd_909 = knobs([55, 45, 70, 25, 60, 40, 77, 45]);
    for (name, set) in [("BD 808", bd_808), ("BD 909", bd_909)] {
        let Typed::Resonator(params) = typed_at(NimbleMachine::Bd, &set) else {
            panic!("BD is a resonator");
        };
        let want = proto::kick_with(
            &proto::Kick {
                f0: params.pitch.get(),
                top: params.pitch.get() * libm::exp2f(params.sweep.get() / 12.0),
                decay: params.decay.get(),
                sweep_time: params.sweep_time.get(),
                click: params.click.get(),
                click_lp: super::parts::low_pass(params.click_tone.get(), sr),
                click_t60: params.click_decay.get(),
                drive: 1.0 + 3.0 * params.drive.get(),
            },
            3 * 48_000,
        );
        let got = play(&mut hit(NimbleMachine::Bd, &set), 3.0);
        let null = null_db(&got, &want[..got.len()]);
        std::println!("{name}: null {null:.1} dB");
        assert!(null < -90.0, "{name} nulls at {null:.1} dB");
    }
    let sd = KnobSet::defaults(Machine::NimbleSd);
    let Typed::Snare(params) = typed_at(NimbleMachine::Sd, &sd) else {
        panic!("SD is the snare");
    };
    let want = proto::snare_with(
        &proto::Snare {
            f0: params.pitch.get(),
            decay: params.decay.get(),
            snap: params.snappy.get(),
            snap_decay: params.snap_decay.get(),
            tone: params.tone.get(),
            balance: params.balance.get(),
            bend: libm::exp2f(params.bend.get() / 12.0),
            low_pass: params.low_pass.get(),
        },
        48_000,
    );
    let got = play(&mut hit(NimbleMachine::Sd, &sd), 1.0);
    let null = null_db(&got, &want[..got.len()]);
    std::println!("SD: null {null:.1} dB");
    assert!(null < -90.0, "SD nulls at {null:.1} dB");
    let clap = KnobSet::defaults(Machine::NimbleClap);
    let Typed::Clap(params) = typed_at(NimbleMachine::Clap, &clap) else {
        panic!("CLAP is the clap");
    };
    let want = proto::clap_with(
        &proto::Clap {
            tone: params.tone.get(),
            res: params.res.get(),
            gap: (params.spread.get() * 48_000.0) as u32,
            claps: u32::from(params.claps.get()),
            burst: params.burst.get(),
            decay: params.decay.get(),
            tail: params.tail.get(),
        },
        48_000,
    );
    let got = play(&mut hit(NimbleMachine::Clap, &clap), 1.0);
    let null = null_db(&got, &want[..got.len()]);
    std::println!("CLAP: null {null:.1} dB");
    assert!(null < -90.0, "CLAP nulls at {null:.1} dB");
}

/// The values our laws give the prototypes' fixed constants, at the
/// defaults, sit within 1 % of them: BD's click one-pole (0.35) and its
/// 4 ms, SD's fifth and 9 kHz, HAT's Q of 1.4, CLAP's 3.5 ms.
#[test]
fn the_added_knobs_default_to_the_prototypes_constants() {
    crate::bank2::DOOR_CELL.open_host_if_linked();
    let sr = SampleRate::HW;
    let near = |got: f32, want: f32| (got - want).abs() <= 0.01 * want;
    let Typed::Resonator(bd) = typed_at(NimbleMachine::Bd, &KnobSet::defaults(Machine::NimbleBd))
    else {
        panic!("BD is a resonator");
    };
    assert!(near(super::parts::low_pass(bd.click_tone.get(), sr), 0.35));
    assert!(near(bd.click_decay.get(), 0.004));
    let Typed::Snare(sd) = typed_at(NimbleMachine::Sd, &KnobSet::defaults(Machine::NimbleSd))
    else {
        panic!("SD is the snare");
    };
    assert!(near(libm::exp2f(sd.bend.get() / 12.0), 1.5));
    assert!(near(sd.low_pass.get(), 9000.0));
    let Typed::Hat(hat) = typed_at(NimbleMachine::Hat, &KnobSet::defaults(Machine::NimbleHat))
    else {
        panic!("HAT is the hat");
    };
    assert!(near(hat.res.get(), 1.4));
    assert!(near(hat.spread.get(), 1.0));
    let Typed::Clap(clap) = typed_at(NimbleMachine::Clap, &KnobSet::defaults(Machine::NimbleClap))
    else {
        panic!("CLAP is the clap");
    };
    assert!(near(clap.burst.get(), 0.0035));
}

/// HAT nulls too, its squares' increments taken at the 23 bits ours
/// carry (`1 + turns`' mantissa, where the prototype's carried 32: the
/// one difference, under 6 mHz): closed and open, under −90 dB. A moved
/// square ratio, band-pass, high-pass or gain fails it.
#[test]
fn the_hat_nulls_against_the_prototype() {
    for decay in [20, 80] {
        let set = knobs([64, decay, 94, 64, 20, 96, 47, 0]);
        let Typed::Hat(params) = typed_at(NimbleMachine::Hat, &set) else {
            panic!("HAT is the hat");
        };
        let f0 = params.pitch.get() / 48_000.0;
        let spread = params.spread.get();
        let bits = |turns: f32| ((1.0 + turns).to_bits() & 0x007F_FFFF) << 9;
        let want = proto::hat_with(
            &proto::Hat {
                inc: proto::RATIOS.map(|ratio| bits(f0 * (1.0 + (ratio - 1.0) * spread))),
                tone: params.tone.get(),
                res: params.res.get(),
                high_pass: params.high_pass.get(),
                decay: params.decay.get(),
                noise: params.noise.get(),
            },
            2 * 48_000,
        );
        let got = play(&mut hit(NimbleMachine::Hat, &set), 2.0);
        let null = null_db(&got, &want[..got.len()]);
        std::println!("HAT DECAY {decay}: null {null:.1} dB");
        assert!(null < -90.0, "HAT DECAY {decay} nulls at {null:.1} dB");
    }
}

/// CLAPS turned down mid-burst to the claps already struck starts the
/// tail at once, as the last clap would have: a live edit never drops it.
#[test]
fn claps_down_to_those_struck_starts_the_tail() {
    crate::bank2::DOOR_CELL.open_host_if_linked();
    let defaults = KnobSet::defaults(Machine::NimbleClap);
    let mut struck = hit(NimbleMachine::Clap, &defaults);
    let mut block: Blk = [0.0; BLOCK_SIZE];
    // The second clap of four falls at about 414 samples: 8 blocks in.
    for _ in 0..8 {
        render(&mut struck, &mut block);
    }
    let mut two = defaults;
    two.set(Knob::C, KnobValue::new(U7::new(18).expect("0..=127")));
    follow(&mut struck, Machine::NimbleClap, &two);
    let started =
        |hit: &Nimble| matches!(&hit.voice, super::Voice::Clap(clap) if clap.tail_started());
    assert!(!started(&struck), "the tail waits for the last clap");
    for _ in 0..40 {
        render(&mut struck, &mut block);
    }
    assert!(started(&struck), "CLAPS down to two dropped the tail");
}
