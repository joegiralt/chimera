// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// A pedal down holds: a suspend lets go with the keys up, NotesOff then
/// the pedal lifted.
#[test]
fn suspend_lifts_a_held_pedal() {
    let mut usb = Usb::new();
    usb.run(&[0x90, 60, 100, 0xB0, 64, 127, 0x80, 60, 0]);
    assert!(usb.slot.holds(), "the pedal holds 60");
    assert!(midi_in::lets_go(Left::Suspend, usb.slot.holds()));
    let mut want = all_notes_off();
    want.push(pedal_up(0));
    assert_eq!(usb.lost().0, want);
    assert!(!usb.slot.holds());
    assert!(!detach(&mut usb, Left::Suspend), "lifted once");
}

#[test]
fn reset_lifts_a_held_pedal() {
    let mut usb = Usb::new();
    usb.run(&[0xB2, 64, 127, 0xB5, 64, 64]);
    let mut want = all_notes_off();
    want.extend([pedal_up(2), pedal_up(5)]);
    assert_eq!(usb.lost().0, want, "a reset always calls `lost`");
}

#[test]
fn a_pedal_let_up_or_reset_holds_nothing() {
    let mut usb = Usb::new();
    usb.run(&[0xB0, 64, 127, 0xB0, 64, 63]);
    assert!(!usb.slot.holds(), "below 64 is up");
    usb.run(&[0xB1, 64, 127, 0xB1, 121, 0]);
    assert!(!usb.slot.holds(), "Reset All Controllers lifts it");
    usb.run(&[0xB1, 64, 127, 0xB1, 123, 0]);
    assert!(usb.slot.holds(), "All Notes Off leaves it down");
    usb.lost();
    assert!(!usb.slot.holds());
    usb.run(&[0xB0, 64, 127]);
    usb.fill();
    usb.feed(&[0xB0, 64, 0]);
    assert!(usb.slot.holds(), "a refused pedal-up still holds");
}

/// The pedal-up a full queue refuses is owed after the NotesOff, delivered
/// once, ahead of anything fed since.
#[test]
fn a_pedal_up_waits_for_room() {
    let mut usb = Usb::new();
    usb.run(&[0xB3, 64, 127]);
    usb.fill();
    usb.lost();
    usb.fill();
    usb.pop(16);
    usb.feed(&[0x90, 60, 100]);
    assert_eq!(
        usb.take().0[48..],
        all_notes_off()[..],
        "no room for the pedal"
    );
    assert!(usb.slot.owes());
    assert_eq!(usb.slot.stats().refused, 2, "the lost, the note");
    assert_eq!(usb.settle(), [pedal_up(3)]);
    assert!(!usb.slot.owes());
    assert_eq!(usb.settle(), [], "once");
}

#[test]
fn stats_count_faults_and_refusals() {
    let mut p = DinPipe::new();
    let mut r = Rec::default();
    p.feed(&[0xC2, 7, 0x40, 0xF9], &mut r);
    let s = p.stats();
    assert_eq!(s.faults.undefined, 1);
    assert_eq!(s.faults.orphan, 0);
    r.refuse = true;
    p.feed(&[0x90, 60, 1, 0xB0, 71, 1, 0xB0, 71, 2], &mut r);
    assert_eq!(p.stats().refused, 1, "the note");
    assert_eq!(p.stats().ctrl_refused, 2, "the CCs");
}
