// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{PHRASES_MD, Wave, ltrack, phrase_err};
use crate::FS;

// ------------------------------------------------------------ phrases

/// A gate: (on, off) s.
pub type Gate = (f64, f64);

/// A sequence step: the note (MIDI) or a rest, and whether it slides.
pub type Step = (Option<u8>, bool);

/// `play.py`'s sequences (16ths): "bass" (110 BPM) and "acid" (136).
pub fn sequence(name: &str) -> (Vec<Step>, f64) {
    let (e1, a1, e2, g1, d2, b1) = (28u8, 33u8, 40u8, 31u8, 38u8, 35u8);
    let n = |v: u8| Some(v);
    if name == "bass" {
        let bar = [
            (n(e1), false),
            (None, false),
            (n(e1), false),
            (n(e2), false),
            (None, false),
            (n(e1), false),
            (n(g1), false),
            (n(a1), false),
            (n(e1), false),
            (None, false),
            (n(e1), false),
            (n(d2), false),
            (None, false),
            (n(b1), false),
            (n(a1), false),
            (n(g1), false),
        ];
        (bar.repeat(4), 110.0)
    } else {
        let (a2, c3, d3, e3, g3, a3) = (45u8, 48u8, 50u8, 52u8, 55u8, 57u8);
        let bar = [
            (n(a2), false),
            (n(a2), true),
            (n(a3), false),
            (n(a2), false),
            (n(c3), true),
            (n(d3), false),
            (n(a2), false),
            (None, false),
            (n(a2), false),
            (n(e3), true),
            (n(d3), true),
            (n(c3), false),
            (n(a2), false),
            (n(g3), true),
            (n(a3), false),
            (n(a2), false),
        ];
        (bar.repeat(4), 136.0)
    }
}

/// Gates (on, off) and pitch changes (t, note) for a sequence from `t0`;
/// a note's gate is 60 % of its 16th unless it slides.
pub fn events(name: &str, t0: f64) -> (Vec<Gate>, Vec<(f64, u8)>) {
    let (steps, bpm) = sequence(name);
    let six = 60.0 / bpm / 4.0;
    let (mut gates, mut pitch) = (Vec::new(), Vec::new());
    let mut t = t0;
    let mut open: Option<f64> = None;
    for (note, slide) in steps {
        match note {
            None => {
                if let Some(on) = open.take() {
                    gates.push((on, t));
                }
            }
            Some(v) => {
                pitch.push((t, v));
                let on = *open.get_or_insert(t);
                if !slide {
                    open = None;
                    gates.push((on, t + 0.6 * six));
                }
            }
        }
        t += six;
    }
    if let Some(on) = open {
        gates.push((on, t));
    }
    (gates, pitch)
}

/// A phrase's synth patch around the filter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Patch {
    /// FREQ at A1 with the envelope at 0 (Hz).
    pub base: f64,
    /// Octaves of FREQ per octave of keys.
    pub track: f64,
    /// The envelope's octaves at its peak.
    pub amt: f64,
    /// The filter envelope's decay τ (s) and sustain.
    pub df: f64,
    pub sf: f64,
    /// The amp envelope's decay τ and sustain.
    pub da: f64,
    pub sa: f64,
    pub res: f64,
    /// The VCO's tuning re A1 = 55 Hz.
    pub cents: f64,
}

/// An ADS that retriggers on each gate: attack 2 ms, decay τ to sustain,
/// release at the decay's τ.
pub fn ads(gates: &[(f64, f64)], n: usize, tau: f64, sus: f64) -> Vec<f64> {
    let mut e = 0.0f64;
    let mut gi = 0;
    let ka = 1.0 / (0.002 * FS);
    let kd = 1.0 - (-1.0 / (tau * FS)).exp();
    let mut attack = false;
    (0..n)
        .map(|i| {
            let t = i as f64 / FS;
            while gi < gates.len() && gates[gi].1 < t {
                gi += 1;
            }
            let on = gi < gates.len() && t >= gates[gi].0;
            if on && (i == 0 || ((i as f64 - 1.0) / FS) < gates[gi].0) {
                attack = true;
            }
            if !on {
                attack = false;
                e += (0.0 - e) * kd;
            } else if attack {
                e += ka;
                if e >= 1.0 {
                    e = 1.0;
                    attack = false;
                }
            } else {
                e += (sus - e) * kd;
            }
            e
        })
        .collect()
}

/// A phrase's stimulus: the VCO (a plain saw at peak ½, each note's own
/// table, phase kept), FREQ per sample, and the amp envelope.
pub struct Phrase {
    pub x: Vec<f64>,
    pub fc: Vec<f64>,
    pub vca: Vec<f64>,
}

