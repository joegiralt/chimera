// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

extern crate std;
use std::boxed::Box;
use std::vec::Vec;

use super::*;
use crate::block::Block;

const SR: u32 = crate::hw::SAMPLE_RATE;

fn with_engine<R>(f: impl FnOnce(&mut VaEngine) -> R) -> R {
    let mut slot = Box::new(MaybeUninit::<VaEngine>::uninit());
    f(VaEngine::init_in_place(&mut slot))
}

fn run(e: &mut VaEngine, p: &VaParams, blocks: usize) -> Vec<u32> {
    let mut out = [0.0f32; BLOCK_SIZE];
    (0..blocks)
        .flat_map(|_| {
            e.render(&mut out, p, SR);
            out.map(f32::to_bits)
        })
        .collect()
}

/// RING of two saws 6 cents apart beats at 0.906 Hz at C4. Its mean over
/// whole beats is zero (the saws' correlation averages out across the
/// beat), so the sweep's "DC" on VA INIT is the beat seen through a
/// window shorter than it, not a DC term in the operator.
#[test]
#[cfg_attr(miri, ignore = "seconds of audio: hours under Miri")]
fn ring_has_no_dc_over_whole_beats() {
    for (amount, stability) in [(0.5, 1.0), (1.0, 1.0)] {
        let p = VaParams {
            mode: VaMode::Ring,
            amount,
            stability,
            fine: [0.0, 6.0],
            ..VaParams::default()
        };
        let y = with_engine(|e| {
            e.note_on(60, &p, PartId::new(0).unwrap(), SR);
            run(e, &p, 225); // past the sweep's DC_FROM
            // 4 beats, to a whole block
            let beat = SR as f32 / (261.625_58 * (exp2(6.0 / 1200.0) - 1.0));
            run(e, &p, (4.0 * beat / BLOCK_SIZE as f32) as usize)
        });
        let y: Vec<f32> = y.into_iter().map(f32::from_bits).collect();
        let mean = |y: &[f32]| y.iter().sum::<f32>() / y.len() as f32;
        let rms = (y.iter().map(|v| v * v).sum::<f32>() / y.len() as f32).sqrt();
        assert!(mean(&y).abs() < 0.003 * rms, "{} of {rms}", mean(&y));
    }
}

/// The carry is `carry_restores_the_state` (spec § Stability, free-run):
/// `carry` is the crate's, so its test lives here.
#[test]
fn carry_restores_the_state() {
    let p = VaParams {
        stability: 0.5,
        fine: [0.0, 6.0],
        ..VaParams::default()
    };
    let part = PartId::new(2).unwrap();
    let c = with_engine(|e| {
        e.place(VoiceIdx::ALL[3]);
        e.note_on(69, &p, part, SR);
        run(e, &p, 225);
        let c = e.carry();
        with_engine(|f| {
            f.restore(c);
            assert_eq!(f.osc_phase(), e.osc_phase());
            assert_eq!(f.character(), e.character());
            assert!(f.character().is_some());
            assert!(!f.is_active());
        });
        c
    });
    let next = || {
        with_engine(|e| {
            e.place(VoiceIdx::ALL[3]);
            e.restore(c);
            e.hold();
            e.note_on(64, &p, part, SR);
            assert_ne!(e.osc_phase(), [0.0; 2], "below STAB 1 the phases run on");
            run(e, &p, 150)
        })
    };
    assert_eq!(next(), next());
}

/// LOOPFM stores its phase in `VarOsc`: the carry restores it, and
/// below STAB 1 the next note runs on from it.
#[test]
fn loopfm_carry_restores() {
    crate::bank2::DOOR_CELL.open_host_if_linked();
    let p = VaParams {
        mode: VaMode::LoopFm,
        amount: 0.8,
        stability: 0.5,
        fine: [0.0, 6.0],
        ..VaParams::default()
    };
    let part = PartId::new(2).unwrap();
    let c = with_engine(|e| {
        e.place(VoiceIdx::ALL[3]);
        e.note_on(69, &p, part, SR);
        run(e, &p, 225);
        let c = e.carry();
        with_engine(|f| {
            f.restore(c);
            assert_eq!(f.osc_phase(), e.osc_phase());
            assert_ne!(f.osc_phase(), [0.0; 2]);
        });
        c
    });
    let next = || {
        with_engine(|e| {
            e.place(VoiceIdx::ALL[3]);
            e.restore(c);
            e.hold();
            e.note_on(64, &p, part, SR);
            assert_ne!(e.osc_phase(), [0.0; 2], "below STAB 1 the phases run on");
            run(e, &p, 150)
        })
    };
    let (a, b) = (next(), next());
    assert!(a.iter().all(|v| f32::from_bits(*v).is_finite()));
    assert_eq!(a, b);
}

