// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The voice chain's skips (ADR 0373, 0374, 0375) and their credits on
//! the bill (ADR 0404), each forceable off in
//! tests, so a test renders the same notes both ways and compares. Off
//! the host's test builds `forced` is `false`, a constant: no code.

/// A skip the chain takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Skip {
    /// An ENV or LFO no route reads is not run (ADR 0373).
    Modulators = 1,
    /// A table operator that can't sound takes no prep (ADR 0375).
    Operators = 1 << 1,
    /// No call for the fixed columns while none is routed.
    FixedColumns = 1 << 2,
    /// CLEAN LP4's cascade idles while fully open (ADR 0374).
    OpenTop = 1 << 3,
    /// The bill's credits for the stages a Sound skips (ADR 0404): forced,
    /// a voice bills its whole chain, as with bank 2 closed.
    Credits = 1 << 4,
}

impl Skip {
    /// Every skip that renders bit for bit: all but `OpenTop`.
    pub const BIT_FOR_BIT: [Skip; 3] = [Skip::Modulators, Skip::Operators, Skip::FixedColumns];
}

#[cfg(any(test, feature = "test-support"))]
mod switch {
    extern crate std;

    use super::Skip;
    use core::cell::Cell;

    // A thread's own: a test forcing a skip leaves the tests beside it,
    // each on its thread, as they were.
    std::thread_local! {
        static FORCED: Cell<u8> = const { Cell::new(0) };
    }

    /// `skips` run their stages again on this thread, the rest skip: for
    /// the tests.
    pub fn force(skips: &[Skip]) {
        FORCED.set(skips.iter().fold(0, |m, &s| m | s as u8));
    }

    #[inline(always)]
    pub fn forced(skip: Skip) -> bool {
        FORCED.get() & skip as u8 != 0
    }
}

#[cfg(any(test, feature = "test-support"))]
pub use switch::{force, forced};

/// Always `false` off the tests.
#[cfg(not(any(test, feature = "test-support")))]
#[inline(always)]
pub const fn forced(_skip: Skip) -> bool {
    false
}
