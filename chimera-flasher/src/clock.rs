// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Time and the watchdog. Interrupts are off while the flasher runs, so
//! nothing else kicks the 100 ms IWDG: every loop kicks on each pass, and
//! every wait ends at its own deadline.

use chimera_hal::units::{Cycles, Hz, Millis};

/// The cycle counter and the watchdog.
pub trait Clock {
    /// The wrapping cycle counter.
    fn now(&mut self) -> Cycles;
    /// Refreshes the IWDG.
    fn kick(&mut self);
}

/// A wait's end, in cycles from its start; well inside one wrap.
#[derive(Clone, Copy, Debug)]
pub struct Deadline {
    start: Cycles,
    span: Cycles,
}

impl Deadline {
    pub fn after(clock: &mut dyn Clock, cpu: Hz, wait: Millis) -> Self {
        let per_ms = cpu.per_ms().map_or(0, |per_ms| per_ms.get());
        Deadline {
            start: clock.now(),
            span: Cycles::new(wait.get().saturating_mul(per_ms)),
        }
    }

    /// Kicks, then says whether the deadline has passed.
    pub fn over(&self, clock: &mut dyn Clock) -> bool {
        clock.kick();
        clock.now().since(self.start) > self.span
    }
}

/// `wait` spent kicking: the gate's hold for a hand on the power.
pub fn hold(clock: &mut dyn Clock, cpu: Hz, wait: Millis) {
    let end = Deadline::after(clock, cpu, wait);
    while !end.over(clock) {}
}
