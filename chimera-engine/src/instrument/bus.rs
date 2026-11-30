// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The block's start: the FX bus's bill and its wakes (ADR 0361),
//! `AdmitDoor::before_notes`' and `open_block`'s, bank 2's. Its own module
//! so `bank2.x` puts it in an S4 group (ADR 0272: S0-S3 is full on ORBIT).

use super::{AudioShared, Instrument};
use crate::dsp::delay::{DelayType, GRAIN_COST};
use crate::dsp::fx_bus::FxBus;
use crate::dsp::fx_bus::awake::{Asks, Fx, FxSet, RevSend, Room, bus_cost, fed};
use crate::dsp::reverb::ReverbType;
use crate::hw::Cost;
use crate::part_eq::bill::SmartBill;

/// What the block's bills read outside bank 2: handed in, so the door's
/// table reaches neither SMART EQ's state nor `recost` in a build that
/// links no synth (sd-probe leaves ITCM empty, ADR 0286).
pub(crate) struct Billing {
    pub(super) smart: SmartBill,
    pub(super) recost: fn(&mut Instrument, &AudioShared),
}

/// The effects a Part's send or a setting feeds, whether or not a note
/// plays: so none wakes an effect that isn't billed. GRAIN runs unfed, and
/// so does every reverb but QUAD, and DUCK.
fn settings(shared: &AudioShared) -> FxSet {
    let (delay, reverb) = (&shared.fx.delay, &shared.fx.reverb);
    let runs = FxSet::EMPTY
        .with_if(Fx::Delay, delay.kind() == DelayType::Grain)
        .with_if(
            Fx::Reverb,
            reverb.kind != ReverbType::Quad || reverb.duck > 0.0,
        );
    shared.parts.iter().fold(runs, |set, part| {
        Fx::ALL
            .into_iter()
            .zip(&part.params.out.sends)
            .fold(set, |set, (fx, send)| set.with_if(fx, send.get() > 0.0))
    })
}

impl Instrument {
    /// Before a block's notes: the new Sounds' fades, and the bus billed
    /// up to what this block's settings feed, so a note beside a wake is
    /// judged on it.
    pub(super) fn before_notes_in(&mut self, shared: &AudioShared) {
        self.fade_replaced_in(shared);
        let (billed, billed_delay) = self.mix.wake.billed();
        let delay = match billed_delay {
            DelayType::Grain => DelayType::Grain,
            DelayType::Tape => shared.fx.delay.kind(),
        };
        // What the last block fed or ran is in `billed`.
        let rev_send = RevSend::of(shared.fx.delay.rev_send.get() > 0.0);
        let on = fed(billed.or(settings(shared)), billed, rev_send);
        if (on, delay) == (billed, billed_delay) {
            return;
        }
        let extra = |kind| match kind {
            DelayType::Tape => Cost::ZERO,
            DelayType::Grain => GRAIN_COST,
        };
        let was = bus_cost(billed) + extra(billed_delay);
        let others = Cost(self.bus_cost.0.saturating_sub(was.0));
        self.bus_cost = bus_cost(on) + extra(delay) + others;
        self.mix.wake.bill(on, delay);
        self.costed = 0;
    }

    /// The block's start: the new Sounds' fades, the bus's bill, the
    /// voices' with what it sheds, then the wakes.
    pub(super) fn open_block_in(
        &mut self,
        fx: &mut FxBus,
        shared: &AudioShared,
        Billing { smart, recost }: Billing,
    ) {
        self.fade_replaced_in(shared);
        let resting = fx.resting();
        let running = FxSet::ALL.without(resting);
        let wanted = fed(
            settings(shared).or(self.mix.sends_up()),
            running,
            fx.rev_send(shared.fx.delay.rev_send),
        );
        let on = wanted.or(running);
        let bill = self.bus_bill(on, shared, smart);
        // A bill a note's `recost` didn't see sheds in this block.
        if bill > self.bus_cost {
            self.costed = 0;
        }
        self.bus_cost = bill;
        self.mix.wake.bill(on, shared.fx.delay.kind());
        recost(self, shared);
        // What sounds, fades too, must fit beside the bus as billed before
        // a held effect is let go; glides never shed, so never count.
        let steady = self.fixed_reserve() + self.alloc.steady_cost();
        let room = if steady <= self.alloc.budget().as_cost() {
            Room::Fits
        } else {
            Room::Short
        };
        let step = self.mix.wake.step(Asks {
            wanted,
            resting,
            delay: shared.fx.delay.kind(),
            room,
        });
        self.mix.restart_sends(step);
        fx.hold(step);
    }

    /// What the block reserves for the bus: its effects `on` by the unit's
    /// reading of them, the reverb TYPE's extra, GRAIN's (ADR 0202), SMART
    /// EQ's wash and the compressor's KEY.
    fn bus_bill(&mut self, on: FxSet, shared: &AudioShared, smart: SmartBill) -> Cost {
        bus_cost(on)
            + self.rev_bill.step(shared.fx.reverb.kind)
            + crate::dsp::delay::extra_cost(&shared.fx.delay)
            + crate::part_eq::bill::wash(&shared.fx.reverb, smart)
            + crate::comp_key::bill::of(shared.fx.comp.key)
    }
}
