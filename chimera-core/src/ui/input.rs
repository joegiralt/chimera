// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_hal::{
    ALL_BUTTONS, ALL_ENCODERS, ButtonId, ButtonState, Controls, Edges, EncoderId, Ms, PART_BUTTONS,
    Turn,
};

use crate::addr::BlockRef;
use crate::dsp::drum::types::PadId;
use crate::dsp::tape_engine::TapeMachine;

use super::block_def::SlotBinding;
use super::blocks::UiBlocks;
use super::filter_panel::{JackSlot, RouteView};
use super::hold::Press;
use super::library::BrowserTab as Tab;
use super::nav::{Location, NavKey, Step};
use super::page::{PageKey, PageLayout};
use super::prime::prime_target;
use super::settings::job::Job;
use super::settings::part::SAVE_ROWS;
use super::settings::{Screen, screen_path};
use super::view::View;
use super::{PrimeStatus, SCRUB_FINGER, UiState};
use super::{
    browser, filter_panel, held, learn, library, mod_grid, reverb_panel, saver, turns, view,
};
#[cfg(feature = "orbit")]
use crate::orbit::scene::SceneIdx;

impl UiState {
    /// Process one frame of input: navigation + encoder deltas, then
    /// ORBIT's commands flushed for the frame's publish.
    pub fn handle_input(&mut self, controls: &impl Controls) {
        let woke =
            self.idle.touch(any_turn(controls), any_down(controls)) == saver::Wake::FirstDetent;
        // The waking detent is the first moved encoder's, found once.
        let drop = woke
            .then(|| {
                ALL_ENCODERS
                    .into_iter()
                    .find(|&e| controls.encoder_delta(e) != 0)
            })
            .flatten();
        // One wrapper always, so the input path is compiled once.
        self.handle_frame(&Frame(controls, drop));
    }

