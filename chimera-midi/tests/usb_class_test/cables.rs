// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// The class-specific MIDIStreaming descriptors, each its bytes.
fn ms_descriptors(c: &[u8]) -> Vec<&[u8]> {
    let ms = c
        .windows(3)
        .rposition(|w| w == [7, 0x24, 0x01])
        .expect("an MS header");
    chain(&c[ms..])
}

/// Each layout's cables (ADR 0243): an embedded IN jack a cable, the bulk
/// OUT endpoint naming them in cable order, each its own name; the IN
/// endpoint cable 0's alone. The bench builds' seven, the shipping builds' one.
#[test]
fn every_cable_has_its_jack_and_name() {
    for (layout, interfaces) in [(Layout::Midi, 4), (Layout::Audio, 5)] {
        let c = configuration(layout, interfaces);
        let d = ms_descriptors(&c);
        let jacks = |kind: u8| -> Vec<(u8, u8)> {
            d.iter()
                .filter(|x| x[1] == 0x24 && x[2] == kind && x[3] == 0x01)
                .map(|x| (x[4], *x.last().unwrap()))
                .collect()
        };
        let (ins, outs) = (jacks(0x02), jacks(0x03));
        let n = cable_count(layout == Layout::Audio);
        assert_eq!(ins.len(), usize::from(n));
        assert_eq!(outs.len(), 1);
        let cs: Vec<&[u8]> = d.iter().filter(|x| x[1] == 0x25).copied().collect();
        assert_eq!(cs.len(), 2);
        let (from_host, to_host) = (cs[0], cs[1]);
        assert_eq!(usize::from(from_host[3]), ins.len());
        assert_eq!(
            from_host[4..],
            ins.iter().map(|j| j.0).collect::<Vec<_>>()[..]
        );
        assert_eq!(&to_host[3..], &[1, outs[0].0]);
        let answers = session(
            layout,
            &ins.iter()
                .map(|&(_, i)| get_descriptor(DescriptorKind::String, i))
                .collect::<Vec<_>>(),
        );
        let names: Vec<String> = answers
            .iter()
            .map(|a| {
                assert!(!a.stalled);
                let u: Vec<u16> = a.sent[2..]
                    .chunks(2)
                    .map(|b| u16::from_le_bytes([b[0], b[1]]))
                    .collect();
                String::from_utf16(&u).unwrap()
            })
            .collect();
        let want: Vec<String> = std::iter::once("Chimera".to_string())
            .chain((1..n).map(|p| format!("Chimera Part {p}")))
            .collect();
        assert_eq!(names, want, "{}", n);
    }
}

/// Every Part cable (ADR 0243) beside both streams fits the static: 417
/// B, served whole.
#[test]
fn part_cables_fit_beside_both_streams() {
    let layout = StaticLayout {
        cables: CABLES,
        ..FULL
    };
    let want = bytes(&layout);
    assert_eq!(want.len(), 417);
    assert!(want.len() <= usb_config::BUF);
    let answers = static_session(want.clone(), &[get_config(0x03FF)]);
    assert_eq!(answers[0].sent, want);
}
