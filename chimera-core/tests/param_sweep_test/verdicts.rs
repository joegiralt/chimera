// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// private #374, ADR 0110: with RES 1 the filter self-oscillates, yet after
/// note-off the voice follows its engine's tail down and frees, with no step
/// at its end.
#[test]
fn a_self_oscillating_filter_dies_with_its_note() {
    for patch in [
        Patch::AlgoInit,
        Patch::ModalInit(ResonatorMode::String),
        Patch::ModalInit(ResonatorMode::Modal),
        Patch::ModalInit(ResonatorMode::Bowed),
        Patch::ModalInit(ResonatorMode::Sympathetic),
    ] {
        let mut b = Bench::new(patch, PartParams::default(), FxParams::OFF);
        b.set(&find(BlockRef::Filter, FilterParams::RESONANCE), 1.0);
        let mut t = Tape::default();
        for blk in 0..30_000 {
            match blk {
                0 => b.note(MidiNote::new(60).unwrap(), Some(Velocity::DEFAULT)),
                150 => b.note(MidiNote::new(60).unwrap(), None),
                _ => {}
            }
            b.render(&mut t);
        }
        let name = patch.name();
        let end = 150
            + t.freed(150)
                .unwrap_or_else(|| panic!("{name}: the voice rings on"));
        let rms = |from: usize, to: usize| {
            let x = &t.bus[from * 64..to * 64];
            (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
        };
        let (at_off, near_end) = (rms(140, 150), rms(end - 40, end));
        assert!(
            near_end < 0.01 * at_off,
            "{name}: {at_off:.3} at note-off, {near_end:.3} before it frees"
        );
        let step = |a: usize, b: usize| {
            t.bus[a * 64..b * 64]
                .windows(2)
                .map(|w| (w[1] - w[0]).abs())
                .fold(0.0, f32::max)
        };
        let (before, at_end) = (step(end - 4, end - 1), step(end - 1, end + 1));
        assert!(at_end <= 1.5 * before, "{name}: a step at the voice's end");
    }
}