    fn handle_frame(&mut self, controls: &impl Controls) {
        self.mix_held = controls.edges(ButtonId::Mix).down;
        let rev = self.project.rev();
        let model = |ui: &Self| {
            let t = ui.project.part(ui.active_part).sound.params.tape();
            (t.machine(), t.direction)
        };
        let was = model(self);
        self.order_pages();
        self.input(controls);
        self.order_pages();
        let jog = self.jog_pass(controls.now_ms());
        // Knob moves the hand may have made: a turn or the reel, each one,
        // and a new MODEL's defaults. Only CCs spend what is left.
        if cfg!(feature = "midi-map") {
            let turns = ALL_ENCODERS
                .iter()
                .filter(|&&e| controls.encoder_delta(e) != 0);
            let now = model(self);
            // At most a MODEL turn's writes (`walk::tape_writes_in`).
            let t = self.project.part(self.active_part).sound.params.tape();
            let defaults = if now != was {
                let turn = held::TapeTurn::Model(now.0);
                crate::bank2::ui_door(|u| u.tape_writes(turn, t)).unwrap_or(0)
            } else {
                0
            };
            self.cc.hand(turns.count() as u8 + u8::from(jog) + defaults);
        }
        // A save or clear moves the browser's hints, costs and meter.
        self.browser_dirty |= self.loc.browse().is_some() && self.project.rev() != rev;
        self.flush_orbit();
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one arm per control and page: the input table; splitting it is chimera#30"
    )]
    fn input(&mut self, controls: &impl Controls) {
        let pushes = self.step_pushes(controls);
        // Any encoder turn or button press retires the last prime-status
        // message (private issue #21; no timer). The MIX+Plus branch below re-sets
        // it when this same frame is itself a prime attempt.
        if any_input(controls) {
            self.prime_status = None;
            if ALL_BUTTONS
                .iter()
                .any(|&b| controls.button_state(b) == ButtonState::Pressed)
            {
                self.held = None;
            }
            self.toast.dismiss();
            self.browser_dirty |= self.refusal.take().is_some();
            self.src.input();
        }
        self.refresh_status();

        // The frame's turns and SEQ's state, once (ADR 0279): bank 2's
        // curves and fine steps; closed, a parameter's and SEQ untouched.
        let feel = crate::bank2::feel::frame(self, controls)
            .unwrap_or_else(|| turns::FrameTurns::closed(controls));
        let presses = self.gates.step(controls, feel.seq);
        // A card row or a library load takes every key, so nothing else
        // starts on the card: MENU cancels it, and the keys that load or
        // save (EDIT, MIX + EDIT, MIX + PLUS) are refused aloud.
        let row = self.src.loading();
        if row || self.lib.busy() {
            let pressed = |key| controls.edges(key).pressed_at.is_some();
            if presses.menu().is_some() {
                if row {
                    self.src.cancel();
                } else {
                    self.cancel_library();
                }
            } else if pressed(ButtonId::Edit)
                || pressed(ButtonId::Plus) && controls.edges(ButtonId::Mix).down
            {
                self.card_busy();
            }
            return;
        }
        if let Some(m) = self.modal.take() {
            if !part_key(controls) {
                self.modal_input(m, controls, &presses);
                return;
            }
            // Dropped: a pending replace with it.
            self.dropped();
        }
        // MENU held while pointing cancels, as tapped (ADR 0288): no save.
        #[cfg(feature = "midi-map")]
        if presses.menu() == Some(Press::Hold)
            && matches!(self.learn, learn::Learn::Pointing(_))
            && self.point(learn::PointAct::MenuHeld) == learn::Took::Frame
        {
            return;
        }
        if presses.menu() == Some(Press::Hold) {
            // A key like any other: it cancels learn (spec § 4).
            self.learn = learn::Learn::Off;
            self.quick_save();
        }
        if self.loc.orbit().is_some() {
            return self.orbit_input(controls, presses);
        }
        let keys = self.nav_keys(controls, presses);
        for k in keys.into_iter().flatten() {
            if self.job.is_some() || self.modal.is_some() {
                break;
            }
            // Pointing judges the key first (ADR 0288): EDIT binding or
            // MENU cancelling takes the frame, so MIDI MAP's keys never
            // read the bind's EDIT again; the rest walk.
            #[cfg(feature = "midi-map")]
            if matches!(self.learn, learn::Learn::Pointing(_)) {
                if self.point(learn::PointAct::Nav(k)) == learn::Took::Frame {
                    return;
                }
            } else if k == NavKey::MixSeq {
                // MIX + SEQ arms or cancels learn; any other nav key
                // cancels it.
                self.toggle_learn();
                continue;
            } else {
                self.learn = learn::Learn::Off;
            }
            #[cfg(not(feature = "midi-map"))]
            {
                self.learn = learn::Learn::Off;
            }
            if let (Some((p, b)), NavKey::Edit) = (self.loc.browse(), k) {
                // MIX + EDIT saves to the source the tab shows; FACTORY
                // is read-only.
                match (self.lib.tab, controls.edges(ButtonId::Mix).down) {
                    (Tab::Project, true) => self.save_part(p),
                    (Tab::Project, false) => self.load_sound(p, b),
                    (Tab::Library, true) => self.name_for_library(p, Some(b)),
                    (Tab::Library | Tab::Factory, false) => self.library_edit(p, b),
                    (Tab::Factory, true) => {}
                }
                continue;
            }
            let cx = self.cx();
            let at = self.loc.settings();
            match self.loc.step(k, &cx, &mut self.recall) {
                Step::Go(to) => {
                    // EDIT+Part and a Part page's EDIT open PROJECT, on the
                    // Part's row; MENU and back keeps the tab.
                    if matches!(k, NavKey::EditPart(_) | NavKey::Edit) && to.browse().is_some() {
                        self.lib.tab = Tab::Project;
                    }
                    self.go(to)
                }
                Step::Act(a) => self.run_act(a, at),
                Step::Screen(s @ (Screen::LoadProject | Screen::ManageProjects)) => {
                    self.queue(Job::List(s))
                }
                #[cfg(feature = "midi-map")]
                Step::Screen(Screen::MidiMap) => {
                    self.go(Location::settings_at(screen_path(Screen::MidiMap), 0))
                }
                Step::Screen(Screen::SaveToProj) => {
                    self.go(Location::settings_at(screen_path(Screen::SaveToProj), 0))
                }
                // On the playing scene's row, as SCN's SAVE starts.
                #[cfg(feature = "orbit")]
                Step::Screen(Screen::SceneSaveTo) => {
                    let row = self.project.orbit().current().get();
                    self.go(Location::settings_at(screen_path(Screen::SceneSaveTo), row))
                }
                Step::Run => match (self.screen(), at) {
                    (Some(Screen::LoadProject), Some(s)) => self.run_load(s.row()),
                    (Some(Screen::ManageProjects), Some(s)) => self.run_manage(s),
                    (Some(Screen::SaveToProj), Some(s)) => {
                        if let Some(&c) = SAVE_ROWS.get(s.row() as usize) {
                            self.run_part_cmd(c);
                        }
                    }
                    #[cfg(feature = "orbit")]
                    (Some(Screen::SceneSaveTo), Some(s)) => {
                        if let Some(&n) = SceneIdx::ALL.get(s.row() as usize) {
                            self.save_scene_in(n);
                        }
                    }
                    // Row 0's EDIT: the Part's rows into a controller map;
                    // MIX + EDIT renames it.
                    #[cfg(feature = "midi-map")]
                    (Some(Screen::MidiMap), Some(s)) if s.row() == 0 && self.map_rows() > 0 => {
                        self.name_controller(controls.edges(ButtonId::Mix).down)
                    }
                    _ => {}
                },
                // ORBIT's acts come from `orbit_keys` only.
                Step::Orbit(_) | Step::Stay => {}
            }
        }

        if let Some((p, b)) = self.loc.browse() {
            let mix = controls.edges(ButtonId::Mix).down;
            let project = self.lib.tab == Tab::Project;
            if project && mix && controls.button_state(ButtonId::Minus) == ButtonState::Pressed {
                self.ask_clear_slot(b);
            }
            if self.modal.is_some() {
                return;
            }
            // B turns between the tabs.
            let tab = self.lib.tab.turned(list_turn(controls, &NOT_B));
            if tab != self.lib.tab {
                self.browser_dirty = true;
                self.lib.entered();
            }
            self.lib.tab = tab;
            let moved = match tab {
                Tab::Project => browser::input(controls, b),
                Tab::Library | Tab::Factory => {
                    browser::input_library(controls, b, library::rows(self.lib.page()))
                }
            };
            if moved != b {
                self.loc = Location::sound_at(p, moved);
                self.browser_dirty = true;
            }
            return;
        }
        #[cfg(feature = "midi-map")]
        if self.screen() == Some(Screen::MidiMap) {
            return self.map_input(controls);
        }
        if self.loc.page(&self.cx()).is_none() {
            return;
        }
        if self.learn_turns(controls) {
            return;
        }

        // Pointing edits nothing: MOD MATRIX's cursor under it is no pad
        // edit (ADR 0288).
        if any_turn(controls) && !matches!(self.learn, learn::Learn::Pointing(_)) {
            self.pad_edited();
        }

        // Encoder deltas -> parameter changes
        let shift = matches!(
            controls.button_state(ButtonId::Mix),
            ButtonState::Pressed | ButtonState::Held
        );

        let def = self.page_def();
        if def.layout == PageLayout::Matrix {
            for (i, &enc) in ALL_ENCODERS.iter().enumerate() {
                let delta = controls.encoder_delta(enc);
                if delta != 0 {
                    self.focus.touch(def.id, i);
                    match i {
                        0 => self.matrix_state.move_row(delta),
                        1 => self.matrix_state.move_col(delta),
                        3 => self.matrix_state.scroll_h(delta),
                        // Pointing edits no amount (ADR 0288).
                        4 if !matches!(self.learn, learn::Learn::Pointing(_)) => {
                            self.matrix_state.adjust_amount(delta);
                            self.sync_mod_state(self.active_part);
                        }
                        _ => {}
                    }
                }
            }
            // MIX + Minus deletes the route under the cursor (spec § 2).
            if shift
                && controls.button_state(ButtonId::Minus) == ButtonState::Pressed
                && !matches!(self.learn, learn::Learn::Pointing(_))
            {
                self.matrix_state.delete_selected();
                self.sync_mod_state(self.active_part);
            }
        } else {
            let at = self.active_part;
            let before = self.ctx();
            let chain = self.chain_of(at);
            for (i, &e) in feel.enc.iter().enumerate() {
                // Pushed, a turn is fine: a tick a frame, no acceleration,
                // and a tenth of a continuous param's step. SEQ held, the
                // same a detent (ADR 0279). MIX wins.
                let pushed = cfg!(feature = "push-encoders") && pushes[i].fine && !shift;
                let (delta, fine) = match e {
                    turns::EncTurn::Still => continue,
                    turns::EncTurn::Plain(t) if pushed => (t.get().signum(), true),
                    turns::EncTurn::Plain(t) => (t.get(), false),
                    turns::EncTurn::Fine(t) => (t.get(), true),
                };
                let v = view::view(def, i, &self.ctx());
                // An empty slot edits nothing, so it does not take the focus.
                if v != View::Empty {
                    self.focus.touch(def.id, i);
                }
                // A turn elsewhere ends the held choice.
                if self.held.is_some_and(|(_, h)| v.addr() != Some(h.addr())) {
                    self.held = None;
                }
                if let View::Route { route, .. } = v {
                    self.edit_route(route, |a| match route {
                        // A detent a step: OFF, HALF, FULL.
                        RouteView::Keybd => (0..delta.unsigned_abs())
                            .fold(a, |a, _| filter_panel::keybd_step(a, delta.signum())),
                        _ if shift => snap_amount(a, delta),
                        _ => (a as i16 + delta as i16).clamp(-127, 127) as i8,
                    });
                    continue;
                }
                if let View::Source(_) = v {
                    self.turn_source(at, delta);
                    continue;
                }
                // A jack moves its cable, never only its param (spec § 2).
                if let Some(slot) = v
                    .addr()
                    .filter(|a| a.block == BlockRef::Filter)
                    .and_then(|a| JackSlot::of(a.param))
                {
                    let sound = self.project.edit_part(at).sound;
                    let step = filter_panel::step_jack(sound, slot, delta);
                    if step.moved {
                        self.matrix_state.load_amounts(&sound.mod_state);
                        self.matrix_state.load_taps(&sound.params.taps);
                    }
                    if step.skipped_in_use {
                        self.prime_status = Some(PrimeStatus::SourceInUse);
                    }
                    continue;
                }
                if view::is_dimmed(&v, &self.project.part(at).sound, &self.ctx()) {
                    continue; // dimmed: the encoder is ignored
                }
                // SCRUB's FINGER turns the reel: `jog_pass` moves POSITION.
                if !shift && v.addr() == Some(SCRUB_FINGER) && self.ctx().tape == TapeMachine::Scrub
                {
                    self.jog.turn(delta, controls.now_ms());
                    self.cc_hand(at, SCRUB_FINGER);
                    continue;
                }
                // The reverb turns by its TYPE's panel, and TYPE keeps the
                // knobs it leaves (reverb TYPEs spec § Pages); the return's
                // SMART EQ role (ADR 0296) is no panel's, a plain choice.
                if let Some(a) = v.addr()
                    && a.block == BlockRef::Reverb
                    && a.param != crate::dsp::reverb::ReverbParams::ROLE
                    && (!shift
                        || reverb_panel::whole_ticks(&self.project.perf().fx.reverb, a.param))
                {
                    let (tempo, _) = crate::meter::rev_clock();
                    let rev = &mut self.project.edit_part(at).fx.reverb;
                    *rev = reverb_panel::turn(rev, a.param, delta, &mut self.rev_knobs, tempo);
                    self.cc_hand(at, a);
                    continue;
                }
                if let PageKey::Legacy(p) = self.page {
                    let params = &mut UiBlocks {
                        project: &mut self.project,
                        part: at,
                        theme: &mut self.theme,
                        midi: &mut self.midi,
                        random: &mut self.random,
                    };
                    if shift {
                        p.snap_encoder(i, delta, params);
                    } else if fine {
                        p.fine_encoder(i, delta, params);
                    } else {
                        p.apply_encoder(i, delta, params);
                    }
                    if let Some(a) = p.binding(i) {
                        self.cc_hand(at, a);
                    }
                    continue;
                }
                if !shift
                    && def
                        .params
                        .get(i)
                        .is_some_and(|s| s.binding == SlotBinding::SelectOp)
                {
                    self.sel_op = self.sel_op.nudged(delta);
                } else if v == View::SelectPad {
                    // A turn stops at pad 1 and 12.
                    let n = self.project.selected_pad(at).index() as i32 + i32::from(delta);
                    let last = PadId::ALL.len() as i32 - 1;
                    self.select_pad(at, PadId::ALL[n.clamp(0, last) as usize]);
                } else if v == View::SelectRoute {
                    // A turn stops at route 1 and 4.
                    use crate::dsp::drum::sound::RouteId;
                    let n = self.sel_route.index() as i32 + i32::from(delta);
                    let last = RouteId::ALL.len() as i32 - 1;
                    self.select_route(RouteId::ALL[n.clamp(0, last) as usize]);
                } else if v == View::SelectTone {
                    // A turn stops at A and D.
                    self.select_tone(self.sel_tone.nudged(delta));
                } else if let Some(a) = v.addr() {
                    // A fine turn changes the step, never the guards.
                    if self.turn_window(at, a, delta, shift)
                        || self.turn_choice(at, a, delta, shift)
                    {
                    } else if fine {
                        self.edit_fine(at, a, delta);
                    } else {
                        self.edit_addr(at, a, delta, shift);
                    }
                    self.cc_hand(at, a);
                }
            }
            #[cfg(feature = "push-encoders")]
            for (i, p) in pushes.iter().enumerate() {
                if p.tap {
                    self.push_default(def, i);
                }
            }
            let def = self.after_edit(at, chain, before, def);

            // MIX + MINUS / PLUS on a pad's page steps the pad, wrapping.
            let step = |b| controls.button_state(b) == ButtonState::Pressed;
            if shift && view::edits_pad(def, self.focus.get(def.id), &self.ctx()) {
                let at = self.active_part;
                let pad = self.project.selected_pad(at);
                if step(ButtonId::Plus) {
                    self.select_pad(at, pad.next());
                    self.pad_edited();
                } else if step(ButtonId::Minus) {
                    self.select_pad(at, pad.prev());
                    self.pad_edited();
                }
            // MIX + MINUS / PLUS on a tone's page steps the tone, wrapping.
            } else if shift && def.edits_tone() {
                if step(ButtonId::Plus) {
                    self.select_tone(self.sel_tone.next());
                } else if step(ButtonId::Minus) {
                    self.select_tone(self.sel_tone.prev());
                }
            // MIX + Plus/Minus: prime/un-prime parameter for modulation
            } else if shift {
                let at = self.active_part;
                let plus = controls.button_state(ButtonId::Plus) == ButtonState::Pressed;
                let on_source = matches!(
                    view::view(def, self.focused_slot(), &self.ctx()),
                    View::Source(_)
                );
                // MIX + PLUS on a card row loads it (spec § 3).
                if plus && on_source {
                    self.load_source(at);
                } else if plus {
                    // Unbound slots prime nothing; non-modulatable params are
                    // refused. Report the outcome in the focus band (private #21):
                    // an already-primed address is a silent `Ok` from
                    // `add`, so it must be checked for before calling it.
                    // A dimmed slot that primes itself is refused; one that
                    // primes elsewhere (AMP's VEL: the VCA) still primes.
                    let v = view::view(def, self.focused_slot(), &self.ctx());
                    let sound = &self.project.part(at).sound;
                    if let Some(a) = v.addr()
                        && prime_target(a) == a
                        && view::is_dimmed(&v, sound, &self.ctx())
                    {
                        self.prime_status = Some(PrimeStatus::NotModulatable);
                    } else if let Some(addr) = self.current_param_addr() {
                        let label = mod_grid::dest_label(addr);
                        let sound = self.project.edit_part(at).sound;
                        self.prime_status = Some(if sound.dest_registry.is_primed(addr) {
                            PrimeStatus::AlreadyRouted
                        } else {
                            match sound.dest_registry.add(addr, label) {
                                Ok(()) => PrimeStatus::Added,
                                Err(e) => e.into(),
                            }
                        });
                        self.matrix_state
                            .rebuild_dests_from_registry(&sound.dest_registry);
                        // Amounts follow their destination's ParamAddr, not the
                        // column: reload from the still-committed ModState so a
                        // stale column (e.g. left over from a Part switch) can't
                        // leak into the new route (private issue #11).
                        self.matrix_state.load_amounts(&sound.mod_state);
                        self.sync_mod_state(at);
                    }
                }
                let focused = view::view(def, self.focused_slot(), &self.ctx());
                if controls.button_state(ButtonId::Minus) == ButtonState::Pressed
                    && let View::Route { route, .. } = focused
                {
                    self.delete_route(route);
                } else if controls.button_state(ButtonId::Minus) == ButtonState::Pressed
                    && let Some(addr) = self.current_param_addr()
                {
                    let sound = self.project.edit_part(at).sound;
                    sound.dest_registry.remove(addr);
                    self.matrix_state
                        .rebuild_dests_from_registry(&sound.dest_registry);
                    // Re-key amounts to the (possibly shifted) destination
                    // columns by ParamAddr rather than position, so surviving
                    // routes keep their own amount, not their old column's
                    // (private issue #11).
                    self.matrix_state.load_amounts(&sound.mod_state);
                    self.sync_mod_state(at);
                }
            }
        }
    }
}

