// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_core::boot::{UsbRetry, UsbState, UsbStep};
use chimera_hal::Ms;
use stm32h7xx_hal::rcc::CoreClocks;

use super::bringup::{init, preflight};
use super::{Usb, UsbParts, bus_step, frame_number};
use chimera_core::errand::Errand;

/// What USB MIDI feeds and empties, kept for the try that connects; none
/// without USB MIDI.
#[cfg(feature = "midi-usb")]
pub type MidiSinks = crate::usb_midi::Sinks;
#[cfg(not(feature = "midi-usb"))]
pub type MidiSinks = ();

/// The port through the boot: waiting for a try that passes `preflight`,
/// up, or given up after `USB_TRIES`. One lives on `synth`'s frame for
/// the whole run, and there's no heap to box `Usb` into.
#[cfg_attr(
    feature = "midi-usb",
    expect(
        clippy::large_enum_variant,
        reason = "one on `synth`'s frame for the whole run: no heap to box `Usb` into"
    )
)]
pub enum PortState {
    Waiting(UsbParts, UsbRetry, MidiSinks),
    Up {
        usb: Usb,
        tries: u8,
        step: UsbStep,
        sof: u32,
    },
    Off,
}

impl PortState {
    pub fn new(parts: UsbParts, midi: MidiSinks) -> PortState {
        PortState::Waiting(parts, UsbRetry::new(), midi)
    }

    /// A try if one is due (`UsbRetry`): `Some` with how it ended. Each
    /// try's waits are bounded, interrupts on, so the synth plays on.
    /// `step` hears each `UsbStep` as the try reaches it.
    pub fn try_up(
        &mut self,
        now: Ms,
        clocks: &CoreClocks,
        cpu_hz: u32,
        step: &mut dyn FnMut(UsbStep, u8),
    ) -> Option<UsbState> {
        let PortState::Waiting(_, retry, _) = self else {
            return None;
        };
        if !retry.due(now) {
            return None;
        }
        let PortState::Waiting(parts, mut retry, midi) = core::mem::replace(self, PortState::Off)
        else {
            return None;
        };
        let tries = retry.tried(now);
        step(UsbStep::Preflight, tries);
        let state = match preflight(parts, cpu_hz) {
            Ok(ready) => {
                let unconnected = init(ready, midi, clocks, cpu_hz);
                step(UsbStep::Init, tries);
                step(UsbStep::Connect, tries);
                let usb = unconnected.connect();
                step(UsbStep::Up, tries);
                *self = PortState::Up {
                    usb,
                    tries,
                    step: UsbStep::Up,
                    sof: frame_number(),
                };
                UsbState::On { tries }
            }
            Err((parts, why)) => {
                let state = UsbState::Off { why, tries };
                if !state.gave_up() {
                    *self = PortState::Waiting(parts, retry, midi);
                }
                state
            }
        };
        Some(state)
    }

    /// The host's progress since the last look, if it moved: the step and
    /// the try that brought the port up.
    pub fn host_step(&mut self) -> Option<(UsbStep, u8)> {
        let PortState::Up {
            usb,
            tries,
            step,
            sof,
        } = self
        else {
            return None;
        };
        let frame = frame_number();
        let next = bus_step(usb.link.with(|c| c.dev.state()), frame != *sof, *step);
        *sof = frame;
        (next != *step).then(|| {
            *step = next;
            (next, *tries)
        })
    }

    /// `f` as an errand (`Link::errand`) while the port is up; else just
    /// `f`, with the proof. Long UI work needs the `&Errand` this hands
    /// out, so it can't run outside one.
    pub fn errand<R>(&mut self, f: impl FnOnce(&Errand) -> R) -> R {
        match self.up() {
            Some(u) => u.link.errand(f),
            // SAFETY: no port up: `OTG_FS` masked, no guard runs.
            None => unsafe { Errand::run(f) },
        }
    }

    pub fn up(&mut self) -> Option<&mut Usb> {
        match self {
            PortState::Up { usb, .. } => Some(usb),
            _ => None,
        }
    }
}
