// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// INIT DRUM's pads struck alone on the unit, whole voice over idle,
/// cycles a sample (`.superpowers/sdd/2026-11-14-drum-perf/
/// unit-costs-9c2cfd1d.md`: rev V, build 9c2cfd1d, 2026-11-14). Pad 8, the
/// closed hat, ended inside the window and read nothing; pads 3 and 12
/// ended inside it too, so read low. JINGLE, SINE and NOISE are not in
/// INIT DRUM: unmeasured, so not here. Pads 3 and 11 re-read on eb442a48,
/// 2026-11-16 (ADR 0275); pad 11 at INIT's BUMP 0 (ADR 0287).
const READ: [(u8, u32); 11] = [
    (1, 800),
    (2, 800),
    (3, 600),
    (4, 600),
    (5, 700),
    (6, 700),
    (7, 700),
    (9, 1400),
    (10, 1400),
    (11, 700),
    (12, 300),
];

/// The unit's reading of INIT DRUM's pad `n`.
fn reading(n: PadId) -> Option<u32> {
    READ.iter().find(|&&(p, _)| pad(p) == n).map(|&(_, r)| r)
}

/// Each INIT DRUM pad, struck alone through the admission on rev V, is
/// booked at least its unit reading × 1.1 (ADR 0056's margin).
#[test]
fn every_pad_books_its_reading() {
    let mut w = common::drum::locked(&WRITER);
    for (n, read) in READ {
        let mut r = drum_rig(&mut w, &Kit::DEFAULT);
        let k = key(pad(n));
        r.note_on_vel(0, k, 127);
        let c = booked(&r, k).0;
        assert!(c * 10 >= read * 11, "pad {n}: {c} for {read} × 1.1");
    }
}

/// A machine the unit read bills `ceil(1.1 × reading) − 83` (ADR 0274),
/// exactly: nothing high, nothing low. Pad 12 (BODY SHAKER) read low and
/// is an estimate, so it is out.
#[test]
fn a_read_machine_bills_its_reading() {
    for (n, read) in READ.into_iter().filter(|&(n, _)| n != 12) {
        let m = Kit::DEFAULT.pad(pad(n)).machine().machine().unwrap();
        assert_eq!(m.cost().0, (read * 11).div_ceil(10) - 83, "pad {n}");
    }
    // COWBELL's BUMP 127 worst block, read the same day (ADR 0287).
    assert_eq!(Ticking::CowbellSwept.cost().0, billed(2000));
}

#[test]
fn a_part_bills_its_costliest_machine() {
    let kicks = kicks();
    assert_eq!(kit_bill(&kicks).kernel(), Machine::ToneKick.cost());
    // A Part bills the worst its machines can run up, at any knobs and
    // pitch: INIT's IMPULSE floored and swept, a COWBELL bumped.
    assert_eq!(
        kit_bill(&Kit::DEFAULT).kernel(),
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
    let part = Voice::drum_cost(&p, &ModState::new(), kit_bill(&Kit::DEFAULT));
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

/// INIT DRUM's 12 pads struck 60 ms apart, three times over, on rev V's
/// budget, each key up a block later: every sounding hit is booked at
/// least its pad's unit reading × 1.1 (`READ`), and only the hits the
/// one steal can't make room for are refused.
#[test]
fn init_drum_roll_stays_in_budget() {
    let mut w = common::drum::locked(&WRITER);
    let mut r = drum_rig(&mut w, &Kit::DEFAULT);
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
                assert!(
                    c * 10 >= read * 11,
                    "block {blk}: {:?} {c} for {read}",
                    h.pad()
                );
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