/// MIX + turn on a route knob: the next of −127, 0, +127 that way.
pub(super) fn snap_amount(a: i8, delta: i8) -> i8 {
    match (delta > 0, a) {
        (true, a) if a < 0 => 0,
        (true, _) => 127,
        (false, a) if a > 0 => 0,
        (false, _) => -127,
    }
}

/// B*n* or MIX+B*n*: the keys a prompt or NAMING lets through, after
/// dropping itself. EDIT+B*n* is theirs.
pub(super) fn part_key(c: &impl Controls) -> bool {
    let down = |b| matches!(c.button_state(b), ButtonState::Pressed | ButtonState::Held);
    !down(ButtonId::Edit)
        && PART_BUTTONS
            .iter()
            .any(|&b| c.button_state(b) == ButtonState::Pressed)
}

/// A list's bar move this frame: the biggest turn among the encoders not
/// in `taken` (the first on a tie), so two brushed together move it once.
/// A list's rows take the gentler acceleration (ADR 0279).
pub(crate) fn list_turn(c: &impl Controls, taken: &[EncoderId]) -> i8 {
    // Bank 2's gentler curve (ADR 0279); closed, a parameter's.
    if let Some(t) = crate::bank2::feel::list(c, taken) {
        return t.get();
    }
    ALL_ENCODERS
        .iter()
        .filter(|e| !taken.contains(e))
        .map(|&e| c.encoder_delta(e))
        .fold(0i8, |m, d| {
            if d.unsigned_abs() > m.unsigned_abs() {
                d
            } else {
                m
            }
        })
}

