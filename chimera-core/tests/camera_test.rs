// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! SETTINGS › PERSONALIZE › CAMERA (ADR 0398): each choice's FRMCTR1
//! bytes, the rates they make by the datasheet's formula, and `init`
//! sending the chosen rate in the table's place.

use chimera_core::block::{Block, DiskCode};
use chimera_core::ui::theme_settings::{Camera, ThemeSettings, frame_rate};
use chimera_hal::panel::{self, FrameRate, Link};

/// The bytes a link carries: each command and its data, in order.
#[derive(Default)]
struct Wire(Vec<(u8, Vec<u8>)>);

impl Link for Wire {
    fn cmd(&mut self, command: u8) {
        self.0.push((command, Vec::new()));
    }
    fn data(&mut self, bytes: &[u8]) {
        self.0.last_mut().unwrap().1.extend_from_slice(bytes);
    }
    fn read(&mut self, _: u8) -> Option<u8> {
        None
    }
    fn reset(&mut self, _: bool) {}
    fn delay_us(&mut self, _: u32) {}
}

fn init_at(rate: FrameRate) -> Vec<(u8, Vec<u8>)> {
    let mut wire = Wire::default();
    panel::init(&mut wire, rate);
    wire.0
}

#[test]
fn each_choice_s_frmctr1_bytes() {
    // DIVA 00 (fosc), RTNA the clocks a line (datasheet V1.11 § 8.3.2).
    assert_eq!(frame_rate(Camera::Off).params(), [0x00, 0x18]);
    assert_eq!(frame_rate(Camera::Hz60).params(), [0x00, 0x10]);
    assert_eq!(frame_rate(Camera::Hz50).params(), [0x00, 0x13]);
    assert_eq!(frame_rate(Camera::Off), FrameRate::STOCK);
}

/// fosc 615 kHz / (RTNA × 324 lines): the datasheet's table, 79 / 119 /
/// 100 Hz. A camera choice puts two whole frames in its 1/60 or 1/50 s
/// exposure; OFF puts 1.32 in 1/60 s.
#[test]
fn the_rates_fill_the_exposure_whole() {
    let mhz = |camera| frame_rate(camera).nominal_mhz();
    assert_eq!(mhz(Camera::Off) / 1000, 79);
    assert_eq!(mhz(Camera::Hz60) / 1000, 118);
    assert_eq!(mhz(Camera::Hz50) / 1000, 99);
    // Frames per exposure, in thousandths, within 1.5 % of two.
    let per = |camera, shutter_hz: u32| mhz(camera) / shutter_hz;
    assert!((1970..=2000).contains(&per(Camera::Hz60, 60)));
    assert!((1990..=2000).contains(&per(Camera::Hz50, 50)));
}

/// OFF's init is the one the panel has always had, byte for byte; each
/// choice changes FRMCTR1's parameters alone, in the same place.
#[test]
fn init_sends_the_chosen_rate_in_the_table_s_place() {
    let stock = init_at(FrameRate::STOCK);
    let b1: Vec<_> = stock
        .iter()
        .filter(|(command, _)| *command == 0xB1)
        .collect();
    assert_eq!(b1, [&(0xB1, vec![0x00, 0x18])]);
    for camera in Camera::ALL {
        let got = init_at(frame_rate(camera));
        assert_eq!(got.len(), stock.len());
        for (sent, was) in got.iter().zip(&stock) {
            if was.0 == 0xB1 {
                let want = (0xB1, frame_rate(camera).params().to_vec());
                assert_eq!(*sent, want, "{camera:?}");
            } else {
                assert_eq!(sent, was, "{camera:?}");
            }
        }
    }
}

#[test]
fn set_frame_rate_is_one_frmctr1() {
    let mut wire = Wire::default();
    panel::set_frame_rate(&mut wire, frame_rate(Camera::Hz50));
    assert_eq!(wire.0, [(0xB1, vec![0x00, 0x13])]);
}

/// Disk codes are frozen: OFF 0, 60 HZ 1, 50 HZ 2; anything else is no
/// CAMERA, and the setting keeps what it had.
#[test]
fn camera_codes_are_frozen_and_checked() {
    for (camera, code, ident) in [
        (Camera::Off, 0, "OFF"),
        (Camera::Hz60, 1, "60HZ"),
        (Camera::Hz50, 2, "50HZ"),
    ] {
        assert_eq!(camera.disk_code(), code);
        assert_eq!(camera.disk_ident(), ident);
        assert_eq!(Camera::from_disk_code(code), Some(camera));
    }
    assert_eq!(Camera::from_disk_code(3), None);
    let mut theme = ThemeSettings::DEFAULT;
    assert_eq!(theme.camera, Camera::Off, "the default is today's refresh");
    assert!(theme.set_enum_code(ThemeSettings::CAMERA, 1));
    assert_eq!(theme.camera, Camera::Hz60);
    assert!(!theme.set_enum_code(ThemeSettings::CAMERA, 0xFF));
    assert_eq!(theme.camera, Camera::Hz60);
}
