// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// usb-device 0.3.2 keeps a static reply (`accept_in_static`) until its
/// data stage ends; a reset, a new SETUP or a host that stops reading
/// leaves it set, and usb-device's next buffered reply would send its
/// bytes. After a configuration read cut short, then after a reset too,
/// every other request is answered as on a device that was never cut.
#[test]
fn a_configuration_read_cut_short_answers_nothing_else_with_its_bytes() {
    let cfg = bytes(&DUPLEX);
    let asks = [
        get_descriptor(1, 0),
        get_descriptor(3, 0),
        get_descriptor(3, 1),
        get_descriptor(3, 2),
        get_descriptor(3, 3),
        get_descriptor(3, 4),
        get_descriptor(0x0F, 0),
        get_status(0, 0),
        get_status(1, 3),
        get_status(2, 0x83),
        GET_CONFIGURATION,
        get_interface(5),
        get_interface(0),
        get_config(9),
        // The device, configuration and BOS at another index (private #943).
        get_descriptor(1, 1),
        get_descriptor(2, 1),
        get_descriptor(0x0F, 1),
    ];
    let clean = static_session(cfg.clone(), &asks);
    assert_eq!(clean[0].sent.len(), 18);
    assert_eq!(clean[13].sent, cfg[..9]);
    for before in [
        vec![Step::Cut(get_config(0x03FF), 2)],
        vec![Step::Cut(get_config(0x03FF), 2), Step::Reset],
        vec![Step::Cut(get_config(0x03FF), 40), Step::Reset],
    ] {
        for (i, &ask) in asks.iter().enumerate() {
            let mut steps = before.clone();
            steps.push(Step::Setup(ask));
            let got = static_steps(cfg.clone(), &steps).pop().unwrap();
            assert_eq!(got.stalled, clean[i].stalled, "request {i}");
            assert_eq!(got.sent, clean[i].sent, "request {i} after a cut read");
        }
    }
}

/// The shipping layout with playback: 332 B, past the 256-B buffer,
/// served whole through usb-device's own poll and cut to each wLength
/// (Linux asks 9 first, Windows 255).
#[test]
fn duplex_layout_reaches_the_host_past_the_control_buffer() {
    let want = bytes(&DUPLEX);
    assert_eq!(want.len(), 332);
    assert!(want.len() > CONTROL_BUF);
    assert_eq!(usize::from(le16(&want, 2)), want.len());
    let lens = [9u16, 255, 331, 332, 512, 0x03FF];
    let a = static_session(
        want.clone(),
        &lens.iter().map(|&n| get_config(n)).collect::<Vec<_>>(),
    );
    for (n, a) in lens.iter().zip(&a) {
        assert!(!a.stalled, "wLength {n}");
        assert_eq!(
            a.sent,
            want[..usize::from(*n).min(want.len())],
            "wLength {n}"
        );
    }
}

/// The full layout: 375 B, served whole.
#[test]
fn full_layout_reaches_the_host_past_the_control_buffer() {
    let want = bytes(&FULL);
    assert_eq!(want.len(), 375);
    let a = static_session(want.clone(), &[get_config(9), get_config(0x03FF)]);
    assert!(!a[0].stalled && !a[1].stalled);
    assert_eq!(a[0].sent, want[..9]);
    assert_eq!(a[1].sent, want);
}

/// Every Part cable (ADR 0243) beside both streams fits the static: 417
/// B, served whole.
#[test]
fn part_cables_fit_beside_both_streams() {
    let l = StaticLayout {
        cables: CABLES,
        ..FULL
    };
    let want = bytes(&l);
    assert_eq!(want.len(), 417);
    assert!(want.len() <= usb_config::BUF);
    let a = static_session(want.clone(), &[get_config(0x03FF)]);
    assert_eq!(a[0].sent, want);
}
