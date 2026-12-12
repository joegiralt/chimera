// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Typed indices: a Part, a pool slot, a set of Parts. Only `new` makes an
//! id, so every one is in range.

use crate::hw::MAX_PARTS;
use crate::preset::MAX_SOUNDS;

/// A `u8` index below `$len`, only `new` (or `ALL`) making one: the
/// struct, `ALL` in order, and `new`. The type adds its own reader.
macro_rules! bounded_index {
    ($(#[$m:meta])* $name:ident < $len:expr) => {
        $(#[$m])*
        pub struct $name(u8);

        impl $name {
            pub const ALL: [$name; $len] = {
                let mut a = [$name(0); $len];
                let mut i = 0;
                while i < $len {
                    a[i] = $name(i as u8);
                    i += 1;
                }
                a
            };

            #[optimize(size)]
            pub const fn new(n: u8) -> Option<$name> {
                if (n as usize) < $len {
                    Some($name(n))
                } else {
                    None
                }
            }
        }
    };
}
pub(crate) use bounded_index;

bounded_index!(
    /// One of the six Parts.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    PartId < MAX_PARTS
);

impl PartId {
    #[optimize(size)]
    pub const fn index(self) -> usize {
        self.0 as usize
    }

    /// As the box numbers it: from 1, as its keys B1 to B6 do.
    pub const fn number(self) -> u8 {
        self.0 + 1
    }

    /// Part `n` as the box numbers them; `None` past them, or 0.
    pub const fn from_number(n: u32) -> Option<PartId> {
        if n >= 1 && n <= MAX_PARTS as u32 {
            Some(PartId(n as u8 - 1))
        } else {
            None
        }
    }

    pub const FIRST: PartId = PartId::ALL[0];
    pub const LAST: PartId = PartId::ALL[MAX_PARTS - 1];
}

bounded_index!(
    /// One of the pool's slots.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    SlotId < MAX_SOUNDS
);

impl SlotId {
    #[optimize(size)]
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

/// A set of Parts, a bit each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct PartSet(u8);

const _: () = assert!(MAX_PARTS <= u8::BITS as usize);

impl PartSet {
    pub const EMPTY: PartSet = PartSet(0);

    #[optimize(size)]
    pub fn with(self, p: PartId) -> PartSet {
        PartSet(self.0 | 1 << p.0)
    }

    /// The bits, for an atomic word.
    #[optimize(size)]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// `bits` back, the bits past the Parts dropped.
    #[optimize(size)]
    pub const fn from_bits(b: u8) -> PartSet {
        PartSet(b & ((1u16 << MAX_PARTS) - 1) as u8)
    }

    /// `self` less `p`. Inlined, so a bank 2 caller keeps it in bank 2.
    #[inline(always)]
    pub const fn without(self, part: PartId) -> PartSet {
        PartSet(self.0 & !(1 << part.0))
    }

    #[optimize(size)]
    pub fn contains(self, p: PartId) -> bool {
        self.0 & 1 << p.0 != 0
    }

    #[optimize(size)]
    pub fn len(self) -> usize {
        self.0.count_ones() as usize
    }

    #[optimize(size)]
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// In Part order.
    #[optimize(size)]
    pub fn iter(self) -> impl Iterator<Item = PartId> {
        PartId::ALL.into_iter().filter(move |&p| self.contains(p))
    }
}
