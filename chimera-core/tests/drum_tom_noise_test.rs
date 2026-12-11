// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! TONE TOM's NOISE is a stick you hear at any PITCH (chimera-releases#25):
//! the burst (a hit at NOISE n less the hit at 0, the same seed; DRIVE 0
//! adds them) against the hit, peaks, on a low and a high tom.

use chimera_core::Velocity;
use chimera_core::dsp::drum::kernel::KernelState;
use chimera_core::dsp::drum::laws::resolve;
use chimera_core::dsp::drum::types::{HitSeed, Knob, KnobSet, KnobValue, Machine, SampleRate};
use chimera_core::hw::BLOCK_SIZE;
use chimera_midi::value::U7;

/// A TONE TOM hit at PITCH `pitch` and NOISE `noise`, its first 100 ms.
fn hit(pitch: u8, noise: u8) -> Vec<f32> {
    let mut ks = KnobSet::defaults(Machine::ToneTom);
    ks.set(Knob::A, KnobValue::new(U7::new(pitch).unwrap()));
    ks.set(Knob::E, KnobValue::new(U7::new(noise).unwrap()));
    let params = resolve(Machine::ToneTom, &ks);
    let mut kernel = KernelState::strike(
        params,
        Velocity::new(110).unwrap(),
        HitSeed::new(7),
        SampleRate::HW,
    );
    let mut out = Vec::new();
    for _ in 0..75 {
        let mut block = [0.0; BLOCK_SIZE];
        kernel.render(&mut block);
        out.extend_from_slice(&block);
    }
    out
}

fn peak(samples: &[f32]) -> f32 {
    samples
        .iter()
        .fold(0.0, |most, sample| most.max(sample.abs()))
}

/// The burst at NOISE `noise` against the hit at 0, dB.
fn burst_db(pitch: u8, noise: u8) -> f32 {
    let (body, with) = (hit(pitch, 0), hit(pitch, noise));
    let burst: Vec<f32> = with
        .iter()
        .zip(&body)
        .map(|(hit, body)| hit - body)
        .collect();
    20.0 * (peak(&burst) / peak(&body)).log10()
}

#[test]
fn tom_noise_is_heard_at_every_pitch() {
    for pitch in [30, 70] {
        let (mid, top) = (burst_db(pitch, 45), burst_db(pitch, 127));
        assert!(
            (-6.0..=6.0).contains(&top),
            "PITCH {pitch}: NOISE 127 {top:.1} dB"
        );
        assert!(
            (-16.0..=-3.0).contains(&mid),
            "PITCH {pitch}: NOISE 45 {mid:.1} dB"
        );
    }
}
