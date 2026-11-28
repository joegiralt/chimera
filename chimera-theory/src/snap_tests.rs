// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::snap::snap_in;
use super::*;

/// Every non-empty set, every note: `snap` moves up at most
/// `snap_reach_up`.
#[test]
fn snap_moves_up_at_most_its_reach() {
    for set in 1..1u16 << 12 {
        for n in 0..=127u8 {
            let to = snap_in(Note(n), set).0;
            let up = to.saturating_sub(n);
            assert!(up <= snap_reach_up(Note(n)), "{n} to {to} in {set:#05x}");
        }
    }
    // Both bounds are reached.
    assert_eq!(snap_in(Note(60), 1 << 5).0, 65);
    assert_eq!(snap_in(Note(0), 1 << 11).0, 11);
}
