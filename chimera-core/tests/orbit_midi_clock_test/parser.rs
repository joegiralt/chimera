// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// The DIN pipe's note queue for `bytes`.
fn queued(bytes: &[u8]) -> Vec<InEvent> {
    struct Q(Vec<InEvent>);
    impl Sinks for Q {
        fn note(&mut self, e: InEvent) -> bool {
            self.0.push(e);
            true
        }
        fn ctrl(&mut self, _: CtrlEvent) -> bool {
            true
        }
    }
    let mut q = Q(Vec::new());
    DinPipe::new().feed(bytes, &mut q);
    q.0
}

#[test]
fn midi_parser_real_time() {
    let got = queued(&[
        0x90, 60, 0xF8, 100, 0xFA, 62, 0xFB, 0, 0xFC, 0xFE, 0xFF, 64, 0xFE, 90,
    ]);
    let ch = MidiChannel::new(0).unwrap();
    let n = |n, kind| {
        InEvent::Note(NoteEvent {
            channel: ch,
            note: MidiNote::new(n).unwrap(),
            kind,
        })
    };
    let mut want = vec![
        InEvent::Rt(RealTime::Clock),
        n(60, NoteKind::On(Velocity::new(100).unwrap())),
        InEvent::Rt(RealTime::Start),
        InEvent::Rt(RealTime::Continue),
        n(62, NoteKind::Off),
        InEvent::Rt(RealTime::Stop),
    ];
    // 0xFF is System Reset now: every channel's sound off and reset.
    for c in 0..16 {
        for mode in [ChannelMode::SoundOff, ChannelMode::ResetControllers] {
            want.push(InEvent::Mode(ChannelModeEvent {
                channel: MidiChannel::new(c).unwrap(),
                mode,
            }));
        }
    }
    want.push(n(64, NoteKind::On(Velocity::new(90).unwrap())));
    assert_eq!(
        got, want,
        "real-time bytes come out where they fall; running status holds; 0xFE drops"
    );
}

fn note(on: bool, n: u8) -> NoteEvent {
    NoteEvent {
        channel: MidiChannel::new(3).unwrap(),
        note: MidiNote::new(n).unwrap(),
        kind: if on {
            NoteKind::On(Velocity::new(77).unwrap())
        } else {
            NoteKind::Off
        },
    }
}

#[test]
fn real_time_keeps_its_order_in_the_queue() {
    const SRC: SourceId<1> = SourceId::new(0);
    let q: NoteSources<1> = NoteSources::new();
    let (mut producers, mut drain) = q.split().unwrap();
    let mut tx = producers.take(SRC).unwrap();
    let sent = [
        InEvent::Note(note(true, 60)),
        InEvent::Rt(RealTime::Clock),
        InEvent::Note(note(false, 60)),
        InEvent::Rt(RealTime::Start),
    ];
    for e in sent {
        assert!(tx.push(e));
    }
    let mut got = Vec::new();
    drain.drain(|source, event| {
        got.push((source, event));
        Turn::Now
    });
    assert_eq!(got, sent.map(|e| (SRC, e)));
    for b in [0xF8, 0xFA, 0xFB, 0xFC] {
        let [rt] = queued(&[b])[..] else {
            panic!("real-time is queued")
        };
        assert!(tx.push(rt));
        drain.drain(|_, event| {
            assert_eq!(event, rt);
            Turn::Now
        });
    }
}
