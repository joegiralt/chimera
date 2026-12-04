// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! DRUM's NIMBLE line (ADR 0381) through the public API: each machine's
//! render and the factory NIMBLE kit's through the `Instrument` held to
//! goldens, a knob swept by hand never stepping a block at a time, and a
//! kit holding NIMBLE pads round-tripping the project codec, an unknown
//! machine code still loading as the pad's default.

mod common;

use chimera_core::Velocity;
use chimera_core::dsp::drum::kernel::KernelState;
use chimera_core::dsp::drum::laws::{knob_spec, resolve};
use chimera_core::dsp::drum::types::{
    ChokeGroup, HitSeed, Kit, Knob, KnobSet, KnobValue, Machine, NimbleMachine, Pad, PadId,
    PadMachine, Pan, SampleRate,
};
use chimera_core::dsp::tape_engine::params::Retrig;
use chimera_core::hw::BLOCK_SIZE;
use chimera_core::project::{PartId, Project};
use chimera_midi::value::U7;
use common::codec_util::{decode_project_lossy, fix_crc, record_offsets};
use common::golden;
use common::project::{decode, encode};
use common::{fnv1a, spots};

type Blk = [f32; BLOCK_SIZE];

/// Long enough for `spots`.
const BLOCKS: usize = 500;

fn u7(v: u8) -> U7 {
    U7::new(v).expect("0..=127")
}

fn pad(m: Machine, knobs: KnobSet) -> Pad {
    Pad::new(m, knobs, U7::MAX, Pan::CENTRE, ChokeGroup::Off, Retrig::Cut)
}

/// `m` struck at `knobs` and velocity 127, `BLOCKS` of it; `turn` may
/// publish the pad's knobs before any block.
fn render(m: Machine, knobs: KnobSet, mut turn: impl FnMut(usize) -> Option<KnobSet>) -> Vec<f32> {
    let mut k = KernelState::strike(
        resolve(m, &knobs),
        Velocity::MAX,
        HitSeed::new(11),
        SampleRate::HW,
    );
    let mut out = Vec::with_capacity(BLOCKS * BLOCK_SIZE);
    for b in 0..BLOCKS {
        if let Some(set) = turn(b) {
            k.follow(&pad(m, set));
        }
        let mut blk: Blk = [0.0; BLOCK_SIZE];
        k.render(&mut blk);
        out.extend_from_slice(&blk);
    }
    out
}

/// Each machine at its defaults, struck alone: the kernel's render.
const KERNEL_GOLDENS: &[(&str, (u64, [u32; 8]))] = &[
    (
        "NIMBLE BD",
        (
            0xee352b046cae9dd9,
            [
                3171416548, 1059270883, 1037752594, 3173646154, 3165253075, 3165334541, 3149453972,
                3098687943,
            ],
        ),
    ),
    (
        "NIMBLE TOM",
        (
            0xc510dd0b65651bdf,
            [
                3155154318, 1057592781, 3175546218, 3162948020, 992314166, 992750737, 3112461549, 0,
            ],
        ),
    ),
    (
        "NIMBLE RIM",
        (
            0xfb8c522f5277d262,
            [1000329716, 1016639926, 0, 0, 0, 0, 0, 0],
        ),
    ),
    (
        "NIMBLE SD",
        (
            0xabc055f00e9d1a07,
            [3193886370, 1045123903, 3104875782, 0, 0, 0, 0, 0],
        ),
    ),
    (
        "NIMBLE HAT",
        (
            0xbfcef3c7bf877f66,
            [3192071729, 993458898, 0, 0, 0, 0, 0, 0],
        ),
    ),
    (
        "NIMBLE CLAP",
        (
            0x269f2e83fa3f9d81,
            [
                3182441544, 1038225908, 1007855481, 971217613, 950194688, 950075701, 0, 0,
            ],
        ),
    ),
];

#[test]
fn each_machine_matches_its_golden() {
    let got: Vec<(&str, (u64, [u32; 8]))> = NimbleMachine::ALL
        .into_iter()
        .map(|n| {
            let m = n.machine();
            let x = render(m, KnobSet::defaults(m), |_| None);
            assert!(x.iter().any(|v| v.abs() > 1e-3), "{n:?} silent");
            (
                chimera_core::dsp::drum::laws::name(m),
                (fnv1a(&x), spots(&x)),
            )
        })
        .collect();
    golden::check(KERNEL_GOLDENS, &got);
}

