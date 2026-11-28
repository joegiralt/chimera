// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{
    Note, Render, SWEEPS_MD, Wave, f_peak, f0_near, gate_of, interp_log, noise, osc_notes, phrase,
    phrase_patch, phrase_start, play, seg,
};
use crate::FS;

// ------------------------------------------------------------ the A/B

/// One take's A/B job: the input (full scale 1), FREQ per sample, the
/// loop gain for the circuit and EXP-C, RES for the firmware's EXP and
/// REV2, and the gain after the filter (the VCA, 1 when none).
pub struct Job {
    pub take: &'static str,
    pub x: Vec<f64>,
    pub fc: Vec<f64>,
    pub k: Vec<f64>,
    pub res_exp: f64,
    pub res_rev2: f64,
    pub vca: Vec<f64>,
}

/// The FREQ tracks the 2026-10-20 comparison inferred per 0.25 s frame of
/// a sweep take (`compare-sweeps.md`, REV2's column), interpolated in log,
/// `n` samples.
pub fn sweep_track(take: &str, n: usize) -> Option<Vec<f64>> {
    let mut on = false;
    let (mut ts, mut fs) = (Vec::new(), Vec::new());
    for l in SWEEPS_MD.lines() {
        if let Some(h) = l.strip_prefix("## ") {
            on = h.trim() == take;
            continue;
        }
        if on && l.starts_with("| ") {
            let c: Vec<&str> = l.split('|').map(str::trim).collect();
            if let (Ok(t), Ok(f)) = (c[1].parse::<f64>(), c[2].parse::<f64>()) {
                ts.push(t);
                fs.push(f.clamp(20.0, 18_000.0));
            }
        }
    }
    (!ts.is_empty()).then(|| {
        (0..n)
            .map(|i| interp_log(&ts, &fs, i as f64 / FS))
            .collect()
    })
}

/// A plain saw at f0 through `gate`, at `level_db` re full scale.
fn gated_saw(f0: f64, gate: &[f64], level_db: f64) -> Vec<f64> {
    let a = 10f64.powf(level_db / 20.0);
    let tab = Wave::saw().table(f0).0;
    play(&tab, &|_| f0, gate.len())
        .iter()
        .zip(gate)
        .map(|(s, g)| s * g * a)
        .collect()
}

/// The sweeps (sweep1, sweep_res5, sweep_res10): the take's f0 and gate,
/// a saw at ½ VCO1 (−10.02 dB, the drive series' middle: the sweeps'
/// level is unknown), the inferred FREQ track; k 0 / 2.13 (the schematic's
/// T3 law at mid knob) / 5.59 (its top), the firmware's voices at the
/// same k on their law (k = 4.21·RES).
pub fn sweep_job(take: &'static str, kobol: &[f64]) -> Option<Job> {
    let (k, r) = match take {
        "sweep1" => (0.0, 0.0),
        "sweep_res5" => (2.13, 2.13 / 4.21),
        "sweep_res10" => (5.59, 1.0),
        _ => return None,
    };
    let f0 = f0_near(seg(kobol, 12.0, 18.0), 56.4, 8);
    let n = kobol.len();
    Some(Job {
        take,
        x: gated_saw(f0, &gate_of(kobol), -10.02),
        fc: sweep_track(take, n)?,
        k: vec![k; n],
        res_exp: r,
        res_rev2: r,
        vca: vec![1.0; n],
    })
}

/// The drive series at RES 7¼ (drive_q, drive_h, drive_f): k 2.32 (the
/// shape fit of the ¼ take, compare-drive.md), FREQ 1017 Hz, VCO1 ¼ / ½ /
/// full at −17.27 / −10.02 / 0 dB (the takes' own H1 steps, the filter
/// being linear there); the firmware's EXP at RES 0.525, REV2 at 0.55.
pub fn drive_job(take: &'static str, kobol: &[f64]) -> Option<Job> {
    let d = DRIVE.iter().find(|t| t.0 == take)?.1;
    let f0 = f0_near(seg(kobol, 2.0, 8.0), 56.4, 4);
    let n = kobol.len();
    Some(Job {
        take,
        x: gated_saw(f0, &gate_of(kobol), d),
        fc: vec![1017.0; n],
        k: vec![2.32; n],
        res_exp: 0.525,
        res_rev2: 0.55,
        vca: vec![1.0; n],
    })
}

