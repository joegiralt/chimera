// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The board marker stock bootloader 1.11 reads at an image's 0x1C.

use chimera_image::board::{BOARD_MARKER_OFFSET, Board, V3_MARKER};

fn image_with(marker: u32) -> Vec<u8> {
    let mut image = vec![0xAA_u8; 64];
    image[BOARD_MARKER_OFFSET..BOARD_MARKER_OFFSET + 4].copy_from_slice(&marker.to_le_bytes());
    image
}

#[test]
fn the_marker_reads_p3v3_in_flash_order() {
    assert_eq!(V3_MARKER.to_le_bytes(), *b"P3V3");
    assert_eq!(BOARD_MARKER_OFFSET, 0x1C);
}

#[test]
fn p3v3_is_a_v3_image() {
    assert_eq!(Board::of_image(&image_with(V3_MARKER)), Some(Board::V3));
}

#[test]
fn a_reserved_zero_or_anything_else_is_pre_v3() {
    assert_eq!(Board::of_image(&image_with(0)), Some(Board::PreV3));
    assert_eq!(
        Board::of_image(&image_with(0x3356_3351)),
        Some(Board::PreV3)
    );
    assert_eq!(
        Board::of_image(&image_with(u32::from_be_bytes(*b"P3V3"))),
        Some(Board::PreV3)
    );
}

#[test]
fn an_image_too_short_for_the_marker_has_no_board() {
    assert_eq!(Board::of_image(&[0; BOARD_MARKER_OFFSET + 3]), None);
    assert_eq!(Board::of_image(&[]), None);
}
