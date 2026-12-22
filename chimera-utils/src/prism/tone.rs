// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! One PRISM tone: a wave, a 2-pole TPT SVF, an amp envelope, a pitch and
//! a filter envelope and two LFOs. Host prototype: coefficients and
//! envelopes run per sample, cost is not the point here.

use chimera_waves::{MIPS, RECIPES, Table, WAVE_LEN, mip_harmonics, render};
use core::f32::consts::{PI, TAU};
use std::sync::{Arc, OnceLock};

pub const RATE: f32 = 48_000.0;
/// A one-shot is rendered for this note and resampled for the others.
pub const ONE_SHOT_ROOT: u8 = 60;
/// Partials above this are left out of every wave.
pub const TOP_HZ: f32 = 20_000.0;

#[derive(Clone)]
pub enum Wave {
    /// An index into `chimera_waves::RECIPES`, read from its mips.
    Table(usize),
    /// One band-limited period of `WAVE_LEN` samples.
    Cycle(Vec<f32>),
    /// A period rendered at note start for the exact sounding pitch, so
    /// formants stay in place and every partial stays under `TOP_HZ`.
    PerNote(Arc<dyn Fn(f32) -> Vec<f32> + Send + Sync>),
    /// Played once, rendered for `ONE_SHOT_ROOT`.
    OneShot(Arc<[f32]>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FilterMode {
    Off,
    Lp,
    Bp,
    Hp,
}

/// JD-style: from `levels[3]` to `levels[0]` over `times_s[0]`, to
/// `levels[1]` over `times_s[1]`, to the sustain `levels[2]` over
/// `times_s[2]`; on release to 0 over `times_s[3]`.
#[derive(Clone, Copy)]
pub struct Env {
    pub times_s: [f32; 4],
    pub levels: [f32; 4],
}

/// A triangle, faded in after its delay.
#[derive(Clone, Copy)]
pub struct Lfo {
    pub rate_hz: f32,
    pub delay_s: f32,
    pub fade_s: f32,
    pub to_pitch_cents: f32,
    pub to_cutoff_oct: f32,
    pub to_amp: f32,
}

impl Lfo {
    pub const OFF: Lfo = Lfo {
        rate_hz: 1.0,
        delay_s: 0.0,
        fade_s: 0.0,
        to_pitch_cents: 0.0,
        to_cutoff_oct: 0.0,
        to_amp: 0.0,
    };
}

#[derive(Clone)]
pub struct ToneParams {
    pub wave: Wave,
    pub coarse_st: f32,
    pub fine_cents: f32,
    pub level: f32,
    /// −1 left … +1 right.
    pub pan: f32,
    pub pitch_env: Env,
    pub pitch_env_cents: f32,
    pub filter: FilterMode,
    pub cutoff_hz: f32,
    /// 0 … 1.
    pub reso: f32,
    pub filter_env: Env,
    pub filter_env_oct: f32,
    pub vel_to_cutoff_oct: f32,
    pub amp_env: Env,
    /// 0: velocity ignored; 1: level follows velocity fully.
    pub vel_to_amp: f32,
    pub lfos: [Lfo; 2],
}

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Segment(usize),
    Sustain,
    Release,
    Done,
}

#[derive(Clone, Copy)]
struct EnvRun {
    env: Env,
    stage: Stage,
    level: f32,
    from: f32,
    elapsed_s: f32,
}

impl EnvRun {
    fn start(env: Env) -> EnvRun {
        let mut run = EnvRun {
            env,
            stage: Stage::Segment(0),
            level: env.levels[3],
            from: env.levels[3],
            elapsed_s: 0.0,
        };
        run.settle();
        run
    }

    fn target(&self) -> f32 {
        match self.stage {
            Stage::Segment(idx) => self.env.levels[idx],
            Stage::Sustain => self.env.levels[2],
            Stage::Release | Stage::Done => 0.0,
        }
    }

    fn length_s(&self) -> f32 {
        match self.stage {
            Stage::Segment(idx) => self.env.times_s[idx],
            Stage::Release => self.env.times_s[3],
            Stage::Sustain | Stage::Done => f32::INFINITY,
        }
    }