/// The 4th difference's RMS in dB: the high band a block-rate step
/// sprays (as `filter_qa_test`'s zipper check).
fn hf(x: &[f32]) -> f32 {
    let d: Vec<f32> = x
        .windows(5)
        .map(|w| w[0] - 4.0 * w[1] + 6.0 * w[2] - 4.0 * w[3] + w[4])
        .collect();
    let rms = (d.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>() / d.len() as f64).sqrt();
    20.0 * rms.max(1e-12).log10() as f32
}

/// A knob turned by hand on a ringing hit, a detent a block, never steps:
/// BD's PITCH on a held body (no sweep, no click, the longest DECAY) and
/// SD's, the tones a staircase would spray with block-rate sidebands. The
/// turn's high band stays within `MARGIN` dB of the louder of its two ends
/// held. A pitch stepped once a block (the ramp's step dropped) sprays
/// past it (see the ADR's Check).
#[test]
fn a_turned_pitch_never_steps() {
    const MARGIN: f32 = 12.0;
    for (m, rest) in [
        (Machine::NimbleBd, [0u8, 127, 0, 0, 0, 0, 77, 45]),
        (Machine::NimbleTom, [0, 127, 0, 0, 0, 0, 77, 45]),
        (Machine::NimbleSd, [0, 127, 0, 50, 35, 40, 0, 93]),
    ] {
        let at = |pitch: u8| {
            let mut v = rest;
            v[0] = pitch;
            KnobSet::new(v.map(|x| KnobValue::new(u7(x))))
        };
        let (from, to, start) = (20u8, 100u8, 8usize);
        let turned = render(m, at(from), |b| {
            (b >= start && b <= start + usize::from(to - from))
                .then(|| at(from + (b - start) as u8))
        });
        let window = start * BLOCK_SIZE..(start + 80) * BLOCK_SIZE;
        let low = render(m, at(from), |_| None);
        let high = render(m, at(to), |_| None);
        let ends = hf(&low[window.clone()]).max(hf(&high[window.clone()]));
        let moving = hf(&turned[window]);
        println!("{m:?}: turn {moving:.1} dB, ends {ends:.1} dB");
        assert!(
            moving <= ends + MARGIN,
            "{m:?} steps: {moving:.1} over {ends:.1}"
        );
    }
}

/// A knob jumped end to end in one publish (a CC jump, a MIDI MAP move)
/// never jumps the output: no sample-to-sample move past the louder end's
/// biggest, for every knob of every machine but CLAP's timing.
#[test]
fn a_jumped_knob_never_jumps_the_output() {
    let jump = |x: &[f32]| {
        x.windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0f32, f32::max)
    };
    for n in NimbleMachine::ALL {
        let m = n.machine();
        // CLAP's CLAPS and SPREAD time its claps: a turn moves the next
        // clap's onset, an event, not a ramp.
        let timing = |k: Knob| m == Machine::NimbleClap && matches!(k, Knob::C | Knob::D);
        for k in Knob::ALL
            .into_iter()
            .filter(|&k| knob_spec(m, k).is_some() && !timing(k))
        {
            let base = KnobSet::defaults(m);
            for end in [0u8, 127] {
                let mut far = base;
                far.set(k, KnobValue::new(u7(end)));
                let turned = render(m, base, |b| (b == 2).then_some(far));
                let a = render(m, base, |_| None);
                let b = render(m, far, |_| None);
                let w = 2 * BLOCK_SIZE..40 * BLOCK_SIZE;
                let most = jump(&a[w.clone()]).max(jump(&b[w.clone()]));
                let got = jump(&turned[w]);
                assert!(
                    got <= 1.05 * most + 1e-4,
                    "{n:?} {k:?} to {end}: a jump of {got} past {most}"
                );
            }
        }
    }
}

