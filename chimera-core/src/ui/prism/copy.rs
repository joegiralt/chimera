// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Copying a tone as a carry, as a hardware sequencer drags a track:
//! MIX + MINUS / PLUS steps the tone at once and arms a carry from the
//! tone it left; held 500 ms, the carry starts, more presses move the
//! target (A to D, wrapping), and letting go of MIX copies the source
//! onto it. The source itself, any other key, or a page, Part or Sound
//! change cancels with nothing written. MIX alone never fires a hold.

use super::ToneSel;
use super::select::PrismUi;
use crate::addr::{BlockRead, ParamAddr, Tone};
use crate::project::PartId;
use crate::tracked::Stamp;
use crate::ui::UiState;
use crate::ui::block_def::Half;
use crate::ui::page::PageKey;
use chimera_hal::{ALL_BUTTONS, ButtonId, ButtonState, Controls, Ms};

/// How long MIX + MINUS / PLUS stays down before the carry starts.
pub const HOLD_MS: u32 = 500;

/// What a carry was armed on: any change to it cancels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Guard {
    pub page: PageKey,
    pub part: PartId,
    pub stamp: Stamp,
}

/// The carry's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Carry {
    Idle,
    /// MIX + MINUS / PLUS down since `pressed_at`, stepped off `from`.
    Armed {
        from: Tone,
        pressed_at: Ms,
        guard: Guard,
    },
    /// Carrying `from` onto the selected tone.
    Carrying {
        from: Tone,
        guard: Guard,
    },
}

impl Carry {
    /// The tone being carried, once the carry has started.
    pub const fn carrying(self) -> Option<Tone> {
        match self {
            Carry::Carrying { from, .. } => Some(from),
            Carry::Idle | Carry::Armed { .. } => None,
        }
    }

    const fn guard(self) -> Option<Guard> {
        match self {
            Carry::Idle => None,
            Carry::Armed { guard, .. } | Carry::Carrying { guard, .. } => Some(guard),
        }
    }
}

/// The keys a tone page reads this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToneKeys {
    pub mix: ButtonState,
    pub plus: ButtonState,
    pub minus: ButtonState,
    /// Any other button pressed this frame.
    pub other: bool,
    pub now: Ms,
}

impl ToneKeys {
    pub fn read(controls: &dyn Controls) -> ToneKeys {
        let own = [ButtonId::Mix, ButtonId::Plus, ButtonId::Minus];
        ToneKeys {
            mix: controls.button_state(ButtonId::Mix),
            plus: controls.button_state(ButtonId::Plus),
            minus: controls.button_state(ButtonId::Minus),
            other: ALL_BUTTONS.iter().any(|&button| {
                !own.contains(&button) && controls.button_state(button) == ButtonState::Pressed
            }),
            now: controls.now_ms(),
        }
    }
}

/// What the keys did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CarryAct {
    None,
    Step(ToneSel),
    Copy { from: Tone, to: Tone },
    Cancel,
}

const fn down(state: ButtonState) -> bool {
    matches!(state, ButtonState::Pressed | ButtonState::Held)
}

/// This frame's `keys` on `ui`, its carry armed with `guard`.
pub fn on_keys(ui: &mut PrismUi, keys: ToneKeys, guard: Guard) -> CarryAct {
    let step_up = if keys.plus == ButtonState::Pressed {
        Some(true)
    } else if keys.minus == ButtonState::Pressed {
        Some(false)
    } else {
        None
    };
    match ui.carry {
        Carry::Carrying { from, .. } => {
            if keys.other {
                ui.carry = Carry::Idle;
                return CarryAct::Cancel;
            }
            if !down(keys.mix) {
                ui.carry = Carry::Idle;
                return match ui.sel.tone() {
                    Some(to) if to != from => CarryAct::Copy { from, to },
                    _ => CarryAct::Cancel,
                };
            }
            let Some(up) = step_up else {
                return CarryAct::None;
            };
            let at = ui.sel.tone().unwrap_or(from);
            CarryAct::Step(ToneSel::One(if up { at.next() } else { at.prev() }))
        }
        Carry::Armed {
            from, pressed_at, ..
        } if step_up.is_none() => {
            if keys.other || !down(keys.mix) || !(down(keys.plus) || down(keys.minus)) {
                ui.carry = Carry::Idle;
            } else if keys.now.since(pressed_at) >= HOLD_MS {
                ui.carry = Carry::Carrying { from, guard };
            }
            CarryAct::None
        }
        Carry::Idle | Carry::Armed { .. } => {
            let Some(up) = step_up.filter(|_| down(keys.mix)) else {
                return CarryAct::None;
            };
            let next = if up { ui.sel.next() } else { ui.sel.prev() };
            ui.carry = match (ui.sel, next) {
                (ToneSel::One(from), ToneSel::One(_)) => Carry::Armed {
                    from,
                    pressed_at: keys.now,
                    guard,
                },
                _ => Carry::Idle,
            };
            CarryAct::Step(next)
        }
    }
}

/// What a carry on `ui` is armed on now.
pub(super) fn guard_of(ui: &UiState) -> Guard {
    Guard {
        page: ui.page,
        part: ui.active_part,
        stamp: ui.project.part(ui.active_part).sound.stamp(),
    }
}

/// The carry dropped when what it was armed on has changed.
pub(super) fn check(ui: &mut UiState) {
    let now = guard_of(ui);
    if ui.prism.carry.guard().is_some_and(|armed| armed != now) {
        ui.prism.carry = Carry::Idle;
    }
}

/// Tone `from`'s two blocks copied onto tone `to` of the active Part,
/// ON included, through the cells' own write.
pub fn copy_tone(ui: &mut UiState, from: Tone, to: Tone) {
    let part = ui.active_part;
    for half in [Half::Tone, Half::Mod] {
        for spec in half.block(from).specs() {
            let sound = &ui.project.part(part).sound.params;
            let value = sound
                .block(half.block(from))
                .map(|block| block.get(spec.id));
            let Some(value) = value else {
                continue;
            };
            let addr = ParamAddr {
                block: half.block(to),
                param: spec.id,
            };
            ui.edit_to(part, addr, value);
        }
    }
}
