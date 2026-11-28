// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Ek, Ty, Variant};
use chimera_core::dsp::reverb::ReverbType;
use serde_json::{Map, Value};

// ── variants: knob → Ek ──

fn expl((lo, hi): (f64, f64), p: f64) -> f64 {
    lo * (hi / lo).powf(p.clamp(0.0, 1.0))
}

fn lin((lo, hi): (f64, f64), p: f64) -> f64 {
    lo + (hi - lo) * p.clamp(0.0, 1.0)
}

pub type K = Map<String, Value>;

pub(super) fn kv(k: &K, n: &str) -> f64 {
    k.get(n).and_then(Value::as_f64).unwrap_or(0.0)
}

/// GATE's starting knobs (`reverb.rs` START).
pub(super) const GATE_START: [(&str, f64); 7] = [
    ("size", 0.55),
    ("time", 0.3),
    ("tone", 0.2),
    ("diffuse", 0.7),
    ("predelay", 0.0),
    ("shape", 0.2),
    ("damping", 0.3),
];

fn gate_base(k: &K) -> Ek {
    let t = kv(k, "time");
    Ek {
        length_ms: expl((40.0, 600.0), kv(k, "size")),
        rt60_s: expl((0.15, 0.8), t),
        tail: (t / 0.05).clamp(0.0, 1.0),
        regen: 0.0,
        tone_hz: expl((10_000.0, 2_500.0), kv(k, "tone")),
        taps: lin((6.0, 12.0), kv(k, "diffuse")),
        g: lin((0.5, 0.7), kv(k, "diffuse")),
        pre_ms: 0.0,
        shape_db: lin((0.0, -18.0), kv(k, "shape")),
        rising: false,
        diff_ms: vec![4.3, 7.1],
        tdamp_hz: 0.0,
        post: false,
        n: 0,
        hit_db: 0.0,
        onset_ms: 0.0,
        steps: 0,
        ramp_ms: vec![],
        ramp_g: 0.0,
        wet: 1.0,
        gamma: 1.0,
        regen_hz: 6_000.0,
    }
}

/// gate4: PRE-DLY, TONE 12 k → 1 k, g 0–0.8, +11.3/17 ms allpasses, DAMP.
fn gate4(k: &K) -> Ek {
    Ek {
        tone_hz: expl((12_000.0, 1_000.0), kv(k, "tone")),
        g: lin((0.0, 0.8), kv(k, "diffuse")),
        pre_ms: lin((0.0, 80.0), kv(k, "predelay")),
        diff_ms: vec![4.3, 7.1, 11.3, 17.0],
        tdamp_hz: expl((12_000.0, 2_000.0), kv(k, "damping")),
        ..gate_base(k)
    }
}

/// gate5: gate4 with the diffuser after the taps (the approved move) and
/// SHAPE to −30 dB.
fn gate5(k: &K) -> Ek {
    Ek {
        post: true,
        shape_db: lin((0.0, -30.0), kv(k, "shape")),
        ..gate4(k)
    }
}

pub(super) fn rev_v2(k: &K, n: usize) -> Ek {
    Ek {
        length_ms: expl((150.0, 800.0), kv(k, "size")),
        rt60_s: 1.0,
        tail: 0.0,
        regen: 0.8 * kv(k, "time"),
        tone_hz: expl((12_000.0, 1_200.0), kv(k, "tone")),
        taps: 12.0,
        g: lin((0.0, 0.7), kv(k, "diffuse")),
        pre_ms: 0.0,
        shape_db: lin((0.0, 60.0), kv(k, "shape")),
        rising: true,
        diff_ms: vec![4.3, 7.1],
        tdamp_hz: 0.0,
        post: true,
        n,
        hit_db: lin((0.0, 20.0), kv(k, "hit")),
        onset_ms: lin((0.0, 150.0), kv(k, "onset")),
        steps: 0,
        ramp_ms: vec![],
        ramp_g: 0.0,
        wet: 1.0,
        gamma: 1.0,
        regen_hz: 6_000.0,
    }
}

/// The dense-ramp trials: 12 taps through a ramp allpass chain.
fn rev_chain(k: &K, ms: &[f64]) -> Ek {
    Ek {
        ramp_ms: ms.to_vec(),
        ramp_g: lin((0.0, 0.75), kv(k, "ramp")),
        ..rev_v2(k, 12)
    }
}

const GATE_DIMS: &[&str] = &[
    "size", "time", "tone", "diffuse", "shape", "predelay", "damping",
];
const REV_DIMS: &[&str] = &["size", "time", "tone", "diffuse", "shape", "hit", "onset"];
/// The firmware's REVERSE: ONSET is PRE-DLY's slot; the hit is fixed.
const FW_REV_DIMS: &[&str] = &["size", "time", "tone", "diffuse", "shape", "predelay"];
const REVR_DIMS: &[&str] = &[
    "size", "time", "tone", "diffuse", "shape", "hit", "onset", "ramp",
];

