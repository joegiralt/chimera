// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! FX refactor lock (ADR 0011, ADR 0014): chorus, delay and reverb output
//! frozen bit-for-bit before their buffers were trimmed to what their ranges
//! need. Re-record only for an intended sound change (`common::golden`).

mod common;

use chimera_core::dsp::Stereo;
use chimera_core::dsp::chorus::{ChorusParams, JunoChorus};
use chimera_core::dsp::delay::{DelayParams, TapeDelay};
use chimera_core::dsp::rev::Reverb;
use chimera_core::dsp::rev::sync::Tempo;
use chimera_core::dsp::reverb::{KnobMemory, RevSync, ReverbParams, ReverbType};
use chimera_hal::BLOCK_SIZE;
use common::{SR, fnv1a};

/// 50 blocks of a 110 Hz saw at 0.5, then silence; 450 blocks in all so a
/// 500 ms delay repeats at least once.
const BURST_BLOCKS: usize = 50;
const FX_BLOCKS: usize = 450;

#[derive(Clone, Copy)]
enum Fx {
    Chorus(ChorusParams),
    Delay(DelayParams),
    Reverb(ReverbParams),
}

/// ROOM at each MidiVerb II program's knobs, fitted on the Rust render
/// by the reference harness (ADR 0095): (program, its golden's name,
/// SIZE, DECAY, TONE, DIFFUSE, PRE-DLY, DAMP, LOOPS), SMEAR 0. Only the
/// programs whose fit passes.
const MV2_ROOM: &[(u8, &str, [f32; 7])] = &[
    (
        1,
        "rev_room_mv01",
        [0.42, 0.189, 0.036, 0.0, 0.0, 0.923, 0.0],
    ), // Small Bright .1
    (
        2,
        "rev_room_mv02",
        [0.924, 0.495, 0.024, 0.0, 0.073, 0.695, 0.0],
    ), // Small Bright .2
    (
        3,
        "rev_room_mv03",
        [0.847, 0.534, 0.034, 0.026, 0.088, 0.611, 0.161],
    ), // Small Bright .3
    (
        5,
        "rev_room_mv05",
        [0.644, 0.718, 0.0, 0.0, 0.085, 0.426, 0.634],
    ), // Medium Bright .6
    (
        8,
        "rev_room_mv08",
        [0.615, 0.708, 0.91, 0.0, 0.085, 0.402, 0.796],
    ), // Medium Dark .6
    (
        9,
        "rev_room_mv09",
        [0.44, 0.736, 0.937, 1.0, 0.079, 0.0, 1.0],
    ), // Medium Dark .5
    (
        10,
        "rev_room_mv10",
        [0.729, 0.756, 0.03, 1.0, 0.075, 0.0, 0.636],
    ), // Medium Bright .6
    (
        11,
        "rev_room_mv11",
        [0.847, 0.791, 0.0, 0.57, 0.092, 0.25, 0.863],
    ), // Medium Bright .8
    (
        14,
        "rev_room_mv14",
        [0.739, 0.897, 0.982, 0.745, 0.078, 0.0, 0.39],
    ), // Medium Dark 1.0
];

/// HALL at each MidiVerb II program's knobs, fitted on the Rust render by
/// the reference harness (ADR 0095 § HALL, as built): (program, its
/// golden's name, SIZE, DECAY, TONE, DIFFUSE, PRE-DLY, DAMP, SPREAD,
/// DENSITY), SMEAR 0. Only the programs whose fit passes.
const MV2_HALL: &[(u8, &str, [f32; 8])] = &[
    (
        7,
        "rev_hall_mv07",
        [
            0.170210, 0.224012, 0.972377, 0.308901, 0.174513, 0.637420, 0.425948, 0.340929,
        ],
    ),
    (
        12,
        "rev_hall_mv12",
        [
            0.523392, 0.189015, 0.834296, 0.652109, 0.081013, 0.862286, 0.046252, 0.107316,
        ],
    ),
    (
        13,
        "rev_hall_mv13",
        [
            0.636440, 0.213503, 0.796419, 0.947771, 0.060180, 0.959060, 0.007908, 1.000000,
        ],
    ),
    (
        15,
        "rev_hall_mv15",
        [
            0.206956, 0.173205, 0.006000, 0.833305, 0.000000, 0.563724, 0.000000, 0.119115,
        ],
    ),
    (
        16,
        "rev_hall_mv16",
        [
            0.054513, 0.206937, 0.116147, 0.442535, 0.014680, 0.012000, 0.012150, 0.496340,
        ],
    ),
    (
        22,
        "rev_hall_mv22",
        [
            0.042824, 0.388192, 0.000000, 0.251913, 0.013013, 0.316364, 0.004384, 0.296924,
        ],
    ),
    (
        23,
        "rev_hall_mv23",
        [
            0.921878, 0.300266, 0.012000, 0.383327, 0.058513, 0.626335, 0.878866, 0.207298,
        ],
    ),
    (
        27,
        "rev_hall_mv27",
        [
            0.107666, 0.455419, 0.269498, 0.533509, 0.015013, 0.246368, 0.008505, 0.223087,
        ],
    ),
];

