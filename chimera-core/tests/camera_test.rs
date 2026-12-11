// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! SETTINGS › PERSONALIZE › CAMERA (ADR 0391): each choice's FRMCTR1
//! bytes, the rates they make by the datasheet's formula, and `init`
//! sending the chosen rate in the table's place.

use chimera_core::block::{Block, DiskCode};
use chimera_core::ui::theme_settings::{Camera, ThemeSettings, frame_rate};
use chimera_hal::panel::{self, FrameRate, Link};

/// The bytes a link carries: each command and its data, in order.
#[derive(Default)]
struct Wire(Vec<(u8, Vec<u8>)>);

impl Link for Wire {
    fn cmd(&mut self, c: u8) {
        self.0.push((c, Vec::new()));
    }
    fn data(&mut self, d: &[u8]) {
        self.0.last_mut().unwrap().1.extend_from_slice(d);
    }
    fn read(&mut self, _: u8) -> Option<u8> {
        None
    }
    fn reset(&mut self, _: bool) {}
    fn delay_us(&mut self, _: u32) {}
}

fn init_at(rate: FrameRate) -> Vec<(u8, Vec<u8>)> {
    let mut w = Wire::default();
    panel::init(&mut w, rate);
    w.0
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
    let mhz = |c| frame_rate(c).nominal_mhz();
    assert_eq!(mhz(Camera::Off) / 1000, 79);
    assert_eq!(mhz(Camera::Hz60) / 1000, 118);
    assert_eq!(mhz(Camera::Hz50) / 1000, 99);
    // Frames per exposure, in thousandths, within 1.5 % of two.
    let per = |c, shutter_hz: u32| mhz(c) / shutter_hz;
    assert!((1970..=2000).contains(&per(Camera::Hz60, 60)));
    assert!((1990..=2000).contains(&per(Camera::Hz50, 50)));
}

/// OFF's init is the one the panel has always had, byte for byte; each
/// choice changes FRMCTR1's parameters alone, in the same place.
#[test]
fn init_sends_the_chosen_rate_in_the_table_s_place() {
    let stock = init_at(FrameRate::STOCK);
    let b1: Vec<_> = stock.iter().filter(|(c, _)| *c == 0xB1).collect();
    assert_eq!(b1, [&(0xB1, vec![0x00, 0x18])]);
    for c in Camera::ALL {
        let got = init_at(frame_rate(c));
        assert_eq!(got.len(), stock.len());
        for (g, s) in got.iter().zip(&stock) {
            if s.0 == 0xB1 {
                assert_eq!(*g, (0xB1, frame_rate(c).params().to_vec()), "{c:?}");
            } else {
                assert_eq!(g, s, "{c:?}");
            }
        }
    }
}

#[test]
fn set_frame_rate_is_one_frmctr1() {
    let mut w = Wire::default();
    panel::set_frame_rate(&mut w, frame_rate(Camera::Hz50));
    assert_eq!(w.0, [(0xB1, vec![0x00, 0x13])]);
}

/// Disk codes are frozen: OFF 0, 60 HZ 1, 50 HZ 2; anything else is no
/// CAMERA, and the setting keeps what it had.
#[test]
fn camera_codes_are_frozen_and_checked() {
    for (c, code, ident) in [
        (Camera::Off, 0, "OFF"),
        (Camera::Hz60, 1, "60HZ"),
        (Camera::Hz50, 2, "50HZ"),
    ] {
        assert_eq!(c.disk_code(), code);
        assert_eq!(c.disk_ident(), ident);
        assert_eq!(Camera::from_disk_code(code), Some(c));
    }
    assert_eq!(Camera::from_disk_code(3), None);
    let mut t = ThemeSettings::DEFAULT;
    assert_eq!(t.camera, Camera::Off, "the default is today's refresh");
    assert!(t.set_enum_code(ThemeSettings::CAMERA, 1));
    assert_eq!(t.camera, Camera::Hz60);
    assert!(!t.set_enum_code(ThemeSettings::CAMERA, 0xFF));
    assert_eq!(t.camera, Camera::Hz60);
}