pub(super) fn variant(name: &str) -> Result<Variant, String> {
    let v = |ty, dims, sweep, starts, ek| Variant {
        ty,
        fw: None,
        dims,
        sweep,
        starts,
        ek,
    };
    let fw = |ty, t, dims| Variant {
        ty,
        fw: Some(t),
        dims,
        sweep: 160,
        starts: 3,
        ek: gate_base,
    };
    Ok(match name {
        // The firmware as built (ADR 0095 § GATE and REVERSE, as built).
        "fw-gate" => fw(Ty::Gate, ReverbType::Gate, GATE_DIMS),
        // A wider search: gate4's sweep and starts.
        "fw-gate-wide" => Variant {
            sweep: 280,
            starts: 5,
            ..fw(Ty::Gate, ReverbType::Gate, GATE_DIMS)
        },
        "fw-reverse" => fw(Ty::Rev, ReverbType::Reverse, FW_REV_DIMS),
        "gate4" => v(Ty::Gate, GATE_DIMS, 280, 5, gate4),
        "gate5" => v(Ty::Gate, GATE_DIMS, 280, 5, gate5),
        "gate6" => v(Ty::Gate, GATE_DIMS, 280, 5, |k| Ek {
            diff_ms: vec![2.3, 4.3, 7.1, 11.3, 17.0],
            ..gate5(k)
        }),
        // gate6 with DENSITY's low end dry: the diffuser's share 1.5·DENSITY
        // (capped at 1), its g 0.2 → 0.8.
        "gate7" => v(Ty::Gate, GATE_DIMS, 280, 5, |k| Ek {
            diff_ms: vec![2.3, 4.3, 7.1, 11.3, 17.0],
            g: lin((0.2, 0.8), kv(k, "diffuse")),
            wet: (1.5 * kv(k, "diffuse")).clamp(0.0, 1.0),
            ..gate5(k)
        }),
        "rev16og" => v(Ty::Rev, REV_DIMS, 120, 3, |k| Ek {
            gamma: 1.6,
            ..rev_v2(k, 16)
        }),
        "rev12c3g" => v(Ty::Rev, REVR_DIMS, 160, 3, |k| Ek {
            gamma: 1.6,
            ..rev_chain(k, &[5.3, 9.7, 14.9])
        }),
        "rev16ogs" => v(Ty::Rev, REV_DIMS, 120, 3, |k| Ek {
            gamma: 1.6,
            steps: 4,
            ..rev_v2(k, 16)
        }),
        "rev24og" => v(Ty::Rev, REV_DIMS, 120, 3, |k| Ek {
            gamma: 1.6,
            ..rev_v2(k, 24)
        }),
        // rev16og on GATE's gate7 diffuser (one engine): five allpasses,
        // g 0.2 → 0.8, the diffused share 1.5·DENSITY.
        "rev16ogu" => v(Ty::Rev, REV_DIMS, 120, 3, |k| Ek {
            gamma: 1.6,
            diff_ms: vec![2.3, 4.3, 7.1, 11.3, 17.0],
            g: lin((0.2, 0.8), kv(k, "diffuse")),
            wet: (1.5 * kv(k, "diffuse")).clamp(0.0, 1.0),
            ..rev_v2(k, 16)
        }),
        // rev16ogu with REGEN's one-pole open (the unit's regen is flat).
        "rev16ogu2" => v(Ty::Rev, REV_DIMS, 120, 3, |k| Ek {
            gamma: 1.6,
            diff_ms: vec![2.3, 4.3, 7.1, 11.3, 17.0],
            g: lin((0.2, 0.8), kv(k, "diffuse")),
            wet: (1.5 * kv(k, "diffuse")).clamp(0.0, 1.0),
            regen_hz: 0.0,
            ..rev_v2(k, 16)
        }),
        // GATE's five allpasses, fully diffused (REVERSE's own DENSITY
        // law: g 0 → 0.8), REGEN's one-pole open.
        "rev16ogu3" => v(Ty::Rev, REV_DIMS, 120, 3, |k| Ek {
            gamma: 1.6,
            diff_ms: vec![2.3, 4.3, 7.1, 11.3, 17.0],
            g: lin((0.0, 0.8), kv(k, "diffuse")),
            regen_hz: 0.0,
            ..rev_v2(k, 16)
        }),
        "rev12c3s" => v(Ty::Rev, REVR_DIMS, 160, 3, |k| {
            rev_chain(k, &[5.3, 9.7, 14.9])
        }),
        "rev16c2" => v(Ty::Rev, REVR_DIMS, 160, 3, |k| Ek {
            n: 16,
            ..rev_chain(k, &[9.7, 14.9])
        }),
        "rev16o" => v(Ty::Rev, REV_DIMS, 120, 3, |k| rev_v2(k, 16)),
        "rev16os" => v(Ty::Rev, REV_DIMS, 120, 3, |k| Ek {
            steps: 4,
            ..rev_v2(k, 16)
        }),
        "rev12c2" => v(Ty::Rev, REVR_DIMS, 160, 3, |k| rev_chain(k, &[13.0, 23.0])),
        "rev12c3" => v(Ty::Rev, REVR_DIMS, 160, 3, |k| {
            rev_chain(k, &[13.0, 23.0, 31.0])
        }),
        "rev8c3" => v(Ty::Rev, REVR_DIMS, 160, 3, |k| Ek {
            n: 8,
            ..rev_chain(k, &[13.0, 23.0, 31.0])
        }),
        _ => return Err(format!("{name}: no such model variant")),
    })
}