/// BLOOM at each MidiVerb II program's knobs, fitted on the Rust render by
/// the reference harness (ADR 0095): (program, its golden's name, SWELL,
/// DECAY, TONE, DIFFUSE, PRE-DLY), SMEAR 0. One point for both, as the
/// unit's: only PRE-DLY differs, and each passes a step off on every knob.
const MV2_BLOOM: &[(u8, &str, [f32; 5])] = &[
    (45, "rev_bloom_mv45", [0.705, 0.948, 0.578, 0.165, 0.132]), // Bloom 1 8 Sec
    (49, "rev_bloom_mv49", [0.705, 0.948, 0.578, 0.165, 0.815]), // Bloom 2 7 Sec
];

/// GATE at each MidiVerb II program's knobs, fitted on the Rust render
/// (ADR 0095 § GATE and REVERSE, as built): (program, its golden's name,
/// LENGTH, TAIL, TONE, DENSITY, SHAPE, PRE-DLY, DAMP), SMEAR 0. Only the
/// programs whose fit passes.
const MV2_GATE: &[(u8, &str, [f32; 7])] = &[
    (
        31,
        "rev_gate_mv31",
        [0.335, 0.992, 0.0, 0.85, 0.142, 0.212, 0.187],
    ), // Slow Gate 200
    (
        32,
        "rev_gate_mv32",
        [0.539, 0.944, 0.332, 0.777, 0.113, 0.214, 0.097],
    ), // Slow Gate 250
    (
        34,
        "rev_gate_mv34",
        [0.895, 0.668, 0.0, 0.812, 0.0, 0.21, 0.165],
    ), // Slow Gate 450
    (
        35,
        "rev_gate_mv35",
        [0.585, 0.633, 0.383, 0.341, 0.742, 0.116, 1.0],
    ), // Fast Gate 150
    (
        36,
        "rev_gate_mv36",
        [0.452, 0.05, 0.658, 0.624, 0.679, 0.88, 0.525],
    ), // Fast Gate 75
];

/// REVERSE likewise, judged close at relaxed tolerances:
/// (program, name, LENGTH, REGEN, TONE, DENSITY, CURVE, ONSET).
const MV2_REVERSE: &[(u8, &str, [f32; 6])] = &[
    (
        40,
        "rev_reverse_mv40",
        [0.692, 0.0, 0.136, 0.899, 0.601, 0.593],
    ), // Reverse 400
    (
        47,
        "rev_reverse_mv47",
        [0.691, 0.335, 0.141, 0.737, 0.743, 0.364],
    ), // Regen. 2 Sec
    (
        48,
        "rev_reverse_mv48",
        [0.693, 0.938, 0.149, 1.0, 0.677, 0.432],
    ), // Regen. 8 Sec
];

