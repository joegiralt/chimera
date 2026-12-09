// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// What Part 1's hit on `key` books for its kernel: its booking less a
/// lone KICK's on the same kit, plus the KICK's machine.
fn kernel_booked(w: &mut KitWriter, kit: &Kit, key: u8, after: usize) -> Option<u32> {
    let mut k = drum_rig(w, kit);
    k.note_on_vel(0, self::key(pad(1)), 127);
    let rest = booked(&k, self::key(pad(1))).0 - Machine::ToneKick.cost().0;
    let mut r = drum_rig(w, kit);
    r.note_on_vel(0, key, 127);
    r.render(after);
    slot_for(&r, key).map(|v| r.inst.allocator().slots()[v].cost().0 - rest)
}

/// private #991: a COWBELL at BUMP 127 is booked its sweep head's worst block
/// (about 2,000 over idle on the unit, 2026-11-16) while its pulses render
/// a sample at a time, then its plateau (600–700) once the sweep is
/// spent; at BUMP 0 (INIT) its plateau from the strike.
#[test]
fn a_bumped_cowbell_bills_its_head_then_its_plateau() {
    let mut w = common::drum::locked(&WRITER);
    let bell = key(pad(11));
    let mut k = Kit::DEFAULT;
    k.pad_mut(pad(11)).knobs_mut().set(Knob::B, at(127));
    assert_eq!(
        kernel_booked(&mut w, &k, bell, 0),
        Some(Machine::ToneCowbell.cost().0)
    );
    k.pad_mut(pad(11)).knobs_mut().set(Knob::H, at(127));
    assert_eq!(kernel_booked(&mut w, &k, bell, 0), Some(billed(2000)));
    assert_eq!(kernel_booked(&mut w, &k, bell, 1), Some(billed(2000)));
    // 200 ms on, the 6 ms bump is spent.
    assert_eq!(
        kernel_booked(&mut w, &k, bell, SR_BLOCKS / 5),
        Some(Machine::ToneCowbell.cost().0)
    );
}

/// private #991: a PLAIN IMPULSE at SWEEP 64 is booked its sweeping pulse
/// (estimated 1,300) until the sweep is spent, then its plateau (600).
#[test]
fn a_swept_impulse_bills_its_sweep_then_its_plateau() {
    let mut w = common::drum::locked(&WRITER);
    let imp = key(pad(3));
    let mut k = Kit::DEFAULT;
    k.pad_mut(pad(3)).knobs_mut().set(Knob::B, at(127));
    assert_eq!(
        kernel_booked(&mut w, &k, imp, 0),
        Some(Machine::PlainImpulse.cost().0)
    );
    k.pad_mut(pad(3)).knobs_mut().set(Knob::C, at(64));
    assert_eq!(kernel_booked(&mut w, &k, imp, 0), Some(billed(1300)));
    assert_eq!(
        kernel_booked(&mut w, &k, imp, SR_BLOCKS / 5),
        Some(Machine::PlainImpulse.cost().0)
    );
}

