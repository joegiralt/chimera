// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The drums over a quiet bed, for the owner's ear (ADR 0382): a three-note
//! C minor on VA INIT, its filter part closed, its Part levelled to about
//! −18 LUFS alone and no limiting, under the NIMBLE and INIT grooves at the
//! old drum level (9 dB down) and today's. The bed's level and limiting
//! alone and each groove's drum-to-bed balance by band go in the manifest.
//! QA only: `cargo test --release -p chimera-core --test drum_bed_ab_test --
//! --ignored --nocapture` (`DRUM_BED_DIR` the folder, `~/dev/reviews/drum-bed-ab`
//! by default).

mod common;

use chimera_core::MidiChannel;
use chimera_core::dsp::Db;
use chimera_core::dsp::SendLevel;
use chimera_core::dsp::drum::types::Kit;
use chimera_core::dsp::drum::view::KitWriter;
use chimera_core::hw::BLOCK_SIZE;
use chimera_core::params::{EngineType, INIT_VOLUME, ParamSnapshot};
use chimera_core::part::DacPair;
use chimera_core::preset::Sound;
use chimera_core::project::PartId;
use common::bed::{BED, BED_CUTOFF_HZ, BED_PART_LEVEL, BED_VEL};
use common::inst_rig::InstRig;

const BPS: usize = 48_000 / BLOCK_SIZE;
const SR: f64 = 48_000.0;
const BED_LUFS: f32 = -18.0;

#[derive(Clone, Copy)]
struct Setup {
    drum_db: Db,
    bed_level: f32,
    /// Both Parts' trim, dB: −30 reads the mix under the limiter's knee.
    all_db: Db,
    stems: bool,
}

fn rig(writer: &mut KitWriter, kit: &Kit, setup: Setup) -> InstRig {
    for part in PartId::ALL {
        writer.publish(part, kit);
        let _: Option<chimera_core::dsp::drum::view::Struck> = writer.take_hit(part);
    }
    let mut rig = InstRig::with_budget(common::drum::PLAY_BUDGET);
    let va = Sound::init(EngineType::Va);
    let trim = |db: Db| 10f32.powf(db.get() / 20.0);
    for (index, part) in rig.shared.parts.iter_mut().enumerate() {
        part.mix.channel = MidiChannel::new(match index {
            0 => 0,
            1 => 1,
            _ => 15,
        })
        .unwrap();
        match index {
            0 => {
                *part.params = ParamSnapshot::for_engine(EngineType::Drum);
                part.params.out.volume = INIT_VOLUME * trim(setup.drum_db) * trim(setup.all_db);
                if setup.stems {
                    part.mix.output = DacPair::P2;
                }
            }
            1 => {
                *part.params = va.params.clone();
                *part.mod_state = va.mod_state.clone();
                part.params.filter.cutoff = BED_CUTOFF_HZ;
                part.params.out.volume *= trim(setup.all_db);
                part.mix.level = setup.bed_level;
            }
            _ => {}
        }
        part.params.out.sends = [SendLevel::OFF; 3];
    }
    rig
}

/// Pair 1 and pair 2, each interleaved L/R.
fn render(
    rig: &mut InstRig,
    blocks: usize,
    mut each: impl FnMut(&mut InstRig, usize),
) -> (Vec<f32>, Vec<f32>) {
    let (mut one, mut two) = (Vec::new(), Vec::new());
    for count in 0..blocks {
        each(rig, count);
        rig.render(1);
        one.extend_from_slice(&rig.out()[0]);
        two.extend_from_slice(&rig.out()[1]);
    }
    (one, two)
}

fn wav(path: &std::path::Path, lr: &[f32]) {
    let data = (lr.len() * 4) as u32;
    let mut bytes = Vec::with_capacity(44 + lr.len() * 4);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&3u16.to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&48_000u32.to_le_bytes());
    bytes.extend_from_slice(&(48_000u32 * 8).to_le_bytes());
    bytes.extend_from_slice(&8u16.to_le_bytes());
    bytes.extend_from_slice(&32u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data.to_le_bytes());
    for x in lr {
        bytes.extend_from_slice(&x.to_le_bytes());
    }
    std::fs::write(path, bytes).unwrap();
}

fn db(amplitude: f64) -> f64 {
    20.0 * amplitude.max(1e-9).log10()
}

fn mono(lr: &[f32]) -> Vec<f64> {
    lr.chunks(2)
        .map(|pair| 0.5 * (f64::from(pair[0]) + f64::from(pair[1])))
        .collect()
}

