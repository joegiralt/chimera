// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! What the FX bus bills (ADR 0361): the effects some Part or setting feeds
//! or whose tail still runs, by the unit's reading of that set; and the
//! effects held at rest while their room is made (`Wake`).

use super::FX_SENDS;
use crate::dsp::delay::DelayType;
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

/// How an effect stands after a block, and whether the next may run it.
/// Zero bytes are `Awake`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Rest {
    /// It ran.
    #[default]
    Awake,
    /// It took its whole idle skip: a block on a +0 send takes it again.
    Resting,
    /// Resting, and kept so: its block is silence and nothing in it moves.
    Held,
}

impl Rest {
    pub const fn rests(self) -> bool {
        matches!(self, Rest::Resting | Rest::Held)
    }

    /// Held or let go; an effect awake can't be held.
    pub const fn hold(self, held: bool) -> Rest {
        match self {
            Rest::Awake => Rest::Awake,
            Rest::Resting | Rest::Held if held => Rest::Held,
            Rest::Resting | Rest::Held => Rest::Resting,
        }
    }

    /// After a block that took the idle skip or not.
    pub const fn after(idle: bool) -> Rest {
        if idle { Rest::Resting } else { Rest::Awake }
    }
}

/// REV SEND, as the mixer's state and the setting have it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RevSend {
    Shut,
    /// Its setting or its ease is above 0.
    Open,
}

impl RevSend {
    pub const fn of(up: bool) -> RevSend {
        if up { RevSend::Open } else { RevSend::Shut }
    }
}

/// `fed` with the reverb that the delay, fed or still running (`running`),
/// feeds through REV SEND.
pub const fn fed(fed: FxSet, running: FxSet, rev_send: RevSend) -> FxSet {
    let delay = fed.or(running).contains(Fx::Delay);
    fed.with_if(Fx::Reverb, delay && matches!(rev_send, RevSend::Open))
}

/// The bus with `on` awake and the rest asleep, every one of them at its
/// worst. Never the sum of the effects' rows: each set's own reading (ADR
/// 0261), the costliest of the 0.4 unit's runs (rev V at 480 MHz,
/// bench-stress, six A16+17 voices rendered between its blocks), rounded
/// up; with the reverb asleep, past what its tail's floor still runs (ADR
/// 0361): read after a tail on 0.4.1's unit, +45 on the bus asleep, so each
/// set with the reverb asleep bills a reading and that (ADR 0367): CHO+DLY
/// 0.4's. CHO and DLY bill their own TAIL rows, read on main ea6460f6
/// (ADR 0383).
pub fn bus_cost(on: FxSet) -> Cost {
    // By `Fx::bit`: the chorus 1, the delay 2, the reverb 4.
    const BILLS: [Cost; 1 << FX_SENDS] = [
        Cost(575),                  // BUS ASLEEP 525, TAIL 570
        Cost(685),                  // TAIL CHO 681
        Cost(855),                  // TAIL DLY 855
        Cost(965),                  // ASLEEP REV 0.4's 920 + 45 (915 on 0.4.1)
        Cost(925),                  // AWAKE REV 907
        Cost(1040),                 // ASLEEP DLY 1020
        Cost(1225),                 // ASLEEP CHO 1204
        super::FxBus::COST_NO_TAPE, // BUS+V 1251, 1255 on the re-bill's run
    ];
    // The master tape's bus has no such rows: billed whole.
    if cfg!(feature = "master-tape") {
        return super::FxBus::COST_TAPE;
    }
    BILLS
        .get(usize::from(on.0))
        .copied()
        .unwrap_or(super::FxBus::COST)
}

/// Whether what sounds, fades too, fits beside the bus as billed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Room {
    Fits,
    Short,
}

/// A block as `Wake` sees it.
#[derive(Clone, Copy, Debug)]
pub struct Asks {
    /// The effects some send or setting feeds (`fed`).
    pub wanted: FxSet,
    pub resting: FxSet,
    pub delay: DelayType,
    pub room: Room,
}

/// What a block does with the effects.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WakeStep {
    /// Kept at rest, their sends at 0.
    pub held: FxSet,
    /// Let go: their sends ease in from 0.
    pub opened: FxSet,
}

/// What the bus's bill stands for, between a block's start and the next's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Billed {
    pub on: FxSet,
    pub delay: DelayType,
    /// Those the block may have run: running at its start, or fed by a
    /// Part that could sound in it.
    pub ran: FxSet,
}

/// The effects fed as the last block left them, and those held: an effect
/// at rest that comes to be fed is billed at once, but stays at rest until
/// what sounds fits beside that bill, so it never runs beside the voices
/// its wake sheds (ADR 0361).
#[derive(Clone, Copy, Debug)]
pub struct Wake {
    wanted: FxSet,
    held: FxSet,
    delay: DelayType,
    billed: Billed,
}

