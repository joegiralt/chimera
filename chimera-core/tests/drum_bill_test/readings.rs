// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Each machine's whole hit on the unit, cycles a sample (ADR 0383): the
/// slope of the worst marginal block over 0 to 8 pads struck (ADR 0262),
/// DECAY and AMP at 127, VARIETY 0, rev V at 480 MHz, main ea6460f6,
/// 2026-12-08 (`unit-041.md` § 2a). NIMBLE's with their knobs turned, the
/// costliest of a kernel's machines.
const READ: [(Machine, u32); 18] = [
    (Machine::ToneKick, 480),
    (Machine::ToneSnare, 480),
    (Machine::ToneTom, 391),
    (Machine::ToneClap, 417),
    (Machine::ToneCowbell, 500),
    (Machine::ToneCymbal, 970),
    (Machine::MetalHat, 900),
    (Machine::MetalJingle, 1100),
    (Machine::BodyShaker, 468),
    (Machine::PlainSine, 290),
    (Machine::PlainNoise, 300),
    (Machine::PlainImpulse, 380),
    (Machine::NimbleBd, 351),
    (Machine::NimbleTom, 351),
    (Machine::NimbleRim, 351),
    (Machine::NimbleSd, 380),
    (Machine::NimbleHat, 348),
    (Machine::NimbleClap, 351),
];

/// Machines the unit hasn't read yet, billed from a host estimate with a
/// margin (UNIT-FIT): NIMBLE COWBELL (ADR 0386).
const UNREAD: [Machine; 1] = [Machine::NimbleCowbell];

/// NIMBLE COWBELL's host estimate, its kernel's cycles a sample (ADR
/// 0386): HAT's unit kernel scaled by the two kernels' M7 static counts.
const COWBELL_ESTIMATE: u32 = 173;

/// An unread machine bills its estimate with a clear margin, and NIMBLE
/// COWBELL no more than NIMBLE HAT, its kin with three times the squares.
#[test]
fn an_unread_machine_bills_over_its_estimate() {
    let bell = Machine::NimbleCowbell.cost().0;
    assert!(bell >= COWBELL_ESTIMATE + COWBELL_ESTIMATE / 4, "{bell}");
    assert!(bell <= Machine::NimbleHat.cost().0, "{bell}");
    assert_eq!(bell % 5, 0, "{bell}");
}

/// The rest of the TONE kit's bill, beside its kernel (ADR 0274).
const REST: u32 = 83;

/// The unit's whole hit of the machine the TONE kit's pad `n` plays.
fn reading(n: PadId) -> Option<u32> {
    let m = Kit::tone().pad(n).machine().machine()?;
    READ.iter().find(|&&(r, _)| r == m).map(|&(_, read)| read)
}

/// Each TONE kit pad, struck alone through the admission on rev V, is
/// booked at least its machine's whole hit on the unit.
#[test]
fn every_pad_books_its_reading() {
    let mut w = common::drum::locked(&WRITER);
    for n in PadId::ALL {
        let Some(read) = reading(n) else { continue };
        let mut r = drum_rig(&mut w, &Kit::tone());
        let k = key(n);
        r.note_on_vel(0, k, 127);
        let c = booked(&r, k).0;
        assert!(c >= read, "pad {}: {c} for {read}", n.number());
    }
}

/// Every machine bills its whole hit rounded up to 5, less the rest
/// (ADR 0383, by ADR 0262's rule), exactly: nothing high, nothing low.
#[test]
fn a_read_machine_bills_its_reading() {
    for m in Machine::ALL {
        let Some(&(_, read)) = READ.iter().find(|&&(r, _)| r == m) else {
            assert!(UNREAD.contains(&m), "{m:?}: no reading and no estimate");
            continue;
        };
        assert_eq!(m.cost().0, read.div_ceil(5) * 5 - REST, "{m:?}");
    }
    // COWBELL's BUMP 127 worst block, read on 2026-11-16 (ADR 0287).
    assert_eq!(Ticking::CowbellSwept.cost().0, billed(2000));
}