/// Every NIMBLE knob is a pad cell: labelled, and written only where the
/// machine has it.
#[test]
fn nimble_knobs_are_labelled() {
    for n in NimbleMachine::ALL {
        let m = n.machine();
        let count = Knob::ALL
            .iter()
            .filter(|&&k| knob_spec(m, k).is_some())
            .count();
        assert!(count >= 7, "{n:?} has {count} knobs");
        for k in Knob::ALL {
            if let Some(s) = knob_spec(m, k) {
                assert!(!s.label.is_empty() && s.label.len() <= 11, "{n:?} {k:?}");
            }
        }
    }
}

/// A kit with every NIMBLE machine on a pad, edited, saves and loads
/// byte for byte; its codes are 14–19 (13 is NONE's).
#[test]
fn a_nimble_kit_round_trips() {
    let (mut p, _) = Project::boxed();
    *p.kit_mut(PartId::ALL[2]) = Kit::nimble();
    let k = p.kit_mut(PartId::ALL[2]).pad_mut(PadId::ALL[0]);
    k.knobs_mut().set(Knob::H, KnobValue::new(u7(99)));
    let f = encode(&p);
    let (mut q, _) = Project::boxed();
    decode(&f, &mut q).expect("a NIMBLE kit loads");
    assert_eq!(q.kit(PartId::ALL[2]), p.kit(PartId::ALL[2]));
    assert_eq!(encode(&q), f);
    let codes: Vec<u8> = NimbleMachine::ALL
        .iter()
        .map(|n| n.machine().code())
        .collect();
    assert_eq!(codes, [14, 15, 16, 17, 18, 19]);
}

/// A firmware before NIMBLE reads codes 14–19 as unknown and loads each
/// such pad as its default, lossy: as a code past this firmware's (20)
/// loads here.
#[test]
fn an_unknown_machine_code_loads_the_pads_default() {
    let (mut p, _) = Project::boxed();
    *p.kit_mut(PartId::ALL[0]) = Kit::nimble();
    let mut f = encode(&p);
    let offs = record_offsets(&f);
    let kit = offs[..offs.len() - 1]
        .iter()
        .copied()
        .find(|&o| u16::from_le_bytes([f[o], f[o + 1]]) == 0x0024)
        .expect("a Kit record");
    f[kit + 4] = 20;
    fix_crc(&mut f);
    let (mut q, _) = Project::boxed();
    assert!(decode_project_lossy(&f, &mut q).expect("it loads"), "lossy");
    let got = q.kit(PartId::ALL[0]).pad(PadId::ALL[0]);
    assert_eq!(got.machine(), Kit::DEFAULT.pad(PadId::ALL[0]).machine());
    assert_eq!(got.knobs(), Kit::DEFAULT.pad(PadId::ALL[0]).knobs());
    assert_eq!(
        q.kit(PartId::ALL[0]).pad(PadId::ALL[1]).machine(),
        PadMachine::Machine(Machine::NimbleSd)
    );
}

/// The factory NIMBLE kit through the `Instrument`: every pad struck a
/// block apart, 2 s, Part 1's bus.
const KIT_GOLDENS: &[(&str, (u64, [u32; 8]))] = &[(
    "nimble_kit",
    (
        0x44230ffd958dc7df,
        [
            1003949200, 1047527734, 1025816403, 1007686534, 3146751530, 3148834955, 3133708761,
            3091659522,
        ],
    ),
)];

#[test]
fn the_nimble_kit_matches_its_golden() {
    use chimera_core::dsp::drum::view::KitWriter;
    let mut w = KitWriter::take().expect("the kit writer, once a binary");
    let mut r = common::drum::drum_rig(
        &mut w,
        // Pins how the hits play, not what fits (`strike_burst_test`).
        common::drum::PLAY_BUDGET,
        &Kit::DEFAULT,
        &Kit::nimble(),
    );
    let mut out = Vec::new();
    for b in 0..2 * 48_000 / BLOCK_SIZE {
        if b < 12 {
            r.note_on_vel(0, b as u8, 110);
        }
        r.render(1);
        out.extend_from_slice(r.inst.part_bus(0));
    }
    assert!(out.iter().any(|v| v.abs() > 1e-2), "silent");
    golden::check(KIT_GOLDENS, &[("nimble_kit", (fnv1a(&out), spots(&out)))]);
}
