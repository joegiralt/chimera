// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Time and the watchdog. Interrupts are off while the flasher runs, so
//! nothing else kicks the 100 ms IWDG: every wait loop kicks on each pass
//! and ends at its own deadline, and there is no other loop.

/// The cycle counter and the watchdog.
pub trait Clock {
    /// Cycles since some start, wrapping.
    fn now(&mut self) -> u32;
    /// Refreshes the IWDG.
    fn kick(&mut self);
}

/// A wait's end, in cycles from its start; well inside one wrap.
#[derive(Clone, Copy, Debug)]
pub struct Deadline {
    start: u32,
    span: u32,
}

impl Deadline {
    pub fn after_ms(clock: &mut dyn Clock, cpu_hz: u32, ms: u32) -> Self {
        Deadline {
            start: clock.now(),
            span: ms.saturating_mul(cpu_hz / 1000),
        }
    }

    /// Kicks, then says whether the deadline has passed.
    pub fn over(&self, clock: &mut dyn Clock) -> bool {
        clock.kick();
        clock.now().wrapping_sub(self.start) > self.span
    }
}

/// `ms` spent kicking: the gate's hold for a hand on the power.
pub fn hold(clock: &mut dyn Clock, cpu_hz: u32, ms: u32) {
    let end = Deadline::after_ms(clock, cpu_hz, ms);
    while !end.over(clock) {}
}
