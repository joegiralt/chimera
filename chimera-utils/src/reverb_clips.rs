// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The reverb fixes' before/after clips and numbers: a snare into ROOM (the
//! ring in its tail), a chord stab into QUAD at three send levels (the tail
//! to -76 dB), and ROOM's DECAY sweep at high DIFFUSE and LOOPS (noise-burst
//! RT60s). Raw 24-bit mono WAVs, the reverb's return alone (MIX 1) through
//! the real `FxBus`, nothing normalised; the numbers go to `numbers.json`.

use crate::devices::{Device, REVERB_KNOBS, render_reverb};
use crate::metrics::{BANDS, noise_band_rt60};
use crate::reference::write_pcm24;
use crate::sig::{slope, welch};
use crate::stim::{listen, noise_stim};
use chimera_core::dsp::reverb::ReverbType;
use rayon::prelude::*;
use serde_json::{Value, json};
use std::path::Path;

use crate::SR;

/// The tail's floor: where the unit's loopback read silence (private #142).
const FLOOR_DB: f64 = -76.0;
/// Send peaks, dBFS: the old test's burst, and the synth's own level.
const SENDS_DB: [f64; 3] = [-6.0, -20.0, -30.0];
/// The 1 kHz band's place in `BANDS`.
const KHZ: usize = 3;
const NOISE_SEEDS: u32 = 4;

/// The TYPE's start knobs with `set` overriding by name.
fn knobs(ty: ReverbType, set: &[(&str, f32)]) -> Vec<f32> {
    let mut values: Vec<f32> = Device::Reverb(ty)
        .knobs()
        .iter()
        .map(|knob| knob.default)
        .collect();
    for (name, value) in set {
        if let Some(slot) = REVERB_KNOBS.iter().position(|knob| knob == name) {
            values[slot] = *value;
        }
    }
    values
}

fn to_f32(x: &[f64]) -> Vec<f32> {
    x.iter().map(|&sample| sample as f32).collect()
}

fn to_f64(x: Vec<f32>) -> Vec<f64> {
    x.into_iter().map(f64::from).collect()
}

fn db(power: f64) -> f64 {
    10.0 * power.max(1e-30).log10()
}

fn peak_of(x: &[f64]) -> f64 {
    x.iter().fold(0.0, |top, sample| top.max(sample.abs()))
}

/// `x` peaking at `peak_db` dBFS, then `tail_s` of silence.
fn at_peak(x: &[f64], peak_db: f64, tail_s: f64) -> Vec<f64> {
    let gain = 10f64.powf(peak_db / 20.0) / peak_of(x);
    let mut y: Vec<f64> = x.iter().map(|sample| sample * gain).collect();
    y.resize(y.len() + (tail_s * SR) as usize, 0.0);
    y
}

fn write(dir: &Path, name: &str, x: &[f64]) -> Result<String, String> {
    let file = format!("{name}.wav");
    write_pcm24(&dir.join(&file), x, SR as u32)?;
    Ok(file)
}

/// The strongest narrow line above 1.5 kHz in `tail`: (Hz, dB over the
/// median of its neighbours, the line's level in dBFS).
fn ring_line(tail: &[f64]) -> (f64, f64, f64) {
    const SEG: usize = 1_024;
    const SPAN: usize = 8;
    let (freq, psd) = welch(tail, SR, SEG);
    let step = freq[1] - freq[0];
    let lo = (1_500.0 / step) as usize;
    let hi = (12_000.0 / step) as usize;
    let mut best = (0.0, f64::MIN, 0.0);
    for bin in lo..hi {
        let mut near: Vec<f64> = psd[bin - SPAN..=bin + SPAN]
            .iter()
            .map(|&line| db(line))
            .collect();
        near.sort_by(f64::total_cmp);
        let over = db(psd[bin]) - near[near.len() / 2];
        if over > best.1 {
            let power: f64 = psd[bin - 3..=bin + 3].iter().sum::<f64>() * step;
            best = (freq[bin], over, db(power));
        }
    }
    best
}

/// The tail windows the ring is looked for in, seconds after the hit.
const WINDOWS_S: [(f64, f64); 5] = [
    (0.15, 0.65),
    (0.65, 1.15),
    (1.15, 1.65),
    (1.65, 2.15),
    (2.15, 2.65),
];

