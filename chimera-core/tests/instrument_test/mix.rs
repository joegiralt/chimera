// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn pan_law_is_constant_power() {
    let (l, r) = pan_gains(0.0);
    assert!(
        (l - core::f32::consts::FRAC_1_SQRT_2).abs() < 1e-7 && l == r,
        "centre = -3 dB per side"
    );
    assert_eq!(pan_gains(-1.0), (1.0, 0.0), "hard left");
    assert_eq!(pan_gains(1.0), (0.0, 1.0), "hard right");
    assert_eq!(pan_gains(-3.0), pan_gains(-1.0), "clamped left");
    assert_eq!(pan_gains(2.5), pan_gains(1.0), "clamped right");
    assert_eq!(pan_gains(f32::NAN), pan_gains(0.0), "NaN is centre");
    for p in [-0.7f32, -0.2, 0.3, 0.9] {
        let (l, r) = pan_gains(p);
        assert!((l * l + r * r - 1.0).abs() < 1e-6, "pan {p}");
    }
}

/// The DAC pair gets the part's mono bus × pan gain × level, then × the
/// output trim, one limiter lookahead (a block) later.
#[test]
fn part_bus_is_panned_and_levelled_into_its_pair() {
    let mut rig = Rig::new();
    let mut shared = AudioShared::default();
    shared.parts[0].mix.level = 0.5;
    shared.parts[0].mix.pan = -1.0;
    rig.inst.handle(on(0, 60), &shared);
    for _ in 0..4 {
        rig.block(&shared);
    }
    let bus = *rig.inst.part_bus(0);
    rig.block(&shared);
    let (l, r) = lr(&rig.out()[0]);
    assert!(peak(&bus) > 0.01);
    for i in 0..BLOCK_SIZE {
        assert_eq!(l[i], bus[i] * 0.5 * OUTPUT_GAIN, "sample {i}");
        assert_eq!(r[i], 0.0);
    }
    assert_eq!(
        peak(&rig.out()[1]) + peak(&rig.out()[2]),
        0.0,
        "other pairs silent"
    );
}

/// The bench times `mix_parts` alone: it is exactly `render`'s steps 2–4.
#[test]
fn mix_parts_alone_is_renders_mix() {
    let mut rig = Rig::new();
    let mut shared = AudioShared::default();
    shared.parts[0].mix.pan = 0.3;
    shared.parts[0].params.out.sends = [0.2, 0.3, 0.4].map(SendLevel::new);
    shared.fx.delay.mix = 0.5;
    rig.inst.handle(on(0, 60), &shared);
    rig.block(&shared);
    let bus = *rig.inst.part_bus(0);
    assert!(peak(&bus) > 0.01);
    let mut buses = [[0.0; BLOCK_SIZE]; MAX_PARTS];
    buses[0] = bus;
    let mut written = [false; MAX_PARTS];
    written[0] = true;
    let mut fx = Box::new(FxBus::new());
    let mut sends = [[0.0; BLOCK_SIZE]; FX_SENDS];
    let mut out = Box::new(DacBlocks::new());
    *out.mix() = [[1.0; BLOCK_SIZE * 2]; DAC_PAIRS];
    let scope = mix_parts(
        &buses,
        &written,
        &mut sends,
        &mut MixState::default(),
        &mut fx,
        &shared,
        Tempo::DEFAULT,
        SR,
        &mut out,
    );
    assert_eq!(scope, bus);
    assert_eq!(out.out(), rig.out());
}

