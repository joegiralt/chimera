// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// USB cable n is Part n's, on the channel the UI last gave it (private #840);
/// cable 0 and any past the Parts are no Part's.
#[test]
fn a_part_cable_plays_on_its_parts_channel() {
    use chimera_engine::midi_in::PartChannels;
    use chimera_midi::usb::unpack;
    let cable = |n: u8| unpack([n << 4 | 0x09, 0x90, 60, 100]).unwrap().0;
    let parts = PartChannels::new();
    assert_eq!(parts.of_cable(cable(0)), None);
    assert_eq!(parts.of_cable(cable(1)), Some(ch(0)), "the default");
    parts.set(2, ch(9));
    assert_eq!(parts.of_cable(cable(3)), Some(ch(9)));
    assert_eq!(parts.of_cable(cable(6)), Some(ch(5)));
    assert_eq!(parts.of_cable(cable(7)), None);
}

/// A Part cable's message between cable 0's SysEx packets goes past the
/// shared parser: the SysEx arrives whole, the note plays (private #840 review).
#[test]
fn a_part_cable_message_never_cuts_cable_zeros_sysex() {
    let mut usb = Usb::new();
    usb.feed(&[0xF0, 0x7E, 0x7F]);
    let mut out = DinSinks {
        notes: &mut usb.notes,
        ctrl: usb.ring,
        sysex: None,
    };
    usb.slot.feed_msg(&[0x92, 60, 100], &mut out);
    let (notes, ctrl) = usb.run(&[0x06, 0x01, 0xF7]);
    assert_eq!(notes, [on(2, 60, 100)]);
    assert!(
        ctrl.iter().any(|e| matches!(e, CtrlEvent::Identity { .. })),
        "{ctrl:?}"
    );
}

#[cfg(feature = "tuning")]
#[test]
fn mts_retunes_the_mts_table() {
    use chimera_engine::tuning::TUNINGS;
    // A Part that follows MTS plays it: key 61 to 61.5, then a bulk dump
    // sized past the old 32 B buffer sets every key.
    TUNINGS.follow_mts(5, true);
    let r = pipe(&[0xF0, 0x7F, 0x7F, 8, 2, 0, 1, 61, 61, 0x40, 0, 0xF7]);
    assert!(r.ctrl.is_empty());
    assert_eq!(TUNINGS.offset(5, 61), 0.5);
    let mut b = vec![0x7E, 0x7F, 8, 1, 0];
    b.extend_from_slice(&[b' '; 16]);
    for k in 0..128u8 {
        b.extend_from_slice(&[k, 0x10, 0]);
    }
    b.push(b.iter().fold(0, |a, x| a ^ x) & 0x7F);
    let mut m = vec![0xF0];
    m.extend(b);
    m.push(0xF7);
    pipe(&m);
    assert_eq!(TUNINGS.offset(5, 61), 0.125);
    assert_eq!(TUNINGS.offset(5, 0), 0.125);
    TUNINGS.follow_mts(5, false);
    assert_eq!(TUNINGS.offset(5, 61), 0.0);
}

/// private #884: DIN's slot says when it owes (a refused wheel, a silence's
/// NotesOff), so its shell retries with no byte to come: an empty feed,
/// as the ISR's retry calls it, lands it and clears the debt.
#[test]
fn din_owes_until_an_empty_feed_lands_it() {
    let mut din = Din::new();
    assert!(!din.slot.owes());
    din.run(&[0xB0, 1, 10]);
    din.fill();
    din.feed(&[0xB0, 1, 0]);
    assert!(din.slot.owes(), "the refused wheel is owed");
    din.take();
    let mut out = DinSinks {
        notes: &mut din.notes,
        ctrl: din.ring,
        sysex: None,
    };
    midi_in::feed(&mut din.slot, &[], &mut out);
    assert_eq!(din.take().0, [expr(0, Expr::Wheel(u7(0)))]);
    assert!(!din.slot.owes());
    // A silence's NotesOff into a full queue: owed too.
    din.run(&[0xFE]);
    din.fill();
    din.feed(&[]);
    assert!(din.slot.owes());
    din.take();
    let mut out = DinSinks {
        notes: &mut din.notes,
        ctrl: din.ring,
        sysex: None,
    };
    midi_in::feed(&mut din.slot, &[], &mut out);
    assert_eq!(din.take().0.len(), 16, "every channel's NotesOff");
    assert!(!din.slot.owes());
}
