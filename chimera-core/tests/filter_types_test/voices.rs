// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// A voice at `res` and 500 Hz, C4 held 0.5 s, run until its engine ends:
/// every sample, and the voice, idle again.
fn ring_out(engine: EngineType, res: f32) -> (Vec<f32>, Rig, ParamSnapshot) {
    let mut p = ParamSnapshot::for_engine(engine);
    (p.filter.cutoff, p.filter.resonance) = (500.0, res);
    let mut r = Rig::new(SR);
    r.note_on(MidiNote::new(60).unwrap(), Velocity::new(100).unwrap(), &p);
    let mut out = Vec::new();
    let mut b = [0.0f32; BLOCK_SIZE];
    for blk in 0..20_000 {
        if blk == 375 {
            r.note_off();
        }
        r.render(&mut b, &p, &ModState::new());
        out.extend_from_slice(&b);
        if !r.is_active() {
            // One more block: the idle voice's silence.
            r.render(&mut b, &p, &ModState::new());
            out.extend_from_slice(&b);
            return (out, r, p);
        }
    }
    panic!("{engine:?}: never ended");
}

/// ALGO and MODAL INIT at RES 1: the amp gate (ADR 0110) has taken the ring
/// down when the engine ends (private #374), and what is left fades over one block,
/// so the end steps no more than the ring itself does.
#[test]
fn a_voice_ending_mid_oscillation_fades_without_a_click() {
    for engine in [EngineType::Algo, EngineType::Modal] {
        let (y, ..) = ring_out(engine, 1.0);
        let step = |w: &[f32]| {
            w.windows(2)
                .map(|p| (p[1] - p[0]).abs())
                .fold(0.0f32, f32::max)
        };
        let n = y.len();
        // The ring before the end, and the end: the fade block and silence.
        let (ring, end) = (
            step(&y[n - 40 * BLOCK_SIZE..n - 2 * BLOCK_SIZE]),
            step(&y[n - 2 * BLOCK_SIZE - 1..]),
        );
        println!("{engine:?}: ring step {ring:.4}, end step {end:.4}");
        assert!(
            end <= ring * 1.1 + 1e-5,
            "{engine:?}: the end steps {end}, the ring {ring}"
        );
    }
}

/// The same, with the voice stolen (`kill`) in the block its engine ends
/// in: the steal fade stops with the engine, half way down, and the end
/// fade takes it the rest of the way.
#[test]
fn an_engine_ending_inside_a_steal_fade_fades_too() {
    for engine in [EngineType::Algo, EngineType::Modal] {
        // The block the engine ends in: the last but the idle one.
        let (y, ..) = ring_out(engine, 1.0);
        let end = y.len() / BLOCK_SIZE - 2;
        let mut p = ParamSnapshot::for_engine(engine);
        (p.filter.cutoff, p.filter.resonance) = (500.0, 1.0);
        let mut r = Rig::new(SR);
        r.note_on(MidiNote::new(60).unwrap(), Velocity::new(100).unwrap(), &p);
        let (mut out, mut b) = (Vec::new(), [0.0f32; BLOCK_SIZE]);
        for blk in 0..=end + 1 {
            if blk == 375 {
                r.note_off();
            }
            if blk == end {
                r.kill();
            }
            r.render(&mut b, &p, &ModState::new());
            out.extend_from_slice(&b);
        }
        assert!(!r.is_active(), "{engine:?}: still active");
        let step = |w: &[f32]| {
            w.windows(2)
                .map(|p| (p[1] - p[0]).abs())
                .fold(0.0f32, f32::max)
        };
        let n = out.len();
        let (ring, end) = (
            step(&out[n - 40 * BLOCK_SIZE..n - 2 * BLOCK_SIZE]),
            step(&out[n - 2 * BLOCK_SIZE - 1..]),
        );
        println!("{engine:?} stolen: ring step {ring:.4}, end step {end:.4}");
        assert!(
            end <= ring + 1e-5,
            "{engine:?}: the end steps {end}, the ring {ring}"
        );
    }
}

/// A voice that ended self-oscillating starts its next note from rest: bit
/// for bit as a voice that ended at RES 0 does (the engine before the
/// filter ran the same either way), and on ALGO as a fresh voice does.
/// MODAL's engine itself doesn't restart bit for bit as a fresh one.
#[test]
fn a_voice_reused_after_oscillation_starts_from_rest() {
    let first_block = |r: &mut Rig, p: &ParamSnapshot| {
        let mut b = [0.0f32; BLOCK_SIZE];
        r.note_on(MidiNote::new(60).unwrap(), Velocity::new(100).unwrap(), p);
        r.render(&mut b, p, &ModState::new());
        b.map(f32::to_bits)
    };
    for engine in [EngineType::Algo, EngineType::Modal] {
        for next_res in [1.0, 0.0] {
            let (_, mut rang, mut p) = ring_out(engine, 1.0);
            let (_, mut quiet, _) = ring_out(engine, 0.0);
            p.filter.resonance = next_res;
            let got = first_block(&mut rang, &p);
            assert_eq!(
                got,
                first_block(&mut quiet, &p),
                "{engine:?} next RES {next_res}"
            );
            if engine == EngineType::Algo {
                assert_eq!(
                    got,
                    first_block(&mut Rig::new(SR), &p),
                    "fresh, next RES {next_res}"
                );
            }
        }
    }
}

#[test]
fn default_mode_is_in_modes_and_mode_stays_in_modes() {
    assert_eq!(FilterKind::Svf.default_mode(), FilterMode::Lp24);
    assert_eq!(
        FilterParams::default().mode(),
        FilterKind::Svf.default_mode()
    );
    // MODE's static default is the index of CLEAN's.
    let spec = FILTER_SPECS
        .iter()
        .find(|s| s.id == FilterParams::MODE)
        .unwrap();
    assert_eq!(
        FilterKind::Svf.modes()[spec.default as usize],
        FilterKind::Svf.default_mode()
    );
    for k in FilterKind::BUILT {
        let modes = k.modes();
        assert!(modes.contains(&k.default_mode()), "{k:?}");
        assert_eq!(k.mode_labels().len(), modes.len(), "{k:?}");
        let mut p = FilterParams::default();
        p.set_kind(k);
        for v in 0..=7 {
            p.write(FilterParams::MODE, v as f32);
            assert!(modes.contains(&p.mode()), "{k:?} write {v}");
        }
        for code in 0..=255u8 {
            let mut q = p;
            q.set_enum_code(FilterParams::MODE, code);
            assert!(modes.contains(&q.mode()), "{k:?} code {code}");
        }
    }
}