/// Sequence `name` from `t0` for `n` samples through `p`.
pub fn phrase(name: &str, t0: f64, n: usize, p: &Patch) -> Phrase {
    let (gates, pitch) = events(name, t0);
    let ef = ads(&gates, n, p.df, p.sf);
    let vca = ads(&gates, n, p.da, p.sa);
    let note_at = |i: usize| {
        let t = i as f64 / FS;
        pitch
            .iter()
            .rev()
            .find(|(pt, _)| *pt <= t)
            .map_or(pitch[0].1, |x| x.1)
    };
    let hz = |u: u8| 55.0 * 2f64.powf((f64::from(u) - 33.0 + p.cents / 100.0) / 12.0);
    let mut uniq: Vec<u8> = pitch.iter().map(|q| q.1).collect();
    uniq.sort();
    uniq.dedup();
    let tabs: Vec<(u8, Vec<f64>)> = uniq
        .iter()
        .map(|&u| (u, Wave::saw().table(hz(u)).0))
        .collect();
    let mut x = vec![0.0; n];
    let mut ph = 0.0f64;
    for (i, s) in x.iter_mut().enumerate() {
        let nt = note_at(i);
        let tab = &tabs
            .iter()
            .find(|(k, _)| *k == nt)
            .map_or(&tabs[0].1, |t| &t.1);
        let m = tab.len();
        let pp = ph * m as f64;
        let j = pp as usize;
        let u = pp - j as f64;
        *s = 0.5 * (tab[j % m] * (1.0 - u) + tab[(j + 1) % m] * u);
        ph = (ph + hz(nt) / FS).fract();
    }
    let fc = (0..n)
        .map(|i| {
            (p.base * 2f64.powf(p.track * (f64::from(note_at(i)) - 33.0) / 12.0 + p.amt * ef[i]))
                .clamp(20.0, 18_000.0)
        })
        .collect();
    Phrase { x, fc, vca }
}

/// Where a phrase take starts: its first 10 ms frame within 30 dB of its
/// top, plus half a frame.
pub fn phrase_start(take: &[f64]) -> f64 {
    let kt = ltrack(take);
    let top = kt.iter().fold(f64::MIN, |m, v| m.max(v.0));
    kt.iter().position(|v| v.0 > top - 30.0).unwrap_or(0) as f64 * 0.01 + 1024.0 / FS
}

/// `kobol phrases`' fit: coordinate descent on the patch from `seed`, the
/// score `phrase_err` of `model` (rendering `Phrase`s at RES `p.res`) on
/// the take's track `kt`. Four rounds, the steps × 0.6 a round.
pub fn fit_phrase(
    kt: &[(f64, f64)],
    seed: Patch,
    score: &dyn Fn(&Patch) -> Vec<(f64, f64)>,
) -> (Patch, f64) {
    let mut p = seed;
    let mut e = phrase_err(kt, &score(&p));
    let mut step = [0.5f64, 0.5, 1.0, 0.5, 0.2, 0.5, 0.2, 0.1];
    for _ in 0..4 {
        for (d, st) in step.iter().enumerate() {
            for sg in [-1.0, 1.0] {
                let mut q = p;
                let s = sg * st;
                match d {
                    0 => q.base *= 2f64.powf(s),
                    1 => q.track = (q.track + s).clamp(0.0, 2.5),
                    2 => q.amt = (q.amt + s).clamp(0.0, 8.0),
                    3 => q.df = (q.df * 2f64.powf(s)).clamp(0.01, 3.0),
                    4 => q.sf = (q.sf + s).clamp(0.0, 1.0),
                    5 => q.da = (q.da * 2f64.powf(s)).clamp(0.01, 3.0),
                    6 => q.sa = (q.sa + s).clamp(0.0, 1.0),
                    _ => q.res = (q.res + s).clamp(0.0, 1.0),
                }
                let eq = phrase_err(kt, &score(&q));
                if eq < e {
                    (p, e) = (q, eq);
                }
            }
        }
        step.iter_mut().for_each(|s| *s *= 0.6);
    }
    (p, e)
}

/// The fit's 54 seeds: RES 0.5/0.8/0.97 × base 80/300/1200 Hz × env
/// 1/3/5 oct × track 1/2.
pub fn phrase_seeds() -> Vec<Patch> {
    let mut v = Vec::new();
    for res in [0.5, 0.8, 0.97] {
        for base in [80.0, 300.0, 1200.0] {
            for amt in [1.0, 3.0, 5.0] {
                for track in [1.0, 2.0] {
                    v.push(Patch {
                        base,
                        track,
                        amt,
                        df: 0.15,
                        sf: 0.5,
                        da: 0.2,
                        sa: 0.6,
                        res,
                        cents: -120.0,
                    });
                }
            }
        }
    }
    v
}

/// The patch the 2026-10-20 comparison fitted for the firmware's EXP on
/// phrase take `take` (`compare-phrases.md`), the A/B's patch for every
/// filter.
pub fn phrase_patch(take: &str) -> Option<Patch> {
    let l = PHRASES_MD
        .lines()
        .find(|l| l.starts_with(&format!("- {take} exp:")))?;
    let num = |key: &str| -> Option<f64> {
        let i = l.find(key)? + key.len();
        l[i..]
            .trim_start()
            .split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
            .next()?
            .parse()
            .ok()
    };
    Some(Patch {
        base: num("FREQ@A1")?,
        track: num("track")?,
        amt: num("env")?,
        df: num("filter decay")?,
        sf: num("sustain")?,
        da: num("amp decay")?,
        sa: l
            .rsplit("sustain")
            .next()
            .and_then(|s| s.trim().split(',').next())
            .and_then(|s| s.parse().ok())
            .unwrap_or(1.0),
        res: num("RES")?,
        cents: -120.0,
    })
}
