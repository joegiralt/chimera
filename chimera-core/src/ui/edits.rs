// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::addr::{BlockRef, ParamAddr};
use crate::dsp::algo::kinds::step_kind;
use crate::dsp::algo::params::step_alg;
use crate::dsp::drum::types::PadId;
use crate::project::{Line, PartId};

use super::UiState;
use super::block_def::BlockDef;
use super::block_def::slot_addr;
use super::blocks::UiBlocks;
#[cfg(any(test, feature = "test-support"))]
use super::fmt::FmtBuf;
use super::nav::{PartChain, Rung};
use super::page::PageKey;
#[cfg(any(test, feature = "test-support"))]
use super::perf::PerfStats;
#[cfg(any(test, feature = "test-support"))]
use super::renderer;
use super::settings::prompt;
use super::theme_settings::PadFollow;
use super::view::SlotCtx;
use super::{held, kit_groups, onset, part_page, part_voices, view};
#[cfg(any(test, feature = "test-support"))]
use crate::addr::Op;
#[cfg(any(test, feature = "test-support"))]
use crate::scope::SCOPE_LEN;

impl UiState {
    /// A CC or pushed turn lands on a kind or an algorithm the formant
    /// budget refuses: say so (an encoder turn shows it dimmed instead).
    #[inline(never)]
    fn formant_full(&mut self, at: PartId, a: ParamAddr, delta: i8, shift: bool) {
        let Some(cell) = held::applies(a, shift) else {
            return;
        };
        let p = &self.project.part(at).sound.params.algo;
        let refused = match cell {
            held::Cell::Wave(op) => {
                let d = if shift {
                    delta.signum() * i8::MAX
                } else {
                    delta
                };
                let from = p.kinds().get(op.index());
                step_kind(p.kinds(), p.linked(), op.index(), from, d).refused
            }
            held::Cell::Alg(side) => {
                let id = side.param();
                step_alg(p, id, p.side(id), delta).refused
            }
        };
        if refused {
            self.error(Line::new(prompt::FORMANT_FULL));
        }
    }

    /// An encoder turn on WAVE or ALG A/B (ADR 0151): onto a kind or an
    /// algorithm the budget refuses it lands dimmed with its reason, and
    /// nothing is written; onto one it allows, it is written. `false` for
    /// any other cell.
    pub(super) fn turn_choice(&mut self, at: PartId, a: ParamAddr, delta: i8, shift: bool) -> bool {
        // TUNING walks the card's files past MTS: the card work turns it
        // (`tuning::work_in`, ADR 0259); closed, the plain edit.
        #[cfg(feature = "tuning")]
        if a == view::TUNING && crate::bank2::ui_door(|_| ()).is_some() {
            let d = self.tuned.turn.map_or(0, |t| t.1);
            self.tuned.turn = Some((at, d.saturating_add(delta)));
            return true;
        }
        if a == held::MODEL || a == held::DIRECTION {
            return self.turn_model(at, a, delta, shift);
        }
        // DRUM's CHOKE (ADR 0280): bank 2's; closed, the plain edit.
        if a == held::CHOKE
            && let Some(s) = crate::bank2::groups(kit_groups::Ask::Turn(self, at, delta, shift))
        {
            return matches!(s, kit_groups::Said::Moved(true));
        }
        // MAX VOICES and RESERVE (ADR 0281): bank 2's; closed, the plain
        // edit.
        if let Some(cell) = held::VoiceCell::of(a)
            && let Some(t) = self.voices_act(at, cell, part_voices::Act::Turn { delta, shift })
        {
            return t != part_voices::Turned::Refused;
        }
        let Some(cell) = held::applies(a, shift) else {
            return false;
        };
        let p = &self.project.part(at).sound.params.algo;
        let held = self.held.filter(|&(h, c)| h == at && c.addr() == a);
        let (pick, refused) = match cell {
            held::Cell::Wave(op) => {
                let d = if shift {
                    delta.signum() * i8::MAX
                } else {
                    delta
                };
                let from = match held {
                    Some((_, held::Held::Sound(held::Pick::Wave(_, k)))) => k,
                    Some((_, held::Held::Sound(held::Pick::Alg(..) | held::Pick::Tape(_))))
                    | Some((_, held::Held::Choke(_) | held::Held::Voices(_)))
                    | None => p.kinds().get(op.index()),
                };
                let s = step_kind(p.kinds(), p.linked(), op.index(), from, d);
                (held::Pick::Wave(op, s.to), s.refused)
            }
            held::Cell::Alg(side) => {
                let from = match held {
                    Some((_, held::Held::Sound(held::Pick::Alg(_, x)))) => x,
                    Some((_, held::Held::Sound(held::Pick::Wave(..) | held::Pick::Tape(_))))
                    | Some((_, held::Held::Choke(_) | held::Held::Voices(_)))
                    | None => p.side(side.param()),
                };
                let s = step_alg(p, side.param(), from, delta);
                (held::Pick::Alg(side, s.to), s.refused)
            }
        };
        let h = held::Held::Sound(pick);
        if refused {
            self.held = Some((at, h));
        } else {
            self.held = None;
            self.edit_in(at, a, part_page::Edit::To(f32::from(h.code())));
        }
        true
    }

