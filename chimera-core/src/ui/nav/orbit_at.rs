// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::orbit::{RINGS, RingIdx};
use crate::project::PartId;
use crate::ui::block_def::Move;
use crate::ui::orbit::{ORB_NODE, ORBIT_CHAIN, RING_NODE, SCN_NODE};

use super::steps::sub_move;
use super::{
    CUSTOM_PAGE, Loc, Location, NavCtx, NavKey, OrbitAct, OrbitAt, OrbitCx, OrbitKey, Recall, Step,
};
use crate::ui::block_def::PageAt;

impl OrbitAt {
    /// ORB, ring 1.
    pub const HOME: OrbitAt = OrbitAt {
        page: ORBIT_CHAIN.home(),
        ring: RingIdx::ALL[0],
    };

    pub fn page(self) -> PageAt {
        self.page
    }

    pub fn ring(self) -> RingIdx {
        self.ring
    }

    pub fn with_ring(self, ring: RingIdx) -> OrbitAt {
        OrbitAt { ring, ..self }
    }

    /// ORB › CUSTOM, the same ring.
    pub fn custom(self) -> OrbitAt {
        OrbitAt {
            page: CUSTOM_PAGE,
            ..self
        }
    }

    pub(super) fn on(self, node: usize) -> bool {
        self.page.node() as usize == node
    }

    pub(super) fn step(self, k: OrbitKey, cx: &NavCtx, r: &Recall) -> Step {
        let go = |o: OrbitAt| Step::Go(Location(Loc::Orbit(o)));
        let page = |at: Option<PageAt>| at.map_or(Step::Stay, |page| go(OrbitAt { page, ..self }));
        let sub = self.page.sub() as usize;
        match k {
            OrbitKey::Ring(ring) => {
                // On RING the sub-page shown stays; elsewhere the last one.
                let page = if self.on(RING_NODE) {
                    self.page
                } else {
                    r.ring_page
                };
                go(OrbitAt { page, ring })
            }
            OrbitKey::Cross(ring) => {
                let p = cx.orbit.targets[ring.get() as usize];
                Step::Go(Location(Loc::Pages(p, r.pages_of(p, cx))))
            }
            OrbitKey::Mute(ring) => Step::Orbit(OrbitAct::Mute(ring)),
            OrbitKey::PlayStop => Step::Orbit(OrbitAct::PlayStop),
            OrbitKey::Plus => page(ORBIT_CHAIN.step(self.page, Move::Next)),
            OrbitKey::Minus => page(ORBIT_CHAIN.step(self.page, Move::Prev)),
            // SCN's commit: SAVE → n, EDIT under either PAGES.
            OrbitKey::Edit if self.on(SCN_NODE) => Step::Orbit(OrbitAct::SaveTo),
            OrbitKey::Edit | OrbitKey::SeqTap => {
                let k = if k == OrbitKey::Edit {
                    NavKey::Edit
                } else {
                    NavKey::SeqTap
                };
                match sub_move(cx.pages, k) {
                    // Up a sub-page, never a save (ADR 0081).
                    Some(Move::Up) => page(ORBIT_CHAIN.step(self.page, Move::Up)),
                    Some(Move::Down) if self.on(RING_NODE) => {
                        let n = ORBIT_CHAIN.blocks[RING_NODE].sub_page_count().max(1);
                        page(ORBIT_CHAIN.page(RING_NODE, (sub + 1) % n))
                    }
                    // Down (private #316): ORB's one sub-page, CUSTOM, always
                    // opens, a named scale shown by its notes (ADR 0084);
                    // from it, down wraps back to ORB.
                    Some(Move::Down) if self.on(ORB_NODE) && sub == 1 => {
                        page(ORBIT_CHAIN.page(ORB_NODE, 0))
                    }
                    Some(Move::Down) if self.on(ORB_NODE) => page(Some(CUSTOM_PAGE)),
                    _ => Step::Stay,
                }
            }
            OrbitKey::MenuTap => Step::Go(r.resolve(r.orbit_from, cx)),
        }
    }
}

impl From<OrbitAt> for Location {
    fn from(o: OrbitAt) -> Location {
        Location(Loc::Orbit(o))
    }
}

impl OrbitCx {
    /// Ring *n* plays Part *n*.
    pub const NONE: OrbitCx = OrbitCx {
        targets: {
            let mut t = [PartId::ALL[0]; RINGS];
            let mut i = 0;
            while i < RINGS {
                t[i] = PartId::ALL[i];
                i += 1;
            }
            t
        },
    };
}
