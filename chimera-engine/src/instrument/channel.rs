// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{
    AdmitDoor, AudioShared, HeldKeys, Instrument, NO_SOURCES, NoteOrigin, RESNAP_GLIDE_MS,
    SYMPATHETIC, bend_unit,
};
use crate::MidiChannel;
use crate::dsp::engines::EngineCtx;
use crate::dsp::fx_bus::FxBus;
use crate::dsp::knobs::Pace;
use crate::dsp::rev::sync::Tempo;
use crate::dsp::voice::Own;
use crate::hw::{MAX_PARTS, MAX_VOICES};
use crate::mpe::OwnIn;
use crate::mpe::Zones;
use crate::note_queue::{BendEvent, ChannelMode, ChannelModeEvent, Expr, ExprEvent, SustainEvent};
use crate::orbit::ring::Harmony;
#[cfg(feature = "bank2-gate")]
use crate::params::EngineType;
use crate::part::Held;
#[cfg(feature = "bank2-gate")]
use crate::project::PartId;
use crate::voice_alloc::VoiceIdx;

impl Instrument {
    /// Part `part`'s pitch bend now, semitones: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn bend_of(&self, part: usize) -> f32 {
        self.knobs[part].0.bend()
    }

    pub(super) fn pedal_down(&self, ch: MidiChannel) -> bool {
        self.pedal & (1 << ch.get()) != 0
    }

    /// Voice `v`'s note came on `ch`, or plays `ch`'s Parts (a member of
    /// its MPE zone).
    fn in_zone(&self, v: usize, ch: MidiChannel) -> bool {
        self.note_channel[v] == ch || self.master[v] == ch
    }

    /// Each voice's own expression targets (`mpe::own`, ADR 0252): its
    /// key's poly pressure, and a live note on an MPE member channel that
    /// channel's bend, pressure and timbre; `None` with bank 2's door
    /// closed (`mpe::poly_only` each).
    pub(super) fn owns(&self, zones: Zones) -> Option<[Own; MAX_VOICES]> {
        let mut out = [Own::default(); MAX_VOICES];
        let i = OwnIn {
            zones,
            channel: &self.note_channel,
            origin: &self.note_origin,
            wheel: &self.wheel,
            expr: &self.expr,
            poly: &self.poly,
        };
        crate::mpe::own(&i, &mut out).then_some(out)
    }

    /// Voice `v`'s own of `owns`.
    pub(super) fn own_of(&self, owns: &Option<[Own; MAX_VOICES]>, v: usize) -> Own {
        owns.as_ref()
            .map_or_else(|| crate::mpe::poly_only(self.poly[v]), |o| o[v])
    }

    /// Voice `v`'s note ends (its last key up, or the pedal).
    pub(super) fn let_go(&mut self, vi: VoiceIdx) {
        let v = vi.index();
        self.alloc.release(vi);
        self.resnap_to[v] = None;
        // A voice that never sounded has no note to let go of.
        let Some(part) = self.sounding[v] else {
            return;
        };
        self.voices[v].note_off(&mut EngineCtx {
            sym: &mut self.sym,
            streams: None,
            src: &NO_SOURCES,
            part,
            tune: self.tune,
        });
    }

    /// A channel's wheel moved: its Parts' pitch glides there
    /// (`ease_bend`), never steps.
    pub fn bend(&mut self, ev: BendEvent) {
        self.wheel[usize::from(ev.channel.get())] = ev.value.clamp(-8192, 8191);
    }

    /// A channel's mod wheel or pressure: its Parts' WHEEL and PRESSURE
    /// glide there (`ease_bend`). Poly pressure reaches the held voices its
    /// key struck on that channel, never ORBIT's.
    pub fn expr(&mut self, ev: ExprEvent) {
        let ch = usize::from(ev.channel.get()) & 15;
        match ev.expr {
            Expr::Wheel(v) => self.expr[ch][0] = v.get(),
            Expr::Pressure(v) => self.expr[ch][1] = v.get(),
            Expr::Timbre(v) => self.expr[ch][2] = v.get(),
            Expr::Poly(key, v) => {
                for vi in VoiceIdx::ALL {
                    let i = vi.index();
                    // A held key's voice: a releasing one of a re-struck
                    // key keeps its last value.
                    if self.alloc.slot(vi).held()
                        && self.note_channel[i] == ev.channel
                        && self.note_origin[i] == NoteOrigin::Live
                        && self.keys[i] == key
                    {
                        self.poly[i] = v.get();
                    }
                }
            }
        }
    }

    /// A channel's sustain pedal: down holds the keys it lifts; up lets
    /// them go.
    pub fn sustain(&mut self, ev: SustainEvent) {
        let bit = 1 << ev.channel.get();
        if ev.down {
            self.pedal |= bit;
            return;
        }
        self.pedal &= !bit;
        for vi in VoiceIdx::ALL {
            let v = vi.index();
            if self.sustained[v] && self.master[v] == ev.channel {
                self.sustained[v] = false;
                if self.alloc.slot(vi).held() && self.held_keys[v].is_empty() {
                    self.let_go(vi);
                }
            }
        }
    }

    /// CC 120, 121, 123 on a channel's Parts.
    pub fn channel_mode(&mut self, ev: ChannelModeEvent) {
        let ch = ev.channel;
        match ev.mode {
            ChannelMode::ResetControllers => {
                self.bend(BendEvent {
                    channel: ch,
                    value: 0,
                });
                self.sustain(SustainEvent {
                    channel: ch,
                    down: false,
                });
                self.expr[usize::from(ch.get()) & 15] = [0; 3];
                for vi in VoiceIdx::ALL {
                    let v = vi.index();
                    if self.note_channel[v] == ch {
                        self.poly[v] = 0;
                    }
                }
            }
            ChannelMode::NotesOff => {
                crate::played::clear_channel(ch.get());
                for vi in VoiceIdx::ALL {
                    let v = vi.index();
                    if self.alloc.slot(vi).held()
                        && self.in_zone(v, ch)
                        && self.note_origin[v] == NoteOrigin::Live
                        && !self.held_keys[v].is_empty()
                    {
                        self.held_keys[v] = HeldKeys::EMPTY;
                        if self.pedal_down(self.master[v]) {
                            self.sustained[v] = true;
                        } else {
                            self.let_go(vi);
                        }
                    }
                }
            }
            // The hold's mark (ADR 0366): nothing to a Part.
            ChannelMode::Program => {}
            ChannelMode::SoundOff => {
                crate::played::clear_channel(ch.get());
                for vi in VoiceIdx::ALL {
                    let v = vi.index();
                    if !self.alloc.slot(vi).is_free() && self.in_zone(v, ch) {
                        self.sound_off(vi);
                    }
                }
            }
        }
    }

    /// A Part's new Sound (its `loads` moved, private #14): its held voices fade
    /// (`part_sound::fade_replaced_in`, bank 2's), and the bus's bill rises
    /// to its settings (`before_notes_in`). Called before a block's notes,
    /// as `open_block` before its render, so a note after the load plays
    /// the new Sound.
    pub(super) fn before_notes(&mut self, shared: &AudioShared) {
        let _ = Self::part_door(|d| d.before_notes(self, shared));
    }

    /// The block's start (`AdmitDoor::open_block`). With the door closed
    /// the bus's effects don't run: its bill is their worst's.
    pub(super) fn open_block(&mut self, fx: &mut FxBus, shared: &AudioShared) {
        let billing = super::bus::Billing {
            smart: self.smart_load(shared),
            recost: Self::recost,
        };
        if Self::part_door(|d| d.open_block(self, fx, shared, billing)).is_none() {
            self.bus_cost = FxBus::COST;
            self.recost(shared);
        }
    }

    /// `f` on `AdmitDoor`'s entries for a Part's Sound (private #14, private #164):
    /// bank 2's through the door (`None` while it is closed), else the
    /// host's own table. A firmware built without bank 2 has none.
    #[inline(always)]
    pub(super) fn part_door<R>(f: impl FnOnce(&AdmitDoor) -> R) -> Option<R> {
        #[cfg(feature = "bank2")]
        {
            crate::bank2::DOOR_CELL.with(|d| f(&d.admit))
        }
        #[cfg(all(not(feature = "bank2"), not(target_os = "none")))]
        {
            Some(f(&Self::ADMIT))
        }
        #[cfg(all(not(feature = "bank2"), target_os = "none"))]
        {
            let _ = f;
            None
        }
    }

    /// Voice `v` fades out now, whatever holds it (CC 120's; a new Sound's
    /// in bank 2, `part_sound`, inlined there).
    pub(super) fn sound_off(&mut self, v: VoiceIdx) {
        let i = v.index();
        self.held_keys[i] = HeldKeys::EMPTY;
        self.sustained[i] = false;
        self.resnap_to[i] = None;
        self.alloc.kill(v);
        self.shed(v);
    }

    /// Whether `part`'s Sound is TAPE.
    #[cfg(feature = "bank2-gate")]
    fn part_is_tape(shared: &AudioShared, part: PartId) -> bool {
        shared.parts[part.index()].params.engine() == EngineType::Tape
    }

    /// Whether voice `v` still plays a TAPE Part's Sound, or is booked to
    /// one (a TAPE note waiting on a fading voice).
    #[cfg(feature = "bank2-gate")]
    fn is_tape(&self, vi: VoiceIdx, shared: &AudioShared) -> bool {
        let v = vi.index();
        let slot = *self.alloc.slot(vi);
        !slot.is_free()
            && (self.sounding[v].is_some_and(|q| Self::part_is_tape(shared, q))
                || slot.part().is_some_and(|q| Self::part_is_tape(shared, q)))
    }

    /// CC 120 for TAPE's voices alone, on any channel: a bank-2 write is
    /// about to take TAPE's DSP away, so they fade now (not a release
    /// tail), and a key held down does not come back. The other Parts play.
    /// A TAPE sound fading under another Part's waiting note (a steal)
    /// only loses its DSP: the slot and the note stay, and start when it
    /// rests. Only a gate build's `bank2 erase` writes under an open door.
    #[cfg(feature = "bank2-gate")]
    pub fn sound_off_tape(&mut self, shared: &AudioShared) {
        for vi in VoiceIdx::ALL {
            let v = vi.index();
            if !self.is_tape(vi, shared) {
                continue;
            }
            let owner = self.alloc.slot(vi).part();
            if owner.is_some_and(|q| !Self::part_is_tape(shared, q)) && self.waiting[v].is_some() {
                let _ = self.voices[v].kill();
            } else {
                self.sound_off(vi);
            }
        }
    }

    /// A TAPE voice still sounds, fading too.
    #[cfg(feature = "bank2-gate")]
    pub fn tape_sounding(&self, shared: &AudioShared) -> bool {
        VoiceIdx::ALL.into_iter().any(|v| self.is_tape(v, shared))
    }

    /// Each Part's wheel reach in semitones, glided as a knob: a Part with
    /// no voice lands (nothing to zip).
    pub(super) fn ease_bend(&mut self, shared: &AudioShared, playing: [bool; MAX_PARTS]) {
        let k = match self.knob_pace {
            Pace::Glide(_) => Some(self.bend_k),
            Pace::Land => None,
        };
        for ((knobs, part), playing) in self.knobs.iter_mut().zip(&shared.parts).zip(playing) {
            let w = self.wheel[usize::from(part.mix.channel.get())];
            knobs.0.ease_bend(
                bend_unit(w) * f32::from(part.mix.bend),
                k.filter(|_| playing),
            );
            let e = self.expr[usize::from(part.mix.channel.get()) & 15];
            knobs
                .0
                .ease_expr(e.map(|x| f32::from(x) / 127.0), k.filter(|_| playing));
        }
    }

    /// ORBIT's key and chord, handed on each block by its runner: live
    /// keys snap to it (`None`: ORBIT stopped, nothing snaps).
    pub fn set_harmony(&mut self, h: Option<Harmony>) {
        self.harmony = h;
    }

    /// ORBIT's tempo this block (`OrbitRunner::tempo`): what the reverb's
    /// synced times follow.
    pub fn set_tempo(&mut self, t: Tempo) {
        self.tempo = t;
    }

    /// The tempo the reverb follows.
    pub fn tempo(&self) -> Tempo {
        self.tempo
    }

    /// Any harmony change (spec § 5.2): each held live voice on a HELD
    /// RE-SNAP Part glides to its key snapped to the harmony now, from the
    /// key, never from where it was. At most one
    /// retune a voice; a SYMP voice whose rings' growth doesn't fit the
    /// block's clear budget waits for the next block's.
    pub fn resnap(&mut self, shared: &AudioShared) {
        let Some(h) = self.harmony else {
            return;
        };
        for vi in VoiceIdx::ALL {
            let v = vi.index();
            let s = *self.alloc.slot(vi);
            let (Some(q), Some(now)) = (s.part(), s.note()) else {
                continue;
            };
            let part = &shared.parts[q.index()];
            if !s.held()
                || s.dying()
                || self.note_origin[v] != NoteOrigin::Live
                || part.mix.held != Held::Resnap
            {
                continue;
            }
            let to = part.live_note(self.keys[v], Some(h));
            if to != now {
                self.alloc.renote(vi, to);
                self.resnap_to[v] = Some(to);
            }
        }
        self.serve_resnaps();
    }

    /// The re-snaps the clear budget lets start: a SYMP voice's takes its
    /// rings' growth from it, unless a note waits on it first; any other
    /// writes nothing it bills. A voice let go meanwhile has none.
    pub(super) fn serve_resnaps(&mut self) {
        let glide = RESNAP_GLIDE_MS * self.sample_rate.get() / 1000;
        for vi in VoiceIdx::ALL {
            let v = vi.index();
            let Some(to) = self.resnap_to[v] else {
                continue;
            };
            if !self.alloc.slot(vi).held() {
                self.resnap_to[v] = None;
                continue;
            }
            if self.voices[v].kind() == SYMPATHETIC {
                let bytes = self.voices[v].retune_clear(&self.sym, to);
                if self.clear_backlog || bytes > self.clear_avail() {
                    continue;
                }
                self.clear_left -= bytes;
            }
            let keep =
                crate::tuning::keep_for(RESNAP_GLIDE_MS as f32 / 3_000.0, self.sample_rate.get());
            let Some(part) = self.sounding[v] else {
                continue;
            };
            let off = crate::tuning::offset(part.index(), to.get());
            self.tuned.glide(v, off, keep);
            self.voices[v].retune(
                to,
                glide,
                &mut EngineCtx {
                    sym: &mut self.sym,
                    streams: None,
                    src: &NO_SOURCES,
                    part,
                    tune: self.tune,
                },
            );
            self.resnap_to[v] = None;
        }
    }
}
