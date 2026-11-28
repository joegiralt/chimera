// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Notes, bend, the pedal, channel mode (120, 121, 123) and clock, with
/// running status, note-on velocity 0, real-time inside messages, other CCs
/// (not queued) and bytes the old parser also drops.
const OLD_ROUTE_CORPUS: &[u8] = &[
    0x90, 60, 100, 64, 90, 60, 0, // running status, vel 0 = off
    0x80, 64, 40, //
    0xE0, 0x00, 0x40, 0x7F, 0x7F, // bend centre, then max
    0xB0, 64, 127, 64, 0, // pedal down, up
    0xB1, 71, 33, // free CC: not the queue's
    0x91, 0xF8, 62, 0xF8, 99, // clock inside a message
    0xFA, 0xFB, 0xFC, 0xF8, // transport
    0xB2, 120, 0, 121, 0, 123, 0, // mode, running status
    0xC0, 5, // program: not the queue's
    0xD0, 50,   // pressure: not the queue's
    0xFE, // active sensing: not the queue's
    0x93, 70, 80, 0x83, 70, 0,
];

/// What the old `MidiParser` + `route` queued for `OLD_ROUTE_CORPUS`,
/// recorded from it before it was deleted (Task 8, ruling R5).
fn old_route_queued() -> Vec<InEvent> {
    let bend = |value| {
        InEvent::Bend(BendEvent {
            channel: ch(0),
            value,
        })
    };
    let pedal = |down| {
        InEvent::Sustain(SustainEvent {
            channel: ch(0),
            down,
        })
    };
    vec![
        on(0, 60, 100),
        on(0, 64, 90),
        off(0, 60),
        off(0, 64),
        bend(0),
        bend(8191),
        pedal(true),
        pedal(false),
        InEvent::Rt(RealTime::Clock),
        InEvent::Rt(RealTime::Clock),
        on(1, 62, 99),
        InEvent::Rt(RealTime::Start),
        InEvent::Rt(RealTime::Continue),
        InEvent::Rt(RealTime::Stop),
        InEvent::Rt(RealTime::Clock),
        mode(2, ChannelMode::SoundOff),
        mode(2, ChannelMode::ResetControllers),
        mode(2, ChannelMode::NotesOff),
        // PRESSURE's source (private #514); the map hears it too.
        expr(0, Expr::Pressure(u7(50))),
        on(3, 70, 80),
        off(3, 70),
    ]
}

#[test]
fn pipe_matches_old_route_for_notes_bend_sustain_clock() {
    let want = old_route_queued();
    let r = pipe(OLD_ROUTE_CORPUS);
    assert_eq!(r.notes, want);
    // The old route's one CC (71 on channel 2) rides the ring; Reset All
    // Controllers its own event (ADR 0263); pressure is new there, and so
    // is the program change (private #515).
    let ccs: Vec<_> = r
        .ctrl
        .iter()
        .filter(|e| matches!(e, CtrlEvent::Ctl(_, Ctl::Cc { .. })))
        .collect();
    assert_eq!(
        ccs,
        [&CtrlEvent::Ctl(
            ch(1),
            Ctl::Cc {
                cc: FreeCc::new(71).unwrap(),
                value: u7(33)
            }
        )]
    );
    assert!(r.ctrl.contains(&CtrlEvent::Reset(ch(2))));
    assert_eq!(
        r.ctrl.len(),
        4,
        "and the program and pressure: {:?}",
        r.ctrl
    );
    // The same bytes in awkward slices: the pipe keeps state across `feed`s.
    let mut p = DinPipe::new();
    let mut r = Rec::default();
    for b in OLD_ROUTE_CORPUS.chunks(3) {
        p.feed(b, &mut r);
    }
    assert_eq!(r.notes, want);
}

