// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! A tone's envelope: three timed segments, a sustain and a release, all
//! straight lines, from a start level. Advanced once a block; the tone
//! ramps between the block's ends per sample.

/// `levels[0..3]` are the three segments' targets (`levels[2]` is the
/// sustain), `levels[3]` the start; `times_s[0..3]` the segments,
/// `times_s[3]` the release (to 0).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EnvSettings {
    pub times_s: [f32; 4],
    pub levels: [f32; 4],
}

impl EnvSettings {
    /// Up at once, held, cut at release: no envelope.
    pub const GATE: EnvSettings = EnvSettings {
        times_s: [0.0; 4],
        levels: [1.0, 1.0, 1.0, 0.0],
    };
    /// Always 0: an unused modulation envelope.
    pub const ZERO: EnvSettings = EnvSettings {
        times_s: [0.0; 4],
        levels: [0.0; 4],
    };

    /// Attack from 0 to 1, decay to `sustain`, release to 0.
    pub const fn adsr(attack_s: f32, decay_s: f32, sustain: f32, release_s: f32) -> EnvSettings {
        EnvSettings {
            times_s: [attack_s, decay_s, 0.0, release_s],
            levels: [1.0, sustain, sustain, 0.0],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Segment(u8),
    Sustain,
    Release,
    Done,
}

#[derive(Clone, Copy, Debug)]
pub struct EnvRun {
    stage: Stage,
    level: f32,
    from: f32,
    elapsed_s: f32,
}

impl EnvRun {
    pub const IDLE: EnvRun = EnvRun {
        stage: Stage::Done,
        level: 0.0,
        from: 0.0,
        elapsed_s: 0.0,
    };

    pub fn start(settings: &EnvSettings) -> EnvRun {
        let start = settings.levels[3];
        let mut run = EnvRun {
            stage: Stage::Segment(0),
            level: start,
            from: start,
            elapsed_s: 0.0,
        };
        run.settle(settings);
        run
    }

    pub fn level(&self) -> f32 {
        self.level
    }

    fn target(&self, settings: &EnvSettings) -> f32 {
        match self.stage {
            Stage::Segment(idx) => settings
                .levels
                .get(usize::from(idx))
                .copied()
                .unwrap_or(0.0),
            Stage::Sustain => settings.levels[2],
            Stage::Release | Stage::Done => 0.0,
        }
    }

    fn length_s(&self, settings: &EnvSettings) -> f32 {
        match self.stage {
            Stage::Segment(idx) => settings
                .times_s
                .get(usize::from(idx))
                .copied()
                .unwrap_or(0.0)
                .max(0.0),
            Stage::Release => settings.times_s[3].max(0.0),
            Stage::Sustain | Stage::Done => f32::INFINITY,
        }
    }

    /// Passes every segment already over, zero-length ones at once.
    fn settle(&mut self, settings: &EnvSettings) {
        while self.elapsed_s >= self.length_s(settings) {
            self.elapsed_s -= self.length_s(settings);
            self.level = self.target(settings);
            self.from = self.level;
            self.stage = match self.stage {
                Stage::Segment(idx) if idx < 2 => Stage::Segment(idx + 1),
                Stage::Segment(_) | Stage::Sustain => Stage::Sustain,
                Stage::Release | Stage::Done => Stage::Done,
            };
        }
    }

    /// Release from wherever the envelope is: no jump.
    pub fn release(&mut self) {
        if self.stage != Stage::Done {
            self.stage = Stage::Release;
            self.from = self.level;
            self.elapsed_s = 0.0;
        }
    }

    /// The level `dt_s` later.
    pub fn advance(&mut self, settings: &EnvSettings, dt_s: f32) -> f32 {
        self.elapsed_s += dt_s;
        self.settle(settings);
        let length = self.length_s(settings);
        if length.is_finite() && length > 0.0 {
            self.level =
                self.from + (self.target(settings) - self.from) * (self.elapsed_s / length);
        }
        self.level
    }

    /// Finished: released to silence, or sustaining at 0.
    pub fn silent(&self, settings: &EnvSettings) -> bool {
        self.stage == Stage::Done || (self.stage == Stage::Sustain && settings.levels[2] == 0.0)
    }
}
