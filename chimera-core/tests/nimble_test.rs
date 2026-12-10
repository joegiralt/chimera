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

fn u7(value: u8) -> U7 {
    U7::new(value).expect("0..=127")
}

fn pad(machine: Machine, knobs: KnobSet) -> Pad {
    Pad::new(
        machine,
        knobs,
        U7::MAX,
        Pan::CENTRE,
        ChokeGroup::Off,
        Retrig::Cut,
    )
}

/// `m` struck at `knobs` and velocity 127, `BLOCKS` of it; `turn` may
/// publish the pad's knobs before any block.
fn render(
    machine: Machine,
    knobs: KnobSet,
    mut turn: impl FnMut(usize) -> Option<KnobSet>,
) -> Vec<f32> {
    let mut kernel = KernelState::strike(
        resolve(machine, &knobs),
        Velocity::MAX,
        HitSeed::new(11),
        SampleRate::HW,
    );
    let mut out = Vec::with_capacity(BLOCKS * BLOCK_SIZE);
    for block in 0..BLOCKS {
        if let Some(set) = turn(block) {
            kernel.follow(&pad(machine, set));
        }
        let mut blk: Blk = [0.0; BLOCK_SIZE];
        kernel.render(&mut blk);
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
            0x80e2b6202f41b955,
            [3192071729, 993458898, 0, 0, 0, 0, 0, 0],
        ),
    ),
    (
        "NIMBLE CLAP",
        (
            0x0d4fe498962f8139,
            [
                3182441545, 1038225913, 1007855472, 971217623, 950194690, 950075704, 0, 0,
            ],
        ),
    ),
    (
        "NIMBLE BELL",
        (
            0xbbc375c0177c16a1,
            [
                3189097020, 3183933437, 1001044827, 975329550, 3090872282, 3062693347, 3105958024,
                0,
            ],
        ),
    ),
];

#[test]
fn each_machine_matches_its_golden() {
    let got: Vec<(&str, (u64, [u32; 8]))> = NimbleMachine::ALL
        .into_iter()
        .map(|nimble| {
            let machine = nimble.machine();
            let x = render(machine, KnobSet::defaults(machine), |_| None);
            assert!(x.iter().any(|v| v.abs() > 1e-3), "{nimble:?} silent");
            (
                chimera_core::dsp::drum::laws::name(machine),
                (fnv1a(&x), spots(&x)),
            )
        })
        .collect();
    golden::check(KERNEL_GOLDENS, &got);
}

/// The 4th difference's RMS in dB: the high band a block-rate step
/// sprays (as `filter_qa_test`'s zipper check).
fn hf(x: &[f32]) -> f32 {
    let diff: Vec<f32> = x
        .windows(5)
        .map(|window| window[0] - 4.0 * window[1] + 6.0 * window[2] - 4.0 * window[3] + window[4])
        .collect();
    let rms = (diff
        .iter()
        .map(|value| f64::from(*value).powi(2))
        .sum::<f64>()
        / diff.len() as f64)
        .sqrt();
    20.0 * rms.max(1e-12).log10() as f32
}