/// #503: a snare into ROOM at its start knobs; the strongest narrow line
/// above 1.5 kHz in each window of the tail.
fn snare(dir: &Path, label: &str, decay: f32) -> Result<Value, String> {
    let hit = listen("snare").ok_or("snare")?;
    let ty = ReverbType::Room;
    let out = to_f64(render_reverb(
        ty,
        &knobs(ty, &[("time", decay)]),
        &to_f32(&hit),
    ));
    let file = write(dir, &format!("room_snare_decay{decay}_{label}"), &out)?;
    let windows: Vec<Value> = WINDOWS_S
        .iter()
        .map(|&(from_s, to_s)| {
            let part = &out[(from_s * SR) as usize..(to_s * SR) as usize];
            let (hz, over_db, line_db) = ring_line(part);
            let rms =
                db(part.iter().map(|sample| sample * sample).sum::<f64>() / part.len() as f64);
            json!({"from_s": from_s, "to_s": to_s, "window_rms_dbfs": rms,
                "ring_hz": hz.round(), "ring_over_neighbours_db": over_db,
                "ring_line_dbfs": line_db})
        })
        .collect();
    Ok(json!({"file": file, "windows": windows}))
}

/// Seconds from the stab's end to the last sample above `FLOOR_DB`.
fn tail_to_floor(out: &[f64], from: usize) -> f64 {
    let floor = 10f64.powf(FLOOR_DB / 20.0);
    let last = out
        .iter()
        .rposition(|sample| sample.abs() > floor)
        .unwrap_or(from);
    last.saturating_sub(from) as f64 / SR
}

/// The 50 ms frames' RMS level in dBFS.
const FRAME: usize = 2_400;

fn envelope(out: &[f64]) -> Vec<f64> {
    out.as_chunks::<FRAME>()
        .0
        .iter()
        .map(|frame| db(frame.iter().map(|sample| sample * sample).sum::<f64>() / FRAME as f64))
        .collect()
}

/// RT60 from the 50 ms RMS envelope's slope between `hi_db` and `lo_db`
/// dBFS, before it first falls under `lo_db`.
fn env_rt60(out: &[f64], hi_db: f64, lo_db: f64) -> Option<f64> {
    let env = envelope(out);
    let end = env
        .iter()
        .position(|&level| level < lo_db)
        .unwrap_or(env.len());
    let (times, levels): (Vec<f64>, Vec<f64>) = env[..end]
        .iter()
        .enumerate()
        .filter(|&(_, &level)| level <= hi_db)
        .map(|(frame_idx, &level)| ((frame_idx * FRAME) as f64 / SR, level))
        .unzip();
    (times.len() > 4).then(|| -60.0 / slope(&times, &levels))
}

fn silent_after(out: &[f64], from: usize) -> f64 {
    out.iter()
        .rposition(|sample| *sample != 0.0)
        .unwrap_or(from)
        .saturating_sub(from) as f64
        / SR
}

/// Where the -25..-45 dBFS window's line crosses `FLOOR_DB`, s from `from`:
/// the tail a ring with no floor of its own would keep.
fn ideal_tail(out: &[f64], from: usize) -> Option<f64> {
    let env = envelope(out);
    let end = env
        .iter()
        .position(|&level| level < -45.0)
        .unwrap_or(env.len());
    let (times, levels): (Vec<f64>, Vec<f64>) = env[..end]
        .iter()
        .enumerate()
        .filter(|&(_, &level)| level <= -25.0)
        .map(|(frame_idx, &level)| ((frame_idx * FRAME) as f64 / SR, level))
        .unzip();
    let count = times.len() as f64;
    let (mean_t, mean_l) = (
        times.iter().sum::<f64>() / count,
        levels.iter().sum::<f64>() / count,
    );
    let fall = slope(&times, &levels);
    (times.len() > 4).then(|| (FLOOR_DB - mean_l) / fall + mean_t - from as f64 / SR)
}

/// #142: QUAD at TIME 1 (GRIT is retired) on a stab at three send peaks.
fn stab(dir: &Path, label: &str) -> Result<Vec<Value>, String> {
    let hit = listen("stab").ok_or("stab")?;
    let hit = &hit[..(0.5 * SR) as usize];
    let ty = ReverbType::Quad;
    SENDS_DB
        .iter()
        .map(|&send_db| {
            let x = at_peak(hit, send_db, 20.0);
            let out = to_f64(render_reverb(ty, &knobs(ty, &[("time", 1.0)]), &to_f32(&x)));
            let file = write(dir, &format!("quad_stab_{send_db:.0}db_{label}"), &out)?;
            Ok(json!({"send_db": send_db, "file": file,
                "tail_to_minus76_s": tail_to_floor(&out, hit.len()),
                "tail_to_minus76_without_a_floor_s": ideal_tail(&out, hit.len()),
                "silent_after_s": silent_after(&out, hit.len()),
                "rt60_s_at_minus25_to_minus45": env_rt60(&out, -25.0, -45.0),
                "rt60_s_at_minus45_to_minus65": env_rt60(&out, -45.0, -65.0)}))
        })
        .collect()
}

