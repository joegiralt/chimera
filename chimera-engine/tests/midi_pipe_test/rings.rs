// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

fn data(i: u16) -> CtrlEvent {
    CtrlEvent::Ctl(
        ch((i % 16) as u8),
        Ctl::Data {
            sel: Sel::Nrpn(U14::new(i).unwrap()),
            value: DataValue::Fine(U14::new(16383 - i).unwrap()),
        },
    )
}

#[test]
fn ring_drop_loses_whole_events() {
    let ring: CtrlRing = CtrlRing::new();
    for n in 0..64 {
        assert!(ring.push(data(n)));
    }
    assert!(!ring.push(data(900)));
    assert_eq!(ring.dropped(), 1);
    assert_eq!(ring.pop(), Some(data(0)));
    assert!(ring.push(data(901)), "room freed");
    let all: Vec<_> = ring.drain().collect();
    assert_eq!(all.len(), 64);
    for (i, e) in all[..63].iter().enumerate() {
        assert_eq!(*e, data(i as u16 + 1), "survivor {i} whole");
    }
    assert_eq!(all[63], data(901), "the next one is intact");
    assert_eq!(ring.pop(), None);
}

/// USB's ring takes a host's burst whole: 3,780 B on the unit, 420 note
/// pairs each with a CC, landed between two UI laps. DIN's stays 64.
#[test]
fn usb_ring_takes_a_burst_whole() {
    assert_eq!(CTRL_RING_LEN, 64, "DIN's ring unchanged");
    assert_eq!(core::mem::size_of::<CtrlRing>(), 64 * 8 + 12);
    let ring: CtrlRing<CTRL_USB_LEN> = CtrlRing::new();
    for n in 0..420 {
        assert!(ring.push(data(n)), "CC {n} refused");
    }
    assert_eq!(ring.dropped(), 0);
    assert!(ring.drain().eq((0..420).map(data)), "in order, whole");
}

/// A build with no MIDI map drops the ring unread each pass, so a flood
/// never counts as a drop.
#[test]
fn clear_drops_what_waits_and_frees_the_ring() {
    let ring: CtrlRing = CtrlRing::new();
    for n in 0..64 {
        assert!(ring.push(data(n)));
    }
    ring.clear();
    assert_eq!(ring.pop(), None);
    for n in 0..64 {
        assert!(ring.push(data(n)), "room for a whole ring again");
    }
    assert_eq!(ring.dropped(), 0);
    assert_eq!(ring.pop(), Some(data(0)));
}

/// One drain over both ports: DIN's first, each tagged with its port.
#[test]
fn ports_drain_din_then_usb_tagged() {
    let ports: CtrlPorts = CtrlPorts::new();
    assert!(ports.usb.push(data(10)));
    assert!(ports.din.push(data(1)));
    assert!(ports.usb.push(data(11)));
    assert!(ports.din.push(data(2)));
    let all: Vec<_> = ports.drain().collect();
    assert_eq!(
        all,
        [
            (Port::Din, data(1)),
            (Port::Din, data(2)),
            (Port::Usb, data(10)),
            (Port::Usb, data(11)),
        ]
    );
    assert_eq!(ports.drain().next(), None);
}

#[test]
fn ports_clear_both() {
    let ports: CtrlPorts<64> = CtrlPorts::new();
    assert!(ports.din.push(data(1)) && ports.usb.push(data(2)));
    ports.clear();
    assert_eq!(ports.drain().next(), None);
}

#[test]
fn cc_flood_never_drops_note_ons() {
    let queue = NoteQueue::new();
    let (mut notes, mut audio) = queue.split().unwrap();
    let ring = CtrlRing::new();
    struct Door<'a, 'q> {
        notes: &'a mut chimera_engine::note_queue::NoteProducer<'q>,
        ring: &'a CtrlRing,
    }
    impl Sinks for Door<'_, '_> {
        fn note(&mut self, e: InEvent) -> bool {
            self.notes.push(e)
        }
        fn ctrl(&mut self, e: CtrlEvent) -> bool {
            self.ring.push(e)
        }
    }
    let mut p = DinPipe::new();
    let (mut sent, mut heard) = (0, 0);
    for i in 0..10_000u32 {
        let mut door = Door {
            notes: &mut notes,
            ring: &ring,
        };
        if i % 300 == 0 {
            sent += 1;
            p.feed(&[0x90, 60, 100], &mut door);
        } else {
            p.feed(&[0xB0, 71, (i % 128) as u8], &mut door);
        }
        if i % 64 == 63 {
            while let Some(e) = audio.pop() {
                assert!(matches!(e, InEvent::Note(_)));
                heard += 1;
            }
        }
    }
    while audio.pop().is_some() {
        heard += 1;
    }
    assert!(sent > 0);
    assert_eq!(heard, sent);
    assert_eq!(queue.dropped(), 0);
    assert!(
        ring.dropped() > 0,
        "the undrained ring fills, not the queue"
    );
    assert_eq!(p.stats().refused, 0, "the queue refused nothing");
    assert_eq!(
        u32::from(p.stats().ctrl_refused),
        ring.dropped(),
        "the ring's drops, counted apart"
    );
}

#[test]
fn active_sensing_arms_and_idle_releases_once() {
    let mut p = DinPipe::new();
    let mut r = Rec::default();
    p.idle(&mut r);
    assert!(r.notes.is_empty() && r.ctrl.is_empty(), "never armed");
    p.feed(&[0xFE], &mut r);
    assert!(p.sensing_armed());
    assert!(
        r.notes.is_empty() && r.ctrl.is_empty(),
        "FE is not an event"
    );
    p.idle(&mut r);
    assert_eq!(r.notes.len(), 16);
    for (c, e) in r.notes.iter().enumerate() {
        assert_eq!(
            *e,
            InEvent::Mode(ChannelModeEvent {
                channel: ch(c as u8),
                mode: ChannelMode::NotesOff
            })
        );
    }
    assert_eq!(r.ctrl, [CtrlEvent::SensingLost]);
    assert!(!p.sensing_armed());
    p.idle(&mut r);
    assert_eq!(r.notes.len(), 16, "once per silence");
}
