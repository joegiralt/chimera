// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The proof code runs on the thread the UI loop runs on: what shows the
//! watchdog the UI alive takes it (ADR 0353), so no interrupt can.

use core::marker::PhantomData;

/// Neither `Send` nor `Sync`: it can't reach an interrupt through a static.
/// Zero-sized.
#[derive(Clone, Copy)]
pub struct UiThread(PhantomData<*const ()>);

impl UiThread {
    /// # Safety
    /// From thread mode, never an interrupt. Broken, a hung UI loop can
    /// read as alive.
    pub unsafe fn claim() -> UiThread {
        UiThread(PhantomData)
    }
}