/// private #991: an IMPULSE whose WIDTH floors at its pitch renders a sample at a
/// time for as long as it sounds (`Pulse::sweep`), at full SWEEP dearer
/// still, and a sweep floors it while its head is high enough: TONAL on
/// it, 2 kHz (an octave up) at full WIDTH. Desktop timing
/// puts it near a 2,000 reading, 2,700 with SWEEP 127, both estimates
/// pending the unit (ADR 0287).
#[test]
fn a_floored_impulse_bills_its_floor_and_its_sweep() {
    let mut w = common::drum::locked(&WRITER);
    let mut k = Kit::DEFAULT;
    k.set_tonal(Tonal::Pad(pad(3)));
    let knobs = k.pad_mut(pad(3)).knobs_mut();
    for (kn, v) in [(Knob::A, 127), (Knob::B, 127), (Knob::G, 127)] {
        knobs.set(kn, at(v));
    }
    assert_eq!(
        kernel_booked(&mut w, &k, 60, 0),
        Some(Machine::PlainImpulse.cost().0)
    );
    assert_eq!(kernel_booked(&mut w, &k, 72, 0), Some(billed(2000)));
    assert_eq!(
        kernel_booked(&mut w, &k, 72, SR_BLOCKS / 5),
        Some(billed(2000))
    );
    let knobs = k.pad_mut(pad(3)).knobs_mut();
    knobs.set(Knob::C, at(127));
    knobs.set(Knob::D, at(30));
    assert_eq!(kernel_booked(&mut w, &k, 72, 0), Some(billed(2700)));
    assert_eq!(
        kernel_booked(&mut w, &k, 72, SR_BLOCKS / 2),
        Some(billed(2000))
    );
    // At its tuned pitch the sweep's head floors it, its tail doesn't.
    assert_eq!(kernel_booked(&mut w, &k, 60, 0), Some(billed(2700)));
    assert_eq!(
        kernel_booked(&mut w, &k, 60, SR_BLOCKS / 2),
        Some(Machine::PlainImpulse.cost().0)
    );
    // The dearest bill there is: a DRUM voice's with no kit read.
    assert_eq!(KernelBill::MAX_COST.0, billed(2700));
}

/// ADR 0318: pad 5 on LADDER struck, then its pad turned NONE: the hit
/// rings on and keeps LADDER's bill until it ends (`ringing_kits`, private #977),
/// though the kit's bill no longer folds the pad.
#[test]
fn a_ringing_hit_whose_pad_turns_none_keeps_its_bill() {
    let mut w = common::drum::locked(&WRITER);
    let ladder = pad5_on(FilterKind::Ladder);
    let mut r = drum_rig(&mut w, &ladder);
    r.note_on_vel(0, key(pad(5)), 127);
    r.render(2);
    let struck = booked(&r, key(pad(5)));
    let mut none = ladder;
    none.pad_mut(pad(5)).set_machine(PadMachine::None);
    w.publish(PartId::ALL[0], &none);
    // The publish's decode and glide blocks (private #962), then the hit as struck.
    r.render(2);
    let mut blocks = 0;
    while sounding(&r).contains(&pad(5)) {
        assert_eq!(booked(&r, key(pad(5))), struck, "block {blocks}");
        r.render(1);
        blocks += 1;
        assert!(blocks < 4000, "pad 5 ends");
    }
    assert!(blocks > 4, "rang {blocks} blocks");
}

/// The hits Part 1 holds after `n` STACK KICKs a block apart on rev V.
fn kicks_held(kit: &Kit, n: usize) -> usize {
    let mut w = common::drum::locked(&WRITER);
    let mut r = drum_rig(&mut w, kit);
    for _ in 0..n {
        r.note_on_vel(0, key(pad(1)), 127);
        r.render(1);
    }
    r.inst
        .allocator()
        .slots()
        .iter()
        .filter(|s| s.part() == Some(PartId::ALL[0]) && !s.dying())
        .count()
}

/// ADR 0318: the dear pad set NONE frees its shape, mods and gate from
/// every hit's bill (each hit bills its own kernel, ADR 0287): the KICKs
/// it held back fit one more.
#[test]
fn a_none_dear_pad_admits_another_hit() {
    let mut dear = Kit::DEFAULT;
    dear.pad_mut(pad(1)).set_retrig(Retrig::Stack);
    let s = dear.pad_mut(pad(7)).sound_mut();
    s.filter_mut().set_kind(FilterKind::Ladder);
    route(s, 0, RouteSource::Lfo, RouteDest::Cutoff, 40);
    s.amp_mut().set_gate(lpg::Knobs::of([0.5, 0.0, 0.0]));
    let mut none = dear;
    none.pad_mut(pad(7)).set_machine(PadMachine::None);
    let n = 2 * chimera_core::hw::MAX_VOICES;
    let (d, f) = (kicks_held(&dear, n), kicks_held(&none, n));
    assert!(f > d, "NONE {f} hits, dear {d}");
}