#[test]
fn a_part_bills_its_costliest_machine() {
    let kicks = kicks();
    assert_eq!(kit_bill(&kicks).kernel(), Machine::ToneKick.cost());
    // A Part bills the worst its machines can run up, at any knobs and
    // pitch: the TONE kit's IMPULSE floored and swept, a COWBELL bumped.
    assert_eq!(
        kit_bill(&Kit::tone()).kernel(),
        Ticking::ImpulseFlooredSwept.cost()
    );
    let mut bell = kicks;
    bell.pad_mut(pad(11))
        .set_machine(Machine::ToneCowbell.into());
    assert_eq!(kit_bill(&bell).kernel(), Ticking::CowbellSwept.cost());
    let mut one = kicks;
    one.pad_mut(pad(7)).set_machine(Machine::MetalJingle.into());
    assert_eq!(kit_bill(&one).kernel(), Machine::MetalJingle.cost());
    // No kit read yet: the costliest of all, as `Voice::cost` bills.
    assert_eq!(KitBill::NONE.kernel(), KernelBill::MAX_COST);
    let p = drum_init();
    assert_eq!(
        Voice::drum_cost(&p, &ModState::new(), KitBill::NONE).whole(),
        cost(&p)
    );
    // A hit of a cheaper machine bills under its Part; an ended one, no
    // kernel.
    let part = Voice::drum_cost(&p, &ModState::new(), kit_bill(&Kit::tone()));
    let kick = part.hit(HitKernel::Sounding(KernelBill::Machine(Machine::ToneKick)));
    assert!(kick < part.whole());
    assert_eq!(
        part.hit(HitKernel::Sounding(KernelBill::Ticking(
            Ticking::ImpulseFlooredSwept
        ))),
        part.whole()
    );
    assert_eq!(part.hit(HitKernel::Ended) + Machine::ToneKick.cost(), kick);
}

/// The TONE kit's 12 pads struck 60 ms apart, three times over, on rev V's
/// budget, each key up a block later: every sounding hit is booked at
/// least its machine's whole hit on the unit (`READ`), and only the hits the
/// one steal can't make room for are refused.
#[test]
fn init_drum_roll_stays_in_budget() {
    let mut w = common::drum::locked(&WRITER);
    let mut r = drum_rig(&mut w, &Kit::tone());
    let budget = REV_V_BUDGET;
    let gap = (0.06 * common::SR as f32) as usize / chimera_hal::BLOCK_SIZE;
    let reserved = FxBus::COST.0 + CONTROL_RESERVE.0;
    let (mut most, mut struck, mut refused) = (0, 0, vec![]);
    let tail = 4 * common::SR as usize / chimera_hal::BLOCK_SIZE;
    for blk in 0..36 * gap + tail {
        if blk % gap == 0 && struck < 36 {
            let was = r.inst.allocator().refused();
            r.note_on_vel(0, key(PadId::ALL[struck % 12]), 127);
            if r.inst.allocator().refused() != was {
                refused.push(struck);
            }
            struck += 1;
        }
        r.render(1);
        // A sequencer's gate: each key up a block after its strike.
        if blk % gap == 1 && struck <= 36 {
            r.note_off(0, key(PadId::ALL[(struck - 1) % 12]));
        }
        let slots = r.inst.allocator().slots();
        let mut n = 0;
        for (v, h) in drum_hits(&r.inst) {
            n += 1;
            let c = slots[v].cost().0;
            if let Some(read) = reading(h.pad()) {
                assert!(c >= read, "block {blk}: {:?} {c} for {read}", h.pad());
            }
        }
        let live: u32 = slots
            .iter()
            .filter(|s| !s.dying())
            .map(|s| s.cost().0)
            .sum();
        assert!(
            live + reserved <= budget.as_cost().0,
            "block {blk}: live {live}"
        );
        most = most.max(n);
    }
    // PLAIN IMPULSE read 600 (ADR 0275), no longer billed beside the
    // metals' 1,457: no strike is refused.
    assert_eq!(refused, [], "the strikes refused");
    assert_eq!(r.inst.allocator().refused(), 0);
    assert!(most >= 4, "the roll keeps {most} hits");
}
