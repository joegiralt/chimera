// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! PRISM's throwaway host prototype (chimera#76, the design in
//! docs/superpowers/specs/2026-12-17-prism-design.md): four cheap tones a
//! note, rendered for the owner's ear. No firmware code.

pub mod tone;

pub mod recipe;
#[cfg(test)]
mod tone_test;

pub mod classics;
pub mod patch;
#[cfg(test)]
mod recipe_test;
pub mod sounds;

#[cfg(test)]
mod patch_test;

use patch::{Patch, Take, play};
use std::path::Path;
use std::time::Instant;
use tone::Tone;

const LETTERS: [char; 4] = ['a', 'b', 'c', 'd'];

fn write(path: &Path, take: &Take) -> Result<(), String> {
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: 48_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer =
        hound::WavWriter::create(path, spec).map_err(|err| format!("{}: {err}", path.display()))?;
    for (left, right) in take.left.iter().zip(&take.right) {
        for sample in [left, right] {
            writer
                .write_sample((sample * 32_767.0).round() as i16)
                .map_err(|err| err.to_string())?;
        }
    }
    writer.finalize().map_err(|err| err.to_string())
}

fn peak(take: &Take) -> f32 {
    take.left
        .iter()
        .chain(&take.right)
        .fold(0.0f32, |most, sample| most.max(sample.abs()))
}

/// Host ns a tone-sample for one table tone with its filter on, best of five.
fn tone_ns(patch: &Patch) -> f64 {
    let params = &patch.tones[patch.tones.len() - 1];
    (0..5)
        .map(|_| {
            let mut tone = Tone::start(params, 60, 0.8);
            let (mut out_l, mut out_r) = (vec![0.0; 48_000], vec![0.0; 48_000]);
            let started = Instant::now();
            tone.render(&mut out_l, &mut out_r);
            std::hint::black_box(&out_l);
            started.elapsed().as_nanos() as f64 / 48_000.0
        })
        .fold(f64::MAX, f64::min)
}

/// `prism-listen OUTDIR`: each sound's phrase, then each of its tones
/// alone, as `<sound>.wav` and `<sound>_<letter>.wav`; never normalised.
pub fn run(args: &[String]) -> Result<(), String> {
    let [dir] = args else {
        return Err("prism-listen OUTDIR".into());
    };
    let dir = Path::new(dir);
    std::fs::create_dir_all(dir).map_err(|err| format!("{}: {err}", dir.display()))?;
    for (patch, phrase) in sounds::phrases().into_iter().chain(classics::phrases()) {
        let take = play(&patch, &phrase);
        let loudest = peak(&take);
        if loudest >= 1.0 {
            return Err(format!("{} clips at {loudest}", patch.name));
        }
        write(&dir.join(format!("{}.wav", patch.name)), &take)?;
        println!(
            "{} peak {:.1} dBFS most tones {}",
            patch.name,
            20.0 * loudest.log10(),
            take.most_tones
        );
        for (idx, solo_tone) in patch.tones.iter().enumerate() {
            let solo = Patch {
                tones: vec![solo_tone.clone()],
                name: patch.name,
                chorus: patch.chorus,
                reverb: patch.reverb,
            };
            write(
                &dir.join(format!("{}_{}.wav", patch.name, LETTERS[idx])),
                &play(&solo, &phrase),
            )?;
        }
    }
    println!("tone ns/sample {:.1}", tone_ns(&sounds::brass()));
    Ok(())
}

#[cfg(test)]
mod firmware_test;