    /// Passes every segment already over (zero-length ones at once).
    fn settle(&mut self) {
        while self.elapsed_s >= self.length_s() {
            self.elapsed_s -= self.length_s();
            self.level = self.target();
            self.from = self.level;
            self.stage = match self.stage {
                Stage::Segment(idx) if idx < 2 => Stage::Segment(idx + 1),
                Stage::Segment(_) => Stage::Sustain,
                Stage::Release => Stage::Done,
                Stage::Sustain => Stage::Sustain,
                Stage::Done => Stage::Done,
            };
        }
    }

    fn release(&mut self) {
        if self.stage != Stage::Done {
            self.stage = Stage::Release;
            self.from = self.level;
            self.elapsed_s = 0.0;
            self.settle();
        }
    }

    fn next(&mut self) -> f32 {
        self.elapsed_s += 1.0 / RATE;
        self.settle();
        let length = self.length_s();
        if length.is_finite() {
            self.level = self.from + (self.target() - self.from) * (self.elapsed_s / length);
        }
        self.level
    }

    /// Finished: released to silence, or sustaining at 0.
    fn silent(&self) -> bool {
        self.stage == Stage::Done || (self.stage == Stage::Sustain && self.env.levels[2] == 0.0)
    }
}

/// Zavalishin's topology-preserving SVF, 2 poles.
#[derive(Clone, Copy, Default)]
pub(super) struct Svf {
    ic1: f32,
    ic2: f32,
}

impl Svf {
    pub(super) fn process(
        &mut self,
        input: f32,
        cutoff_hz: f32,
        reso: f32,
        mode: FilterMode,
    ) -> f32 {
        let gain = (PI * cutoff_hz.clamp(10.0, RATE * 0.45) / RATE).tan();
        let damping = 2.0 - 2.0 * reso.clamp(0.0, 1.0) * 0.98;
        let a1 = 1.0 / (1.0 + gain * (gain + damping));
        let a2 = gain * a1;
        let a3 = gain * a2;
        let v3 = input - self.ic2;
        let band = a1 * self.ic1 + a2 * v3;
        let low = self.ic2 + a2 * self.ic1 + a3 * v3;
        self.ic1 = 2.0 * band - self.ic1;
        self.ic2 = 2.0 * low - self.ic2;
        match mode {
            FilterMode::Off => input,
            FilterMode::Lp => low,
            FilterMode::Bp => band,
            FilterMode::Hp => input - damping * band - low,
        }
    }
}

fn tables() -> &'static Vec<[Table; MIPS]> {
    static TABLES: OnceLock<Vec<[Table; MIPS]>> = OnceLock::new();
    TABLES.get_or_init(|| RECIPES.iter().map(render).collect())
}

/// The mip with the most harmonics that all stay under `TOP_HZ`.
fn mip_for(freq_hz: f32) -> usize {
    let allowed = (TOP_HZ / freq_hz.max(1.0)) as usize;
    (0..MIPS)
        .find(|&mip| mip_harmonics(mip) <= allowed)
        .unwrap_or(MIPS - 1)
}

fn note_hz(note: f32) -> f32 {
    440.0 * 2f32.powf((note - 69.0) / 12.0)
}

/// The wave a note plays: a `PerNote` wave rendered for the note with
/// its coarse and fine tuning; any other wave as it is.
pub fn resolve(params: &ToneParams, note: u8) -> Wave {
    match &params.wave {
        Wave::PerNote(render_at) => {
            let sounding = f32::from(note) + params.coarse_st + params.fine_cents / 100.0;
            Wave::Cycle(render_at(note_hz(sounding)))
        }
        wave @ (Wave::Table(_) | Wave::Cycle(_) | Wave::OneShot(_)) => wave.clone(),
    }
}

pub struct Tone {
    params: ToneParams,
    note: u8,
    vel: f32,
    phase: f32,
    elapsed_s: f32,
    amp: EnvRun,
    pitch: EnvRun,
    cutoff: EnvRun,
    svf: Svf,
    shot_done: bool,
}

impl Tone {
    pub fn start(params: &ToneParams, note: u8, vel: f32) -> Tone {
        let params = ToneParams {
            wave: resolve(params, note),
            ..params.clone()
        };
        let (amp_env, pitch_env, filter_env) =
            (params.amp_env, params.pitch_env, params.filter_env);
        Tone {
            params,
            note,
            vel,
            phase: 0.0,
            elapsed_s: 0.0,
            amp: EnvRun::start(amp_env),
            pitch: EnvRun::start(pitch_env),
            cutoff: EnvRun::start(filter_env),
            svf: Svf::default(),
            shot_done: false,
        }
    }

