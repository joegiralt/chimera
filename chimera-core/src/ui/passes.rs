// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_hal::{ALL_ENCODERS, Controls, Ms};

use crate::dsp::tape_engine::TapeMachine;
use crate::instrument::{LfoView, PartHeads};
use crate::project::PartSet;

#[cfg(feature = "push-encoders")]
use super::block_def::BlockDef;
use super::block_def::VizType;
#[cfg(feature = "push-encoders")]
use super::filter_panel::JackSlot;
#[cfg(any(test, feature = "test-support"))]
use super::hint;
#[cfg(feature = "push-encoders")]
use super::page::PageKey;
#[cfg(feature = "push-encoders")]
use super::part_page;
#[cfg(any(test, feature = "test-support"))]
use super::perf::PerfStats;
#[cfg(feature = "test-support")]
use super::pit_tuner;
#[cfg(any(test, feature = "test-support"))]
use super::renderer;
#[cfg(feature = "push-encoders")]
use super::reverb_panel;
#[cfg(feature = "push-encoders")]
use super::view::View;
use super::{SCRUB_FINGER, UiState};
use super::{jog, lfo_glyph, push, tape_strip, view};
#[cfg(feature = "push-encoders")]
use crate::addr::BlockRef;
#[cfg(feature = "test-support")]
use crate::project::PartId;
#[cfg(any(test, feature = "test-support"))]
use crate::scope::SCOPE_LEN;

impl UiState {
    /// The LFO page's playhead (ADR 0177): while one is up, the audio
    /// watches the active Part and the page reads its slot's newest voice;
    /// none on any other page.
    #[inline(never)]
    pub(super) fn lfo_pass(&mut self) {
        let at = self.active_part.index();
        let slot = match self.page_def().viz {
            VizType::Lfo(s) => Some(s),
            _ => None,
        };
        self.lfo_from.watch(slot.map(|_| at));
        self.lfo_head = slot.and_then(|s| {
            let a = self.lfo_from.read(s.index());
            let phase = a.phase.filter(|_| a.part == at)?;
            Some(lfo_glyph::Head::next(self.lfo_head, phase))
        });
    }

    /// The strip's overview, worked out on a strip page when the source
    /// it shows isn't the one held (the page opened on another Part, or
    /// SOURCE changed); never on START or END.
    pub(super) fn strip_pass(&mut self) {
        if self.page_def().viz != VizType::Strip {
            return;
        }
        let r = self.project.part(self.active_part).sound.source_ref();
        let v = r.and_then(|r| self.project.pool().source_view(r));
        let held = r.filter(|_| v.is_some());
        // Keyed on the ref: a source file is write-once and sealed, and its
        // ref's CRC is over its bytes, so other bytes are another ref.
        // Worked out only with the UI's table open (ADR 0175), so a bank 2
        // installed later fills it.
        if held != self.strip_of && crate::bank2::ui_door(|_| ()).is_some() {
            self.strip_of = held;
            self.overview = v.map_or(tape_strip::Overview::EMPTY, |v| {
                tape_strip::Overview::of(&v, 0.0, 1.0)
            });
        }
    }

    /// A card row loading: BUSY, and MENU cancels.
    pub fn source_loading(&self) -> bool {
        self.src.loading()
    }

    /// TAPE's SOURCE as the active Part's SRC reads it.
    pub fn source_state(&self) -> view::SourceState {
        self.ctx().src
    }

    /// The strip reads its heads from `from` (the goldens' own), not the
    /// audio's.
    pub fn hear_heads(&mut self, from: &'static PartHeads) {
        self.heads_from = from;
    }

    /// PIT's tuner takes `note` as `part`'s last, and the edited Part as
    /// `sounding`, never the audio's: for the goldens and tests.
    #[cfg(feature = "test-support")]
    pub fn hear_note(&mut self, part: PartId, note: Option<crate::MidiNote>, sounding: bool) {
        self.tuner.hear(part, note, sounding);
    }

    /// PIT's corner as last worked out: for the tests.
    #[cfg(feature = "test-support")]
    pub fn tuner(&self) -> &pit_tuner::Shown {
        &self.tuner.shown
    }

    /// The LFO page's playhead reads `from` (the goldens' own), not the
    /// audio's.
    pub fn hear_lfo(&mut self, from: &'static LfoView) {
        self.lfo_from = from;
    }

    /// The header's dots read `live` as the sounding Parts until the next
    /// `update`: for the goldens and tests.
    pub fn show_sounding(&mut self, live: PartSet) {
        self.live = live;
    }