/// The carry holds the walks and the streams themselves: two engines
/// restoring one carry would agree whatever it held.
#[test]
fn the_carry_holds_the_walks_and_streams() {
    let p = VaParams {
        stability: 0.25,
        ..VaParams::default()
    };
    with_engine(|e| {
        e.place(VoiceIdx::ALL[1]);
        e.note_on(69, &p, PartId::new(1).unwrap(), SR);
        run(e, &p, 300);
        with_engine(|f| {
            f.restore(e.carry());
            let (mut a, mut b) = (e.stab, f.stab);
            for _ in 0..64 {
                let d = Depth::new(0.25);
                assert_eq!(a.step(d), b.step(d));
                let js = JitterScale::new(d);
                assert_eq!(js.draw(&mut a), js.draw(&mut b));
            }
        });
    });
}

/// STAB 1 on an idle engine that ran before starts at phase 0: it
/// renders as an engine that never played.
#[test]
fn stab_one_resets_a_restored_engine() {
    let part = PartId::new(0).unwrap();
    let alive = VaParams {
        stability: 0.5,
        fine: [0.0, 6.0],
        ..VaParams::default()
    };
    let c = with_engine(|e| {
        e.note_on(69, &alive, part, SR);
        run(e, &alive, 77);
        e.carry()
    });
    let steady = VaParams {
        fine: [0.0, 6.0],
        ..VaParams::default()
    };
    let played = with_engine(|e| {
        e.restore(c);
        assert_ne!(e.osc_phase(), [0.0; 2]);
        e.hold();
        e.note_on(69, &steady, part, SR);
        assert_eq!(e.osc_phase(), [0.0; 2]);
        run(e, &steady, 150)
    });
    let fresh = with_engine(|e| {
        e.hold();
        e.note_on(69, &steady, part, SR);
        run(e, &steady, 150)
    });
    assert_eq!(played, fresh);
}

/// Every MODE's output bits, hashed (FNV-1a): two notes, STABILITY's
/// jitter, SUB, a SHAPE and a MODE change under way. The constant is
/// main's before NOISE (ADR 0197): LEVEL 0 must leave every bit as it was.
/// Re-pinned when SYNC's slave started on the master's phase at the
/// swap (private #670), and for AM's corrected product (private #660, ADR 0321).
#[test]
fn noise_off_is_bit_identical() {
    crate::bank2::DOOR_CELL.open_host_if_linked();
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for (i, &m) in VaMode::ALL.iter().enumerate() {
        let p = VaParams {
            mode: m,
            amount: 0.7,
            sub: 0.4,
            stability: 0.6,
            wave: [0.5, 0.9],
            shape: [0.3, 0.0],
            fine: [0.0, 7.0],
            coarse: [0, 5],
            ..VaParams::default()
        };
        let next = VaParams {
            mode: VaMode::ALL[(i + 3) % VaMode::ALL.len()],
            ..p
        };
        let bits = with_engine(|e| {
            e.place(VoiceIdx::ALL[1]);
            e.note_on(45, &p, PartId::new(1).unwrap(), SR);
            let mut v = run(e, &p, 120);
            e.note_on(64, &p, PartId::new(1).unwrap(), SR);
            v.extend(run(e, &next, 120));
            v
        });
        for b in bits {
            for byte in b.to_le_bytes() {
                h = (h ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
        }
    }
    assert_eq!(h, 0x822e_87e3_5cd8_723d, "hash {h:#018x}");
}

/// A modulated CRSE written raw: NaN lands on 0 semitones, the far ends on
/// ±24.
#[test]
fn a_raw_coarse_write_maps_nan_to_unison_and_clamps() {
    let mut params = VaParams::default();
    for (raw, semis) in [
        (f32::NAN, 0),
        (1e9, 24),
        (-1e9, -24),
        (-3.6, -4),
        (24.4, 24),
    ] {
        params.write(VaParams::CRSE1, raw);
        assert_eq!(params.get(VaParams::CRSE1), semis as f32, "{raw}");
    }
}
