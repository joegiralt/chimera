// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// DIN's slot carries no held keys: only USB's reads them.
#[test]
fn only_usb_tracks_what_it_holds() {
    // Past the SysEx room, a pipe is under a key set (256 B) three times
    // (AUTO's latch, ADR 0254, and MPE's owed slide, ADR 0252, took it
    // past twice: 520 B with `controller-maps`).
    assert!(
        size_of::<PipeSlot>() - midi_in::SYSEX_LEN < 768,
        "a key set is 256 B"
    );
    assert!(size_of::<UsbSlot>() >= size_of::<PipeSlot>() + 256);
}

#[test]
fn idle_after_fe_releases_all_channels() {
    let mut din = Din::new();
    din.run(&[0x90, 60, 100, 0xFE]);
    assert!(din.slot.sensing_armed(), "the ISR arms the timeout");
    let (notes, ctrl) = din.run(&[]);
    assert_eq!(notes, all_notes_off(), "notes off, not sound off");
    assert_eq!(ctrl, [CtrlEvent::SensingLost]);
    assert!(!din.slot.sensing_armed(), "the ISR disarms");
}

#[test]
fn idle_before_fe_does_nothing() {
    let mut din = Din::new();
    assert!(!din.slot.sensing_armed(), "nothing built, nothing armed");
    assert_eq!(din.run(&[]), (vec![], vec![]), "an unbuilt pipe");
    din.run(&[0x90, 60, 100, 0xF8]);
    assert!(!din.slot.sensing_armed());
    assert_eq!(din.run(&[]), (vec![], vec![]), "no FE yet");
}

#[test]
fn fe_rearms_after_timeout() {
    let mut din = Din::new();
    din.run(&[0xFE]);
    assert_eq!(din.run(&[]).0, all_notes_off());
    assert_eq!(din.run(&[]), (vec![], vec![]), "once per silence");
    din.run(&[0x90, 60, 100]);
    assert!(!din.slot.sensing_armed(), "notes alone don't re-arm");
    din.run(&[0xFE]);
    assert!(din.slot.sensing_armed(), "the next FE does");
    assert_eq!(din.run(&[]).0, all_notes_off());
}

/// USB's detach: every channel let go, sensing armed or not, every time;
/// the UI told only when it let go of something (a host's re-enumeration
/// with nothing down says nothing, private #818).
#[test]
fn lost_releases_every_channel() {
    let mut usb = Usb::new();
    usb.run(&[0x90, 60, 100, 0x99, 36, 100]);
    assert_eq!(usb.lost(), (all_notes_off(), vec![CtrlEvent::SensingLost]));
    assert_eq!(
        usb.lost(),
        (all_notes_off(), vec![]),
        "each transition, told once"
    );
    usb.run(&[0xB0, 64, 127]);
    assert_eq!(usb.lost().1, [CtrlEvent::SensingLost], "a pedal down");
    usb.run(&[0x91, 62, 100, 0xFE]);
    let (notes, ctrl) = usb.lost();
    assert_eq!(notes, all_notes_off(), "armed too");
    assert_eq!(ctrl, [CtrlEvent::SensingLost]);
}

#[test]
fn suspend_lets_go_only_while_usb_holds_a_key() {
    let mut usb = Usb::new();
    assert!(!detach(&mut usb, Left::Suspend), "nothing played yet");
    usb.run(&[0x90, 60, 100, 0x80, 60, 0]);
    assert!(!detach(&mut usb, Left::Suspend), "played and let go");
    usb.run(&[0x90, 60, 100, 0x90, 60, 0]);
    assert!(!usb.slot.holds(), "velocity 0 lets go");
    assert_eq!(usb.take(), (vec![], vec![]), "a DIN-held note survives");
    usb.run(&[0x90, 60, 100, 62, 100, 0x80, 60, 0]);
    assert!(usb.slot.holds(), "62 still down");
    assert!(detach(&mut usb, Left::Suspend));
    assert!(!usb.slot.holds(), "`lost` lets go of all");
    assert!(!detach(&mut usb, Left::Suspend), "nothing since");
}

