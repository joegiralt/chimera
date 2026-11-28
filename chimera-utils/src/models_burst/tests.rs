// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

use super::reverse_metrics::argmax;
use super::variants::{K, rev_v2};
use crate::SR;
use crate::stim::{CLICK_AT, click};
use serde_json::json;

#[test]
fn prime_lengths_match_the_engine() {
    assert_eq!(
        [4.3, 7.1, 3.1, 8.3, 6.1, 37.0, 11.0].map(prime_ms),
        [103, 167, 73, 199, 149, 887, 263]
    );
}

#[test]
fn an_undiffused_hit_lands_at_length() {
    let mut k = K::new();
    for (n, v) in [
        ("size", 0.5),
        ("shape", 0.5),
        ("hit", 0.5),
        ("diffuse", 0.5),
    ] {
        k.insert(n.into(), json!(v));
    }
    let ek = rev_v2(&k, 16);
    let h = render(&ek, &click(1.0));
    let at = argmax(&h.iter().map(|v| v.abs()).collect::<Vec<_>>()) - CLICK_AT - LATENCY;
    let want = ek.length_ms * SR / 1000.0;
    assert!((at as f64 - want).abs() < 4.0, "{at} vs {want}");
}
