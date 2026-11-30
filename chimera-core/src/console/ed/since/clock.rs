// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The clock the synced cells' texts read, as `ed since` last reported it.

use super::super::addr::{BusBlock, EdBlock};
use crate::dsp::rev::sync::FoldState;
use crate::ui::UiState;
use crate::ui::cell_text::CellOwn;

/// The tempo in quarters of a BPM, the grid it is published on
/// (`meter::clock_word`): 16 bits hold every tempo the word does.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct QuarterBpm(u16);

impl QuarterBpm {
    /// `t`, which sits on the grid already (`meter::rev_clock` reads it
    /// off the word): a cast, where `clock_word`'s round is bank 1's.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_ed.since.quarter_bpm")
    )]
    pub(super) fn of(t: crate::dsp::rev::sync::Tempo) -> QuarterBpm {
        QuarterBpm((t.0 * 4.0) as u16)
    }
}

/// What the synced cells' texts read beyond their own values, when last
/// reported: the reverb's (the box's `rev_text_key`: PRE-DLY's pull in
/// HALL's plate zone, the tempo and the reverb's fold a synced cell's
/// note reads) and the delay's fold, which its note reads (ADR 0302,
/// `delay_sync::note_text`). A change answers the block whose texts read
/// what moved, `again`. 8 B, as the `u64` it replaces.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct ClockSeen {
    /// PRE-DLY's pull, its bits.
    pre: u32,
    tempo: QuarterBpm,
    rev: FoldState,
    pub(super) delay: FoldState,
}

/// The buses whose values are answered again under unchanged bits.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Again {
    Reverb,
    Delay,
    Both,
}

impl Again {
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.since.again_has"))]
    pub(super) fn has(self, at: EdBlock) -> bool {
        match (self, at) {
            (Again::Reverb | Again::Both, EdBlock::Bus(BusBlock::Reverb))
            | (Again::Delay | Again::Both, EdBlock::Bus(BusBlock::Delay)) => true,
            (Again::Reverb | Again::Delay | Again::Both, _) => false,
        }
    }
}

impl ClockSeen {
    /// Read once an answer (`Reading`): the tempo and the reverb's fold
    /// from the cells' own snapshot, the delay's fold from the meter.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.since.clock_now"))]
    pub(super) fn now(ui: &UiState, own: &CellOwn) -> ClockSeen {
        let pre = crate::dsp::reverb::plate_pull(&ui.project().perf().fx.reverb).predelay;
        let (t, rev) = own.rev_clock;
        ClockSeen {
            pre: pre.to_bits(),
            tempo: QuarterBpm::of(t),
            rev,
            delay: crate::meter::delay_fold(),
        }
    }

    /// The buses whose texts moved since `self`, if any: the delay's note
    /// reads its fold alone, the reverb's cells the rest.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_ed.since.clock_again")
    )]
    pub(super) fn again(self, now: ClockSeen) -> Option<Again> {
        let rev = (self.pre, self.tempo, self.rev) != (now.pre, now.tempo, now.rev);
        match (rev, self.delay != now.delay) {
            (false, false) => None,
            (true, false) => Some(Again::Reverb),
            (false, true) => Some(Again::Delay),
            (true, true) => Some(Again::Both),
        }
    }
}