fn peak(lr: &[f32]) -> f64 {
    db(f64::from(
        lr.iter()
            .fold(0.0f32, |most, sample| most.max(sample.abs())),
    ))
}

fn rms(samples: &[f64]) -> f64 {
    db(
        (samples.iter().map(|value| value * value).sum::<f64>() / samples.len().max(1) as f64)
            .sqrt(),
    )
}

/// RBJ biquad, `high` pass or low pass at `freq`, Q 1/√2.
fn biquad(input: &[f64], freq: f64, high: bool) -> Vec<f64> {
    let omega = 2.0 * std::f64::consts::PI * freq / SR;
    let (sin, cos) = omega.sin_cos();
    let alpha = sin / (2.0 * std::f64::consts::FRAC_1_SQRT_2);
    let (b0, b1, b2) = if high {
        ((1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0)
    } else {
        ((1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0)
    };
    let (a0, a1, a2) = (1.0 + alpha, -2.0 * cos, 1.0 - alpha);
    let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
    input
        .iter()
        .map(|&x0| {
            let y0 = (b0 * x0 + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2) / a0;
            (x2, x1, y2, y1) = (x1, x0, y1, y0);
            y0
        })
        .collect()
}

fn band(input: &[f64], lo: f64, hi: f64) -> Vec<f64> {
    biquad(
        &biquad(&biquad(&biquad(input, lo, true), lo, true), hi, false),
        hi,
        false,
    )
}

const BANDS: [(&str, f64, f64); 3] = [
    ("kick 40-120 Hz", 40.0, 120.0),
    ("snare body 150-300 Hz", 150.0, 300.0),
    ("snare/hat 2-8 kHz", 2000.0, 8000.0),
];

const GROOVE: [(u8, &str); 6] = [
    (1, "X.....x.X......."),
    (2, "....X.......X..."),
    (8, "x.X.x.X.x.X.x..."),
    (9, "..............X."),
    (4, "............X..."),
    (6, "..........x....."),
];

/// Two bars at 120 BPM, the bed held from the start.
fn groove(
    writer: &mut KitWriter,
    kit: &Kit,
    setup: Setup,
    drums: bool,
    bed: bool,
) -> (Vec<f32>, Vec<f32>) {
    let mut played = rig(writer, kit, setup);
    let step = BPS / 8;
    render(&mut played, step * 32 + BPS, |rig, count| {
        if count == 0 && bed {
            for note in BED {
                rig.note_on_vel(1, note, BED_VEL);
            }
        }
        if drums && count % step == 0 && count / step < 32 {
            let at = (count / step) % 16;
            for (pad, row) in GROOVE {
                let vel = match row.as_bytes()[at] {
                    b'X' => 127,
                    b'x' => 80,
                    _ => continue,
                };
                rig.note_on_vel(0, 35 + pad, vel);
            }
        }
    })
}

/// Mean and max gain reduction, dB: `out` against `under` (the same mix
/// 30 dB down), block by block where it sounds.
fn reduction(out: &[f64], under: &[f64]) -> (f64, f64) {
    let mut grs = Vec::new();
    for (out_block, under_block) in out.chunks(BLOCK_SIZE).zip(under.chunks(BLOCK_SIZE)) {
        if rms(out_block) > -60.0 {
            grs.push(rms(under_block) + 30.0 - rms(out_block));
        }
    }
    let mean = grs.iter().sum::<f64>() / grs.len().max(1) as f64;
    (
        mean.max(0.0),
        grs.iter().fold(0.0f64, |most, gr| most.max(*gr)),
    )
}

#[test]
#[ignore = "QA renders for the owner: --ignored --nocapture"]
fn drum_bed_set() {
    let dir = std::env::var("DRUM_BED_DIR")
        .unwrap_or_else(|_| format!("{}/dev/reviews/drum-bed-ab", std::env::var("HOME").unwrap()));
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut writer = KitWriter::take().unwrap();
    let init = Kit::init();
    // The bed's Part level for −18 LUFS alone: once at 0.8, then scaled.
    let alone = |writer: &mut KitWriter, bed_level: f32, all_db: Db| {
        let setup = Setup {
            drum_db: Db::ZERO,
            bed_level,
            all_db,
            stems: false,
        };
        groove(writer, &init, setup, false, true).0
    };
    let first = common::sweep::lufs(&alone(&mut writer, 0.8, Db::ZERO));
    let bed_level = 0.8 * 10f32.powf((BED_LUFS - first) / 20.0);
    assert!(
        (bed_level - BED_PART_LEVEL).abs() < 0.005,
        "the bed levels at {bed_level:.3}: set common::bed's BED_PART_LEVEL"
    );
    let bed = alone(&mut writer, bed_level, Db::ZERO);
    let bed_lufs = common::sweep::lufs(&bed);
    let (bed_gr_mean, bed_gr_max) = reduction(
        &mono(&bed),
        &mono(&alone(&mut writer, bed_level, Db::new(-30.0))),
    );
    wav(&dir.join("bed-alone.wav"), &bed);
    println!(
        "bed: Part level {bed_level:.3}, {bed_lufs:.1} LUFS, peak {:.1} dBFS, limiting {bed_gr_mean:.2} mean / {bed_gr_max:.2} max dB",
        peak(&bed)
    );
    let mut entries = vec![format!(
        "    {{\"file\": \"bed-alone.wav\", \"what\": \"the bed alone\", \"lufs\": {bed_lufs:.1}, \"peak_dbfs\": {:.1}, \"limiter_gr_mean_db\": {bed_gr_mean:.2}, \"limiter_gr_max_db\": {bed_gr_max:.2}}}",
        peak(&bed)
    )];
    for (name, kit) in [("nimble", Kit::nimble()), ("init", Kit::init())] {
        for (tag, about, drum_db) in [
            (
                "before",
                "drums 9 dB down, as before ADR 0382",
                Db::new(-9.0),
            ),
            ("now", "drums at today's level (ADR 0382)", Db::ZERO),
        ] {
            let setup = Setup {
                drum_db,
                bed_level,
                all_db: Db::ZERO,
                stems: false,
            };
            let (mix, _) = groove(&mut writer, &kit, setup, true, true);
            let under = groove(
                &mut writer,
                &kit,
                Setup {
                    all_db: Db::new(-30.0),
                    ..setup
                },
                true,
                true,
            )
            .0;
            let (gr_mean, gr_max) = reduction(&mono(&mix), &mono(&under));
            let (bed_stem, drums) = groove(
                &mut writer,
                &kit,
                Setup {
                    stems: true,
                    ..setup
                },
                true,
                true,
            );
            let (dm, bm) = (mono(&drums), mono(&bed_stem));
            let mut cols = vec![("full band".to_string(), rms(&dm), rms(&bm))];
            for (label, lo, hi) in BANDS {
                cols.push((
                    label.to_string(),
                    rms(&band(&dm, lo, hi)),
                    rms(&band(&bm, lo, hi)),
                ));
            }
            let file = format!("groove-{name}-{tag}.wav");
            wav(&dir.join(&file), &mix);
            let line: Vec<String> = cols
                .iter()
                .map(|(label, drums, bed)| format!("{label}: {:+.1}", drums - bed))
                .collect();
            println!(
                "{name:7} {tag:6} peak {:5.1}, limiting {gr_mean:.2} mean / {gr_max:.2} max; drums − bed {}",
                peak(&mix),
                line.join("  ")
            );
            let balance: Vec<String> = cols
                .iter()
                .map(|(label, drums, bed)| format!("{{\"band\": \"{label}\", \"drums_rms_db\": {drums:.1}, \"bed_rms_db\": {bed:.1}, \"drums_minus_bed_db\": {:.1}}}", drums - bed))
                .collect();
            entries.push(format!(
                "    {{\"file\": \"{file}\", \"kit\": \"{}\", \"what\": \"{about}\", \"peak_dbfs\": {:.1}, \"limiter_gr_mean_db\": {gr_mean:.2}, \"limiter_gr_max_db\": {gr_max:.2}, \"balance\": [{}]}}",
                name.to_uppercase(),
                peak(&mix),
                balance.join(", ")
            ));
        }
    }
    let manifest = format!(
        "{{\n  \"about\": \"The drums over a quiet bed (ADR 0382): VA INIT, its filter at 1.2 kHz, C4 Eb4 G4 at velocity 90 held, its Part levelled to about -18 LUFS alone. Each kit's groove two bars at 120 BPM on Part 1 through the whole Instrument and limiter, pair 1 L/R, 48 kHz stereo float, never normalised, at the old drum level (9 dB down) and today's. Balance: the drum Part's RMS against the bed's, each read from its own DAC pair in the same render, full band and three bands. Limiting: the mix against itself 30 dB down.\",\n  \"bed\": {{\"part_level\": {bed_level:.3}, \"lufs\": {bed_lufs:.1}}},\n  \"clips\": [\n{}\n  ]\n}}\n",
        entries.join(",\n")
    );
    std::fs::write(dir.join("manifest.json"), manifest).unwrap();
}