    /// A MODEL turn on a streamed source (ADR 0151's rule): onto a machine
    /// the source refuses (`needs_ram`) it lands dimmed with the reason,
    /// nothing written, so a key never plays into silence. `false` off a
    /// streamed source: the plain edit.
    fn turn_model(&mut self, at: PartId, a: ParamAddr, delta: i8, shift: bool) -> bool {
        if self.streams(at) == held::Source::InRam {
            return false;
        }
        let sound = &self.project.part(at).sound;
        let Some(now) =
            held::TapeTurn::of(a, crate::block::Block::get(&sound.params.tape, a.param))
        else {
            return false;
        };
        let from = match self.held {
            Some((h, held::Held::Sound(held::Pick::Tape(t)))) if h == at && t.addr() == a => t,
            Some((_, held::Held::Sound(_) | held::Held::Choke(_) | held::Held::Voices(_)))
            | None => now,
        };
        let to = from.step(delta, shift);
        let pick = held::Pick::Tape(to);
        if pick.why(sound, held::Source::Streamed).is_some() {
            self.held = Some((at, held::Held::Sound(pick)));
        } else {
            self.held = None;
            if to != now {
                self.edit_in(at, a, part_page::Edit::To(f32::from(to.code())));
            }
        }
        true
    }

    /// START or END turned on a held source (private #698 finding 6): in time,
    /// `onset::stepped`; with MIX, to the next onset the turn's way, or
    /// left where it is with none in RAM. `false` for any other cell.
    pub(super) fn turn_window(&mut self, at: PartId, a: ParamAddr, delta: i8, shift: bool) -> bool {
        use crate::dsp::tape_engine::TapeEngineParams as T;
        if a.block != BlockRef::TapeEngine || !matches!(a.param, T::START | T::END) {
            return false;
        }
        let view::SourceState::Held { rate, frames, .. } = self.ctx().src else {
            return false;
        };
        let sound = &self.project.part(at).sound;
        let now = crate::block::Block::get(&sound.params.tape, a.param);
        let to = if shift {
            let r = sound.source_ref();
            let held = r.and_then(|r| self.project.pool().held(r));
            let from = (now * frames as f32) as u32;
            held.and_then(|h| onset::onset(h, frames, from, delta > 0))
                .map_or(now, |f| f as f32 / frames.max(1) as f32)
        } else {
            onset::stepped(now, delta, rate.get(), frames)
        };
        if to != now {
            self.edit_in(at, a, part_page::Edit::To(to));
        }
        true
    }

    /// Where Part `at`'s source plays from: the turn's, a CC's and `ed
    /// set`'s one test, inlined into each (bank 2's `ed` keeps no call into
    /// bank 1).
    #[inline(always)]
    pub(crate) fn streams(&self, at: PartId) -> held::Source {
        let r = self.project.part(at).sound.source_ref();
        match r.is_some_and(|r| self.project.pool().streamed(r)) {
            true => held::Source::Streamed,
            false => held::Source::InRam,
        }
    }

    /// A turn or an edit on MAX VOICES or RESERVE, bank 2's
    /// (`part_voices`): `None` with the door closed. Out of line: bank 1's
    /// one stub for both.
    #[inline(never)]
    fn voices_act(
        &mut self,
        at: PartId,
        cell: held::VoiceCell,
        act: part_voices::Act,
    ) -> Option<part_voices::Turned> {
        let mut out = None;
        let job = part_voices::Job::Act {
            ui: self,
            at,
            cell,
            act,
            out: &mut out,
        };
        crate::bank2::voices(part_voices::Ask::Judge(job));
        out
    }

    /// Why a held MAX VOICES or RESERVE is refused, if it still is: bank
    /// 2's (`part_voices`), `None` closed. Out of line: bank 1's stub.
    #[inline(never)]
    fn voices_held(&self, at: PartId, hold: held::VoicesHold) -> Option<held::Reason> {
        let mut out = None;
        let job = part_voices::Job::Held {
            ui: self,
            at,
            hold,
            out: &mut out,
        };
        crate::bank2::voices(part_voices::Ask::Judge(job));
        out.and_then(Result::err).map(held::Reason::Voices)
    }

