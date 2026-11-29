// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// A layout with both streams parsed: six interfaces, one Audio function
/// over four, AudioControl's two chains, the capture's alts, MIDI on 4,
/// the playback's two alts on 5, the feedback's pairing, and full speed's
/// periodic budget with the largest alts on together.
fn parses_whole(c: &[u8], six: bool) {
    assert_eq!(c[4], 6);
    let mut at = 0;
    while at < c.len() {
        assert!(c[at] >= 2);
        at += usize::from(c[at]);
    }
    assert_eq!(at, c.len());
    let d = chain(c);
    let iads: Vec<&&[u8]> = d.iter().filter(|x| x[1] == 0x0B).collect();
    assert_eq!(iads[1][2..5], [2, 4, 0x01]);

    // AudioControl: the header lists 3, MIDI's 4 and 5; its total is the
    // header and four terminals.
    let ac = d.iter().position(|x| x[1] == 4 && x[2] == 2).unwrap();
    let hdr = d[ac + 1];
    assert_eq!(hdr[..5], [11, 0x24, 0x01, 0x00, 0x01]);
    assert_eq!(hdr[7..], [3, 3, 4, 5]);
    let total: usize = d[ac + 1..ac + 6].iter().map(|x| x.len()).sum();
    assert_eq!(usize::from(le16(hdr, 5)), total);
    // Capture: IT 1 (line, L R first) into OT 2 (USB).
    let (it1, ot2, it3, ot4) = (d[ac + 2], d[ac + 3], d[ac + 4], d[ac + 5]);
    let ch = if six { 6 } else { 2 };
    assert_eq!(
        (it1[2], it1[3], le16(it1, 4), it1[7]),
        (0x02, 1, 0x0603, ch)
    );
    assert_eq!(le16(it1, 8), 0x0003);
    assert_eq!((ot2[2], ot2[3], le16(ot2, 4), ot2[7]), (0x03, 2, 0x0101, 1));
    // Playback: IT 3 (USB, stereo) into OT 4 (line: the main out).
    assert_eq!((it3[2], it3[3], le16(it3, 4), it3[7]), (0x02, 3, 0x0101, 2));
    assert_eq!((ot4[2], ot4[3], le16(ot4, 4), ot4[7]), (0x03, 4, 0x0603, 3));

    // Each alt setting: its format's channels and its endpoints.
    let mut alts: Vec<(u8, u8, Vec<&[u8]>)> = Vec::new();
    for x in &d {
        match x[1] {
            4 => alts.push((x[2], x[3], vec![x])),
            _ => {
                if let Some(a) = alts.last_mut() {
                    a.2.push(x)
                }
            }
        }
    }
    let alt = |i: u8, n: u8| &alts.iter().find(|a| (a.0, a.1) == (i, n)).unwrap().2;
    let eps = |v: &Vec<&[u8]>| -> Vec<Vec<u8>> {
        v.iter().filter(|x| x[1] == 5).map(|x| x.to_vec()).collect()
    };
    let channels = |v: &Vec<&[u8]>| v.iter().find(|x| x[1] == 0x24 && x[2] == 2).unwrap()[4];
    for (i, n) in [(3, 0), (5, 0)] {
        assert!(eps(alt(i, n)).is_empty(), "alt 0 takes no bandwidth");
    }
    // MIDIStreaming on 4, its class unchanged.
    assert_eq!(alt(4, 0)[0][5..7], [0x01, 0x03]);
    // Capture alt 1 stereo (and alt 2 six channels), asynchronous IN.
    let s1 = eps(alt(3, 1));
    assert_eq!(channels(alt(3, 1)), 2);
    assert_eq!(
        (s1[0][2], s1[0][3], le16(&s1[0], 4)),
        (0x84, 0x05, uac::PACKET)
    );
    let biggest = if six {
        let s2 = eps(alt(3, 2));
        assert_eq!(channels(alt(3, 2)), 6);
        assert_eq!((s2[0][2], s2[0][3]), (0x84, 0x05));
        assert_eq!(le16(&s2[0], 4), usb_config::SIX_PACKET);
        le16(&s2[0], 4)
    } else {
        assert!(!alts.iter().any(|a| (a.0, a.1) == (3, 2)));
        le16(&s1[0], 4)
    };
    // Playback alt 1: an asynchronous OUT synced by the feedback IN that
    // follows it (Linux: the data's bSynchAddress is the feedback's, the
    // feedback's own is 0, its type isochronous); 3 bytes, 10.14.
    let p = eps(alt(5, 1));
    assert_eq!(channels(alt(5, 1)), 2);
    assert_eq!(p.len(), 2);
    let (data, fb) = (&p[0], &p[1]);
    assert_eq!((data[0], data[2], data[3]), (9, 0x03, 0x05));
    assert_eq!(le16(data, 4), uac_out::PACKET);
    assert_eq!(data[8], fb[2]);
    assert_eq!(
        (fb[0], fb[2] & 0x80, fb[3], le16(fb, 4)),
        (9, 0x80, 0x11, 3)
    );
    assert_eq!((fb[6], fb[7], fb[8]), (1, uac_out::REFRESH, 0));
    // Every interface's bNumEndpoints is what follows it.
    for (i, n, v) in &alts {
        assert_eq!(usize::from(v[0][4]), eps(v).len(), "interface {i} alt {n}");
    }
    // Full speed's periodic budget (USB 2.0 § 5.6.4: 90 % of 1,500 B, 9 B
    // a transaction) with the largest capture, the playback and its
    // feedback on together.
    let periodic = biggest + le16(data, 4) + le16(fb, 4) + 3 * 9;
    assert!(periodic <= 1_350, "{periodic} B a frame");
    // Every endpoint address once in any alt, the capture's in both.
    let mut addrs: Vec<u8> = d
        .iter()
        .filter(|x| x[1] == 5)
        .map(|x| x[2])
        .filter(|&a| a != 0x84)
        .collect();
    let all = addrs.len();
    addrs.sort();
    addrs.dedup();
    assert_eq!(addrs.len(), all);
}

#[test]
fn duplex_layout_parses_whole() {
    parses_whole(&bytes(&DUPLEX), false);
}

#[test]
fn full_layout_parses_whole() {
    parses_whole(&bytes(&FULL), true);
}

/// The host starts and stops the capture and the playback with
/// SET_INTERFACE, each read back; settings past alt 1 stall; MIDI's and
/// AudioControl's only setting is still taken; a bus reset stops both.
#[test]
fn duplex_alt_settings_reach_the_class() {
    let a = static_session(
        bytes(&DUPLEX),
        &[
            set_interface(Iface::Capture, 1),
            set_interface(Iface::Playback, 1),
            get_interface(Iface::Capture),
            get_interface(Iface::Playback),
            set_interface(Iface::Playback, 2),
            set_interface(Iface::Capture, 2),
            get_interface(Iface::Playback),
            set_interface(Iface::Playback, 0),
            get_interface(Iface::Playback),
            set_interface(Iface::MidiStreaming, 0),
            set_interface(Iface::AudioControl, 0),
        ],
    );
    assert!(!a[0].stalled && !a[1].stalled);
    assert_eq!((a[2].sent.clone(), a[3].sent.clone()), (vec![1], vec![1]));
    assert!(a[4].stalled && a[5].stalled, "alt 2 is no setting");
    assert_eq!(a[6].sent, [1]);
    assert!(!a[7].stalled);
    assert_eq!(a[8].sent, [0]);
    assert!(!a[9].stalled && !a[10].stalled);
}
