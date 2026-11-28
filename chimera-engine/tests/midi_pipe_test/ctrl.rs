// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// private #515: a program change reaches the control ring with the bank its CC 0
/// and CC 32 selected, running status and all.
#[test]
fn program_change_reaches_the_ring_with_its_bank() {
    let r = pipe(&[0xC2, 7, 0xB0, 0, 1, 32, 2, 0xC0, 9, 5]);
    let prog = |c: u8, bank: Option<U14>, p: u8| {
        CtrlEvent::Ctl(
            ch(c),
            Ctl::Program {
                bank,
                program: u7(p),
            },
        )
    };
    assert_eq!(
        r.ctrl,
        [
            prog(2, None, 7),
            prog(0, Some(U14::from_parts(u7(1), u7(2))), 9),
            prog(0, None, 5),
        ]
    );
    assert!(r.notes.is_empty());
}

fn arb_sel() -> impl Strategy<Value = Sel> {
    (any::<bool>(), 0..=16383u16).prop_map(|(n, v)| {
        let v = U14::new(v).unwrap();
        if n { Sel::Nrpn(v) } else { Sel::Rpn(v) }
    })
}

fn arb_ctrl() -> impl Strategy<Value = CtrlEvent> {
    let c = (0..16u8).prop_map(|c| Channel::new(c).unwrap());
    let v7 = (0..=127u8).prop_map(|v| U7::new(v).unwrap());
    let free = (0..=119u8).prop_filter_map("free", FreeCc::new);
    prop_oneof![
        (c.clone(), free, v7.clone())
            .prop_map(|(c, cc, value)| CtrlEvent::Ctl(c, Ctl::Cc { cc, value })),
        (c.clone(), arb_sel(), v7.clone()).prop_map(|(c, sel, v)| CtrlEvent::Ctl(
            c,
            Ctl::Data {
                sel,
                value: DataValue::Coarse(v)
            }
        )),
        (c.clone(), arb_sel(), 0..=16383u16).prop_map(|(c, sel, v)| CtrlEvent::Ctl(
            c,
            Ctl::Data {
                sel,
                value: DataValue::Fine(U14::new(v).unwrap())
            }
        )),
        (c.clone(), arb_sel(), any::<bool>()).prop_map(|(c, sel, up)| CtrlEvent::Ctl(
            c,
            Ctl::Step {
                sel,
                dir: if up { Dir::Up } else { Dir::Down }
            }
        )),
        (c.clone(), proptest::option::of(0..=16383u16), v7.clone()).prop_map(|(c, b, program)| {
            CtrlEvent::Ctl(
                c,
                Ctl::Program {
                    bank: b.map(|b| U14::new(b).unwrap()),
                    program,
                },
            )
        }),
        (c, v7.clone()).prop_map(|(c, p)| CtrlEvent::Ctl(c, Ctl::Pressure(p))),
        v7.prop_map(|dev| CtrlEvent::Identity { dev }),
        Just(CtrlEvent::SensingLost),
    ]
}

proptest! {
    #[test]
    fn pack_round_trips(e in arb_ctrl()) {
        prop_assert_eq!(CtrlEvent::unpack(e.pack()), Some(e));
    }

    /// Garbage never panics, and what it reads packs back to itself.
    #[test]
    fn unpack_garbage(w in any::<[u32; 2]>()) {
        if let Some(e) = CtrlEvent::unpack(w) {
            prop_assert_eq!(CtrlEvent::unpack(e.pack()), Some(e));
        }
    }
}

/// Ported from `chimera-core/tests/midi_route_test.rs`: the map's CC
/// number and the ones it never maps.
#[test]
fn cc_newtype_and_reserved() {
    use chimera_engine::midi_in::Cc;
    assert_eq!(Cc::new(127).map(Cc::get), Some(127));
    assert_eq!(Cc::new(128), None);
    let reserved: Vec<u8> = (0..=127)
        .filter(|&n| Cc::new(n).unwrap().is_reserved())
        .collect();
    let want: Vec<u8> = [0, 6, 32, 38, 64]
        .into_iter()
        .chain(96..=101)
        .chain(120..=127)
        .collect();
    assert_eq!(reserved, want);
}

/// DIN's sensing lost lets go of its pedals too, after the NotesOff (private #849).
#[test]
fn din_sensing_lost_lifts_a_held_pedal() {
    let mut din = Din::new();
    din.run(&[0xB2, 64, 127, 0xB5, 64, 127, 0xB5, 64, 0, 0xFE]);
    let mut want = all_notes_off();
    want.push(pedal_up(2));
    assert_eq!(din.run(&[]).0, want, "only the pedal still down");
    din.run(&[0xFE]);
    assert_eq!(din.run(&[]).0, all_notes_off(), "lifted once");
}

/// A silence into a full queue: the NotesOff it can't place count as
/// refused, so status shows them though no byte follows (private #865).
#[test]
fn idle_into_a_full_queue_counts_the_refusal() {
    let mut din = Din::new();
    din.run(&[0xFE]);
    din.fill();
    din.feed(&[]);
    assert_eq!(din.slot.stats().refused, 1);
    let mut usb = Usb::new();
    usb.run(&[0x90, 60, 100]);
    usb.fill();
    usb.lost();
    assert_eq!(usb.slot.stats().refused, 1);
}
