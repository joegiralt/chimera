// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The PreenFM3 mainboard an image says it is for. Stock bootloader 1.11
//! reads the vector table's reserved word at 0x1C (Ixox's
//! `PFM3_BOARD_MARKER_OFFSET`): on a V3 mainboard it boots and flashes
//! only an image holding "P3V3" there, on an older one only an image
//! that doesn't. Chimera's table leaves the word 0 and Chimera doesn't
//! run on V3 boards, so a build carrying the marker is refused.

/// The marker's offset into the image.
pub const BOARD_MARKER_OFFSET: usize = 0x1C;
/// "P3V3" as a little-endian word.
pub const V3_MARKER: u32 = u32::from_le_bytes(*b"P3V3");

/// Which mainboards stock bootloader 1.11 would run the image on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Board {
    /// No "P3V3": every board before V3.
    PreV3,
    /// "P3V3": V3 mainboards only.
    V3,
}

impl Board {
    /// The board `image` is for; `None` if it ends before the marker.
    pub fn of_image(image: &[u8]) -> Option<Self> {
        let word = image.get(BOARD_MARKER_OFFSET..BOARD_MARKER_OFFSET + 4)?;
        let marker = u32::from_le_bytes(word.try_into().ok()?);
        Some(if marker == V3_MARKER {
            Board::V3
        } else {
            Board::PreV3
        })
    }
}