/// QUAD at TIME 1 on a hot noise burst (-6 dBFS RMS, clipped at ±0.95): the
/// return's RMS and peak, which a clipped ring would change.
fn hot_noise() -> Value {
    let (burst, _) = noise_stim(7, 2.0, 3.0);
    let x: Vec<f64> = burst
        .iter()
        .map(|sample| (sample * 2.0).clamp(-0.95, 0.95))
        .collect();
    let ty = ReverbType::Quad;
    let out = to_f64(render_reverb(ty, &knobs(ty, &[("time", 1.0)]), &to_f32(&x)));
    let rms = db(out.iter().map(|sample| sample * sample).sum::<f64>() / out.len() as f64);
    json!({"return_rms_dbfs": rms, "return_peak_dbfs": db(peak_of(&out).powi(2))})
}

/// The 1 kHz RT60 of ROOM on noise bursts at `set`, s.
fn room_rt60(set: &[(&str, f32)]) -> Option<f64> {
    let ty = ReverbType::Room;
    let values = knobs(ty, set);
    let (charge_s, tail_s) = (3.0, 6.0);
    let runs: Vec<Vec<f64>> = (0..NOISE_SEEDS)
        .map(|seed| {
            let (x, _) = noise_stim(seed, charge_s, tail_s);
            to_f64(render_reverb(ty, &values, &to_f32(&x)))
        })
        .collect();
    noise_band_rt60(&runs, (charge_s * SR) as usize).bands[KHZ]
}

/// #373: DECAY at 1 (a 2 s RT60) over SIZE and LOOPS at DIFFUSE 1 and ½,
/// as the 1 kHz RT60 against the target; and a stab at four DECAYs.
fn decay(dir: &Path, label: &str) -> Result<Value, String> {
    debug_assert_eq!(BANDS[KHZ], 1000, "KHZ is the 1 kHz band's place in BANDS");
    let target = 2.0;
    let grid: Vec<(f32, f32, f32)> = [1.0f32, 0.5, 0.0]
        .iter()
        .flat_map(|&diffuse| {
            [0.0f32, 0.5, 1.0].iter().flat_map(move |&loops| {
                [0.0f32, 0.5, 1.0]
                    .iter()
                    .map(move |&size| (diffuse, loops, size))
            })
        })
        .collect();
    // DAMP open and SMEAR off, as the RT60 law's own test holds them.
    let rows: Vec<Value> = grid
        .par_iter()
        .map(|&(diffuse, loops, size)| {
            let set = [
                ("time", 1.0),
                ("diffuse", diffuse),
                ("shape", loops),
                ("size", size),
                ("damping", 0.0),
            ];
            let rt60 = room_rt60(&set);
            json!({"diffuse": diffuse, "loops": loops, "size": size,
                "rt60_1k_s": rt60, "vs_target": rt60.map(|measured| measured / target - 1.0)})
        })
        .collect();
    let hit = listen("stab").ok_or("stab")?;
    let hit = &hit[..(0.5 * SR) as usize];
    let ty = ReverbType::Room;
    let mut sweep = Vec::new();
    for time in [0.25f32, 0.5, 0.75, 1.0] {
        let set = [
            ("time", time),
            ("diffuse", 1.0),
            ("shape", 1.0),
            ("size", 0.5),
            ("damping", 0.0),
        ];
        let x = at_peak(hit, -12.0, 4.0);
        sweep.extend(to_f64(render_reverb(ty, &knobs(ty, &set), &to_f32(&x))));
    }
    let file = write(dir, &format!("room_decay_sweep_{label}"), &sweep)?;
    Ok(json!({"target_rt60_s": target, "file": file, "rows": rows}))
}

/// `reverb-clips DIR LABEL`: the clips as `<name>_<LABEL>.wav`, the numbers
/// as `numbers_<LABEL>.json`.
pub fn run(args: &[String]) -> Result<(), String> {
    let [dir, label] = args else {
        return Err("usage: reverb-clips DIR LABEL".into());
    };
    let dir = Path::new(dir);
    std::fs::create_dir_all(dir).map_err(|err| format!("{}: {err}", dir.display()))?;
    let numbers = json!({
        "room_snare": [snare(dir, label, 0.718)?, snare(dir, label, 1.0)?],
        "quad_stab": stab(dir, label)?,
        "quad_hot_noise": hot_noise(),
        "room_decay": decay(dir, label)?,
    });
    let text = serde_json::to_string_pretty(&numbers).map_err(|err| err.to_string())?;
    println!("{text}");
    std::fs::write(dir.join(format!("numbers_{label}.json")), text).map_err(|err| err.to_string())
}
