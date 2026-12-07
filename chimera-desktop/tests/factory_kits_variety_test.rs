// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The factory kits and VARIETY (ADR 0372): they ship at VARIETY 0, and
//! at pad 0 each plays its groove bit for bit at any KIT VARIETY; BOOM BOX
//! at VARIETY 96 renders to a pinned hash (`drum_variety_kit`), which
//! pins the draw (its table and its stream).

use std::sync::{LazyLock, Mutex};

use chimera_core::dsp::drum::types::{Kit, KitVariety, PadId, Variety};
use chimera_core::dsp::drum::view::KitWriter;
use chimera_core::dsp::fx_bus::FxBus;
use chimera_core::hw::{CPU_HZ_REV_V, SampleBudget};
use chimera_core::instrument::{AudioShared, DacBlocks, Instrument};
use chimera_core::note_queue::{NoteEvent, NoteKind};
use chimera_core::params::EngineType;
use chimera_core::preset::Sound;
use chimera_core::project::{PartId, Performance};
use chimera_core::scope::{ScopeWriter, scope_buffer};
use chimera_core::source_table::GateView;
use chimera_core::{MidiNote, Velocity};
use chimera_desktop::factory_sounds::{build, source};
use chimera_hal::{BLOCK_SIZE, SAMPLE_RATE};
use chimera_midi::value::U7;

const SOURCES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../tools/factory-sounds");

static WRITER: LazyLock<Mutex<KitWriter>> =
    LazyLock::new(|| Mutex::new(KitWriter::take().expect("the kit writer, once")));

/// `snd` playing `kit`'s groove rows twice (16 steps at 110 BPM) on Part
/// 1: pair 1's L/R, from boot's hit seeds.
fn groove(snd: &Sound, kit: &Kit, rows: &[(PadId, Vec<u8>)]) -> Vec<f32> {
    let mut writer = WRITER
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    writer.reset();
    for part in PartId::ALL {
        writer.publish(
            part,
            if part == PartId::ALL[0] {
                kit
            } else {
                &Kit::DEFAULT
            },
        );
    }
    let mut perf = Performance::new();
    **perf.edit(PartId::ALL[0]).sound = snd.clone();
    let channel = perf.part(PartId::ALL[0]).mix.channel;
    let shared = Box::new(AudioShared::from_performance(&perf));
    let mut inst = Box::new(Instrument::new(
        SAMPLE_RATE,
        SampleBudget::for_cpu(CPU_HZ_REV_V),
    ));
    let mut fx = Box::new(FxBus::new());
    let mut dac = Box::new(DacBlocks::new());
    let mut scope = ScopeWriter::new(Box::leak(Box::new(scope_buffer())).split().0);
    let step_blocks = (60.0 / 110.0 / 4.0 * SAMPLE_RATE as f32 / BLOCK_SIZE as f32) as usize;
    let steps = rows.iter().map(|(_, row)| row.len()).max().unwrap_or(16);
    let mut out = Vec::new();
    for block in 0..2 * steps * step_blocks {
        if block % step_blocks == 0 {
            let step = (block / step_blocks) % steps;
            for (pad, row) in rows {
                if let Some(&vel) = row.get(step).filter(|&&vel| vel > 0) {
                    let ev = NoteEvent {
                        channel,
                        note: MidiNote::new(pad.index() as u8).unwrap(),
                        kind: NoteKind::On(Velocity::new(vel).unwrap()),
                    };
                    inst.handle_with(ev, &shared, &GateView::empty());
                }
            }
        }
        inst.render_with(&mut fx, &mut dac, &shared, &mut scope, &GateView::empty());
        out.extend_from_slice(&dac.out()[0]);
    }
    out
}

fn with(kit: &Kit, amount: u8, pct: u8) -> Kit {
    let mut varied = *kit;
    for pad in PadId::ALL {
        varied
            .pad_mut(pad)
            .set_variety(Variety::new(U7::new(amount).unwrap()));
    }
    varied.set_variety(KitVariety::new(pct).unwrap());
    varied
}

fn fnv1a(samples: &[f32]) -> u64 {
    samples.iter().fold(0xcbf2_9ce4_8422_2325, |hash, sample| {
        sample
            .to_bits()
            .to_le_bytes()
            .iter()
            .fold(hash, |hash, &byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
            })
    })
}

#[test]
fn every_factory_kit_ships_at_0_and_plays_as_before_at_any_kit_scale() {
    let all = build::sources(std::path::Path::new(SOURCES)).unwrap();
    let kits: Vec<_> = all
        .iter()
        .filter(|src| src.engine == EngineType::Drum)
        .collect();
    assert!(kits.len() >= 8);
    for src in kits {
        let name = src.name.as_str();
        assert!(
            PadId::ALL
                .into_iter()
                .all(|pad| src.kit.pad(pad).variety() == Variety::ZERO),
            "{name} ships with VARIETY"
        );
        assert_eq!(src.kit.variety(), KitVariety::DEFAULT, "{name}");
        let snd = source::to_sound(src).unwrap();
        let rows = &src.groove.as_ref().unwrap().rows;
        let plain = groove(&snd, &src.kit, rows);
        for pct in [0, 200] {
            let got = groove(&snd, &with(&src.kit, 0, pct), rows);
            assert!(
                got.iter()
                    .zip(&plain)
                    .all(|(got, want)| got.to_bits() == want.to_bits()),
                "{name} at KIT {pct} %"
            );
        }
    }
}

/// BOOM BOX at VARIETY 96: the draw, pinned (re-recorded for ADR 0382's
/// 9 dB and BOOM BOX's trim). `GOLDEN_RECORD=1` prints it.
#[test]
fn drum_variety_kit_golden() {
    const WANT: u64 = 0x4770_2e1e_775f_1231;
    let all = build::sources(std::path::Path::new(SOURCES)).unwrap();
    let src = all
        .iter()
        .find(|src| src.name.as_str() == "BOOM BOX")
        .unwrap();
    let snd = source::to_sound(src).unwrap();
    let rows = &src.groove.as_ref().unwrap().rows;
    let got = fnv1a(&groove(&snd, &with(&src.kit, 96, 100), rows));
    if std::env::var_os("GOLDEN_RECORD").is_some() {
        println!("drum_variety_kit: {got:#018x}");
        return;
    }
    assert_eq!(got, WANT, "drum_variety_kit: GOLDEN_RECORD=1 prints it");
}