/// Before the first block: the bus billed whole, nothing fed.
impl Default for Wake {
    fn default() -> Self {
        Wake {
            wanted: FxSet::EMPTY,
            held: FxSet::EMPTY,
            delay: DelayType::Tape,
            billed: Billed {
                on: FxSet::ALL,
                delay: DelayType::Tape,
                ran: FxSet::ALL,
            },
        }
    }
}

impl Wake {
    /// A block: each effect `wanted` since the last one and `resting` is
    /// held while there is no room; one held stays so till there is, it is
    /// no longer fed, or it wakes. GRAIN started on a resting delay is
    /// newly wanted: it runs unfed.
    pub fn step(&mut self, asks: Asks) -> WakeStep {
        let Asks {
            wanted,
            resting,
            delay,
            room,
        } = asks;
        let mut before = self.wanted;
        if delay == DelayType::Grain && self.delay != DelayType::Grain {
            before = before.without(FxSet::EMPTY.with(Fx::Delay));
        }
        (self.wanted, self.delay) = (wanted, delay);
        let was = self.held;
        let held = was.or(wanted.without(before)).and(wanted).and(resting);
        self.held = match room {
            Room::Fits => FxSet::EMPTY,
            Room::Short => held,
        };
        WakeStep {
            held: self.held,
            opened: was.without(self.held),
        }
    }

    /// The bill let `dropped` go: fed again this block, each is newly fed.
    pub fn drop_fed(&mut self, dropped: FxSet) {
        self.wanted = self.wanted.without(dropped);
    }

    pub const fn held(&self) -> FxSet {
        self.held
    }

    pub const fn billed(&self) -> Billed {
        self.billed
    }

    pub fn bill(&mut self, billed: Billed) {
        self.billed = billed;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asks(wanted: FxSet, resting: FxSet, room: Room) -> Asks {
        Asks {
            wanted,
            resting,
            delay: DelayType::Tape,
            room,
        }
    }

    #[test]
    fn a_resting_effect_is_held_once_wanted_till_what_sounds_fits() {
        let chorus = FxSet::EMPTY.with(Fx::Chorus);
        let mut wake = Wake::default();
        let mut step = |wanted, resting, room| wake.step(asks(wanted, resting, room));
        let (none, all) = (FxSet::EMPTY, FxSet::ALL);
        let holds = |held| WakeStep { held, opened: none };
        let opens = |opened| WakeStep { held: none, opened };
        assert_eq!(step(none, all, Room::Short), holds(none));
        for _ in 0..2 {
            assert_eq!(step(chorus, all, Room::Short), holds(chorus));
        }
        assert_eq!(step(chorus, all, Room::Fits), opens(chorus));
        // Wanted before and still at rest (no note yet): not held again.
        assert_eq!(step(chorus, all, Room::Short), holds(none));
        // Closed and reopened on a tail still running: nothing to hold.
        step(none, all.without(chorus), Room::Short);
        assert_eq!(step(chorus, all.without(chorus), Room::Short), holds(none));
        // Held, then no longer fed: let go, its sends at 0 again.
        step(none, all, Room::Short);
        step(chorus, all, Room::Short);
        assert_eq!(step(none, all, Room::Short), opens(chorus));
        // Held, then awake all the same: as let go.
        step(chorus, all, Room::Short);
        assert_eq!(
            step(chorus, all.without(chorus), Room::Short),
            opens(chorus)
        );
        // With room it never waits.
        step(none, all, Room::Short);
        assert_eq!(step(chorus, all, Room::Fits), opens(none));
    }

    #[test]
    fn grain_started_at_rest_is_wanted_anew() {
        let delay = FxSet::EMPTY.with(Fx::Delay);
        let mut wake = Wake::default();
        wake.step(asks(delay, FxSet::ALL, Room::Fits));
        let grain = Asks {
            delay: DelayType::Grain,
            ..asks(delay, FxSet::ALL, Room::Short)
        };
        assert_eq!(wake.step(grain).held, delay);
        // On a delay that runs there is nothing to hold.
        let mut wake = Wake::default();
        wake.step(asks(delay, FxSet::EMPTY, Room::Fits));
        let running = Asks {
            resting: FxSet::ALL.without(delay),
            ..grain
        };
        assert!(wake.step(running).held.is_empty());
    }

    #[test]
    fn only_rest_is_held() {
        assert_eq!(Rest::Awake.hold(true), Rest::Awake);
        assert_eq!(Rest::Resting.hold(true), Rest::Held);
        assert_eq!(Rest::Held.hold(false), Rest::Resting);
        assert!(Rest::Held.rests() && !Rest::Awake.rests());
    }

    #[test]
    fn rev_send_brings_the_reverb_with_the_delay() {
        let delay = FxSet::EMPTY.with(Fx::Delay);
        let none = FxSet::EMPTY;
        assert_eq!(fed(delay, none, RevSend::Shut), delay);
        assert_eq!(fed(delay, none, RevSend::Open), delay.with(Fx::Reverb));
        // The delay's tail too.
        assert_eq!(fed(none, delay, RevSend::Open), none.with(Fx::Reverb));
        assert_eq!(fed(none, none, RevSend::Open), none);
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
