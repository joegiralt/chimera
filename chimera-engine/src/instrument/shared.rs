// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::dsp::drum::sound::{KitBill, PartBill};
use core::mem::MaybeUninit;
use core::ptr::addr_of_mut;

use crate::MidiNote;
use crate::dsp::fx_bus::FxParams;
use crate::dsp::knobs::{KnobDelta, KnobPublisher, Knobs};
use crate::dsp::prism::engine::PrismEngine;
use crate::dsp::voice::Voice;
use crate::hw::{Cost, MAX_PARTS};
use crate::in_place::by_value;
use crate::modulation::ModState;
use crate::mpe::Zones;
use crate::orbit::ring::Harmony;
use crate::orbit::runner::OrbitShared;
use crate::params::{EngineType, ParamSnapshot};
use crate::part::{Held, LiveSnap, PartParams};
use crate::preset::{Part, Performance, Sound};
use crate::project::{Loads, Project, SourceId};
use crate::tracked::Tracked;
use chimera_theory::{Note, snap};

/// One Part as the audio thread sees it.
#[derive(Clone, Debug)]
pub struct PartAudio {
    /// The Sound, stamped as published: a write past the publisher (a
    /// test's, the bench's) moves the stamp, and the knobs read it whole.
    pub params: Tracked<ParamSnapshot>,
    pub mod_state: Tracked<ModState>,
    /// What changed in its knobs (ADR 0115): all the audio reads of them.
    pub knobs: KnobDelta,
    pub mix: PartParams,
    /// The Part's Sound loads: a change lands its knobs.
    pub loads: Loads,
    /// CC 11, expression (ADR 0263): the mix plays LEVEL and the sends
    /// under it (`part::expressed`). In the struct's padding.
    pub expression: crate::part::Expression,
    /// The pool's id for its Sound's source (spec § 4): what a TAPE
    /// note-on latches. `None` with no source, or none in the pool.
    pub source: Option<SourceId>,
}

/// The Performance state the audio needs (ADR 0021: through a triple buffer).
#[derive(Clone, Debug)]
pub struct AudioShared {
    pub parts: [PartAudio; MAX_PARTS],
    pub fx: FxParams,
    /// The load epoch this snapshot was published under (ADR 0046).
    pub epoch: u32,
    pub orbit: OrbitShared,
    /// SETTINGS > TUNING, cents (`MidiSettings::tune`), from SYSTEM.
    pub tune: i8,
    /// MIDI CONFIG › MPE's zones (`MidiSettings::mpe`, ADR 0252).
    pub mpe: Zones,
}

impl Default for AudioShared {
    fn default() -> Self {
        Self::from_performance(&Performance::new())
    }
}

impl PartAudio {
    /// `p` as the audio reads it but `loads`, which `fill` sets (in here,
    /// or in `init_in_place`, it costs ~0.8 KB of flash). Left at `NONE`,
    /// the first publish moves it: one landing, before any note.
    /// `p` as published, with `knobs`, its delta: stamped as its Sound.
    fn of(p: &Part, knobs: KnobDelta) -> Self {
        let stamp = p.sound.stamp();
        Self {
            params: Tracked::new(p.sound.params.clone(), stamp),
            mod_state: Tracked::new(p.sound.mod_state.clone(), stamp),
            knobs,
            mix: p.mix,
            loads: Loads::NONE,
            expression: p.expression(),
            source: None,
        }
    }

    /// Cycles/sample of a voice of this Part: its Sound's (a DRUM Part's
    /// at `kit`, split at its kernel), and where a re-snap can move it
    /// (SNAP on, HELD RE-SNAP) the retune its glide runs each block.
    pub(super) fn voice_cost(&self, kit: KitBill) -> PartBill {
        let glide = match (self.mix.snap, self.mix.held) {
            (LiveSnap::Off, _) | (_, Held::Stay) => Cost::ZERO,
            (_, Held::Resnap) => Voice::glide_cost(&self.params, &self.mod_state),
        };
        let (p, m) = (&*self.params, &*self.mod_state);
        let own = match p.engine() {
            EngineType::Drum => Voice::drum_cost(p, m, kit),
            // Split at its tones, as DRUM at its kernel: a voice bills
            // those sounding (`recost`).
            EngineType::Prism => {
                let tones = PrismEngine::sound_cost(p);
                PartBill::new(Cost(Voice::cost(p, m).0.saturating_sub(tones.0)), tones)
            }
            EngineType::Algo | EngineType::Modal | EngineType::Tape | EngineType::Va => {
                PartBill::flat(Voice::cost(p, m))
            }
        };
        own.with(glide)
    }

    /// `key` as this Part plays it live under `h` (spec § 5.2): snapped to
    /// its SNAP while ORBIT runs, else as played.
    pub(super) fn live_note(&self, key: MidiNote, h: Option<Harmony>) -> MidiNote {
        let (Some(h), Some(to)) = (h, self.mix.snap.target()) else {
            return key;
        };
        Note::new(key.get())
            .and_then(|n| MidiNote::new(snap(n, h.target(to)).get()))
            .unwrap_or(key)
    }
}

/// A held key on a HELD RE-SNAP Part glides to its new note over this
/// (95 % of the way, as GLIDE TIME is, ADR 0065): quick enough to follow
/// the chord, slow enough not to click (spec § 5.2).
pub const RESNAP_GLIDE_MS: u32 = 40;

