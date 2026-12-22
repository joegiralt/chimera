// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! A tone: one wave source through a 2-pole SVF and an amp, with its own
//! pitch, filter and amp envelopes and two LFOs. Control runs once a block;
//! pitch, cutoff, level and pan ramp per sample, so nothing steps.

use super::env::{EnvRun, EnvSettings};
use super::lfo::{LfoRun, LfoSettings};
use super::period::{LoopRecipe, PERIOD_LEN, Period, build};
use super::strike::{Strike, StrikeRecipe};
use super::svf::{FilterMode, Svf};
use crate::dsp::algo::kernel::read;
use crate::dsp::algo::math::clampf;
use crate::dsp::algo::waves::{WaveId, mip_position};
use chimera_hal::{BLOCK_SIZE, SAMPLE_RATE};
use core::f32::consts::FRAC_PI_2;

const DT_S: f32 = BLOCK_SIZE as f32 / SAMPLE_RATE as f32;
const PER_SAMPLE: f32 = 1.0 / BLOCK_SIZE as f32;
const PHASE_PER_HZ: f32 = (1u64 << 32) as f32 / SAMPLE_RATE as f32;
const SAMPLE_SCALE: f32 = 1.0 / 32_768.0;
const TOP_MIP: f32 = 7.0;
/// Key follow, filter key follow and key bias pivot on middle C.
const PIVOT_NOTE: f32 = 60.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WaveSource {
    /// One of ALGO's 16 tables, read where it lives.
    Table(WaveId),
    /// A recipe loop, built for the note's own pitch at note-on.
    Loop(&'static LoopRecipe),
    /// A one-shot strike, played live; it hands its tone back when done.
    Strike(&'static StrikeRecipe),
    /// White noise (a breath), shaped by the tone's filter.
    Noise,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToneSettings {
    pub on: bool,
    pub wave: WaveSource,
    pub low: u8,
    pub high: u8,
    pub level: f32,
    /// −1 left … 1 right.
    pub pan: f32,
    pub coarse_st: f32,
    pub fine_cents: f32,
    /// 1 tracks the keyboard, 0 plays one pitch on every key.
    pub key_follow: f32,
    /// Each note detuned at random by up to this.
    pub random_cents: f32,
    pub pitch_env: EnvSettings,
    pub pitch_env_cents: f32,
    pub filter: FilterMode,
    pub cutoff_hz: f32,
    pub reso: f32,
    /// Octaves of cutoff per octave of key, around middle C.
    pub filter_key_follow: f32,
    pub vel_to_cutoff_oct: f32,
    pub filter_env: EnvSettings,
    pub filter_env_oct: f32,
    pub amp_env: EnvSettings,
    /// 0: velocity does nothing; 1: level follows velocity fully.
    pub vel_to_amp: f32,
    /// dB per octave of key, around middle C.
    pub key_bias_db: f32,
    pub lfos: [LfoSettings; 2],
}

impl ToneSettings {
    /// `wave` at full level, centred, unfiltered, gated: a starting point.
    pub const fn plain(wave: WaveSource) -> ToneSettings {
        ToneSettings {
            on: true,
            wave,
            low: 0,
            high: 127,
            level: 1.0,
            pan: 0.0,
            coarse_st: 0.0,
            fine_cents: 0.0,
            key_follow: 1.0,
            random_cents: 0.0,
            pitch_env: EnvSettings::ZERO,
            pitch_env_cents: 0.0,
            filter: FilterMode::Off,
            cutoff_hz: 20_000.0,
            reso: 0.0,
            filter_key_follow: 0.0,
            vel_to_cutoff_oct: 0.0,
            filter_env: EnvSettings::ZERO,
            filter_env_oct: 0.0,
            amp_env: EnvSettings::GATE,
            vel_to_amp: 0.0,
            key_bias_db: 0.0,
            lfos: [LfoSettings::OFF, LfoSettings::OFF],
        }
    }

    /// Whether a note sounds this tone at all.
    pub fn plays(&self, note: u8) -> bool {
        self.on && (self.low..=self.high).contains(&note)
    }
}

/// What the tone reads, made at note-on.
#[derive(Clone, Copy)]
#[expect(
    clippy::large_enum_variant,
    reason = "one source per tone, built in place: boxing needs a heap"
)]
enum Source {
    Table(WaveId),
    Loop(Period),
    Strike(Strike),
    Noise(u32),
}

fn exp2(octaves: f32) -> f32 {
    libm::exp2f(octaves)
}

/// Equal-power pan gains.
fn pan_gains(pan: f32) -> (f32, f32) {
    let angle = (clampf(pan, -1.0, 1.0) + 1.0) * 0.5 * FRAC_PI_2;
    (libm::cosf(angle), libm::sinf(angle))
}

#[derive(Clone, Copy)]
pub struct Tone {
    source: Source,
    sounding: bool,
    note: u8,
    vel: f32,
    detune_cents: f32,
    phase: u32,
    step: u32,
    amp: EnvRun,
    pitch: EnvRun,
    cutoff: EnvRun,
    lfos: [LfoRun; 2],
    svf: Svf,
    gain: f32,
    gains: (f32, f32),
}

impl Default for Tone {
    fn default() -> Tone {
        Tone::new()
    }
}

impl Tone {
    pub const fn new() -> Tone {
        Tone {
            source: Source::Noise(1),
            sounding: false,
            note: 60,
            vel: 0.0,
            detune_cents: 0.0,
            phase: 0,
            step: 0,
            amp: EnvRun::IDLE,
            pitch: EnvRun::IDLE,
            cutoff: EnvRun::IDLE,
            lfos: [LfoRun::IDLE; 2],
            svf: Svf::new(),
            gain: 0.0,
            gains: (0.0, 0.0),
        }
    }

    /// Whether the tone is on the bill: started, not played out.
    pub fn sounding(&self) -> bool {
        self.sounding
    }

    /// The note's pitch before envelopes and LFOs, in Hz.
    fn base_hz(&self, settings: &ToneSettings) -> f32 {
        let keyed = PIVOT_NOTE + settings.key_follow * (f32::from(self.note) - PIVOT_NOTE);
        let cents = settings.coarse_st * 100.0 + settings.fine_cents + self.detune_cents;
        440.0 * exp2((keyed - 69.0) / 12.0 + cents / 1_200.0)
    }

    pub fn start(&mut self, settings: &ToneSettings, note: u8, vel: f32, seed: u32) {
        let mut seed = seed | 1;
        let mut draw = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        let detune = (draw() as i32) as f32 * (1.0 / (1u32 << 31) as f32);
        self.note = note;
        self.vel = clampf(vel, 0.0, 1.0);
        self.detune_cents = detune * settings.random_cents;
        let hz = self.base_hz(settings);
        self.source = match settings.wave {
            WaveSource::Table(id) => Source::Table(id),
            WaveSource::Loop(recipe) => {
                let mut period: Period = [0; PERIOD_LEN + 1];
                build(recipe, hz, &mut period);
                Source::Loop(period)
            }
            WaveSource::Strike(recipe) => Source::Strike(Strike::start(recipe, hz, draw())),
            WaveSource::Noise => Source::Noise(draw() | 1),
        };
        self.phase = 0;
        self.step = (hz * PHASE_PER_HZ) as u32;
        self.amp = EnvRun::start(&settings.amp_env);
        self.pitch = EnvRun::start(&settings.pitch_env);
        self.cutoff = EnvRun::start(&settings.filter_env);
        self.lfos = [
            LfoRun::start(&settings.lfos[0], draw()),
            LfoRun::start(&settings.lfos[1], draw()),
        ];
        self.svf = Svf::new();
        self.svf.snap(
            self.cutoff_hz(settings, 0.0, self.cutoff.level()),
            settings.reso,
        );
        self.gain = 0.0;
        self.gains = pan_gains(settings.pan);
        self.sounding = true;
    }

    pub fn release(&mut self) {
        self.amp.release();
        self.pitch.release();
        self.cutoff.release();
    }

    /// Lets the tone go at once (its voice was taken).
    pub fn stop(&mut self) {
        self.sounding = false;
    }

    fn cutoff_hz(&self, settings: &ToneSettings, lfo_oct: f32, env: f32) -> f32 {
        let octaves = env * settings.filter_env_oct
            + self.vel * settings.vel_to_cutoff_oct
            + settings.filter_key_follow * (f32::from(self.note) - PIVOT_NOTE) / 12.0
            + lfo_oct;
        settings.cutoff_hz * exp2(octaves)
    }

    /// Fills `buf` with the source, the phase step ramping to `step_to`.
    fn read(&mut self, buf: &mut [f32; BLOCK_SIZE], step_to: u32, hz: f32) {
        let step_from = self.step as f32;
        let step_slope = (step_to as f32 - step_from) * PER_SAMPLE;
        match &mut self.source {
            Source::Table(id) => {
                let mip = mip_position(hz).min(TOP_MIP);
                let lower = libm::floorf(mip);
                let (lo, hi) = (
                    id.table(lower as usize),
                    id.table((lower + 1.0).min(TOP_MIP) as usize),
                );
                let xfade = mip - lower;
                for (idx, sample) in buf.iter_mut().enumerate() {
                    *sample = read(lo, hi, xfade, self.phase) * SAMPLE_SCALE;
                    self.phase = self
                        .phase
                        .wrapping_add((step_from + step_slope * idx as f32) as u32);
                }
            }
            Source::Loop(period) => {
                for (idx, sample) in buf.iter_mut().enumerate() {
                    *sample = read(period, period, 0.0, self.phase) * SAMPLE_SCALE;
                    self.phase = self
                        .phase
                        .wrapping_add((step_from + step_slope * idx as f32) as u32);
                }
            }
            Source::Strike(strike) => {
                buf.fill(0.0);
                strike.render(buf);
            }
            Source::Noise(seed) => {
                for sample in buf.iter_mut() {
                    *seed ^= *seed << 13;
                    *seed ^= *seed >> 17;
                    *seed ^= *seed << 5;
                    *sample = (*seed as i32) as f32 * (1.0 / (1u32 << 31) as f32);
                }
            }
        }
        self.step = step_to;
    }

    /// Adds the next block into `left` and `right`.
    pub fn render(
        &mut self,
        settings: &ToneSettings,
        left: &mut [f32; BLOCK_SIZE],
        right: &mut [f32; BLOCK_SIZE],
    ) {
        if !self.sounding {
            return;
        }
        let (mut lfo_cents, mut lfo_oct, mut lfo_amp) = (0.0, 0.0, 0.0);
        for (run, lfo) in self.lfos.iter_mut().zip(&settings.lfos) {
            if lfo.moves_anything() {
                let value = run.advance(lfo, DT_S);
                lfo_cents += value * lfo.to_pitch_cents;
                lfo_oct += value * lfo.to_cutoff_oct;
                lfo_amp += value * lfo.to_amp;
            }
        }
        let pitch_env = self.pitch.advance(&settings.pitch_env, DT_S);
        let filter_env = self.cutoff.advance(&settings.filter_env, DT_S);
        let amp_env = self.amp.advance(&settings.amp_env, DT_S);
        let hz = self.base_hz(settings)
            * exp2((pitch_env * settings.pitch_env_cents + lfo_cents) / 1_200.0);
        let step_to = (clampf(hz, 0.0, SAMPLE_RATE as f32 * 0.5) * PHASE_PER_HZ) as u32;

        let mut buf = [0.0f32; BLOCK_SIZE];
        self.read(&mut buf, step_to, hz);
        let cutoff = self.cutoff_hz(settings, lfo_oct, filter_env);
        self.svf
            .run(&mut buf, settings.filter, cutoff, settings.reso);

        let vel_gain = 1.0 - clampf(settings.vel_to_amp, 0.0, 1.0) * (1.0 - self.vel);
        let bias = libm::powf(
            10.0,
            settings.key_bias_db * (f32::from(self.note) - PIVOT_NOTE) / 12.0 / 20.0,
        );
        let gain_to = (amp_env * settings.level * vel_gain * bias * (1.0 + lfo_amp)).max(0.0);
        let gains_to = pan_gains(settings.pan);
        let gain_slope = (gain_to - self.gain) * PER_SAMPLE;
        let left_slope = (gains_to.0 - self.gains.0) * PER_SAMPLE;
        let right_slope = (gains_to.1 - self.gains.1) * PER_SAMPLE;
        for (idx, sample) in buf.iter().enumerate() {
            let step = (idx + 1) as f32;
            let out = sample * (self.gain + gain_slope * step);
            left[idx] += out * (self.gains.0 + left_slope * step);
            right[idx] += out * (self.gains.1 + right_slope * step);
        }
        self.gain = gain_to;
        self.gains = gains_to;

        let shot_over = matches!(&self.source, Source::Strike(strike) if strike.done());
        if shot_over || self.amp.silent(&settings.amp_env) {
            self.sounding = false;
        }
    }
}
