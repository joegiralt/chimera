// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::types::{KernelBill, Kit, PadId};
use super::{
    FilterShape, HitKernel, KERNEL_BITS, KitBill, MODS_BITS, PAD_AMP_COST, PAD_ROUTED_COST,
    PadMods, PadSound, PartBill, Runs,
};
use crate::dsp::filter::{FilterKind, K2040Voice};
use crate::dsp::lpg;
use crate::hw::Cost;

impl FilterShape {
    const ALL: [FilterShape; 6] = [
        FilterShape(0),
        FilterShape(1),
        FilterShape(2),
        FilterShape(3),
        FilterShape(4),
        FilterShape(5),
    ];

    pub const fn of(kind: FilterKind, voice: K2040Voice) -> FilterShape {
        FilterShape(match (kind, voice) {
            (FilterKind::Svf, _) => 0,
            (FilterKind::Dirty, _) => 1,
            (FilterKind::Ladder, _) => 2,
            (FilterKind::Sem, _) => 3,
            (FilterKind::K2040, K2040Voice::Rev2) => 4,
            (FilterKind::K2040, K2040Voice::Exp) => 5,
        })
    }

    pub const fn kind(self) -> FilterKind {
        match self.0 {
            0 => FilterKind::Svf,
            1 => FilterKind::Dirty,
            2 => FilterKind::Ladder,
            3 => FilterKind::Sem,
            _ => FilterKind::K2040,
        }
    }

    pub const fn voice(self) -> K2040Voice {
        if self.0 == 5 {
            K2040Voice::Exp
        } else {
            K2040Voice::Rev2
        }
    }

    const fn bit(self) -> u8 {
        1 << self.0
    }
}

impl PadMods {
    pub(super) const ALL: [PadMods; 3] = [PadMods::None, PadMods::Amp, PadMods::Routed];

    pub const fn cost(self) -> Cost {
        match self {
            PadMods::None => Cost::ZERO,
            PadMods::Amp => PAD_AMP_COST,
            PadMods::Routed => PAD_ROUTED_COST,
        }
    }
}

impl KitBill {
    /// No pad: the Sound's filter alone, the costliest machine.
    pub const NONE: KitBill = KitBill {
        shapes: 0,
        moving: 0,
        mods: PadMods::None,
        kernel: None,
        gated: false,
    };

    /// The filter shapes the pads play, each with whether a pad route
    /// moves it.
    pub fn shapes(self) -> impl Iterator<Item = (FilterShape, bool)> {
        FilterShape::ALL
            .into_iter()
            .filter(move |f| self.shapes & f.bit() != 0)
            .map(move |f| (f, self.moving & f.bit() != 0))
    }

    /// The costliest pad's AMP and routes.
    pub const fn mods(self) -> Cost {
        self.mods.cost()
    }

    /// A pad's gate runs (`lpg::Knobs` above 0).
    pub const fn gated(self) -> bool {
        self.gated
    }

    /// The Part's kernel bill: the costliest its pads' machines can run
    /// up, at any knobs, pitch and rate (a hit bills its own,
    /// `PartBill::hit`); the costliest of all with no kit read.
    pub const fn kernel(self) -> Cost {
        match self.kernel {
            Some(m) => m.cost(),
            None => KernelBill::MAX_COST,
        }
    }

    pub const fn to_bits(self) -> u32 {
        let kernel = match self.kernel {
            Some(k) => k.index() as u32 + 1,
            None => 0,
        };
        self.mods as u32
            | kernel << 4
            | (self.shapes as u32) << 16
            | (self.moving as u32) << 24
            | (self.gated as u32) << 31
    }

    pub const fn from_bits(b: u32) -> KitBill {
        let k = (b >> 4 & KERNEL_BITS) as usize;
        let mods = (b & MODS_BITS) as usize;
        KitBill {
            mods: if mods < PadMods::ALL.len() {
                PadMods::ALL[mods]
            } else {
                PadMods::Routed
            },
            kernel: if k >= 1 && k <= KernelBill::ALL.len() {
                Some(KernelBill::ALL[k - 1])
            } else {
                None
            },
            shapes: (b >> 16) as u8 & 0x3f,
            moving: (b >> 24) as u8 & 0x3f,
            gated: b >> 31 != 0,
        }
    }
}

/// `kit`'s bill: every pad's filter shape, whether a pad's gate runs, the
/// costliest pad's mods and the costliest bill its machines can run up.
pub fn kit_bill(kit: &Kit) -> KitBill {
    PadId::ALL.iter().fold(KitBill::NONE, |b, &p| {
        // A NONE pad never runs: it bills nothing (ADR 0318).
        let Some(machine) = kit.pad(p).machine().machine() else {
            return b;
        };
        let mc = KernelBill::worst(machine);
        KitBill {
            kernel: match b.kernel {
                Some(was) if was.cost() >= mc.cost() => Some(was),
                _ => Some(mc),
            },
            ..b.with(Runs::of(kit.pad(p).sound()))
        }
    })
}

impl Runs {
    /// A pad's, from its sound.
    pub fn of(s: &PadSound) -> Runs {
        Runs {
            shape: FilterShape::of(s.filter.kind, s.filter.voice),
            moving: s.routes.moves_filter(),
            mods: s.mods(),
            gated: s.amp.gate != lpg::Knobs::default(),
        }
    }
}

impl KitBill {
    /// `self` with what `r` runs: a pad's, or a ringing hit's
    /// (`DrumEngine::runs`, private #977).
    pub fn with(self, r: Runs) -> KitBill {
        let f = r.shape.bit();
        KitBill {
            shapes: self.shapes | f,
            moving: self.moving | if r.moving { f } else { 0 },
            mods: self.mods.max(r.mods),
            gated: self.gated || r.gated,
            ..self
        }
    }
}

impl PartBill {
    pub const ZERO: PartBill = PartBill::flat(Cost::ZERO);

    /// `rest` beside a kernel billed `kernel`.
    pub const fn new(rest: Cost, kernel: Cost) -> PartBill {
        PartBill { rest, kernel }
    }

    /// A bill with no kernel: not DRUM.
    pub const fn flat(c: Cost) -> PartBill {
        PartBill::new(c, Cost::ZERO)
    }

    /// `extra` on every voice of the Part (a knob's glide).
    pub fn with(self, extra: Cost) -> PartBill {
        PartBill::new(self.rest + extra, self.kernel)
    }

    /// The Part's voice: the rest at its kit's costliest machine.
    pub fn whole(self) -> Cost {
        self.rest + self.kernel
    }

    /// A hit's voice: the rest and its own kernel.
    pub fn hit(self, k: HitKernel) -> Cost {
        self.rest
            + match k {
                HitKernel::Sounding(m) => m.cost(),
                HitKernel::Ended => Cost::ZERO,
            }
    }
}
