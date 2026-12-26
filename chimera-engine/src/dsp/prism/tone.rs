// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! A tone: one wave source through a 2-pole SVF and an amp, with its own
//! pitch, filter and amp envelopes and two LFOs. Control runs once a block;
//! pitch, cutoff, level and pan ramp per sample, so nothing steps.

use super::convert::{BLOCK_F32, PHASE_PER_HZ, trunc_u32, trunc_usize};
use super::env::{EnvRun, EnvSettings};
use super::lfo::{LfoRun, LfoSettings};
use super::period::{Headroom, LoopRecipe, PERIOD_LEN, Period, build};
use super::strike::{Strike, StrikeRecipe};
use super::svf::{FilterMode, Svf};
use crate::dsp::algo::kernel::read;
use crate::dsp::algo::math::clampf;
use crate::dsp::algo::waves::{WaveId, mip_position};
use crate::dsp::{xorshift_noise, xorshift32};
use crate::hw::{BLOCK_SIZE, SAMPLE_RATE_HZ};
use core::f32::consts::FRAC_PI_2;

const DT_S: f32 = BLOCK_F32 / SAMPLE_RATE_HZ;
const PER_SAMPLE: f32 = 1.0 / BLOCK_F32;
const SAMPLE_SCALE: f32 = 1.0 / 32_768.0;
const TOP_MIP: f32 = 7.0;
/// Key follow, filter key follow and key bias pivot on middle C.
const PIVOT_NOTE: f32 = 60.0;
/// A.KEYB boosts no more than this; its cut is free, as a JD's.
const KEY_BIAS_CEILING_DB: f32 = 12.0;
/// The bend a loop is built to climb: `part::INIT_BEND`'s two semitones.
/// A wider wheel, a matrix PITCH route or an MPE bend past it may fold
/// its top partials back.
const BEND_REACH_CENTS: f32 = 200.0;
/// What a CUTOFF turn or CC keeps of its way each block: a knob's glide
/// (`knobs::coeff(GlideMs::KNOB, 48 kHz)`), in octaves.
pub const CUTOFF_GLIDE_KEEP: f32 = 0.956_528_8;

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
    /// A loop whose period is still to be built: silence until `build`.
    Unbuilt(&'static LoopRecipe),
}

/// The most a note climbs over its pitch at note-on, in cents: its pitch
/// envelope's peak, its LFOs' pitch depths and `BEND_REACH_CENTS`.
fn reach_cents(settings: &ToneSettings) -> f32 {
    let envelope = settings
        .pitch_env
        .levels
        .iter()
        .fold(0.0f32, |most, level| {
            most.max(level * settings.pitch_env_cents)
        });
    let lfos: f32 = settings
        .lfos
        .iter()
        .map(|lfo| libm::fabsf(lfo.to_pitch_cents))
        .sum();
    envelope + lfos + BEND_REACH_CENTS
}

