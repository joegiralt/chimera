// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{AfterFade, Voice};
use crate::Velocity;
#[cfg(any(test, feature = "test-support"))]
use crate::addr::ParamAddr;
#[cfg(any(test, feature = "test-support"))]
use crate::dsp::engines::EngineSlot;
use crate::dsp::engines::SlotKind;
use crate::dsp::modal::SymPool;
#[cfg(any(test, feature = "test-support"))]
use crate::dsp::modulator::{EnvSlot, LfoSlot};
use crate::meter::Clip;
use crate::params::ParamSnapshot;
use crate::project::SourceId;

impl Voice {
    /// Fading toward a restart of its held note on a changed Sound
    /// (`AfterFade::Restart`).
    pub fn restarts(&self) -> bool {
        self.after_fade == AfterFade::Restart
    }

    /// Its slot rings a pool set (Sympathetic with a halo).
    pub fn rings(&self) -> bool {
        self.slot.rings()
    }

    /// The filter settings the last block played, routes applied: for the
    /// tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn played_filter(&self) -> crate::params::FilterParams {
        self.played.filter
    }

    /// `addr`'s value the last block handed the engine, knobs and routes
    /// applied (stored units): for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn played_value(&self, addr: ParamAddr) -> f32 {
        self.played_live.get(addr).unwrap_or_else(|| {
            crate::addr::BlockRead::block(&self.played, addr.block)
                .map_or(f32::NAN, |b| b.get(addr.param))
        })
    }

    /// The MORPH the last block played, routes applied (stored units): for
    /// the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn played_morph(&self) -> f32 {
        self.played_live.morph
    }

    /// A glide steal's ratio now, 1 at rest: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn slide(&self) -> f32 {
        self.slot.slide()
    }

    /// The kind its slot holds.
    pub fn kind(&self) -> SlotKind {
        self.slot.kind()
    }

    /// Its Part's fast pitch routes can pass a semitone
    /// (`engines::pitch_ramps`): ALGO ramps its increments (private #164).
    pub fn set_pitch_ramps(&mut self, on: bool) {
        self.slot.set_pitch_ramps(on);
    }

    /// Its engine slot: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn slot(&self) -> &EngineSlot {
        &self.slot
    }

    /// LFO `s`'s phase: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn lfo_phase(&self, s: LfoSlot) -> f32 {
        self.lfos[s.index()].phase()
    }

    /// ENV `s`'s output: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn env_output(&self, slot: EnvSlot) -> f32 {
        self.envs[slot.index()].output()
    }

    /// The sounding (or last) note's velocity.
    pub fn velocity(&self) -> Velocity {
        self.last_velocity
    }

    /// Idle, and no note waits for it: a Sympathetic slot rests and gives
    /// its lease back, and any promise it held is cancelled. For an engine
    /// that went quiet on its own; every other way to idle rebuilds.
    pub fn rest(&mut self, pool: &mut SymPool) {
        debug_assert!(!self.active);
        let kind = self.slot.kind();
        if kind != kind.resting() {
            self.rebuild(kind.resting(), pool);
        }
        pool.alloc_mut().cancel(self.id);
    }

    /// `params` plays another engine or Modal model than the slot holds.
    pub(super) fn switched(&self, params: &ParamSnapshot) -> bool {
        SlotKind::of(params) != self.slot.kind()
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// A note on `params` needs its slot rebuilt: another engine or model,
    /// or a bare Sympathetic slot whose new note was promised a set.
    pub(super) fn stale(&self, params: &ParamSnapshot, pool: &SymPool) -> bool {
        self.switched(params) || (self.slot.is_bare() && pool.alloc().promised(self.id))
    }

    /// A note-on on `params` starts now: the voice isn't fading, nor
    /// sounding a slot the note must rebuild (`note_on` then waits the
    /// fade).
    pub fn starts_now(&self, params: &ParamSnapshot, pool: &SymPool) -> bool {
        self.fade == 0 && !(self.active && self.stale(params, pool))
    }

    /// The VCA's gain last block, in 65 535ths.
    pub fn level(&self) -> u16 {
        self.level
    }

    /// Fading out: a steal's, a shed's, or ahead of a queued note.
    pub fn fading(&self) -> bool {
        self.fade > 0
    }

    /// The last block's LEVEL clip (`filter::clip_amount`).
    pub fn filter_clip(&self) -> Clip {
        self.filter_clip
    }

    /// The filter's LEVEL clipper runs next block (`LevelStage::running`):
    /// what its bill reads.
    pub fn filter_level_running(&self) -> bool {
        self.filter.level_running()
    }

    /// Sounding: its engine is active and, with routes into VCA, one of
    /// them holds it (spec § 4); a TAPE note with none, its key.
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// The strip's heads (`TapeEngine::heads`): none unless TAPE plays.
    pub fn heads(&self) -> crate::dsp::tape_engine::Heads {
        self.slot.heads()
    }

    /// A streamed note sounds: its deck owns the voice's ring. Otherwise
    /// the ring holds nothing of this voice's (private #586).
    pub fn streams(&self) -> bool {
        self.active && self.slot.streams()
    }

    /// Each LFO's phase, 0..1, for the LFO page's playhead (ADR 0177).
    pub fn lfo_view_phases(&self) -> [f32; 3] {
        self.lfos.each_ref().map(|l| l.view_phase())
    }

    /// The sources this voice reads or will, for the audio's `sounding`
    /// mask (spec § 4): only while active (an idle engine keeps its last
    /// source latched, and must not hold its row), the latched one, fading
    /// too, and the one a note queued behind the fade latched.
    pub fn reads(&self) -> [Option<SourceId>; 2] {
        if !self.active {
            return [None; 2];
        }
        let queued = self.after_fade != AfterFade::Idle;
        [self.slot.source(), self.last_source.filter(|_| queued)]
    }
}