    /// SCRUB's reel this pass: POSITION moves at the jog's speed, gliding
    /// to a stop through DRAG once the FINGER is let go. Bank 2's: closed,
    /// the reel stands.
    pub(super) fn jog_pass(&mut self, now_ms: Ms) -> bool {
        let t = *self.project.part(self.active_part).sound.params.tape();
        if t.machine != TapeMachine::Scrub {
            self.jog = jog::Jog::new();
            return false;
        }
        let jog = &mut self.jog;
        let mv = crate::bank2::ui_door(|d| d.jog(jog, now_ms, t.drag)).unwrap_or(0.0);
        if mv != 0.0 {
            if let Some(p) = self
                .project
                .edit_part(self.active_part)
                .sound
                .params
                .tape_mut()
            {
                p.position = crate::dsp::clampf(p.position + mv, 0.0, 1.0);
            }
            // The reel is the hand: a mapped POSITION's ramp stops (private #524).
            self.cc_hand(self.active_part, SCRUB_FINGER);
        }
        mv != 0.0
    }

    /// SYSTEM's PUSH ENCODERS, in a build that has them (ADR 0140).
    pub(super) fn push_on(&self) -> bool {
        cfg!(feature = "push-encoders") && self.midi.push()
    }

    /// SYSTEM's PUSH ENCODERS as last edited: the scan's read width. Read
    /// in place: a copy of `MidiSettings` out of `midi()` cost the main
    /// loop a stack slot and ~200 B of bank 1.
    #[inline(always)]
    pub fn push_encoders(&self) -> bool {
        self.midi.push()
    }

    /// Each encoder's push this frame (ADR 0140); with PUSH ENCODERS off,
    /// none, and any push held is forgotten, not let go.
    pub(super) fn step_pushes(
        &mut self,
        c: &impl Controls,
    ) -> [push::PushStep; chimera_hal::NUM_ENCODERS] {
        if !self.push_on() {
            self.pushes = Default::default();
            return Default::default();
        }
        core::array::from_fn(|i| {
            let e = ALL_ENCODERS[i];
            self.pushes[i].step(c.push(e), c.encoder_delta(e) != 0)
        })
    }

    /// A push tap on `slot` (ADR 0140): its value to the default, through
    /// the path MIX + turn's landmarks take. A cell with no value (empty,
    /// an action, a readout, a card row), a dimmed one, a jack, SCRUB's
    /// FINGER and the reverb's word choices take none.
    #[cfg(feature = "push-encoders")]
    pub(super) fn push_default(&mut self, def: &'static BlockDef, slot: usize) {
        let ctx = self.ctx();
        let v = view::view(def, slot, &ctx);
        if let View::Route { route, .. } = v {
            self.focus.touch(def.id, slot);
            self.edit_route(route, |_| 0);
            return;
        }
        let Some(a) = v.addr().or_else(|| match (v, self.page) {
            (View::Legacy { .. }, PageKey::Legacy(p)) => p.binding(slot),
            _ => None,
        }) else {
            return;
        };
        let at = self.active_part;
        let whole = a.block == BlockRef::Reverb
            && reverb_panel::whole_ticks(&self.project.perf().fx.reverb, a.param);
        let jack = a.block == BlockRef::Filter && JackSlot::of(a.param).is_some();
        let finger = a == SCRUB_FINGER && ctx.tape == TapeMachine::Scrub;
        if whole || jack || finger || view::is_dimmed(&v, &self.project.part(at).sound, &ctx) {
            return;
        }
        self.focus.touch(def.id, slot);
        // A fresh Sound's value under the Part's choices; the mix's, the
        // FX's and SETTINGS' cells, and a closed door, the spec's.
        let fresh = crate::bank2::feel::fresh(self, a);
        if let Some(d) = fresh.or_else(|| a.spec().map(|s| s.default)) {
            self.edit_in(at, a, part_page::Edit::To(d));
        }
    }

    /// The focused cell's band hint, as `render` draws it.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn focus_hint_for_test(&self) -> hint::Hint {
        let scope = [0.0; SCOPE_LEN];
        let perf = PerfStats::zero();
        renderer::Renderer::focus_hint(&self.frame(&perf, None, &scope))
    }

    /// The page's six values as stored, the display's glide aside.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn stored_values_for_test(&self) -> [f32; 6] {
        let ctx = self.ctx();
        super::page_values(
            self.page,
            self.page_def(),
            &self.read(self.active_part),
            &ctx,
        )
    }

    /// `cell` on the active Part as stored.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn stored_value_for_test(&self, cell: crate::addr::ParamAddr) -> Option<f32> {
        use crate::addr::BlockRead;
        let read = self.read(self.active_part);
        read.block(cell.block).map(|block| block.get(cell.param))
    }

    /// The focused cell's band label, as `render` draws it.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn focus_label_for_test(&self) -> crate::ui::fmt::FmtBuf {
        let scope = [0.0; SCOPE_LEN];
        let perf = PerfStats::zero();
        let f = self.frame(&perf, None, &scope);
        let v = view::view(f.def, f.focus, &f.ctx);
        renderer::band_label(&f, &v)
    }
}