crate::in_place::field_list!(AudioShared => AudioShared { parts, fx, epoch, orbit, tune, mpe });

impl AudioShared {
    pub fn from_performance(perf: &Performance) -> Self {
        // SAFETY: `init_in_place` writes every field of the slot.
        unsafe { by_value(|slot| Self::init_in_place(slot, perf)) }
    }

    /// Build from `perf` in `slot`, one `PartAudio` at a time: the stack
    /// never holds the whole struct.
    pub fn init_in_place<'s>(slot: &'s mut MaybeUninit<Self>, perf: &Performance) -> &'s mut Self {
        let p = slot.as_mut_ptr();
        // SAFETY: `p` comes from a live `&mut MaybeUninit<Self>`, so it is
        // valid, aligned and unaliased. `field_list!` above fails to compile
        // if a field is added; each field is written once through a raw
        // pointer before `assume_init_mut`.
        unsafe {
            let parts = addr_of_mut!((*p).parts).cast::<PartAudio>();
            // The destination's length bounds the writes, not the source's.
            for i in 0..MAX_PARTS {
                parts
                    .add(i)
                    .write(PartAudio::of(&perf.parts()[i], KnobDelta::default()));
            }
            addr_of_mut!((*p).fx).write(perf.fx);
            addr_of_mut!((*p).epoch).write(0);
            addr_of_mut!((*p).orbit).write(OrbitShared::default());
            addr_of_mut!((*p).tune).write(0);
            addr_of_mut!((*p).mpe).write(Zones::OFF);
            slot.assume_init_mut()
        }
    }

    /// Overwrite with `perf` (the UI's per-frame publish), tagged with
    /// the load `epoch`, one Part at a time in place: the stack holds one
    /// `PartAudio`, not the whole struct. The destructuring lists every
    /// field, so a new one fails to compile here. Every Part's source is
    /// `None`, which mutes TAPE: the tests' publish, never a shell's. No
    /// knob deltas: the knobs read a Sound whole when its stamp moves.
    #[cfg(any(test, feature = "test-support"))]
    pub fn update_from(&mut self, perf: &Performance, epoch: u32) {
        self.fill(perf, |_| None, epoch, |_, _| KnobDelta::default());
    }

    /// The shells' publish: `project`'s Performance as `update_from`, each
    /// Part's source the id its pool holds for its Sound's ref (pass 2's,
    /// `source_store`'s or `source_absent`'s), a lookup, never a load; and
    /// each Part's knob delta from `knobs`, the UI's side (ADR 0115).
    pub fn update_from_project(
        &mut self,
        project: &Project,
        epoch: u32,
        knobs: &mut KnobPublisher,
    ) {
        let pool = project.pool();
        self.fill(
            project.perf(),
            |p| pool.find_source(p.sound.source?.r),
            epoch,
            |i, p| knobs.publish(i, &p.sound, p.loads()),
        );
    }

    /// Part `i` given `sound`, `loads` its Sound loads, as a publish gives
    /// it (ADR 0115): its values stamped as `sound`, its knob delta from
    /// `knobs`. The bench's one-Part publish, which `fill` makes for each.
    pub fn publish_sound(
        &mut self,
        i: usize,
        sound: &Tracked<Sound>,
        loads: Loads,
        knobs: &mut KnobPublisher,
    ) {
        let d = &mut self.parts[i];
        let stamp = sound.stamp();
        d.params = Tracked::new(sound.params.clone(), stamp);
        d.mod_state = Tracked::new(sound.mod_state.clone(), stamp);
        (d.knobs, d.loads) = (knobs.publish(i, sound, loads), loads);
    }

    /// Every Part's values, each stamped as its Sound (equal stamps, equal
    /// values), with its knob delta.
    fn fill(
        &mut self,
        perf: &Performance,
        source: impl Fn(&Part) -> Option<SourceId>,
        epoch: u32,
        mut knobs: impl FnMut(usize, &Part) -> KnobDelta,
    ) {
        let Self {
            parts,
            fx,
            epoch: e,
            // `UiState::publish_orbit` writes it, in the same publish.
            orbit: _,
            // Likewise: the shells write them, from SYSTEM.
            tune: _,
            mpe: _,
        } = self;
        for (i, (d, p)) in parts.iter_mut().zip(perf.parts()).enumerate() {
            *d = PartAudio::of(p, knobs(i, p));
            d.source = source(p);
            d.loads = p.loads();
        }
        *fx = perf.fx;
        *e = epoch;
    }
}

/// Every Part's MAX VOICES and RESERVE in `shared` (ADR 0281). Out of
/// line and rolled: bank 1's, once a snapshot.
#[inline(never)]
#[optimize(size)]
pub(super) fn shares_of(shared: &AudioShared) -> crate::voice_limit::Shares {
    crate::voice_limit::Shares::from_parts(&shared.parts.each_ref().map(|p| p.mix.voices()))
}

/// A new Sound in `part` (its `loads` moved): its knobs read whole and
/// land. Out of line: once a Part, six copies otherwise.
#[inline(never)]
pub(super) fn new_sound((knobs, seen): &mut (Knobs, Loads), part: &PartAudio) {
    if *seen != part.loads {
        *seen = part.loads;
        knobs.land();
    }
}
