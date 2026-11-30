// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The block's start: the FX bus's bill and its wakes (ADR 0361),
//! `AdmitDoor::open_block`'s, bank 2's. Its own module so `bank2.x` puts it in an S4
//! group (ADR 0272: S0-S3 is full on ORBIT).

use super::{AudioShared, Instrument};
use crate::dsp::fx_bus::FxBus;
use crate::dsp::fx_bus::awake::{Fx, FxSet, awake};
use crate::hw::Cost;
use crate::part_eq::bill::SmartBill;

/// What the block's bills read outside bank 2: handed in, so the door's
/// table reaches neither SMART EQ's state nor `recost` in a build that
/// links no synth (sd-probe leaves ITCM empty, ADR 0286).
pub(crate) struct Billing {
    pub(super) smart: SmartBill,
    pub(super) recost: fn(&mut Instrument, &AudioShared),
}

/// The effects some Part sends to, whether or not it plays: a note never
/// wakes an effect that isn't billed.
fn wanted(shared: &AudioShared) -> FxSet {
    shared.parts.iter().fold(FxSet::EMPTY, |set, part| {
        Fx::ALL
            .into_iter()
            .zip(&part.params.out.sends)
            .fold(set, |set, (fx, send)| set.with_if(fx, send.get() > 0.0))
    })
}

impl Instrument {
    /// The block's start: the new Sounds' fades, the bus's bill, the
    /// voices' with what it sheds, then the wakes.
    pub(super) fn open_block_in(
        &mut self,
        fx: &mut FxBus,
        shared: &AudioShared,
        Billing { smart, recost }: Billing,
    ) {
        self.fade_replaced_in(shared);
        let (wanted, resting) = (wanted(shared), fx.resting());
        self.bus_cost = self.bus_bill(
            awake(wanted, resting, shared.fx.delay.rev_send.get() > 0.0),
            shared,
            smart,
        );
        recost(self, shared);
        // What sounds, fades too, must fit beside the bus as billed before
        // a held effect hears its send.
        let fits =
            self.fixed_reserve() + self.alloc.sounding_cost() <= self.alloc.budget().as_cost();
        let opened = self.mix.wake.step(wanted, resting, fits);
        self.mix.restart_sends(opened);
        fx.hold(self.mix.wake.held(), opened);
    }

    /// What the block reserves for the bus: its effects `on` by the unit's
    /// reading of them, the reverb TYPE's extra, GRAIN's (ADR 0202), SMART
    /// EQ's wash and the compressor's KEY.
    fn bus_bill(&mut self, on: FxSet, shared: &AudioShared, smart: SmartBill) -> Cost {
        FxBus::awake_cost(on)
            + self.rev_bill.step(shared.fx.reverb.kind)
            + crate::dsp::delay::extra_cost(&shared.fx.delay)
            + crate::part_eq::bill::wash(&shared.fx.reverb, smart)
            + crate::comp_key::bill::of(shared.fx.comp.key)
    }
}
