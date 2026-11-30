// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_hal::{ButtonId, ButtonState, Controls, EncoderId, PART_BUTTONS};

use crate::orbit::RingIdx;
use crate::project::PartId;

#[cfg(any(test, feature = "test-support"))]
use super::animation;
use super::hold;
use super::hold::Press;
#[cfg(any(test, feature = "test-support"))]
use super::nav::Location;
use super::nav::{NavKey, OrbitKey};
#[cfg(feature = "midi-map")]
use super::settings::Screen;
#[cfg(any(test, feature = "test-support"))]
use super::theme;
use super::{UiState, list_turn};
#[cfg(any(test, feature = "test-support"))]
use crate::dsp::lfo::Lfo;

impl UiState {
    /// The keys this frame, in order: MENU, B*n*, PLUS and MINUS, SEQ, EDIT,
    /// then encoder A on a list. With MIX down, PLUS and MINUS are MIX's
    /// own (prime, delete), never a move.
    pub(super) fn nav_keys(
        &self,
        c: &impl Controls,
        presses: hold::Presses,
    ) -> [Option<NavKey>; 12] {
        let pressed = |b| c.button_state(b) == ButtonState::Pressed;
        let down = |b| matches!(c.button_state(b), ButtonState::Pressed | ButtonState::Held);
        let mix = c.edges(ButtonId::Mix).down;
        let edit = down(ButtonId::Edit);
        let mut keys = [None; 12];
        let mut n = 0;
        let mut push = |k| {
            keys[n] = Some(k);
            n += 1;
        };
        if presses.menu() == Some(Press::Tap) {
            push(NavKey::MenuTap);
        }
        let mut edit_part = false;
        for (p, &b) in PartId::ALL.into_iter().zip(PART_BUTTONS.iter()) {
            if pressed(b) {
                edit_part |= edit;
                push(match (edit, mix) {
                    (true, _) => NavKey::EditPart(p),
                    (_, true) => NavKey::MixPart(p),
                    _ => NavKey::Part(p),
                });
            }
        }
        if !mix && pressed(ButtonId::Minus) {
            push(NavKey::Minus);
        }
        if !mix && pressed(ButtonId::Plus) {
            push(NavKey::Plus);
        }
        if presses.seq() == Some(Press::Tap) {
            push(NavKey::SeqTap);
        }
        if cfg!(feature = "midi-map") && mix && pressed(ButtonId::Seq) {
            push(NavKey::MixSeq);
        }
        #[cfg(feature = "orbit")]
        if presses.seq() == Some(Press::Hold) {
            push(NavKey::SeqHold);
        }
        if pressed(ButtonId::Edit) && !edit_part {
            push(NavKey::Edit);
        }
        #[cfg(feature = "midi-map")]
        let mapping = self.screen() == Some(Screen::MidiMap);
        #[cfg(not(feature = "midi-map"))]
        let mapping = false;
        // MIDI MAP's B to F edit the row under the bar.
        let a = list_turn(c, if mapping { &MAP_EDITS } else { &[] });
        let on_list = self.loc.settings().is_some_and(|s| s.at_leaf().is_none());
        if on_list && a != 0 {
            push(NavKey::Bar(a));
        }
        keys
    }

    /// ORBIT's keys this frame, in order: MENU, B1–B5, B6, MINUS, PLUS,
    /// SEQ, EDIT. MIX + B*n* is a mute on the press, its gate muted, so no
    /// ring tap or cross follows; B*n* alone is a ring on a tap, a cross
    /// on a hold.
    pub(super) fn orbit_keys(&self, c: &impl Controls, p: hold::Presses) -> [Option<OrbitKey>; 11] {
        let pressed = |b| c.button_state(b) == ButtonState::Pressed;
        let mix = c.edges(ButtonId::Mix).down;
        let mut keys = [None; 11];
        let mut n = 0;
        let mut push = |k| {
            keys[n] = Some(k);
            n += 1;
        };
        if p.menu() == Some(Press::Tap) {
            push(OrbitKey::MenuTap);
        }
        for ((r, &b), press) in RingIdx::ALL.into_iter().zip(&PART_BUTTONS).zip(p.ring()) {
            match (mix && pressed(b), press) {
                (true, _) => push(OrbitKey::Mute(r)),
                (_, Some(Press::Tap)) => push(OrbitKey::Ring(r)),
                (_, Some(Press::Hold)) => push(OrbitKey::Cross(r)),
                _ => {}
            }
        }
        if !mix && pressed(ButtonId::B6) {
            push(OrbitKey::PlayStop);
        }
        // MIX + PLUS and MIX + MINUS stay free, as on the ladder.
        if !mix && pressed(ButtonId::Minus) {
            push(OrbitKey::Minus);
        }
        if !mix && pressed(ButtonId::Plus) {
            push(OrbitKey::Plus);
        }
        if p.seq() == Some(Press::Tap) {
            push(OrbitKey::SeqTap);
        }
        if pressed(ButtonId::Edit) {
            push(OrbitKey::Edit);
        }
        keys
    }

    /// One frame's gates and ORBIT keys, as `handle_input` reads them.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn orbit_frame_for_test(&mut self, c: &impl Controls) -> [Option<OrbitKey>; 11] {
        let key = hold::SeqKey::of(c.edges(ButtonId::Seq), c.edges(ButtonId::Mix));
        let seq = hold::SeqHold::of(key, hold::SeqTurn::Untouched);
        let p = self.gates.step(c, seq);
        self.orbit_keys(c, p)
    }

    /// Go straight to `to`, as a key would.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn go_for_test(&mut self, to: Location) {
        self.go(to)
    }

    /// The display's own motion put at rest (chimera-screen's stills,
    /// private #1035): the display LFOs back at their start and the map's scroll on
    /// its page's row, so the next frame depends on the Sound, the page
    /// and the focus alone, never on the frames drawn before it. The
    /// values' animators are already snapped by the page's entry.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn still_for_test(&mut self) {
        self.display_lfos = [Lfo::new(); 3];
        // `update`'s own target for the map's scroll.
        let sub = self.loc.page(&self.cx()).map_or(0, |(_, at)| at.sub());
        let bottom = theme::BRANCH_START_Y + (sub as i32 + 1) * theme::BRANCH_LINE_HEIGHT;
        let over = bottom - chimera_hal::SCREEN_HEIGHT as i32;
        let rows = if over > 0 {
            over as f32 / theme::BRANCH_LINE_HEIGHT as f32
        } else {
            0.0
        };
        self.renderer.branch_scroll.snap(rows);
    }

    /// The animation clock at `frame`: what the next render's animated
    /// glyphs (the braid, the rings, the cube, the tail) read, whatever
    /// ran before (chimera-screen's `frame`).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn frame_for_test(&mut self, frame: u32) {
        self.clock = animation::UiClock::at(frame);
    }

    /// Slot `slot` of the page shown in the focus band, as its last turn
    /// leaves it, its value untouched (chimera-screen's `focus`).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn focus_for_test(&mut self, slot: usize) {
        self.focus.touch(self.page_def().id, slot);
    }
}

/// MIDI MAP's value encoders: CONTROL, MIN, MAX, INPUT, ECHO.
#[cfg(feature = "midi-map")]
pub(super) const MAP_EDITS: [EncoderId; 5] = [
    EncoderId::B,
    EncoderId::C,
    EncoderId::D,
    EncoderId::E,
    EncoderId::F,
];
#[cfg(not(feature = "midi-map"))]
pub(super) const MAP_EDITS: [EncoderId; 0] = [];