#[test]
fn channel_mode_clears_what_usb_holds() {
    let mut usb = Usb::new();
    for bytes in [
        &[0x90, 60, 100, 0xB0, 123, 0][..], // All Notes Off
        &[0x91, 60, 100, 0xB1, 120, 0],     // All Sound Off
        &[0x92, 60, 100, 0xB2, 124, 0],     // Omni off: notes off too
        &[0x93, 60, 100, 0xFF],             // Reset: sound off on all
    ] {
        usb.run(bytes);
        assert!(!usb.slot.holds(), "{bytes:?}");
    }
    usb.run(&[0x90, 60, 100, 0xB0, 121, 0]);
    assert!(usb.slot.holds(), "Reset All Controllers lets nothing go");
    usb.run(&[0xB1, 123, 0]);
    assert!(usb.slot.holds(), "another channel's");
}

/// Held keys, not a count a channel: a key let go on another channel, or
/// one never down, lets nothing go.
#[test]
fn a_stray_note_off_keeps_a_held_key() {
    let mut usb = Usb::new();
    usb.run(&[0x90, 60, 100, 0x81, 60, 0]);
    assert!(usb.slot.holds(), "released on another channel");
    usb.run(&[0x80, 61, 0]);
    assert!(usb.slot.holds(), "a key never down");
    usb.run(&[0x90, 60, 100, 0x80, 60, 0]);
    assert!(!usb.slot.holds(), "twice down, once up: let go");
}

#[test]
fn reset_always_lets_go() {
    let mut usb = Usb::new();
    assert!(detach(&mut usb, Left::Reset), "with nothing held too");
    usb.run(&[0x90, 60, 100]);
    assert!(detach(&mut usb, Left::Reset));
}

/// A key the queue refused is not held.
#[test]
fn a_refused_note_on_is_not_held() {
    let mut usb = Usb::new();
    usb.fill();
    usb.feed(&[0x90, 60, 100]);
    assert!(!usb.slot.holds());
}

/// `lost` into a full queue: its NotesOff wait for room, each channel's
/// once, in order, ahead of anything fed since.
#[test]
fn lost_waits_for_room() {
    let mut usb = Usb::new();
    usb.run(&[0x90, 60, 100]);
    usb.fill();
    let (notes, ctrl) = usb.lost();
    assert_eq!(notes.len(), 64, "only the fill");
    assert_eq!(ctrl, [CtrlEvent::SensingLost], "the UI hears it now");
    assert!(usb.slot.owes());
    usb.fill();
    usb.pop(5);
    usb.feed(&[0x91, 62, 100, 0x81, 62, 0]);
    let got = usb.take().0;
    assert_eq!(got[59..], all_notes_off()[..5], "room for 5, no note");
    assert_eq!(
        usb.slot.stats().refused,
        3,
        "the lost, the note fed meanwhile"
    );
    assert!(usb.slot.owes());
    assert_eq!(usb.settle(), all_notes_off()[5..], "the rest");
    assert!(!usb.slot.owes());
    assert_eq!(usb.settle(), [], "once");
}

#[test]
fn a_second_lost_while_owed_does_not_double() {
    let mut usb = Usb::new();
    usb.fill();
    usb.lost();
    usb.fill();
    let (notes, ctrl) = usb.lost();
    assert_eq!(notes.len(), 64);
    assert_eq!(ctrl, [], "nothing held, nothing told");
    assert_eq!(usb.settle(), all_notes_off());
    assert_eq!(usb.settle(), []);
}

/// Owed NotesOff go ahead of what is fed after room frees.
#[test]
fn owed_notes_off_go_first() {
    let mut usb = Usb::new();
    usb.fill();
    usb.lost();
    usb.feed(&[0x90, 60, 100]);
    let mut want = all_notes_off();
    want.push(on(0, 60, 100));
    assert_eq!(usb.take().0, want);
    assert!(usb.slot.holds());
}