/// `mix_parts` as first written: each Part added into zeroed buffers, then
/// the master section and the limiter; each gain eased as `MixState` eases
/// it.
fn mix_parts_reference(
    buses: &[[f32; BLOCK_SIZE]; MAX_PARTS],
    written: &[bool; MAX_PARTS],
    sends: &mut [[f32; BLOCK_SIZE]; FX_SENDS],
    fx: &mut FxBus,
    shared: &AudioShared,
    dac: &mut DacBlocks,
    eases: &mut [[Ease; 5]; MAX_PARTS],
) -> [f32; BLOCK_SIZE] {
    let out = dac.mix();
    *out = [[0.0; BLOCK_SIZE * 2]; DAC_PAIRS];
    *sends = [[0.0; BLOCK_SIZE]; FX_SENDS];
    let mut scope = [0.0f32; BLOCK_SIZE];
    let k = ease_coeff(SR);
    let mut moving = Vec::new();
    for (p, part) in shared.parts.iter().enumerate() {
        let (gl, gr) = pan_gains(part.mix.pan);
        let [s0, s1, s2] = part.params.out.sends.map(|s| s.gain().get());
        let to = [gl * part.mix.level, gr * part.mix.level, s0, s1, s2];
        if !written[p] {
            for (e, &t) in eases[p].iter_mut().zip(&to) {
                e.land(t);
            }
            continue;
        }
        let g: [(f32, f32); 5] = core::array::from_fn(|j| eases[p][j].step(to[j], k));
        let bus = &buses[p];
        let k = part.mix.output.index();
        for i in 0..BLOCK_SIZE {
            out[k][2 * i] += bus[i] * g[0].0;
            out[k][2 * i + 1] += bus[i] * g[1].0;
            scope[i] += bus[i];
        }
        for (send, &(from, _)) in sends.iter_mut().zip(&g[2..]) {
            for (s, &b) in send.iter_mut().zip(bus) {
                *s += b * from;
            }
        }
        if g.iter().any(|g| g.0 != g.1) {
            moving.push((p, k, g.map(|g| step_of(g, BLOCK_SIZE))));
        }
    }
    // Each moving gain's ramp past its start, after every Part's start.
    let n = |i: usize| (i + 1) as f32;
    for &(p, _, steps) in &moving {
        for (send, &step) in sends.iter_mut().zip(&steps[2..]) {
            if step != 0.0 {
                for (i, (s, &b)) in send.iter_mut().zip(&buses[p]).enumerate() {
                    *s += b * (step * n(i));
                }
            }
        }
    }
    let mut ret = Stereo::SILENT;
    fx.process(sends, &shared.fx, Tempo::DEFAULT, SR, &mut ret);
    for (i, (&l, &r)) in ret.l.iter().zip(&ret.r).enumerate() {
        out[0][2 * i] += l;
        out[0][2 * i + 1] += r;
    }
    for &(p, k, steps) in &moving {
        for (side, &step) in steps[..2].iter().enumerate() {
            if step != 0.0 {
                for (i, &b) in buses[p].iter().enumerate() {
                    out[k][2 * i + side] += b * (step * n(i));
                }
            }
        }
    }
    fx.master(out, &shared.fx, SR);
    fx.limit(dac, &shared.fx, SR);
    scope
}

fn bits<const N: usize>(x: &[f32; N]) -> [u32; N] {
    x.map(f32::to_bits)
}

/// The fused mix is bit-for-bit the reference, every Part written or some,
/// every FX on, pans moving under one `MixState`, signed zeros on the buses.
#[test]
fn mix_parts_is_bit_identical_to_the_reference() {
    let mut x = 0x9e37_79b9u32;
    let mut rnd = move || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x as f32 / u32::MAX as f32
    };
    let mut shared = AudioShared::default();
    shared.fx.chorus.mode = 3;
    shared.fx.chorus.mix = 0.5;
    shared.fx.delay.mix = 0.5;
    shared.fx.reverb.mix = 0.5;
    let (mut fx, mut fx_ref) = (Box::new(FxBus::new()), Box::new(FxBus::new()));
    let mut pans = MixState::default();
    let mut eases = [[Ease::default(); 5]; MAX_PARTS];
    let (mut sends, mut sends_ref) = ([[0.0; BLOCK_SIZE]; FX_SENDS], [[0.0; BLOCK_SIZE]; FX_SENDS]);
    let mut out = Box::new(DacBlocks::new());
    *out.mix() = [[1.0; BLOCK_SIZE * 2]; DAC_PAIRS];
    let mut out_ref = Box::new(DacBlocks::new());
    let pairs = [DacPair::P1, DacPair::P2, DacPair::P3];
    for block in 0..200 {
        for part in shared.parts.iter_mut() {
            // Pans hold for a few blocks, as the cache sees them.
            if block % 4 == 0 {
                part.mix.pan = rnd() * 2.4 - 1.2;
            }
            part.mix.level = rnd();
            part.params.out.sends = [rnd(), rnd(), rnd()].map(SendLevel::new);
            // Each Part's pair held: an OUT move crossfades (private #250, its own
            // test), the reference cuts.
            let pick = pairs[(rnd() * 3.0) as usize % 3];
            if block == 0 {
                part.mix.output = pick;
            }
        }
        let buses: [[f32; BLOCK_SIZE]; MAX_PARTS] = core::array::from_fn(|_| {
            core::array::from_fn(|_| match rnd() {
                r if r < 0.05 => -0.0,
                r if r < 0.1 => 0.0,
                _ => rnd() * 2.0 - 1.0,
            })
        });
        let written: [bool; MAX_PARTS] = match block % 3 {
            0 => [true; MAX_PARTS],
            1 => core::array::from_fn(|_| rnd() < 0.5),
            _ => [false; MAX_PARTS],
        };
        let scope = mix_parts(
            &buses,
            &written,
            &mut sends,
            &mut pans,
            &mut fx,
            &shared,
            Tempo::DEFAULT,
            SR,
            &mut out,
        );
        let scope_ref = mix_parts_reference(
            &buses,
            &written,
            &mut sends_ref,
            &mut fx_ref,
            &shared,
            &mut out_ref,
            &mut eases,
        );
        assert_eq!(bits(&scope), bits(&scope_ref), "block {block}: scope");
        for k in 0..DAC_PAIRS {
            assert_eq!(
                bits(&out.out()[k]),
                bits(&out_ref.out()[k]),
                "block {block}: pair {k}"
            );
        }
        for k in 0..FX_SENDS {
            assert_eq!(
                bits(&sends[k]),
                bits(&sends_ref[k]),
                "block {block}: send {k}"
            );
        }
    }
}

