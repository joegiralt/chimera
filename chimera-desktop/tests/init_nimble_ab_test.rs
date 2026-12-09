// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! DRUM INIT's kit before and after ADR 0387 (slice 1's machines, then the
//! NIMBLE line), for the owner's ear: a four-bar beat, then each pad
//! alone. DRUM INIT's Sound on Part 1, through the whole `Instrument` and
//! limiter on the rev V budget, never normalised. QA only:
//! `cargo test --release -p chimera-desktop --test init_nimble_ab_test -- --ignored --nocapture`
//! (`INIT_NIMBLE_DIR` the folder, `~/dev/reviews/init-nimble-ab` by default).

use chimera_core::dsp::drum::types::{Kit, PadId};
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
use chimera_hal::{BLOCK_SIZE, SAMPLE_RATE};

/// 120 BPM sixteenths.
const STEP_S: f32 = 0.125;

/// The beat: `(pad 1–12, bars it plays in, 16 steps)`, `.` a rest, `x`
/// velocity 100, `X` 127, `o` 60.
const BEAT: [(u8, &[usize], &str); 13] = [
    (1, &[0, 1, 2, 3], "X.......X.x....."),
    (2, &[0, 1, 2, 3], "....X.......X..."),
    (8, &[0, 1, 2, 3], "x.x.x.x.x.x.x..."),
    (9, &[0, 1, 2], "..............X."),
    (10, &[0], "X..............."),
    (3, &[1, 3], "...o......o....."),
    (4, &[3], "....x.......x..."),
    (11, &[2, 3], "..x...x...x...x."),
    (12, &[2, 3], ".o.o.o.o.o.o.o.o"),
    (7, &[3], "..............x."),
    (6, &[3], "...............x"),
    (5, &[1], ".............x.x"),
    (6, &[1], "..............x."),
];

/// `(block, pad, velocity)` hits, block 0 the first.
type Hit = (usize, PadId, u8);

fn beat() -> Vec<Hit> {
    let step_blocks = (STEP_S * SAMPLE_RATE as f32 / BLOCK_SIZE as f32).round() as usize;
    let mut hits = Vec::new();
    for (pad, bars, steps) in BEAT {
        let pad = PadId::new(pad - 1).unwrap();
        for &bar in bars {
            for (step, symbol) in steps.chars().enumerate() {
                let vel = match symbol {
                    'X' => 127,
                    'x' => 100,
                    'o' => 60,
                    _ => continue,
                };
                hits.push(((bar * 16 + step) * step_blocks, pad, vel));
            }
        }
    }
    hits
}

/// `kit` on DRUM INIT's Sound, Part 1, striking `hits` over `blocks`
/// blocks: pair 1's L/R.
fn render(writer: &mut KitWriter, kit: &Kit, hits: &[Hit], blocks: usize) -> Vec<f32> {
    writer.reset();
    for part in PartId::ALL {
        writer.publish(part, kit);
    }
    let mut perf = Performance::new();
    **perf.edit(PartId::ALL[0]).sound = Sound::init(EngineType::Drum);
    let shared = Box::new(AudioShared::from_performance(&perf));
    let drums = shared.parts[0].mix.channel;
    let mut inst = Box::new(Instrument::new(
        SAMPLE_RATE,
        SampleBudget::for_cpu(CPU_HZ_REV_V),
    ));
    let mut fx = Box::new(FxBus::new());
    let mut dac = Box::new(DacBlocks::new());
    let mut scope = ScopeWriter::new(Box::leak(Box::new(scope_buffer())).split().0);
    let mut out = Vec::new();
    for block in 0..blocks {
        for &(_, pad, vel) in hits.iter().filter(|hit| hit.0 == block) {
            let event = NoteEvent {
                channel: drums,
                note: MidiNote::new(pad.index() as u8).unwrap(),
                kind: NoteKind::On(Velocity::new(vel).unwrap()),
            };
            inst.handle_with(event, &shared, &GateView::empty());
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
fn init_nimble_listening_set() {
    let dir = std::env::var("INIT_NIMBLE_DIR").unwrap_or_else(|_| {
        format!(
            "{}/dev/reviews/init-nimble-ab",
            std::env::var("HOME").unwrap()
        )
    });
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut writer = KitWriter::take().expect("the kit writer, once");
    let second = (SAMPLE_RATE as usize).div_ceil(BLOCK_SIZE);
    let beat = beat();
    let beat_blocks = beat.iter().map(|hit| hit.0).max().unwrap() + 2 * second;
    let kits = [("before", Kit::tone()), ("after", Kit::DEFAULT)];
    let mut entries = Vec::new();
    let mut clip = |file: String, kit: &str, what: String, lr: &[f32]| {
        chimera_desktop::listen::write_wav_stereo(&dir.join(&file), lr).unwrap();
        println!("{file:28} {:6.1} dBFS", peak_db(lr));
        entries.push(format!(
            "    {{\"file\": \"{file}\", \"kit\": \"{kit}\", \"what\": \"{what}\", \"peak_dbfs\": {:.1}}}",
            peak_db(lr)
        ));
    };
    for (tag, kit) in &kits {
        let name = format!("INIT {tag}");
        let lr = render(&mut writer, kit, &beat, beat_blocks);
        clip(
            format!("beat-{tag}.wav"),
            &name,
            "four bars at 120 BPM, every pad".into(),
            &lr,
        );
    }
    for pad in PadId::ALL {
        for (tag, kit) in &kits {
            let machine = chimera_core::ui::kit_band::name(kit.pad(pad).machine());
            let lr = render(&mut writer, kit, &[(0, pad, 127)], 2 * second);
            clip(
                format!("pad{:02}-{tag}.wav", pad.index() + 1),
                &format!("INIT {tag}"),
                format!("pad {} alone, {machine}, velocity 127", pad.index() + 1),
                &lr,
            );
        }
    }
    let manifest = format!(
        "{{\n  \"about\": \"DRUM INIT's kit before (slice 1's TONE, METAL, BODY and PLAIN machines) and after ADR 0387 (the NIMBLE line). DRUM INIT's Sound on Part 1, a four-bar beat at 120 BPM, then each pad alone at velocity 127. Through the whole Instrument and limiter on the rev V budget, pair 1 L/R, 48 kHz, never normalised.\",\n  \"clips\": [\n{}\n  ]\n}}\n",
        entries.join(",\n")
    );
    std::fs::write(dir.join("manifest.json"), manifest).unwrap();
}
