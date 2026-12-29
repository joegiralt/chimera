// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use core::mem::MaybeUninit;
use core::ptr::addr_of_mut;

use super::{AfterFade, DC_HZ, VcaRoutes, Voice};
use crate::dsp::algo::engine::AlgoLive;
use crate::dsp::dc_blocker::DcBlocker;
use crate::dsp::ease::Ramp;
use crate::dsp::engines::{EngineSlot, SlotKind};
use crate::dsp::envelope::{EnvMods, Envelope};
use crate::dsp::filter::{Filter, FilterStability};
use crate::dsp::gate::AmpGate;
use crate::dsp::lfo::Lfo;
use crate::dsp::lpg::Lpg;
use crate::dsp::modal::SymPool;
use crate::dsp::voice_fx::VoiceFx;
use crate::in_place::{by_value, uninit_at};
use crate::meter::Clip;
use crate::modulation::MAX_MOD_SOURCES;
use crate::params::ParamSnapshot;
use crate::voice_alloc::VoiceIdx;
use crate::{MidiNote, Velocity};

/// Writes every field of `*p` but `slot`, `id`, `sample_rate` and `rebuilds`. The
/// pattern is exhaustive, so a new field fails to build until it is written
/// here.
macro_rules! write_chain {
    ($p:ident, { $($f:ident: $v:expr),* $(,)? }) => {{
        let _every_field = |v: &Voice| {
            let Voice { slot: _, id: _, sample_rate: _, rebuilds: _, $($f: _),* } = v;
        };
        $(addr_of_mut!((*$p).$f).write($v);)*
    }};
}

impl Voice {
    /// The sample rate is stored once (spec §3), not passed per call. A
    /// lone voice is voice 0.
    pub fn new(sample_rate: u32) -> Self {
        // SAFETY: `init_in_place` writes every field of the slot.
        unsafe { by_value(|slot| Self::init_in_place(slot, sample_rate, VoiceIdx::ALL[0])) }
    }

    pub fn init_in_place(
        slot: &mut MaybeUninit<Self>,
        sample_rate: u32,
        id: VoiceIdx,
    ) -> &mut Self {
        let p = slot.as_mut_ptr();
        // SAFETY: `p` is valid and unaliased; the slot is built in place
        // and every other (small) field is written once before
        // `assume_init_mut`.
        unsafe {
            EngineSlot::init_in_place(uninit_at(addr_of_mut!((*p).slot)), SlotKind::Algo);
            addr_of_mut!((*p).id).write(id);
            addr_of_mut!((*p).sample_rate).write(sample_rate);
            addr_of_mut!((*p).rebuilds).write(0);
            Self::init_chain(p);
            let v = slot.assume_init_mut();
            // Its own noise from boot, not the lone slot's voice 0.
            if let EngineSlot::Algo(a) = &mut v.slot {
                a.seed(id);
            }
            v
        }
    }

    /// Every field but `slot`, `id`, `sample_rate` and `rebuilds`, as `new` builds
    /// it: the one list that `init_in_place` and `reset` share.
    ///
    /// # Safety
    /// `p` must be valid for writes, aligned and unaliased, with
    /// `sample_rate` written.
    unsafe fn init_chain(p: *mut Self) {
        // SAFETY: the caller's guarantee; `sample_rate` is read, every
        // field is written by value, and none has drop glue (asserted
        // above) to skip.
        unsafe {
            let played = ParamSnapshot::default();
            write_chain!(p, {
                fx: VoiceFx::new(),
                filter: Filter::new(),
                stab: FilterStability::NEW,
                fb_last: 0.0,
                filter_clip: Clip::ZERO,
                gate: AmpGate::OPEN,
                dc: DcBlocker::new(DC_HZ, (*p).sample_rate),
                lpg: Lpg::NEW,
                volume: Ramp::default(),
                last: None,
                envs: [Envelope::new(); 3],
                lfos: [Lfo::new(); 3],
                env_mods: [EnvMods::NONE; 3],
                mod_values: [0.0; MAX_MOD_SOURCES],
                press: 0.0,
                bend: 0.0,
                timbre: 0.0,
                vca: VcaRoutes::default(),
                tap_amt: [[0; 4]; 2],
                retrigger: false,
                active: false,
                last_note: MidiNote::A4,
                last_velocity: Velocity::DEFAULT,
                vca_velocity: Velocity::DEFAULT,
                level: 0,
                last_source: None,
                fade: 0,
                after_fade: AfterFade::Idle,
                held: false,
                played_live: AlgoLive::from_params(played.algo()),
                played: played,
            });
        }
    }

    /// Slot rebuilds since the voice was built, wrapping: for the tests
    /// and the bench.
    pub fn rebuilds(&self) -> u16 {
        self.rebuilds
    }

    /// The one path to `slot.rebuild`, counted.
    pub(super) fn rebuild(&mut self, kind: SlotKind, pool: &mut SymPool) {
        self.rebuilds = self.rebuilds.wrapping_add(1);
        self.slot.rebuild(kind, pool.alloc_mut(), self.id)
    }

    /// Back to the state `new` builds, in place: holding `params`' kind if
    /// a note follows, else its resting kind (no pool slot while idle).
    pub(super) fn reset(&mut self, params: &ParamSnapshot, then_plays: bool, pool: &mut SymPool) {
        let kind = SlotKind::of(params);
        self.rebuild(if then_plays { kind } else { kind.resting() }, pool);
        // SAFETY: `self` is a valid, aligned, unaliased `Voice`.
        unsafe { Self::init_chain(self) }
    }
}