    pub fn release(&mut self) {
        self.amp.release();
        self.pitch.release();
        self.cutoff.release();
    }

    pub fn done(&self) -> bool {
        self.shot_done || self.amp.silent()
    }

    fn lfo_amounts(&self) -> (f32, f32, f32) {
        let mut sums = (0.0, 0.0, 0.0);
        for lfo in &self.params.lfos {
            let past = self.elapsed_s - lfo.delay_s;
            if past <= 0.0 {
                continue;
            }
            let fade = if lfo.fade_s > 0.0 {
                (past / lfo.fade_s).min(1.0)
            } else {
                1.0
            };
            let turn = (past * lfo.rate_hz).fract();
            let tri = fade * (4.0 * (turn - 0.5).abs() - 1.0);
            sums.0 += tri * lfo.to_pitch_cents;
            sums.1 += tri * lfo.to_cutoff_oct;
            sums.2 += tri * lfo.to_amp;
        }
        sums
    }

    /// The wave at the current phase, and the phase moved on by `freq_hz`.
    fn read(&mut self, freq_hz: f32) -> f32 {
        match &self.params.wave {
            Wave::Table(idx) => {
                let table = &tables()[*idx][mip_for(freq_hz)];
                let pos = self.phase * WAVE_LEN as f32;
                let at = pos as usize;
                let frac = pos - at as f32;
                let sample =
                    f32::from(table[at]) + frac * (f32::from(table[at + 1]) - f32::from(table[at]));
                self.phase = (self.phase + freq_hz / RATE).fract();
                sample / 32_767.0
            }
            Wave::Cycle(cycle) => {
                let pos = self.phase * cycle.len() as f32;
                let at = pos as usize % cycle.len();
                let frac = pos - pos.floor();
                let sample = cycle[at] + frac * (cycle[(at + 1) % cycle.len()] - cycle[at]);
                self.phase = (self.phase + freq_hz / RATE).fract();
                sample
            }
            Wave::PerNote(_) => unreachable!("resolved in Tone::start"),
            Wave::OneShot(shot) => {
                let at = self.phase as usize;
                if at + 1 >= shot.len() {
                    self.shot_done = true;
                    return 0.0;
                }
                let frac = self.phase - at as f32;
                self.phase += freq_hz / note_hz(f32::from(ONE_SHOT_ROOT));
                shot[at] + frac * (shot[at + 1] - shot[at])
            }
        }
    }

    /// Adds the tone into both channels.
    pub fn render(&mut self, out_l: &mut [f32], out_r: &mut [f32]) {
        let angle = (self.params.pan.clamp(-1.0, 1.0) + 1.0) * TAU / 8.0;
        let (gain_l, gain_r) = (angle.cos(), angle.sin());
        let vel_gain = 1.0 - self.params.vel_to_amp * (1.0 - self.vel);
        for (sample_l, sample_r) in out_l.iter_mut().zip(out_r.iter_mut()) {
            if self.done() {
                return;
            }
            let (lfo_cents, lfo_oct, lfo_amp) = self.lfo_amounts();
            self.elapsed_s += 1.0 / RATE;
            let cents = self.params.coarse_st * 100.0
                + self.params.fine_cents
                + self.pitch.next() * self.params.pitch_env_cents
                + lfo_cents;
            let freq_hz = note_hz(f32::from(self.note)) * 2f32.powf(cents / 1_200.0);
            let raw = self.read(freq_hz);
            let octaves = self.cutoff.next() * self.params.filter_env_oct
                + self.vel * self.params.vel_to_cutoff_oct
                + lfo_oct;
            let filtered = self.svf.process(
                raw,
                self.params.cutoff_hz * 2f32.powf(octaves),
                self.params.reso,
                self.params.filter,
            );
            let out = filtered * self.amp.next() * self.params.level * vel_gain * (1.0 + lfo_amp);
            *sample_l += out * gain_l;
            *sample_r += out * gain_r;
        }
    }
}
