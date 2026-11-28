// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// One frame of input.
#[derive(Default)]
pub struct Input {
    at_ms: u32,
    buttons: Vec<(ButtonId, ButtonState)>,
    /// Latched edges that a `ButtonState` can't say (a tap inside one frame).
    edges: Vec<(ButtonId, Edges)>,
    encoders: Vec<(EncoderId, i8)>,
}

impl Input {
    /// The frame's clock; press and release edges are stamped with it.
    pub fn at(mut self, ms: u32) -> Self {
        self.at_ms = ms;
        self
    }
    pub fn release(b: ButtonId) -> Self {
        Self {
            buttons: vec![(b, ButtonState::Released)],
            ..Self::default()
        }
    }
    /// A frame with `b` still down.
    pub fn held(b: ButtonId) -> Self {
        Self {
            buttons: vec![(b, ButtonState::Held)],
            ..Self::default()
        }
    }
    pub fn press(b: ButtonId) -> Self {
        Self {
            buttons: vec![(b, ButtonState::Pressed)],
            ..Self::default()
        }
    }
    /// `held` down while `b` is pressed (MIX + B1, EDIT + B1, MIX + PLUS).
    pub fn chord(held: ButtonId, b: ButtonId) -> Self {
        Self {
            buttons: vec![(held, ButtonState::Held), (b, ButtonState::Pressed)],
            ..Self::default()
        }
    }
    /// `b` pressed and released inside this one frame (a stalled frame).
    pub fn tap_in_frame(b: ButtonId) -> Self {
        Self {
            edges: vec![(
                b,
                Edges {
                    down: false,
                    pressed_at: Some(Ms(0)),
                    released_at: Some(Ms(50)),
                },
            )],
            ..Self::default()
        }
    }
    /// `b` released inside this frame, at `ms`: the release a stalled
    /// frame latched.
    pub fn released_at(b: ButtonId, ms: u32) -> Self {
        Self {
            at_ms: ms,
            edges: vec![(
                b,
                Edges {
                    down: false,
                    pressed_at: None,
                    released_at: Some(Ms(ms)),
                },
            )],
            ..Self::default()
        }
    }
    /// This frame with `b` held down too.
    pub fn and_held(mut self, b: ButtonId) -> Self {
        self.buttons.push((b, ButtonState::Held));
        self
    }
    /// This frame with `e` turned `delta` too.
    pub fn and_turn(mut self, e: EncoderId, delta: i8) -> Self {
        self.encoders.push((e, delta));
        self
    }
    pub fn turn(e: EncoderId, delta: i8) -> Self {
        Self {
            encoders: vec![(e, delta)],
            ..Self::default()
        }
    }
}

impl Controls for Input {
    fn now_ms(&self) -> Ms {
        Ms(self.at_ms)
    }
    fn encoder_delta(&self, id: EncoderId) -> i8 {
        self.encoders.iter().find(|e| e.0 == id).map_or(0, |e| e.1)
    }
    fn button_state(&self, id: ButtonId) -> ButtonState {
        if let Some(e) = self.edges.iter().find(|e| e.0 == id) {
            return ButtonState::from_edges(e.1);
        }
        self.buttons
            .iter()
            .find(|b| b.0 == id)
            .map_or(ButtonState::Up, |b| b.1)
    }
    fn edges(&self, id: ButtonId) -> Edges {
        if let Some(e) = self.edges.iter().find(|e| e.0 == id) {
            return e.1;
        }
        let now = Some(self.now_ms());
        match self.button_state(id) {
            ButtonState::Up => Edges::default(),
            ButtonState::Pressed => Edges {
                down: true,
                pressed_at: now,
                released_at: None,
            },
            ButtonState::Held => Edges {
                down: true,
                ..Edges::default()
            },
            ButtonState::Released => Edges {
                released_at: now,
                ..Edges::default()
            },
        }
    }
}

pub fn feed(ui: &mut UiState, input: Input) {
    ui.handle_input(&input);
}

/// On the Sound rung, the cursor turned to list entry `entry`.
pub fn to_row(ui: &mut UiState, entry: usize) {
    let at = ui
        .location()
        .browse()
        .expect("on the Sound rung")
        .1
        .cursor();
    feed(ui, Input::turn(EncoderId::A, entry as i8 - at as i8));
}

/// Press, then release 100 ms later.
pub fn tap(ui: &mut UiState, b: ButtonId) {
    feed(ui, Input::press(b).at(0));
    feed(ui, Input::release(b).at(100));
}

/// Press, a frame at `HOLD_MS`, then release.
pub fn hold(ui: &mut UiState, b: ButtonId) {
    feed(ui, Input::press(b).at(0));
    feed(ui, Input::held(b).at(HOLD_MS));
    feed(ui, Input::release(b).at(HOLD_MS + 33));
}

/// Let every lerp settle (the goldens lock the resting screen).
pub fn settle(ui: &mut UiState) {
    for _ in 0..120 {
        ui.update(UiTick::for_test());
    }
}