    /// The choice the focused cell shows dimmed and why, if any.
    pub fn held_choice(&self) -> Option<held::Shown> {
        let (at, h) = self.held?;
        let def = self.page_def();
        let on = slot_addr(def, self.focused_slot(), &self.ctx());
        (at == self.active_part && on == Some(h.addr()))
            .then(|| match h {
                held::Held::Choke(hold) => {
                    match crate::bank2::groups(kit_groups::Ask::Held(self, at, hold)) {
                        Some(kit_groups::Said::Refused(n)) => Some(held::Reason::Groups(n)),
                        _ => None,
                    }
                }
                held::Held::Sound(pick) => pick.why(&self.project.part(at).sound, self.streams(at)),
                held::Held::Voices(hold) => self.voices_held(at, hold),
            })
            .flatten()
            .map(|why| held::Shown { held: h, why })
    }

    /// Part `part`'s selected pad: what its pad cells edit.
    pub fn selected_pad(&self, part: PartId) -> PadId {
        self.project.selected_pad(part)
    }

    /// Selects `pad` on Part `part`. On the shown Part a new pad's cells
    /// start at its own values: nothing glides from the last pad's.
    pub fn select_pad(&mut self, part: PartId, pad: PadId) {
        if self.project.selected_pad(part) == pad {
            return;
        }
        self.project.select_pad(part, pad);
        if part == self.active_part {
            // A held CHOKE was the last pad's.
            self.held = None;
            self.snap_display();
        }
    }

    /// The display jumps to the page's values: nothing glides from the
    /// last pad's, route's or page's.
    #[inline(never)]
    pub(super) fn snap_display(&mut self) {
        let values = self.display_values();
        self.renderer.snap_to_current(values);
    }

    /// The selected pad's route the route cells edit.
    pub fn selected_route(&self) -> crate::dsp::drum::sound::RouteId {
        self.sel_route
    }

    /// Selects route `r`: its cells start at its own values, as a new
    /// pad's do.
    pub fn select_route(&mut self, r: crate::dsp::drum::sound::RouteId) {
        if self.sel_route == r {
            return;
        }
        self.sel_route = r;
        self.snap_display();
    }

    /// A live hit on Part `part`'s `pad`: it lights, and on the shown Part
    /// it is selected as PAD FOLLOW says (ADR 0268).
    pub fn pad_struck(&mut self, part: PartId, pad: PadId) {
        self.project.light_pad(part, pad);
        let follows = match self.theme.pad_follow {
            PadFollow::Off => false,
            PadFollow::Idle => !self.project.pad_follow_hold(part).holds(),
            PadFollow::Always => true,
        };
        if part == self.active_part && follows {
            self.select_pad(part, pad);
        }
    }

    /// An edit on a DRUM Part's own pages, an encoder turn or a pad step,
    /// holds PAD FOLLOW IDLE's pad on that Part (ADR 0268).
    pub(super) fn pad_edited(&mut self) {
        if let Rung::Pages(p, _) = self.loc.rung()
            && self.chain_of(p) == PartChain::Drum
        {
            self.project.pad_edited(p);
        }
    }

    /// Every Part's live hits since the last pass and sounding pads, from
    /// the audio's view: each lights, the last struck last.
    pub fn take_hits(&mut self, kits: &mut crate::dsp::drum::view::KitWriter) {
        for p in PartId::ALL {
            self.project.sound_pads(p, kits.sounding(p));
            if let Some(s) = kits.take_hit(p) {
                for pad in s.pads().iter().filter(|&pad| pad != s.last()) {
                    self.project.light_pad(p, pad);
                }
                self.pad_struck(p, s.last());
            }
        }
    }