/// Send/return: a Part on pair 3, panned hard left, with a reverb send puts
/// no dry signal on pair 1 — pair 1 carries exactly the FX return, × the
/// output trim a limiter lookahead late, which is silent until its first
/// reflection.
#[test]
fn fx_send_puts_no_dry_signal_on_pair_1() {
    // Low enough that the return stays under the limiter's knee (ADR 0109).
    const SEND: SendLevel = SendLevel::new(0.1);
    let mut rig = Rig::new();
    let mut shared = AudioShared::default();
    shared.fx.reverb.mix = 0.5;
    shared.fx.reverb.time = 0.7;
    shared.parts[0].mix.output = DacPair::P3;
    shared.parts[0].mix.pan = -1.0;
    shared.parts[0].params.out.sends[2] = SEND;
    let mut fx = Box::new(FxBus::new());
    rig.inst.handle(on(0, 60), &shared);
    let mut last = Stereo::SILENT;
    for b in 0..120 {
        rig.block(&shared);
        let bus = *rig.inst.part_bus(0);
        let mut sends = [
            [0.0; BLOCK_SIZE],
            [0.0; BLOCK_SIZE],
            bus.map(|s| s * SEND.gain().get()),
        ];
        let mut ret = Stereo::SILENT;
        fx.process(&mut sends, &shared.fx, Tempo::DEFAULT, SR, &mut ret);
        let (l, r) = lr(&rig.out()[0]);
        assert_eq!(
            (l, r),
            (last.l, last.r),
            "block {b}: pair 1 is the return only"
        );
        last = Stereo {
            l: ret.l.map(|x| x * OUTPUT_GAIN),
            r: ret.r.map(|x| x * OUTPUT_GAIN),
        };
        let (l3, r3) = lr(&rig.out()[2]);
        assert_eq!(peak(&r3), 0.0, "block {b}: hard left");
        if b < first_reflection(size_step(shared.fx.reverb.size)) / BLOCK_SIZE {
            assert!(
                b < 2 || peak(&l3) > 0.01,
                "block {b}: the part sounds on pair 3"
            );
            assert_eq!(peak(&rig.out()[0]), 0.0, "block {b}: no dry on pair 1");
        }
    }
    assert!(peak(&rig.out()[0]) > 1e-4, "the wet return arrived");
}

/// FX diet spec § Bus: the chorus returns stereo on pair 1, and the mono
/// sum keeps it.
#[test]
fn the_chorus_returns_stereo_on_pair_1() {
    let mut rig = Rig::new();
    let mut shared = AudioShared::default();
    shared.fx.chorus = ChorusParams {
        mode: 1,
        rate: 0.5,
        depth: 0.5,
        mix: 1.0,
    };
    shared.parts[0].mix.output = DacPair::P3;
    shared.parts[0].params.out.sends = [SendLevel::FULL, SendLevel::OFF, SendLevel::OFF];
    rig.inst.handle(on(0, 60), &shared);
    let (mut l, mut r) = (Vec::new(), Vec::new());
    for _ in 0..100 {
        rig.block(&shared);
        let (a, b) = lr(&rig.out()[0]);
        l.extend(a);
        r.extend(b);
    }
    let rms = |x: &[f32]| (x.iter().map(|s| s * s).sum::<f32>() / x.len() as f32).sqrt();
    let mono: Vec<f32> = l.iter().zip(&r).map(|(a, b)| (a + b) / 2.0).collect();
    assert!(rms(&l) > 1e-3, "the chorus returns");
    assert!(l != r, "the sides differ");
    assert!(rms(&mono) >= 0.5 * rms(&l));
}
