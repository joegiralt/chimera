// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::params::EngineType;
use crate::preset::Sound;
use crate::ui::block_def::ChainDef2;
use crate::ui::block_registry::{self, MODAL_PLUCK_CHAIN};
use crate::ui::theme_settings::AlgoFirst;

use super::PartChain;
use crate::ui::block_def::PageAt;

/// A chain whose tables are bank 2's, asked for by name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bank2Chain {
    /// ALGO's with OSC laid out by operator (ADR 0300).
    AlgoOps,
    /// The same with FORMANT's page.
    AlgoOpsFormant,
    /// PRISM's, with its TONES pages (PRISM plan Task 7).
    Prism,
}

/// A chain from bank 2 (`block_registry::chain_of`); closed, none.
fn door_chain(which: Bank2Chain) -> Option<&'static ChainDef2> {
    let mut out = None;
    crate::bank2::ui_door(|u| {
        u.notes(crate::ui::notes::Ask::Chain {
            which,
            out: &mut out,
        })
    });
    out
}

impl PartChain {
    pub fn of(sound: &Sound) -> PartChain {
        match Self::base(sound.engine()) {
            PartChain::Algo if sound.params.algo().kinds().any_formant() => PartChain::AlgoFormant,
            c => c,
        }
    }

    /// This chain as ALGO PAGES' `first` orders it (ADR 0300): ALGO's
    /// two chains swap for their operator-first twins, the rest stay. The
    /// twins' tables are bank 2's: closed, FIRST is PARAMS whatever it
    /// says, so a place is always on the chain it was made for.
    pub fn ordered(self, first: AlgoFirst) -> PartChain {
        let ops = match first {
            AlgoFirst::Parameter => false,
            AlgoFirst::Operator => door_chain(Bank2Chain::AlgoOps).is_some(),
        };
        match (self, ops) {
            (PartChain::Algo | PartChain::AlgoOps, false) => PartChain::Algo,
            (PartChain::Algo | PartChain::AlgoOps, true) => PartChain::AlgoOps,
            (PartChain::AlgoFormant | PartChain::AlgoOpsFormant, false) => PartChain::AlgoFormant,
            (PartChain::AlgoFormant | PartChain::AlgoOpsFormant, true) => PartChain::AlgoOpsFormant,
            (
                c @ (PartChain::Modal
                | PartChain::Tape
                | PartChain::Va
                | PartChain::Drum
                | PartChain::Prism),
                true | false,
            ) => c,
        }
    }

    /// The chain shows FORMANT's page.
    pub const fn has_formant_page(self) -> bool {
        match self {
            PartChain::AlgoFormant | PartChain::AlgoOpsFormant => true,
            PartChain::Algo
            | PartChain::AlgoOps
            | PartChain::Modal
            | PartChain::Tape
            | PartChain::Va
            | PartChain::Drum
            | PartChain::Prism => false,
        }
    }

    pub fn base(engine: EngineType) -> PartChain {
        match engine {
            EngineType::Algo => PartChain::Algo,
            EngineType::Modal => PartChain::Modal,
            EngineType::Tape => PartChain::Tape,
            EngineType::Va => PartChain::Va,
            EngineType::Drum => PartChain::Drum,
            EngineType::Prism => PartChain::Prism,
        }
    }

    pub fn def(self) -> &'static ChainDef2 {
        match self {
            PartChain::Algo => &block_registry::ALGO_CHAIN,
            PartChain::AlgoFormant => &block_registry::ALGO_FORMANT_CHAIN,
            // Bank 2's tables; `ordered` makes neither while it is closed.
            PartChain::AlgoOps => {
                door_chain(Bank2Chain::AlgoOps).unwrap_or(&block_registry::ALGO_CHAIN)
            }
            PartChain::AlgoOpsFormant => door_chain(Bank2Chain::AlgoOpsFormant)
                .unwrap_or(&block_registry::ALGO_FORMANT_CHAIN),
            PartChain::Modal => &MODAL_PLUCK_CHAIN,
            PartChain::Tape => &block_registry::TAPE_CHAIN,
            PartChain::Va => &block_registry::VA_CHAIN,
            PartChain::Drum => &block_registry::DRUM_CHAIN,
            // Closed, the Sound's pages without TONES.
            PartChain::Prism => {
                door_chain(Bank2Chain::Prism).unwrap_or(&block_registry::PRISM_CLOSED_CHAIN)
            }
        }
    }

    pub fn engine(self) -> EngineType {
        match self {
            PartChain::Algo
            | PartChain::AlgoFormant
            | PartChain::AlgoOps
            | PartChain::AlgoOpsFormant => EngineType::Algo,
            PartChain::Modal => EngineType::Modal,
            PartChain::Tape => EngineType::Tape,
            PartChain::Va => EngineType::Va,
            PartChain::Drum => EngineType::Drum,
            PartChain::Prism => EngineType::Prism,
        }
    }
}

/// `at` on another Part's chain (private #957): as it is on the same chain, by
/// page id on another that has the page, else that chain's home.
pub(super) fn kept(from: PartChain, at: PageAt, to: PartChain) -> PageAt {
    if from == to {
        return at;
    }
    from.def()
        .def_at(at)
        .and_then(|d| to.def().locate(d.id))
        .unwrap_or(to.def().home())
}