/// Out of line: libm inlines `exp2f` at each of the tone's calls.
#[inline(never)]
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
    /// KEYF and F.VEL as the note struck them: note-on params.
    key_follow: f32,
    vel_to_cutoff_oct: f32,
    /// CUTOFF as it glides toward the Sound's.
    cutoff_base_hz: f32,
    phase: u32,
    step: f32,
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
            key_follow: 1.0,
            vel_to_cutoff_oct: 0.0,
            cutoff_base_hz: 20_000.0,
            phase: 0,
            step: 0.0,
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
    #[inline(always)]
    pub fn sounding(&self) -> bool {
        self.sounding
    }

    /// The note's pitch before envelopes and LFOs, in Hz.
    fn base_hz(&self, settings: &ToneSettings) -> f32 {
        let keyed = PIVOT_NOTE + self.key_follow * (f32::from(self.note) - PIVOT_NOTE);
        let cents = settings.coarse_st * 100.0 + settings.fine_cents + self.detune_cents;
        440.0 * exp2((keyed - 69.0) / 12.0 + cents / 1_200.0)
    }

    pub fn start(&mut self, settings: &ToneSettings, note: u8, vel: f32, seed: u32) {
        self.begin(settings, note, vel, seed);
        self.build(settings);
    }

    /// `start` with a loop's period left to `build`, in the voice's render.
    pub fn begin(&mut self, settings: &ToneSettings, note: u8, vel: f32, seed: u32) {
        let mut seed = seed | 1;
        let detune = xorshift_noise(&mut seed);
        let mut draw = || xorshift32(&mut seed);
        self.note = note;
        self.vel = clampf(vel, 0.0, 1.0);
        self.detune_cents = detune * settings.random_cents;
        self.key_follow = settings.key_follow;
        self.vel_to_cutoff_oct = settings.vel_to_cutoff_oct;
        let hz = self.base_hz(settings);
        self.source = match settings.wave {
            WaveSource::Table(id) => Source::Table(id),
            WaveSource::Loop(recipe) => Source::Unbuilt(recipe),
            WaveSource::Strike(recipe) => Source::Strike(Strike::start(recipe, hz, draw())),
            WaveSource::Noise => Source::Noise(draw() | 1),
        };
        self.phase = 0;
        self.step = hz * PHASE_PER_HZ;
        self.amp = EnvRun::start(&settings.amp_env);
        self.pitch = EnvRun::start(&settings.pitch_env);
        self.cutoff = EnvRun::start(&settings.filter_env);
        let [first, second] = &settings.lfos;
        self.lfos = [LfoRun::start(first, draw()), LfoRun::start(second, draw())];
        self.svf = Svf::new();
        self.cutoff_base_hz = settings.cutoff_hz;
        self.svf.snap(
            self.cutoff_hz(settings, 0.0, self.cutoff.level()),
            settings.reso,
        );
        self.gain = 0.0;
        self.gains = pan_gains(settings.pan);
        self.sounding = true;
    }

    /// Whether the tone plays a strike.
    #[inline(always)]
    pub fn strikes(&self) -> bool {
        matches!(self.source, Source::Strike(_))
    }

    /// Builds a waiting loop's period for the note's pitch now, with room
    /// for the most it climbs (`reach_cents`); nothing for any other source.
    /// Inline: its one caller, `kern::render`, is the smaller with it.
    #[inline(always)]
    pub fn build(&mut self, settings: &ToneSettings) {
        if let Source::Unbuilt(recipe) = self.source {
            let mut period: Period = [0; PERIOD_LEN + 1];
            let headroom = Headroom::cents(reach_cents(settings));
            build(recipe, self.base_hz(settings), headroom, &mut period);
            self.source = Source::Loop(period);
        }
    }

    /// The filter's integrator gain at the end of the last block.
    pub fn filter_gain(&self) -> f32 {
        self.svf.gain()
    }

    pub fn release(&mut self) {
        self.amp.release();
        self.pitch.release();
        self.cutoff.release();
    }

    /// Lets the tone go at once (its voice was taken).
    #[inline(always)]
    pub fn stop(&mut self) {
        self.sounding = false;
    }

    fn cutoff_hz(&self, settings: &ToneSettings, lfo_oct: f32, env: f32) -> f32 {
        let octaves = env * settings.filter_env_oct
            + self.vel * self.vel_to_cutoff_oct
            + settings.filter_key_follow * (f32::from(self.note) - PIVOT_NOTE) / 12.0
            + lfo_oct;
        self.cutoff_base_hz * exp2(octaves)
    }

    /// One block of CUTOFF's glide toward the Sound's, a knob's.
    fn glide_cutoff(&mut self, to_hz: f32) {
        // The bits: a held CUTOFF leaves the coefficient as it was.
        if self.cutoff_base_hz.to_bits() != to_hz.to_bits() {
            let ratio = to_hz / self.cutoff_base_hz;
            self.cutoff_base_hz *= libm::powf(ratio, 1.0 - CUTOFF_GLIDE_KEEP);
        }
    }

    /// Fills `buf` with the source, the phase step ramping to `step_to`.
    fn read(&mut self, buf: &mut [f32; BLOCK_SIZE], step_to: f32, hz: f32) {
        let step_from = self.step;
        let step_slope = (step_to - step_from) * PER_SAMPLE;
        match &mut self.source {
            Source::Table(id) => {
                let mip = mip_position(hz).min(TOP_MIP);
                let lower = libm::floorf(mip);
                let (lo, hi) = (
                    id.table(trunc_usize(lower)),
                    id.table(trunc_usize((lower + 1.0).min(TOP_MIP))),
                );
                let xfade = mip - lower;
                for (sample, idx) in buf.iter_mut().zip(0_u16..) {
                    *sample = read(lo, hi, xfade, self.phase) * SAMPLE_SCALE;
                    self.phase = self
                        .phase
                        .wrapping_add(trunc_u32(step_from + step_slope * f32::from(idx)));
                }
            }
            Source::Loop(period) => {
                for (sample, idx) in buf.iter_mut().zip(0_u16..) {
                    *sample = read(period, period, 0.0, self.phase) * SAMPLE_SCALE;
                    self.phase = self
                        .phase
                        .wrapping_add(trunc_u32(step_from + step_slope * f32::from(idx)));
                }
            }
            Source::Strike(strike) => {
                buf.fill(0.0);
                strike.render(buf);
            }
            Source::Noise(seed) => {
                for sample in buf.iter_mut() {
                    *sample = xorshift_noise(seed);
                }
            }
            Source::Unbuilt(_) => buf.fill(0.0),
        }
        self.step = step_to;
    }

    /// Adds the next block into `left` and `right`. Out of line: one copy
    /// for the four tones, not one each.
    #[inline(never)]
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
        let step_to = clampf(hz, 0.0, SAMPLE_RATE_HZ * 0.5) * PHASE_PER_HZ;

        let mut buf = [0.0f32; BLOCK_SIZE];
        self.read(&mut buf, step_to, hz);
        self.glide_cutoff(settings.cutoff_hz);
        let cutoff = self.cutoff_hz(settings, lfo_oct, filter_env);
        self.svf
            .run(&mut buf, settings.filter, cutoff, settings.reso);

        let vel_gain = 1.0 - clampf(settings.vel_to_amp, 0.0, 1.0) * (1.0 - self.vel);
        let bias_db = (settings.key_bias_db * (f32::from(self.note) - PIVOT_NOTE) / 12.0)
            .min(KEY_BIAS_CEILING_DB);
        let bias = libm::powf(10.0, bias_db / 20.0);
        let gain_to = (amp_env * settings.level * vel_gain * bias * (1.0 + lfo_amp)).max(0.0);
        let gains_to = pan_gains(settings.pan);
        let gain_slope = (gain_to - self.gain) * PER_SAMPLE;
        let left_slope = (gains_to.0 - self.gains.0) * PER_SAMPLE;
        let right_slope = (gains_to.1 - self.gains.1) * PER_SAMPLE;
        for ((sample, step), (left, right)) in buf
            .iter()
            .zip(1_u16..)
            .zip(left.iter_mut().zip(right.iter_mut()))
        {
            let step = f32::from(step);
            let out = sample * (self.gain + gain_slope * step);
            *left += out * (self.gains.0 + left_slope * step);
            *right += out * (self.gains.1 + right_slope * step);
        }
        self.gain = gain_to;
        self.gains = gains_to;

        let shot_over = matches!(&self.source, Source::Strike(strike) if strike.done());
        if shot_over || self.amp.silent(&settings.amp_env) {
            self.sounding = false;
        }
    }
}