fn cases() -> Vec<(&'static str, Fx)> {
    let reverb = |smear: f32, size: f32| ReverbParams {
        time: 0.7,
        damping: 0.3,
        size,
        mix: 0.5,
        smear,
        rate: 1.0,
        ..Default::default()
    };
    // A TYPE on its starting knobs, `f` tweaking them. MIX 0.3: at QUAD's
    // loudness a burst, and REGEN's, peak over 1.0 at 0.5.
    let burst = |t: ReverbType, f: fn(&mut ReverbParams)| {
        let mut p = ReverbParams {
            mix: 0.3,
            ..Default::default()
        }
        .with_type(t, &KnobMemory::new());
        f(&mut p);
        Fx::Reverb(p)
    };
    let mut v = vec![
        (
            "chorus_both",
            Fx::Chorus(ChorusParams {
                mode: 3,
                rate: 0.5,
                depth: 0.5,
                mix: 0.5,
            }),
        ),
        (
            "delay_375ms",
            Fx::Delay(DelayParams {
                feedback: 0.6,
                mix: 0.5,
                ..DelayParams::default()
            }),
        ),
        (
            "delay_500ms",
            Fx::Delay(DelayParams {
                time_ms: 500.0,
                feedback: 0.6,
                wow_flutter: 1.0,
                mix: 0.5,
                ..DelayParams::default()
            }),
        ),
        // Five saturated repeats in the render: the feedback loop's lock.
        (
            "delay_feedback_100ms",
            Fx::Delay(DelayParams {
                time_ms: 100.0,
                feedback: 0.6,
                mix: 0.5,
                ..DelayParams::default()
            }),
        ),
        ("reverb_ring", Fx::Reverb(reverb(0.0, 0.5))),
        ("reverb_ring_max_size", Fx::Reverb(reverb(0.0, 1.0))),
        ("reverb_ring_smear", Fx::Reverb(reverb(1.0, 0.5))),
        ("rev_room", burst(ReverbType::Room, |_| {})),
        ("rev_hall", burst(ReverbType::Hall, |_| {})),
        // The plate corner (reverb TYPEs spec § PLATE is a zone of HALL).
        (
            "rev_hall_plate",
            burst(ReverbType::Hall, |p| {
                (
                    p.size, p.time, p.tone, p.diffuse, p.damping, p.predelay, p.smear, p.rate,
                ) = (0.0, 0.35, 0.0, 1.0, 0.1, 0.0, 0.5, 0.6)
            }),
        ),
        ("rev_gate", burst(ReverbType::Gate, |_| {})),
        // Fast Gate: a hard cut, no TAIL.
        (
            "rev_gate_flat_tail0",
            burst(ReverbType::Gate, |p| (p.time, p.shape) = (0.0, 0.0)),
        ),
        // LENGTH synced to 1/8 at 120 BPM: 250 ms (reverb TYPEs T12).
        (
            "rev_gate_sync_8th_120",
            burst(ReverbType::Gate, |p| {
                (p.sync, p.size) = (RevSync::Time, 0.7)
            }),
        ),
        ("rev_reverse", burst(ReverbType::Reverse, |_| {})),
        ("rev_bloom", burst(ReverbType::Bloom, |_| {})),
        (
            "rev_reverse_regen",
            burst(ReverbType::Reverse, |p| p.time = 0.7),
        ),
    ];
    for &(_, name, k) in MV2_ROOM {
        let mut p = ReverbParams {
            mix: 0.3,
            ..Default::default()
        }
        .with_type(ReverbType::Room, &KnobMemory::new());
        (
            p.size, p.time, p.tone, p.diffuse, p.predelay, p.damping, p.shape, p.smear,
        ) = (k[0], k[1], k[2], k[3], k[4], k[5], k[6], 0.0);
        v.push((name, Fx::Reverb(p)));
    }
    for &(_, name, k) in MV2_HALL {
        let mut p = ReverbParams {
            mix: 0.3,
            ..Default::default()
        }
        .with_type(ReverbType::Hall, &KnobMemory::new());
        (
            p.size, p.time, p.tone, p.diffuse, p.predelay, p.damping, p.shape, p.density, p.smear,
        ) = (k[0], k[1], k[2], k[3], k[4], k[5], k[6], k[7], 0.0);
        v.push((name, Fx::Reverb(p)));
    }
    for &(_, name, k) in MV2_BLOOM {
        let mut p = ReverbParams {
            mix: 0.3,
            ..Default::default()
        }
        .with_type(ReverbType::Bloom, &KnobMemory::new());
        (p.size, p.time, p.tone, p.diffuse, p.predelay, p.smear) =
            (k[0], k[1], k[2], k[3], k[4], 0.0);
        v.push((name, Fx::Reverb(p)));
    }
    // MIX 0.25: Slow Gate 200's long TAIL peaks over 1.0 at 0.3.
    let mv = |t: ReverbType| {
        ReverbParams {
            mix: 0.25,
            ..Default::default()
        }
        .with_type(t, &KnobMemory::new())
    };
    for &(_, name, k) in MV2_GATE {
        let mut p = mv(ReverbType::Gate);
        (
            p.size, p.time, p.tone, p.diffuse, p.shape, p.predelay, p.damping, p.smear,
        ) = (k[0], k[1], k[2], k[3], k[4], k[5], k[6], 0.0);
        v.push((name, Fx::Reverb(p)));
    }
    for &(_, name, k) in MV2_REVERSE {
        let mut p = mv(ReverbType::Reverse);
        (
            p.size, p.time, p.tone, p.diffuse, p.shape, p.predelay, p.smear,
        ) = (k[0], k[1], k[2], k[3], k[4], k[5], 0.0);
        v.push((name, Fx::Reverb(p)));
    }
    v
}

