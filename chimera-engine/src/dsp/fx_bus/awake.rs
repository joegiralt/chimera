// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! What the FX bus bills (ADR 0361): the effects a Part sends to or whose
//! tail still runs, by the unit's reading of that set; and the sends held
//! shut while a resting effect's room is made (`Wake`).

use super::FX_SENDS;
use crate::hw::Cost;

/// A bus effect, in send order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fx {
    Chorus,
    Delay,
    Reverb,
}

impl Fx {
    pub const ALL: [Fx; FX_SENDS] = [Fx::Chorus, Fx::Delay, Fx::Reverb];

    const fn bit(self) -> u8 {
        match self {
            Fx::Chorus => 1,
            Fx::Delay => 2,
            Fx::Reverb => 4,
        }
    }
}

/// A set of bus effects, a bit each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FxSet(u8);

impl FxSet {
    pub const EMPTY: FxSet = FxSet(0);
    pub const ALL: FxSet = FxSet((1 << FX_SENDS) - 1);

    pub const fn with(self, fx: Fx) -> FxSet {
        FxSet(self.0 | fx.bit())
    }

    pub const fn with_if(self, fx: Fx, on: bool) -> FxSet {
        if on { self.with(fx) } else { self }
    }

    pub const fn contains(self, fx: Fx) -> bool {
        self.0 & fx.bit() != 0
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub const fn and(self, other: FxSet) -> FxSet {
        FxSet(self.0 & other.0)
    }

    pub const fn or(self, other: FxSet) -> FxSet {
        FxSet(self.0 | other.0)
    }

    pub const fn without(self, other: FxSet) -> FxSet {
        FxSet(self.0 & !other.0)
    }
}

/// The effects to bill: those some Part sends to and those not at rest;
/// with REV SEND up, the delay awake brings the reverb.
pub const fn awake(wanted: FxSet, resting: FxSet, rev_send: bool) -> FxSet {
    let on = wanted.or(FxSet::ALL.without(resting));
    on.with_if(Fx::Reverb, rev_send && on.contains(Fx::Delay))
}

/// The bus with `on` awake and the rest asleep, every one of them at its
/// worst. Never the sum of the effects' rows: each set's own reading (ADR
/// 0261), the costliest of the 0.4 unit's runs (rev V at 480 MHz,
/// bench-stress, six A16+17 voices rendered between its blocks), rounded
/// up past what a tail at rest may still run (ADR 0361).
pub(super) const fn bus_cost(on: FxSet) -> Cost {
    // The master tape's bus has no such rows: billed whole.
    if cfg!(feature = "master-tape") {
        super::FxBus::COST_TAPE
    } else {
        // By `Fx::bit`.
        match on.0 {
            0 => Cost(560),                  // BUS ASLEEP 521
            1 => Cost(675),                  // AWAKE CHO 633
            2 => Cost(845),                  // AWAKE DLY 806
            3 => Cost(960),                  // ASLEEP REV 920
            4 => Cost(925),                  // AWAKE REV 907
            5 => Cost(1040),                 // ASLEEP DLY 1020
            6 => Cost(1225),                 // ASLEEP CHO 1204
            _ => super::FxBus::COST_NO_TAPE, // BUS+V 1255
        }
    }
}

/// The sends as the last block left them, and those held shut: an effect at
/// rest whose send opens is billed at once, but hears nothing until what
/// sounds fits beside that bill, so it never runs beside the voices its
/// wake sheds (ADR 0361).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Wake {
    wanted: FxSet,
    held: FxSet,
}

impl Wake {
    /// A block: each effect `wanted` since the last one and `resting` is
    /// held while what sounds doesn't fit (`fits`) beside its bill, till it
    /// does, its send closes or it wakes. Those that open.
    pub fn step(&mut self, wanted: FxSet, resting: FxSet, fits: bool) -> FxSet {
        let opened = wanted.without(self.wanted);
        self.wanted = wanted;
        let was = self.held;
        let held = was.or(opened).and(wanted).and(resting);
        self.held = if fits { FxSet::EMPTY } else { held };
        was.and(wanted).without(self.held)
    }

    pub const fn held(&self) -> FxSet {
        self.held
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_resting_effect_is_held_once_wanted_till_what_sounds_fits() {
        let chorus = FxSet::EMPTY.with(Fx::Chorus);
        let mut wake = Wake::default();
        assert!(wake.step(FxSet::EMPTY, FxSet::ALL, false).is_empty());
        assert!(wake.held().is_empty());
        for _ in 0..2 {
            assert!(wake.step(chorus, FxSet::ALL, false).is_empty());
            assert_eq!(wake.held(), chorus);
        }
        assert_eq!(wake.step(chorus, FxSet::ALL, true), chorus);
        assert!(wake.held().is_empty());
        // Wanted before and still at rest (no note yet): not held again.
        assert!(wake.step(chorus, FxSet::ALL, false).is_empty());
        assert!(wake.held().is_empty());
        // Closed and reopened on a tail still running: nothing to hold.
        wake.step(FxSet::EMPTY, FxSet::ALL.without(chorus), false);
        wake.step(chorus, FxSet::ALL.without(chorus), false);
        assert!(wake.held().is_empty());
        // Held, then its send closes: nothing opens.
        wake.step(FxSet::EMPTY, FxSet::ALL, false);
        wake.step(chorus, FxSet::ALL, false);
        assert!(wake.step(FxSet::EMPTY, FxSet::ALL, false).is_empty());
        assert!(wake.held().is_empty());
        // With room it never waits.
        assert!(wake.step(chorus, FxSet::ALL, true).is_empty());
        assert!(wake.held().is_empty());
    }

    #[test]
    fn rev_send_brings_the_reverb_with_the_delay() {
        let delay = FxSet::EMPTY.with(Fx::Delay);
        assert_eq!(awake(delay, FxSet::ALL, false), delay);
        assert_eq!(awake(delay, FxSet::ALL, true), delay.with(Fx::Reverb));
        // The delay's tail too.
        assert_eq!(
            awake(FxSet::EMPTY, FxSet::ALL.without(delay), true),
            delay.with(Fx::Reverb)
        );
        assert_eq!(awake(FxSet::EMPTY, FxSet::ALL, true), FxSet::EMPTY);
        assert_eq!(awake(FxSet::EMPTY, FxSet::EMPTY, false), FxSet::ALL);
    }

    /// Never under a 0.4 reading; a set never bills over one that holds it.
    #[cfg(not(feature = "master-tape"))]
    #[test]
    fn each_set_bills_its_reading_and_no_more_than_the_whole() {
        // base and v2 bench-stress (2026-11-25) and phase 0's and the
        // pool's: the costliest of each.
        let read = [521, 633, 806, 920, 907, 1020, 1204, 1255];
        for (set, &least) in (0..).map(FxSet).zip(&read) {
            assert!(bus_cost(set).0 >= least, "{set:?}");
            for fx in Fx::ALL {
                assert!(bus_cost(set) <= bus_cost(set.with(fx)), "{set:?} {fx:?}");
            }
        }
        assert_eq!(bus_cost(FxSet::ALL), super::super::FxBus::COST);
    }
}
