// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! A Part's MAX VOICES and RESERVE (ADR 0281, private #966): at its cap a Part
//! steals its own voice, free voices or not; at or below its reserve
//! another Part's note can't steal its voices; a shed takes guarded
//! voices last; AUTO and 0 pick as before; DRUM's own-voice steal works
//! inside the cap; the cells refuse what can't be honoured; saved with
//! the Part.

#[path = "../common/mod.rs"]
mod common;
#[path = "../screen/mod.rs"]
mod screen;

use std::sync::{Mutex, MutexGuard, OnceLock};

use chimera_core::MidiNote;
use chimera_core::addr::{BlockRead, BlockRef, BlockView, BlockViewMut, Blocks};
use chimera_core::block::Block;
use chimera_core::dsp::drum::types::{Kit, PadId};
use chimera_core::dsp::drum::view::KitWriter;
use chimera_core::dsp::tape_engine::params::Retrig;
use chimera_core::hw::{AUDIO_BUDGET_PERCENT, Cost, MAX_PARTS, MAX_VOICES, SampleBudget};
use chimera_core::part::PartMode::Poly;
use chimera_core::part::PartParams;
use chimera_core::project::{PartId, Project};
use chimera_core::voice_alloc::{Alloc, Allocator, Steal, VoiceIdx, VoiceSet};
use chimera_core::voice_limit::{
    Asked, Booked, Limits, MaxVoices, Refusal, Reserve, Shares, VoiceCap, VoiceCount, VoiceLimit,
};
use common::drum::{PLAY_BUDGET, drum_hits, drum_rig};

const BUDGET: SampleBudget =
    SampleBudget::for_cpu((8_000 * 4_800_000 / AUDIO_BUDGET_PERCENT as u64) as u32);
const NOTE_COST: Cost = Cost(610);
const NONE: Cost = Cost::ZERO;

fn n(v: u8) -> MidiNote {
    MidiNote::new(v).unwrap()
}

fn on(a: &mut Allocator, p: u8, note: u8) -> Alloc {
    a.note_on(part(usize::from(p)), Poly, n(note), NOTE_COST, NONE)
}

fn voice(r: Alloc) -> usize {
    match r {
        Alloc::Voice(v) => v.index(),
        Alloc::Refused => panic!("refused"),
    }
}

fn cap(c: u8) -> MaxVoices {
    MaxVoices::Cap(VoiceCap::new(c).unwrap())
}

fn reserve(r: u8) -> Reserve {
    Reserve::new(VoiceCount::new(r).unwrap())
}

fn part(i: usize) -> PartId {
    PartId::ALL[i]
}

/// Each Part's pair: Part `p`'s from `l`, the rest AUTO.
fn asks(l: &[(usize, Asked)]) -> [Asked; MAX_PARTS] {
    let mut a = [Asked::AUTO; MAX_PARTS];
    for &(p, x) in l {
        a[p] = x;
    }
    a
}

/// An allocator whose Part `p` has `l`, the rest AUTO.
fn limited(l: &[(usize, Asked)]) -> Allocator {
    let mut a = Allocator::new(BUDGET);
    a.set_shares(Shares::from_parts(&asks(l)));
    a
}

fn capped(p: usize, c: u8) -> (usize, Asked) {
    (
        p,
        Asked {
            max: cap(c),
            reserve: Reserve::NONE,
        },
    )
}

fn reserved(p: usize, r: u8) -> (usize, Asked) {
    (
        p,
        Asked {
            max: MaxVoices::Auto,
            reserve: reserve(r),
        },
    )
}

// ---------------------------------------------------------------------------
// MIXER › PRT › VOICES
// ---------------------------------------------------------------------------

use chimera_core::ui::block_registry as reg;
use chimera_core::ui::busy::ToastStep;
use chimera_core::ui::held::{self, Reason};
use chimera_core::ui::{UiState, draw, theme, view};
use chimera_hal::{ButtonId, EncoderId};
use screen::{Input, feed};

mod bounds;
mod drum_cap;
mod instrument;
mod max_voices;
mod mixer_page;
mod reserves;
mod saved;
mod shed;