    /// The slots' context, as the pages read it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn slot_ctx_for_test(&self) -> SlotCtx {
        self.ctx()
    }

    /// Select operator `op`, as the OP page's selector does.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn select_op_for_test(&mut self, op: Op) {
        self.sel_op = op;
    }

    /// Slot `slot`'s text as the page draws it: the box's own words.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn cell_text_for_test(&self, slot: usize) -> FmtBuf {
        let scope = [0.0; SCOPE_LEN];
        let perf = PerfStats::zero();
        let f = self.frame(&perf, None, &scope);
        renderer::value_text(&f, slot, self.display_values()[slot])
    }

    /// The encoder's edit path (spec § 6): `a` on Part `part` turned
    /// `delta`, or snapped, with the formant budget's refusal said on the
    /// active Part. A mapped CC's stepped target moves through it too.
    /// `true` when the value moved.
    pub fn edit_addr(&mut self, part: PartId, a: ParamAddr, delta: i8, snap: bool) -> bool {
        if part == self.active_part {
            self.formant_full(part, a, delta, snap);
        }
        let how = if snap {
            part_page::Edit::Snap(delta)
        } else {
            part_page::Edit::Nudge(delta)
        };
        self.edit_in(part, a, how)
    }

    /// `a` on Part `part` set to the stored value `v`, clamped and
    /// quantized, as a knob's turn lands (the console's `ed set`). `true`
    /// when the value moved.
    pub fn edit_to(&mut self, part: PartId, a: ParamAddr, v: f32) -> bool {
        self.edit_in(part, a, part_page::Edit::To(v))
    }

    /// After an edit of Part `at`, whose chain was `chain` and slots read
    /// `before` on page `def`: the page kept by id, the animators re-seeded
    /// and the page identity refreshed. The page it is now on.
    pub(super) fn after_edit(
        &mut self,
        at: PartId,
        chain: PartChain,
        before: SlotCtx,
        def: &'static BlockDef,
    ) -> &'static BlockDef {
        // An edit may change the Part's chain: keep the page by id.
        let def = if self.chain_of(at) == chain {
            def
        } else {
            let from = self.loc;
            self.loc = self.loc.rechained(at, chain, &self.cx());
            if self.loc != from {
                self.enter_page();
            }
            self.page_def()
        };
        // A KIND, TYPE or operator change re-seeds the page's animators: a lerp
        // between two parameters' values would draw a meaningless sweep.
        // A machine's cells on DECK stay the same params: its defaults
        // glide in.
        let now = self.ctx();
        if now
            != (SlotCtx {
                tape: now.tape,
                once: now.once,
                ..before
            })
        {
            self.snap_display();
        }
        // The operator selection is part of the page identity.
        self.page = PageKey::from_location(self.loc, def, self.sel_op);
        def
    }

    /// A pushed encoder's turn on `a` (ADR 0140): a tenth of a step, the
    /// formant budget's refusal said as a turn's.
    #[cfg(feature = "push-encoders")]
    pub(super) fn edit_fine(&mut self, part: PartId, a: ParamAddr, delta: i8) {
        self.formant_full(part, a, delta, false);
        self.edit_in(part, a, part_page::Edit::Fine(delta));
    }

    /// No pushes in this build: never called, a plain turn.
    #[cfg(not(feature = "push-encoders"))]
    pub(super) fn edit_fine(&mut self, part: PartId, a: ParamAddr, delta: i8) {
        self.edit_addr(part, a, delta, false);
    }

    /// `part_page::edit` on Part `part`'s blocks.
    pub(super) fn edit_in(&mut self, part: PartId, a: ParamAddr, how: part_page::Edit) -> bool {
        // DRUM's CHOKE (ADR 0280): bank 2's; closed, the plain edit.
        if a == held::CHOKE
            && let Some(s) = crate::bank2::groups(kit_groups::Ask::Edit(self, part, how))
        {
            return matches!(s, kit_groups::Said::Moved(true));
        }
        if let Some(cell) = held::VoiceCell::of(a)
            && let Some(t) = self.voices_act(part, cell, part_voices::Act::Edit(how))
        {
            return t.moved();
        }
        let params = &mut UiBlocks {
            project: &mut self.project,
            part,
            theme: &mut self.theme,
            midi: &mut self.midi,
            random: &mut self.random,
        };
        let moved = part_page::edit(params, a, how);
        // TARGET only says what the next turn rolls (ADR 0372).
        if moved && a.block == BlockRef::Random && a.param != crate::randomize::Randomize::TARGET {
            self.roll();
        }
        moved
    }

    /// RANDOMIZE's turn (ADR 0232): the active Part's Sound rolled, bank
    /// 2's (`randomize::kern`). An edit like any other: the knobs glide to
    /// it, the Part reads Edited and RELOAD FROM PROJ undoes it. Closed,
    /// nothing.
    fn roll(&mut self) {
        let (r, part) = (self.random, self.active_part);
        // The Part is written only once the door answers: closed, nothing
        // moves, not even the revision.
        let project = &mut self.project;
        if project.part(part).sound.engine() == crate::params::EngineType::Drum {
            // A DRUM Part rolls its pads, from the base kit (ADR 0372).
            let pad = project.selected_pad(part);
            let base = crate::randomize::KitBase::take(
                &mut self.kit_base,
                part,
                project.rev(),
                project.kit(part),
            );
            crate::bank2::ui_door(|d| d.roll_kit(project.kit_mut(part), base.kit(), pad, &r));
            base.rolled(project.rev());
            return;
        }
        crate::bank2::ui_door(|d| d.roll(project.edit_part(part).sound, &r));
    }
}