/// Ported from `chimera-core/tests/midi_route_test.rs`' `route_splits_ccs`:
/// notes, bend, the pedal and clock queue; a free CC rides the ring. CC 0
/// (which the old route rang) is bank select now, held for a program.
#[test]
fn pipe_splits_ccs_from_the_queue() {
    let r = pipe(&[0x90, 60, 100, 0xE0, 100, 0x40, 0xB0, 64, 127, 0xF8]);
    assert_eq!(r.notes.len(), 4);
    assert!(r.ctrl.is_empty());
    for n in [71, 7] {
        let r = pipe(&[0xB0, n, 33]);
        assert!(r.notes.is_empty());
        assert_eq!(
            r.ctrl,
            [CtrlEvent::Ctl(
                ch(0),
                Ctl::Cc {
                    cc: FreeCc::new(n).unwrap(),
                    value: u7(33)
                }
            )]
        );
    }
    let r = pipe(&[0xB0, 0, 33]);
    assert!(r.notes.is_empty() && r.ctrl.is_empty(), "bank select");
}

#[test]
fn cc_124_127_are_notes_off() {
    for n in 124..=127u8 {
        let r = pipe(&[0xB3, n, 0]);
        assert_eq!(
            r.notes,
            [InEvent::Mode(ChannelModeEvent {
                channel: ch(3),
                mode: ChannelMode::NotesOff
            })],
            "cc {n}"
        );
        assert!(r.ctrl.is_empty());
    }
    let r = pipe(&[0xB3, 122, 127]);
    assert!(
        r.notes.is_empty() && r.ctrl.is_empty(),
        "local control: nothing"
    );
}

#[test]
fn reset_is_sound_off_and_reset_on_all_channels() {
    let r = pipe(&[0xFF]);
    assert_eq!(r.notes.len(), 32);
    for c in 0..16u8 {
        for mode in [ChannelMode::SoundOff, ChannelMode::ResetControllers] {
            let want = InEvent::Mode(ChannelModeEvent {
                channel: ch(c),
                mode,
            });
            assert!(r.notes.contains(&want), "ch {c} {mode:?}");
        }
    }
    assert!(r.ctrl.is_empty());
    // It forgets the NRPN selected: the data entry after it is inert.
    let r = pipe(&[0xB0, 99, 1, 98, 2, 0xFF, 0xB0, 6, 9]);
    assert!(r.ctrl.is_empty(), "{:?}", r.ctrl);
}

/// A Reset into a busy queue: each channel whose SoundOff it refused is
/// owed a NotesOff, and each whose pedal was down a pedal-up, so no note
/// sticks (private #820).
#[test]
fn a_reset_refused_owes_notes_off() {
    let mut usb = Usb::new();
    usb.run(&[0xB7, 64, 127]); // channel 7's pedal down
    usb.fill();
    usb.pop(10); // room for ch 0..=4's two events
    usb.feed(&[0xFF]);
    usb.take();
    let mut want: Vec<_> = (5..16).map(|c| mode(c, ChannelMode::NotesOff)).collect();
    want.push(InEvent::Sustain(SustainEvent {
        channel: ch(7),
        down: false,
    }));
    assert_eq!(usb.settle(), want);
    assert_eq!(usb.settle(), [], "once");
}

#[test]
fn nrpn_arrives_as_one_event() {
    let r = pipe(&[0xB0, 99, 1, 98, 2, 6, 0x40]);
    assert!(r.notes.is_empty());
    assert_eq!(
        r.ctrl,
        [CtrlEvent::Ctl(
            ch(0),
            Ctl::Data {
                sel: Sel::Nrpn(U14::from_parts(u7(1), u7(2))),
                value: DataValue::Coarse(u7(0x40)),
            }
        )]
    );
    let r = pipe(&[0xB5, 71, 9]);
    assert_eq!(
        r.ctrl,
        [CtrlEvent::Ctl(
            ch(5),
            Ctl::Cc {
                cc: FreeCc::new(71).unwrap(),
                value: u7(9)
            }
        )]
    );
}

#[test]
fn identity_request_raises_identity() {
    for dev in [0x7F, 0x00] {
        let r = pipe(&[0xF0, 0x7E, dev, 0x06, 0x01, 0xF7]);
        assert_eq!(r.ctrl, [CtrlEvent::Identity { dev: u7(dev) }]);
    }
    let r = pipe(&[0xF0, 0x7E, 0x05, 0x06, 0x01, 0xF7]);
    assert!(r.ctrl.is_empty(), "another device's request");
}
