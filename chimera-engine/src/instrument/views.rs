// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

use crate::dsp::tape_engine::Heads;
use crate::hw::MAX_PARTS;

/// Each Part's newest TAPE note's heads, for the strip (spec § 3): stored
/// once a block by the audio, read by the UI. Two words a Part, as the
/// chip has no 64-bit atomics: a read may pair one block's head with the
/// next's second, a frame the strip never holds. Held inverted, so
/// `Heads::NONE` is all zeros: no flash for its initial value.
pub struct PartHeads([[AtomicU32; 2]; MAX_PARTS]);

impl PartHeads {
    pub const fn new() -> Self {
        Self([const { [const { AtomicU32::new(0) }; 2] }; MAX_PARTS])
    }

    pub fn publish(&self, part: usize, h: Heads) {
        let w = &self.0[part];
        w[0].store(!(h.raw() as u32), Relaxed);
        w[1].store(!((h.raw() >> 32) as u32), Relaxed);
    }

    pub fn read(&self, part: usize) -> Heads {
        let w = &self.0[part];
        Heads::from_raw(!(u64::from(w[0].load(Relaxed)) | u64::from(w[1].load(Relaxed)) << 32))
    }
}

impl Default for PartHeads {
    fn default() -> Self {
        Self::new()
    }
}

/// The heads the strip draws. Global: at most one test per test binary
/// may play TAPE through an `Instrument`.
pub static HEADS: PartHeads = PartHeads::new();

/// The LFO page's playhead (ADR 0177): the UI names the Part it shows
/// (`watch`), and once a block the audio stores that Part's newest
/// voice's phase in each LFO slot, nothing while no LFO page is up. A word
/// a slot: the Part, a live bit and the phase in 24 bits.
pub struct LfoView {
    watch: AtomicU32,
    at: [AtomicU32; 3],
}

/// One slot's playhead as published.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LfoAt {
    pub part: usize,
    /// The newest voice's phase, 0..1; `None` with no voice.
    pub phase: Option<f32>,
}

impl LfoView {
    const LIVE: u32 = 1 << 31;
    const TURN: f32 = (1 << 24) as f32;

    pub const fn new() -> Self {
        Self {
            watch: AtomicU32::new(0),
            at: [const { AtomicU32::new(0) }; 3],
        }
    }

    /// The UI, each frame: the Part whose LFO page is up, or none. Stored
    /// only when it changes; leaving clears the last playheads, so the
    /// next page up starts with none.
    pub fn watch(&self, part: Option<usize>) {
        let w = part.map_or(0, |p| p as u32 + 1);
        if self.watch.load(Relaxed) == w {
            return;
        }
        self.watch.store(w, Relaxed);
        if part.is_none() {
            self.at.iter().for_each(|w| w.store(0, Relaxed));
        }
    }

    /// The audio: the Part to publish, if any.
    pub fn watched(&self) -> Option<usize> {
        (self.watch.load(Relaxed) as usize).checked_sub(1)
    }

    /// Every slot's, for `part`: its newest voice's phases, or none.
    pub fn publish_all(&self, part: usize, phases: Option<[f32; 3]>) {
        for slot in 0..3 {
            let phase = phases.map(|p| p[slot]);
            self.publish(slot, LfoAt { part, phase });
        }
    }

    pub fn publish(&self, slot: usize, at: LfoAt) {
        let phase = at.phase.map_or(0, |p| {
            Self::LIVE | (crate::dsp::clampf(p, 0.0, 1.0) * Self::TURN) as u32 & 0xff_ffff
        });
        self.at[slot].store(phase | (at.part as u32) << 24, Relaxed);
    }

    pub fn read(&self, slot: usize) -> LfoAt {
        let w = self.at[slot].load(Relaxed);
        LfoAt {
            part: (w >> 24 & 0x7f) as usize,
            phase: (w & Self::LIVE != 0).then(|| (w & 0xff_ffff) as f32 / Self::TURN),
        }
    }
}

impl Default for LfoView {
    fn default() -> Self {
        Self::new()
    }
}

/// The playheads the LFO page draws.
pub static LFO_VIEW: LfoView = LfoView::new();
