// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The kits inspired by the 606, 808 and 909 on the NIMBLE line, for the
//! owner's ear: each kit's QA groove (dry, as its gate plays it), then its
//! groove over the quiet bed (`drum_bed_ab_test`'s: VA INIT at 1.2 kHz,
//! C4 Eb4 G4, its Part at about −18 LUFS alone). Through the whole
//! `Instrument` and limiter, never normalised. QA only:
//! `cargo test --release -p chimera-desktop --test oh_kits_ab_test -- --ignored --nocapture`
//! (`OH_KITS_DIR` the folder, `~/dev/reviews/oh-kits-ab` by default).

use std::sync::{LazyLock, Mutex};

use chimera_core::dsp::drum::types::Kit;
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
use chimera_core::{MidiChannel, MidiNote, Velocity};
use chimera_desktop::factory_sounds::{build, source};
use chimera_hal::{BLOCK_SIZE, SAMPLE_RATE};

const SOURCES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../tools/factory-sounds");
const KITS: [&str; 3] = ["6OH6", "8OH8", "9OH9"];
const BED: [u8; 3] = [60, 63, 67];
const BED_VEL: u8 = 90;
const BED_CUTOFF_HZ: f32 = 1200.0;
const BED_PART_LEVEL: f32 = 0.348;

static WRITER: LazyLock<Mutex<KitWriter>> =
    LazyLock::new(|| Mutex::new(KitWriter::take().expect("the kit writer, once")));

/// `snd`'s `kit` playing its groove twice on Part 1, over the bed on Part
/// 2 when `with_bed`: pair 1's L/R.
fn over_bed(snd: &Sound, kit: &Kit, groove: &source::Groove, with_bed: bool) -> Vec<f32> {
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
    **perf.edit(PartId::ALL[1]).sound = Sound::init(EngineType::Va);
    let mut shared = Box::new(AudioShared::from_performance(&perf));
    let drums = shared.parts[0].mix.channel;
    let bed = MidiChannel::new(1).unwrap();
    for (index, part) in shared.parts.iter_mut().enumerate() {
        part.mix.channel = match index {
            0 => drums,
            1 => bed,
            _ => MidiChannel::new(15).unwrap(),
        };
    }
    shared.parts[1].params.filter.cutoff = BED_CUTOFF_HZ;
    shared.parts[1].mix.level = BED_PART_LEVEL;
    let mut inst = Box::new(Instrument::new(
        SAMPLE_RATE,
        SampleBudget::for_cpu(CPU_HZ_REV_V),
    ));
    let mut fx = Box::new(FxBus::new());
    let mut dac = Box::new(DacBlocks::new());
    let mut scope = ScopeWriter::new(Box::leak(Box::new(scope_buffer())).split().0);
    let on = |channel, note: u8, vel: u8| NoteEvent {
        channel,
        note: MidiNote::new(note).unwrap(),
        kind: NoteKind::On(Velocity::new(vel).unwrap()),
    };
    for note in BED.iter().copied().filter(|_| with_bed) {
        inst.handle_with(on(bed, note, BED_VEL), &shared, &GateView::empty());
    }
    let step_blocks = (groove.step_s() * SAMPLE_RATE as f32 / BLOCK_SIZE as f32).round() as usize;
    let steps = groove.steps();
    let mut out = Vec::new();
    for block in 0..(2 * steps + 8) * step_blocks {
        if block % step_blocks == 0 && block / step_blocks < 2 * steps {
            let step = (block / step_blocks) % steps;
            for (pad, row) in &groove.rows {
                if let Some(&vel) = row.get(step).filter(|&&vel| vel > 0) {
                    inst.handle_with(
                        on(drums, pad.index() as u8, vel),
                        &shared,
                        &GateView::empty(),
                    );
                }
            }
        }
        inst.render_with(&mut fx, &mut dac, &shared, &mut scope, &GateView::empty());
        out.extend_from_slice(&dac.out()[0]);
    }
    out
}

fn peak_db(lr: &[f32]) -> f32 {
    20.0 * lr
        .iter()
        .fold(0.0f32, |most, sample| most.max(sample.abs()))
        .max(1e-9)
        .log10()
}

#[test]
#[ignore = "QA renders for the owner: --ignored --nocapture"]
fn oh_kits_listening_set() {
    let dir = std::env::var("OH_KITS_DIR")
        .unwrap_or_else(|_| format!("{}/dev/reviews/oh-kits-ab", std::env::var("HOME").unwrap()));
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let all = build::sources(std::path::Path::new(SOURCES)).unwrap();
    let mut entries = Vec::new();
    for name in KITS {
        let src = all.iter().find(|src| src.name.as_str() == name).unwrap();
        let snd = source::to_sound(src).unwrap();
        let tag = name.to_lowercase();
        let groove = src.groove.as_ref().unwrap();
        let mut dry = snd.clone();
        dry.params.out.sends = [chimera_core::dsp::SendLevel::OFF; 3];
        let qa = over_bed(&dry, &src.kit, groove, false);
        let bed = over_bed(&snd, &src.kit, groove, true);
        for (file, what, lr) in [
            (
                format!("{tag}-groove.wav"),
                "its QA groove alone, sends off, as the kit gate plays it",
                &qa,
            ),
            (
                format!("{tag}-over-bed.wav"),
                "its groove over the quiet bed",
                &bed,
            ),
        ] {
            chimera_desktop::listen::write_wav_stereo(&dir.join(&file), lr).unwrap();
            println!("{file:24} {:6.1} dBFS", peak_db(lr));
            entries.push(format!(
                "    {{\"file\": \"{file}\", \"kit\": \"{name}\", \"what\": \"{what}\", \"trim_db\": {:.1}, \"peak_dbfs\": {:.1}}}",
                src.trim,
                peak_db(lr)
            ));
        }
    }
    let manifest = format!(
        "{{\n  \"about\": \"6OH6, 8OH8 and 9OH9: factory kits on the NIMBLE line, inspired by the 606, 808 and 909 (not emulations). Each kit's QA groove dry, then over the quiet bed (VA INIT, filter 1.2 kHz, C4 Eb4 G4 at velocity 90, Part level 0.348, about -18 LUFS alone). Through the whole Instrument and limiter on the rev V budget, pair 1 L/R, 48 kHz, never normalised. Each kit trimmed so its QA groove takes at most 1 dB of limiting.\",\n  \"clips\": [\n{}\n  ]\n}}\n",
        entries.join(",\n")
    );
    std::fs::write(dir.join("manifest.json"), manifest).unwrap();
}