/// Block `b` of the input signal; `phase` carries the saw between blocks.
fn input(b: usize, phase: &mut f32) -> [f32; BLOCK_SIZE] {
    let mut block = [0.0f32; BLOCK_SIZE];
    if b < BURST_BLOCKS {
        for s in block.iter_mut() {
            *s = *phase - 0.5;
            *phase = (*phase + 110.0 / SR as f32).fract();
        }
    }
    block
}

/// Stereo effects add L then R per block; the delay its insert output.
fn render(fx: Fx) -> Vec<f32> {
    let mut chorus = Box::new(JunoChorus::new());
    let mut delay = Box::new(TapeDelay::new());
    let mut reverb = Box::new(match fx {
        Fx::Reverb(p) => Reverb::of_type(p.kind),
        _ => Reverb::new(),
    });
    let mut out = Vec::with_capacity(2 * FX_BLOCKS * BLOCK_SIZE);
    let mut phase = 0.0f32;
    for b in 0..FX_BLOCKS {
        let mut block = input(b, &mut phase);
        match fx {
            Fx::Chorus(p) => {
                let mut wet = Stereo::SILENT;
                chorus.process_wet(&block, &p, SR, &mut wet);
                out.extend_from_slice(&wet.l);
                out.extend_from_slice(&wet.r);
            }
            Fx::Delay(p) => {
                delay.process(&mut block, &p, SR);
                out.extend_from_slice(&block);
            }
            Fx::Reverb(p) => {
                let mut wet = Stereo::SILENT;
                reverb.process(&block, &p, p.mix, Tempo::DEFAULT, SR, &mut wet);
                out.extend_from_slice(&wet.l);
                out.extend_from_slice(&wet.r);
            }
        }
    }
    out
}

