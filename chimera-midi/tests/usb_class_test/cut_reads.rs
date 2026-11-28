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
        get_descriptor(DescriptorKind::Device, 0),
        get_descriptor(DescriptorKind::String, 0),
        get_descriptor(DescriptorKind::String, 1),
        get_descriptor(DescriptorKind::String, 2),
        get_descriptor(DescriptorKind::String, 3),
        get_descriptor(DescriptorKind::String, 4),
        get_descriptor(DescriptorKind::Bos, 0),
        get_status(0, 0),
        get_status(1, 3),
        get_status(2, 0x83),
        GET_CONFIGURATION,
        get_interface(Iface::Playback),
        get_interface(Iface::Console),
        get_config(9),
        // The device, configuration and BOS at another index (private #943).
        get_descriptor(DescriptorKind::Device, 1),
        get_descriptor(DescriptorKind::Configuration, 1),
        get_descriptor(DescriptorKind::Bos, 1),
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

fn set_feature(recipient: u8, feature: u8, index: u8) -> [u8; 8] {
    [recipient, 3, feature, 0, index, 0, 0, 0]
}

/// After the host configured the device, set remote wakeup and halted an
/// endpoint, a read cut short still answers GET_CONFIGURATION, every
/// GET_STATUS and GET_INTERFACE as usb-device would; a reset after it
/// answers as a reset device.
#[test]
fn a_cut_read_keeps_the_device_state_usb_device_keeps() {
    let cfg = bytes(&DUPLEX);
    let set = [
        Step::Setup([0x00, 9, 1, 0, 0, 0, 0, 0]),
        Step::Setup(set_feature(0, 1, 0)),
        Step::Setup(set_feature(2, 0, 0x83)),
        Step::Setup(set_interface(Iface::Playback, 1)),
    ];
    let asks = [
        GET_CONFIGURATION,
        get_status(0, 0),
        get_status(2, 0x83),
        get_status(2, 0x02),
        get_interface(Iface::Playback),
        get_interface(Iface::Capture),
    ];
    for reset in [false, true] {
        let mut clean: Vec<Step> = set.to_vec();
        let mut cut: Vec<Step> = set.to_vec();
        cut.push(Step::Cut(get_config(0x03FF), 3));
        if reset {
            clean.push(Step::Reset);
            cut.push(Step::Reset);
        }
        for (i, &ask) in asks.iter().enumerate() {
            let want = {
                let mut s = clean.clone();
                s.push(Step::Setup(ask));
                static_steps(cfg.clone(), &s).pop().unwrap()
            };
            let mut s = cut.clone();
            s.push(Step::Setup(ask));
            let got = static_steps(cfg.clone(), &s).pop().unwrap();
            assert_eq!(
                (got.sent, got.stalled),
                (want.sent, want.stalled),
                "request {i}, reset {reset}"
            );
        }
    }
}