/// The drive takes and their levels re full (dB).
pub const DRIVE: [(&str, f64); 3] = [("drive_q", -17.27), ("drive_h", -10.02), ("drive_f", 0.0)];

/// A phrase take's job: `phrase` from the take's start through its EXP
/// patch; k = 4.21·RES for the circuit and EXP-C.
pub fn phrase_job(take: &'static str, kobol: &[f64]) -> Option<Job> {
    let seq = if take.contains("bass") {
        "bass"
    } else {
        "acid"
    };
    let p = phrase_patch(take)?;
    let n = kobol.len();
    let ph = phrase(seq, phrase_start(kobol), n, &p);
    Some(Job {
        take,
        x: ph.x,
        fc: ph.fc,
        k: vec![4.21 * p.res; n],
        res_exp: p.res,
        res_rev2: p.res,
        vca: ph.vca,
    })
}

/// The self-oscillation take (track2): a −100 dBFS noise seed, FREQ per
/// note at the Kobol's ring pitch (before each model's own tuning, see
/// `tune_to`), k 5.59, the take's gate after.
pub fn selfosc_job(kobol: &[f64]) -> (Job, Vec<Note>) {
    let n = kobol.len();
    let notes = osc_notes(kobol);
    let fc = (0..n).map(|i| notes[note_index(&notes, i)].2).collect();
    (
        Job {
            take: "track2",
            x: noise(1e-5, n),
            fc,
            k: vec![5.59; n],
            res_exp: 1.0,
            res_rev2: 1.0,
            vca: gate_of(kobol),
        },
        notes,
    )
}

/// Which of `notes` sample `i` belongs to (the last begun by 0.1 s on).
pub fn note_index(notes: &[Note], i: usize) -> usize {
    let t = i as f64 / FS;
    notes.iter().rposition(|m| m.0 <= t + 0.1).unwrap_or(0)
}

/// Per note, the FREQ ratio that makes a model whose ring sits at
/// `ratio(fc)·fc` ring at the note's pitch: two passes of `f/ratio(f)`.
pub fn tune_to(notes: &[Note], ratio: &dyn Fn(f64) -> f64) -> Vec<f64> {
    notes
        .iter()
        .map(|nt| {
            let f1 = nt.2 / ratio(nt.2);
            let f2 = f1 * nt.2 / (f1 * ratio(f1));
            f2 / nt.2
        })
        .collect()
}

/// A model's ring pitch over FREQ at `k_or_res`: `f_ring/fc` after 0.5 s
/// on a −100 dBFS noise seed.
pub fn ring_ratio(model: Render, fc: f64, k_or_res: f64) -> f64 {
    let n = (0.8 * FS) as usize;
    let y = model(&noise(1e-5, n), &|_| fc, &|_| k_or_res);
    f_peak(seg(&y, 0.5, 0.8)).0 / fc
}

/// The circuit's ring over FREQ (k 5.59, CI5 at 2 mV), from the lab's
/// ngspice probes at 340 Hz, 1 kHz and 5.3 kHz (`spice/v2/u20*`),
/// log-interpolated: what the A/B tuned the circuit with.
pub fn circuit_ratio(fc: f64) -> f64 {
    let (f, r) = (
        [340.0, 1000.0, 5300.0],
        [348.21 / 340.0, 1014.13 / 1000.0, 5328.41 / 5300.0],
    );
    interp_log(&f, &r, fc)
}
