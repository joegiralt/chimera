// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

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
        Step::Setup(set_interface(5, 1)),
    ];
    let asks = [
        GET_CONFIGURATION,
        get_status(0, 0),
        get_status(2, 0x83),
        get_status(2, 0x02),
        get_interface(5),
        get_interface(3),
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
