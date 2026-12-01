// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use core::sync::atomic::{Ordering, compiler_fence};

use cortex_m::peripheral::scb::SystemHandler;
use cortex_m::peripheral::{NVIC, SCB};
use cortex_m::register::{basepri, basepri_max};
use stm32h7xx_hal::pac;

// The H7 keeps the upper 4 bits of each priority byte: level n is n << 4.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Priority(u8);

impl Priority {
    pub const AUDIO: Priority = Priority::level(0);
    /// MIDI's interrupts, DIN's and USB's: under audio, never nesting.
    #[cfg(any(feature = "midi-din", feature = "midi-usb"))]
    pub const MIDI: Priority = Priority::level(4);
    /// The card's DMA interrupt: under audio and MIDI, over SysTick.
    pub const CARD: Priority = Priority::level(12);
    pub const SYSTICK: Priority = Priority::level(15);
    // Without `midi-usb`, USB has no level: it is polled from the UI loop
    // (ADR 0068).

    const fn level(level: u8) -> Self {
        assert!(level < 16);
        Priority(level << 4)
    }

    pub const fn bits(self) -> u8 {
        self.0
    }
}

const _: () = assert!(Priority::AUDIO.bits() == 0x00 && Priority::SYSTICK.bits() == 0xF0);
const _: () = assert!(Priority::CARD.bits() == 0xC0);
#[cfg(any(feature = "midi-din", feature = "midi-usb"))]
const _: () = assert!(Priority::MIDI.bits() == 0x40);

pub fn set_irq(nvic: &mut NVIC, irq: pac::Interrupt, p: Priority) {
    // SAFETY: priorities can break priority-based critical sections; the
    // one here, `without_systick`, masks SysTick's level alone, and each
    // interrupt is set before it is unmasked.
    unsafe { nvic.set_priority(irq, p.bits()) };
    debug_assert_eq!(NVIC::get_priority(irq), p.bits());
}

pub fn set_systick(scb: &mut SCB, p: Priority) {
    // SAFETY: as in `set_irq`; the first `without_systick` runs after it.
    unsafe { scb.set_priority(SystemHandler::SysTick, p.bits()) };
    debug_assert_eq!(SCB::get_priority(SystemHandler::SysTick), p.bits());
}

/// `body` with SysTick masked and nothing above it: the audio, MIDI and
/// card interrupts run on. From the thread only; not nested (the mask is
/// lifted after, not restored).
#[inline(always)]
pub fn without_systick<Out>(body: impl FnOnce() -> Out) -> Out {
    basepri_max::write(Priority::SYSTICK.bits());
    // `body`'s accesses stay inside the mask.
    compiler_fence(Ordering::SeqCst);
    let out = body();
    compiler_fence(Ordering::SeqCst);
    // SAFETY: 0 masks nothing: BASEPRI's reset value, which every
    // `without_systick` starts from. Nothing else writes it.
    unsafe { basepri::write(0) };
    out
}