const GOLDENS: &[(&str, u64)] = &[
    ("chorus_both", 0x666b43969f8ed31a),          // u32 LFO phase
    ("delay_375ms", 0x27ad936759de7c60),          // i16 line (ADR 0090)
    ("delay_500ms", 0xc8d373624e4ed6d5),          // i16 line (ADR 0090)
    ("delay_feedback_100ms", 0xf4e3becb40f763a3), // i16 line, two-multiply read (ADR 0090)
    // GRIT out (reverb TYPEs T5): SMEAR 0 is the T4 reference's GRIT 0.
    ("reverb_ring", 0x9ba856b838f0cb63),
    ("reverb_ring_max_size", 0x04e2df7756d97194),
    // tail gate + tail low-pass, and ADR 0121 SMEAR depths/RATE
    ("reverb_ring_smear", 0x1b88761cebc29f42),
    // ROOM v2 (ADR 0095, reverb TYPEs T9b), on program 5's knobs; HALL on
    // the LOOP engine (T10).
    ("rev_room", 0x26b083d01a7692f8),
    // ROOM v2 at each MidiVerb II program's fitted knobs (`MV2_ROOM`).
    ("rev_room_mv01", 0x10496e589c83394e),
    ("rev_room_mv02", 0xc476a64eb32c2793),
    ("rev_room_mv03", 0x122a2431e22f33c2),
    ("rev_room_mv05", 0x26b083d01a7692f8),
    ("rev_room_mv08", 0x1cc39a9cbbc80b6e),
    ("rev_room_mv09", 0x309ffff4d3dee87f),
    ("rev_room_mv10", 0x308d3f6cf9199c62),
    ("rev_room_mv11", 0x0161b56447da82d3),
    ("rev_room_mv14", 0xe6cd2c451e4c750b),
    ("rev_hall", 0x6aca219cb0b70005),
    // tail gate + tail low-pass, and ADR 0121 SMEAR depths/RATE
    ("rev_hall_plate", 0xc16ebf2b274f362f),
    // HALL at each MidiVerb II program's fitted knobs (`MV2_HALL`, T10b);
    // START is program 23's, so `rev_hall` and `rev_hall_mv23` agree.
    ("rev_hall_mv07", 0xec1bf9029508bab5),
    ("rev_hall_mv12", 0xd67857728ee8073c),
    ("rev_hall_mv13", 0x2b42ba4d907cc218),
    ("rev_hall_mv15", 0x13a6968b2b22ac98),
    ("rev_hall_mv16", 0xbe7451b932e667b8),
    ("rev_hall_mv22", 0xfae1224ef7c9ddf1),
    ("rev_hall_mv23", 0x6aca219cb0b70005),
    ("rev_hall_mv27", 0x172c5a3d446f4785),
    // GATE and REVERSE on the BURST engine (reverb TYPEs T8).
    ("rev_gate", 0xae13e5dde4003b5d),
    ("rev_gate_flat_tail0", 0xabd350c08bf07adc),
    // LENGTH synced (reverb TYPEs T12); without ORBIT SYNC plays OFF
    // (private #367).
    (
        "rev_gate_sync_8th_120",
        if cfg!(feature = "orbit") {
            0x06d7e091fa143978
        } else {
            0x14016e444006b40d
        },
    ),
    ("rev_reverse", 0xba42a8be357440a8),
    ("rev_reverse_regen", 0x6f74acbee1a3065c),
    // BLOOM (ADR 0095, reverb TYPEs T11) on program 45's knobs, and at
    // each MidiVerb II Bloom's fitted knobs (`MV2_BLOOM`).
    ("rev_bloom", 0xe3efd6f502ebc6ca),
    ("rev_bloom_mv45", 0xe3efd6f502ebc6ca),
    ("rev_bloom_mv49", 0x5c4a7af1488bdf98),
    ("rev_gate_mv31", 0x2d6d80beb85f644c),
    ("rev_gate_mv32", 0x2d844d9b8c1ba203),
    ("rev_gate_mv34", 0x0cc994356672beb1),
    ("rev_gate_mv35", 0xf5c76bebe6eaf1ba),
    ("rev_gate_mv36", 0x6b9cbd7b23bba190),
    ("rev_reverse_mv40", 0x546ceccbd684a489),
    ("rev_reverse_mv47", 0xf5951e010a88f63f),
    ("rev_reverse_mv48", 0xaa90cfde64f51a36),
];

#[test]
fn fx_goldens_match() {
    let got: Vec<_> = cases()
        .into_iter()
        .map(|(name, fx)| (name, fnv1a(&render(fx))))
        .collect();
    common::golden::check(GOLDENS, &got);
}

/// ADR 0011's gate for the FX cases, run before their goldens are
/// recorded: finite, within ±1.0, and audible.
#[test]
fn fx_cases_pass_the_sanity_gate() {
    for (name, fx) in cases() {
        let out = render(fx);
        assert!(out.iter().all(|s| s.is_finite()), "{name}: non-finite");
        let peak = out.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        assert!((1e-3..=1.0).contains(&peak), "{name}: peak {peak}");
    }
}

/// A case whose effect is bypassed would lock only the dry input.
#[test]
fn fx_cases_are_not_dry() {
    let mut phase = 0.0f32;
    let dry: Vec<f32> = (0..FX_BLOCKS).flat_map(|b| input(b, &mut phase)).collect();
    for (name, fx) in cases() {
        assert_ne!(fnv1a(&render(fx)), fnv1a(&dry), "{name} is bypassed");
    }
}
