// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! VARIETY's amounts (ADR 0372): a pad's, its kit's scale, and a hit's.

use chimera_midi::value::U7;

/// A pad's VARIETY, 0..=127: how far each hit strays from the pad's set
/// knobs. 0 plays every hit as set, bit for bit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Variety(U7);

impl Variety {
    pub const ZERO: Variety = Variety(U7::ZERO);

    pub const fn new(amount: U7) -> Variety {
        Variety(amount)
    }

    pub const fn get(self) -> U7 {
        self.0
    }
}

/// KIT VARIETY, 0..=200 %: every pad's VARIETY scaled, so a pad at 0
/// stays solid however far it goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct KitVariety(u8);

impl KitVariety {
    pub const OFF: KitVariety = KitVariety(0);
    /// Each pad as set.
    pub const DEFAULT: KitVariety = KitVariety(100);
    pub const MAX: KitVariety = KitVariety(200);

    /// `pct`, if 0..=200.
    pub const fn new(pct: u8) -> Option<KitVariety> {
        if pct <= KitVariety::MAX.0 {
            Some(KitVariety(pct))
        } else {
            None
        }
    }

    /// A cell's stored value: the whole percent at or under it, held to
    /// 0..=200, built a bit at a time (no float-to-int cast).
    pub fn of_cell(stored: f32) -> KitVariety {
        let held = crate::dsp::clampf(stored, 0.0, f32::from(KitVariety::MAX.0));
        let mut pct = 0_u8;
        for bit in [128_u8, 64, 32, 16, 8, 4, 2, 1] {
            if f32::from(pct + bit) <= held {
                pct += bit;
            }
        }
        KitVariety(pct)
    }

    /// `pct`, held to 200.
    pub const fn clamped(pct: u8) -> KitVariety {
        KitVariety(if pct > KitVariety::MAX.0 {
            KitVariety::MAX.0
        } else {
            pct
        })
    }

    pub const fn percent(self) -> u8 {
        self.0
    }
}

impl Default for KitVariety {
    fn default() -> KitVariety {
        KitVariety::DEFAULT
    }
}

/// A `KitVariety` record's payload: each pad's VARIETY, then KIT
/// VARIETY's percent.
pub const KIT_VARIETY_BYTES: usize = 13;
/// That payload, as a kit holds it unread while bank 2's door is closed.
pub type KitVarietyBytes = [u8; KIT_VARIETY_BYTES];

/// A hit's VARIETY: its pad's scaled by its kit's, 0..=254, where 127 is
/// the ranges table's full reach; and whether its pitch may stray (a kit
/// note may, a TONAL note never).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HitVariety {
    amount: u8,
    pitch: bool,
}

impl HitVariety {
    pub const NONE: HitVariety = HitVariety {
        amount: 0,
        pitch: true,
    };

    /// The view's byte (`of`'s amount) for a hit played as a kit note
    /// (`pitch`) or a TONAL one.
    pub const fn new(amount: u8, pitch: bool) -> HitVariety {
        HitVariety { amount, pitch }
    }

    /// `pad` × `kit`: the effective amount the UI publishes, at most 254.
    pub fn of(pad: Variety, kit: KitVariety) -> u8 {
        let amount = u16::from(pad.0.get()) * u16::from(kit.0) / 100;
        u8::try_from(amount).unwrap_or(u8::MAX)
    }

    pub const fn amount(self) -> u8 {
        self.amount
    }

    /// Every hit as set.
    pub const fn is_none(self) -> bool {
        self.amount == 0
    }

    /// The table's bounds scale: 1 at 127.
    pub fn scale(self) -> f32 {
        f32::from(self.amount) / 127.0
    }

    pub const fn pitch(self) -> bool {
        self.pitch
    }
}

/// A hit as its VARIETY drew it (`dsp::drum::variety::vary`): its kernel
/// params moved, and its level's gain, at most 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VariedHit {
    pub params: crate::dsp::drum::laws::KernelParams,
    pub gain: super::Gain,
}