/// Every encoder but B: the browser's tab turn is B's alone.
pub(super) const NOT_B: [EncoderId; 5] = [
    EncoderId::A,
    EncoderId::C,
    EncoderId::D,
    EncoderId::E,
    EncoderId::F,
];

/// An encoder moved this frame.
pub(super) fn any_turn(controls: &impl Controls) -> bool {
    ALL_ENCODERS.iter().any(|&e| controls.encoder_delta(e) != 0)
}

/// `Controls`, with one detent taken off encoder `.1`, the first that
/// moved in a frame that woke the screen.
pub(super) struct Frame<'a, C>(&'a C, Option<EncoderId>);

impl<C: Controls> Frame<'_, C> {
    /// `id` loses a detent.
    fn dropped(&self, id: EncoderId) -> bool {
        self.1 == Some(id)
    }
}

impl<C: Controls> Controls for Frame<'_, C> {
    fn encoder_delta(&self, id: EncoderId) -> i8 {
        let d = self.0.encoder_delta(id);
        if self.dropped(id) { d - d.signum() } else { d }
    }
    fn turn(&self, id: EncoderId) -> Turn {
        let t = self.0.turn(id);
        if self.dropped(id) {
            t.consume_first()
        } else {
            t
        }
    }
    fn button_state(&self, id: ButtonId) -> ButtonState {
        self.0.button_state(id)
    }
    fn edges(&self, id: ButtonId) -> Edges {
        self.0.edges(id)
    }
    fn now_ms(&self) -> Ms {
        self.0.now_ms()
    }
    fn push(&self, id: EncoderId) -> Edges {
        self.0.push(id)
    }
}

/// A button went down or is held down.
pub(super) fn any_down(controls: &impl Controls) -> bool {
    ALL_BUTTONS.iter().any(|&b| {
        matches!(
            controls.button_state(b),
            ButtonState::Pressed | ButtonState::Held
        )
    })
}

/// Whether `controls` reports an encoder turn or a button press this frame —
/// any of which retires the last prime-status message (private issue #21).
pub(super) fn any_input(controls: &impl Controls) -> bool {
    ALL_ENCODERS.iter().any(|&e| controls.encoder_delta(e) != 0)
        || ALL_BUTTONS
            .iter()
            .any(|&b| controls.button_state(b) == ButtonState::Pressed)
}
