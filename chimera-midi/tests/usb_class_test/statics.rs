// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// The shipping and bench layouts as bytes are what usb-device serves
/// today, byte for byte: the static path changes nothing it replaces.
#[test]
fn static_bytes_match_what_usb_device_serves() {
    let bench = StaticLayout {
        cables: CABLES,
        name: NAME,
        eps: EPS,
        audio: None,
    };
    assert_eq!(bytes(&bench), configuration(Layout::Midi, 4));
    let shipping = usb_config::shipping(NAME, EPS.midi_out, EPS.midi_in, 0x84);
    assert_eq!(bytes(&shipping), configuration(Layout::Audio, 5));
    assert_eq!(EPS.cdc, usb_config::CDC);
}

/// The shipping layout served from the static (`serve`), as the firmware
/// does: Linux reads 9 bytes first, then wTotalLength; Windows asks 255
/// first; any wLength past it gets the 249 B whole. Each is the same
/// bytes usb-device serves itself.
#[test]
fn shipping_layout_served_from_the_static_cuts_to_wlength() {
    let want = configuration(Layout::Audio, 5);
    let l = usb_config::shipping(NAME, EPS.midi_out, EPS.midi_in, 0x84);
    let lens = [9u16, 64, 248, 249, 255, 512, 0x03FF];
    let setups: Vec<[u8; 8]> = lens.iter().map(|&n| get_config(n)).collect();
    let a = static_session(bytes(&l), &setups);
    for (n, a) in lens.iter().zip(&a) {
        assert!(!a.stalled, "wLength {n}");
        assert_eq!(
            a.sent,
            want[..usize::from(*n).min(want.len())],
            "wLength {n}"
        );
    }
    // Any other descriptor still falls to usb-device.
    let r = static_session(bytes(&l), &[get_descriptor(DescriptorKind::Device, 0)]);
    assert_eq!(r[0].sent.len(), 18);
}