/// A knob turned by hand on a ringing hit, a detent a block, never steps:
/// PITCH on BD, TOM and SD's held tones (no sweep, no click, the longest
/// DECAY), which a staircase would spray with block-rate sidebands, and
/// on HAT's squares. The turn's high band stays within `MARGIN` dB of the
/// louder of its two ends held: a pitch stepped once a block sprays past
/// it on the tones (−101 dB against −135 on BD). HAT's edges fill the
/// band anyway, so its increments' ramp a sample is held by the engine's
/// `a_live_edit_ramps_every_coefficient_a_sample`.
#[test]
fn a_turned_pitch_never_steps() {
    const MARGIN: f32 = 12.0;
    for (machine, rest) in [
        (Machine::NimbleBd, [0u8, 127, 0, 0, 0, 0, 77, 45]),
        (Machine::NimbleTom, [0, 127, 0, 0, 0, 0, 77, 45]),
        (Machine::NimbleSd, [0, 127, 0, 50, 35, 40, 0, 93]),
        // HAT's squares alone, its longest DECAY, no noise.
        (Machine::NimbleHat, [0, 127, 94, 64, 0, 96, 47, 0]),
        // COWBELL's squares, its longest tail.
        (Machine::NimbleCowbell, [0, 127, 75, 100, 71, 32, 64, 0]),
    ] {
        let at = |pitch: u8| {
            let mut values = rest;
            values[0] = pitch;
            KnobSet::new(values.map(|x| KnobValue::new(u7(x))))
        };
        let (from, to, start) = (20u8, 100u8, 8usize);
        let turned = render(machine, at(from), |count| {
            (count >= start && count <= start + usize::from(to - from))
                .then(|| at(from + (count - start) as u8))
        });
        let window = start * BLOCK_SIZE..(start + 80) * BLOCK_SIZE;
        let low = render(machine, at(from), |_| None);
        let high = render(machine, at(to), |_| None);
        let ends = hf(&low[window.clone()]).max(hf(&high[window.clone()]));
        let moving = hf(&turned[window]);
        println!("{machine:?}: turn {moving:.1} dB, ends {ends:.1} dB");
        assert!(
            moving <= ends + MARGIN,
            "{machine:?} steps: {moving:.1} over {ends:.1}"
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
            .map(|pair| (pair[1] - pair[0]).abs())
            .fold(0.0f32, f32::max)
    };
    for nimble in NimbleMachine::ALL {
        let machine = nimble.machine();
        // CLAP's CLAPS and SPREAD time its claps: a turn moves the next
        // clap's onset, an event, not a ramp.
        let timing =
            |knob: Knob| machine == Machine::NimbleClap && matches!(knob, Knob::C | Knob::D);
        let turnable = |knob: &Knob| knob_spec(machine, *knob).is_some() && !timing(*knob);
        for knob in Knob::ALL.into_iter().filter(turnable) {
            let base = KnobSet::defaults(machine);
            for end in [0u8, 127] {
                let mut far = base;
                far.set(knob, KnobValue::new(u7(end)));
                let turned = render(machine, base, |count| (count == 2).then_some(far));
                let from = render(machine, base, |_| None);
                let to = render(machine, far, |_| None);
                let window = 2 * BLOCK_SIZE..40 * BLOCK_SIZE;
                let most = jump(&from[window.clone()]).max(jump(&to[window.clone()]));
                let got = jump(&turned[window]);
                assert!(
                    got <= 1.05 * most + 1e-4,
                    "{nimble:?} {knob:?} to {end}: a jump of {got} past {most}"
                );
            }
        }
    }
}

/// Every NIMBLE knob is a pad cell: labelled, and written only where the
/// machine has it.
#[test]
fn nimble_knobs_are_labelled() {
    for nimble in NimbleMachine::ALL {
        let machine = nimble.machine();
        let count = Knob::ALL
            .iter()
            .filter(|&&knob| knob_spec(machine, knob).is_some())
            .count();
        assert!(count >= 7, "{nimble:?} has {count} knobs");
        for knob in Knob::ALL {
            if let Some(knob_spec_of) = knob_spec(machine, knob) {
                assert!(
                    !knob_spec_of.label.is_empty() && knob_spec_of.label.len() <= 11,
                    "{nimble:?} {knob:?}"
                );
            }
        }
    }
}

/// MACHINE's names follow its list: each value's name is its machine's
/// spec's, NONE's at 12.
#[test]
fn machine_names_follow_the_list() {
    use chimera_core::dsp::drum::laws::{MACHINE_NAMES, spec};
    for (value, pad_machine) in PadMachine::ALL.into_iter().enumerate() {
        let want = match pad_machine {
            PadMachine::Machine(machine) => spec(machine).expect("a host links bank 2").name,
            PadMachine::None => PadMachine::NONE_NAME,
        };
        assert_eq!(MACHINE_NAMES.get(value), Some(&want), "value {value}");
    }
}

/// A kit with every NIMBLE machine on a pad, edited, saves and loads
/// byte for byte; its codes are 14–19 (13 is NONE's).
#[test]
fn a_nimble_kit_round_trips() {
    let (mut project, _) = Project::boxed();
    *project.kit_mut(PartId::ALL[2]) = Kit::nimble();
    let pad_now = project.kit_mut(PartId::ALL[2]).pad_mut(PadId::ALL[0]);
    pad_now.knobs_mut().set(Knob::H, KnobValue::new(u7(99)));
    let mut bell = KnobSet::defaults(Machine::NimbleCowbell);
    bell.set(Knob::E, KnobValue::new(u7(90)));
    *project.kit_mut(PartId::ALL[2]).pad_mut(PadId::ALL[11]) = pad(Machine::NimbleCowbell, bell);
    let bytes = encode(&project);
    let (mut loaded, _) = Project::boxed();
    decode(&bytes, &mut loaded).expect("a NIMBLE kit loads");
    assert_eq!(loaded.kit(PartId::ALL[2]), project.kit(PartId::ALL[2]));
    assert_eq!(encode(&loaded), bytes);
    let codes: Vec<u8> = NimbleMachine::ALL
        .iter()
        .map(|n| n.machine().code())
        .collect();
    assert_eq!(codes, [14, 15, 16, 17, 18, 19, 20]);
}

/// A firmware before NIMBLE reads codes 14–20 as unknown and loads each
/// such pad as its default, lossy: as a code past this firmware's (21)
/// loads here.
#[test]
fn an_unknown_machine_code_loads_the_pads_default() {
    let (mut project, _) = Project::boxed();
    *project.kit_mut(PartId::ALL[0]) = Kit::nimble();
    let mut bytes = encode(&project);
    let offs = record_offsets(&bytes);
    let kit = offs[..offs.len() - 1]
        .iter()
        .copied()
        .find(|&offset| u16::from_le_bytes([bytes[offset], bytes[offset + 1]]) == 0x0024)
        .expect("a Kit record");
    bytes[kit + 4] = 21;
    fix_crc(&mut bytes);
    let (mut loaded, _) = Project::boxed();
    assert!(
        decode_project_lossy(&bytes, &mut loaded).expect("it loads"),
        "lossy"
    );
    let got = loaded.kit(PartId::ALL[0]).pad(PadId::ALL[0]);
    assert_eq!(got.machine(), Kit::DEFAULT.pad(PadId::ALL[0]).machine());
    assert_eq!(got.knobs(), Kit::DEFAULT.pad(PadId::ALL[0]).knobs());
    assert_eq!(
        loaded.kit(PartId::ALL[0]).pad(PadId::ALL[1]).machine(),
        PadMachine::Machine(Machine::NimbleSd)
    );
}

/// The factory NIMBLE kit through the `Instrument`: every pad struck a
/// block apart, 2 s, Part 1's bus.
const KIT_GOLDENS: &[(&str, (u64, [u32; 8]))] = &[(
    "nimble_kit",
    (
        0xcbbdaeef0568d5c6,
        [
            1016563149, 1059658548, 1038622169, 1019938803, 3158991502, 3161927445, 3146602419,
            3104584522,
        ],
    ),
)];

#[test]
fn the_nimble_kit_matches_its_golden() {
    use chimera_core::dsp::drum::view::KitWriter;
    let mut writer = KitWriter::take().expect("the kit writer, once a binary");
    let mut rig = common::drum::drum_rig(
        &mut writer,
        // Pins how the hits play, not what fits (`strike_burst_test`).
        common::drum::PLAY_BUDGET,
        &Kit::DEFAULT,
        &Kit::nimble(),
    );
    let mut out = Vec::new();
    for count in 0..2 * 48_000 / BLOCK_SIZE {
        if count < 12 {
            rig.note_on_vel(0, count as u8, 110);
        }
        rig.render(1);
        out.extend_from_slice(rig.inst.part_bus(0));
    }
    assert!(out.iter().any(|value| value.abs() > 1e-2), "silent");
    golden::check(KIT_GOLDENS, &[("nimble_kit", (fnv1a(&out), spots(&out)))]);
}
