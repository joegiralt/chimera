// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The block's start: the FX bus's bill and its wakes (ADR 0361),
//! `AdmitDoor::before_notes`' and `open_block`'s, bank 2's. Its own module
//! so `bank2.x` puts it in an S4 group (ADR 0272: S0-S3 is full on ORBIT).

use super::{AudioShared, Instrument};
use crate::dsp::delay::DelayType;
use crate::dsp::fx_bus::FxBus;
use crate::dsp::fx_bus::awake::{Asks, Billed, Fx, FxSet, RevSend, Room, bus_cost, fed};
use crate::dsp::reverb::ReverbType;
use crate::hw::Cost;
use crate::part_eq::bill::SmartBill;
use crate::project::{PartId, PartSet};

/// What the block's bills read outside bank 2: handed in, so the door's
/// table reaches neither SMART EQ's state nor `recost` in a build that
/// links no synth (the retired sd-probe was one, ADR 0286).
pub(crate) struct Billing {
    pub(super) smart: SmartBill,
    pub(super) recost: fn(&mut Instrument, &AudioShared),
}

/// The effects `parts`' sends feed, whether or not a note plays: so none
/// wakes an effect that isn't billed.
#[inline(never)]
#[optimize(size)]
fn sent(shared: &AudioShared, parts: PartSet) -> FxSet {
    let feeding = PartId::ALL.into_iter().zip(&shared.parts);
    feeding
        .filter(|(id, _)| parts.contains(*id))
        .fold(FxSet::EMPTY, |set, (_, part)| {
            Fx::ALL
                .into_iter()
                .zip(&part.params.out.sends)
                .fold(set, |set, (fx, send)| set.with_if(fx, send.get() > 0.0))
        })
}

/// The effects that run unfed: GRAIN, every reverb but QUAD, and DUCK.
fn unfed(shared: &AudioShared) -> FxSet {
    let (delay, reverb) = (&shared.fx.delay, &shared.fx.reverb);
    let runs = reverb.kind != ReverbType::Quad || reverb.duck > 0.0;
    FxSet::EMPTY
        .with_if(Fx::Delay, delay.kind() == DelayType::Grain)
        .with_if(Fx::Reverb, runs)
}

fn every_part() -> PartSet {
    PartId::ALL
        .into_iter()
        .fold(PartSet::EMPTY, |parts, part| parts.with(part))
}

impl Instrument {
    /// Before a block's notes: the new Sounds' fades, and the bus billed
    /// up to what this block's settings feed, so a note beside a wake is
    /// judged on it.
    #[optimize(size)]
    pub(super) fn before_notes_in(&mut self, shared: &AudioShared) {
        self.fade_replaced_in(shared);
        let was = self.mix.wake.billed();
        let delay = match was.delay {
            DelayType::Grain => DelayType::Grain,
            DelayType::Tape => shared.fx.delay.kind(),
        };
        let rev_send = RevSend::of(shared.fx.delay.rev_send.get() > 0.0);
        let now = sent(shared, every_part()).or(unfed(shared));
        let on = fed(now.or(was.ran), was.ran, rev_send);
        let cost = |on, delay: DelayType| bus_cost(on) + delay.extra_cost();
        let (before, after) = (cost(was.on, was.delay), cost(on, delay));
        if after <= before {
            return;
        }
        let others = Cost(self.bus_cost.0.saturating_sub(before.0));
        self.bus_cost = after + others;
        self.mix.wake.bill(Billed { on, delay, ..was });
        self.mix.wake.drop_fed(was.on.without(on));
        self.costed = 0;
    }

    /// The block's start: the new Sounds' fades, the bus's bill, the
    /// voices' with what it sheds, then the wakes.
    #[optimize(size)]
    pub(super) fn open_block_in(
        &mut self,
        fx: &mut FxBus,
        shared: &AudioShared,
        Billing { smart, recost }: Billing,
    ) {
        self.fade_replaced_in(shared);
        let resting = fx.resting();
        let running = FxSet::ALL.without(resting);
        let rev_send = fx.rev_send(shared.fx.delay.rev_send);
        // A Part that can't sound this block feeds nothing: its eases land.
        let sounding = self.reserved_parts();
        let easing = self.mix.sends_up(sounding).or(unfed(shared));
        let wanted = fed(sent(shared, every_part()).or(easing), running, rev_send);
        let on = wanted.or(running);
        let ran = fed(sent(shared, sounding).or(easing), running, rev_send).or(running);
        let bill = self.bus_bill(on, shared, smart);
        // A bill a note's `recost` didn't see sheds in this block.
        if bill > self.bus_cost {
            self.costed = 0;
        }
        self.bus_cost = bill;
        let delay = shared.fx.delay.kind();
        self.mix.wake.bill(Billed { on, delay, ran });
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
            delay,
            room,
        });
        self.mix.restart_sends(step);
        fx.hold(step);
    }

    /// What the block reserves for the bus: its effects `on` by the unit's
    /// reading of them, the reverb TYPE's extra, GRAIN's (ADR 0202), SMART
    /// EQ's wash and the compressor's KEY.
    #[optimize(size)]
    fn bus_bill(&mut self, on: FxSet, shared: &AudioShared, smart: SmartBill) -> Cost {
        bus_cost(on)
            + self.rev_bill.step(shared.fx.reverb.kind)
            + crate::dsp::delay::extra_cost(&shared.fx.delay)
            + crate::part_eq::bill::wash(&shared.fx.reverb, smart)
            + crate::comp_key::bill::of(shared.fx.comp.key)
    }
}
