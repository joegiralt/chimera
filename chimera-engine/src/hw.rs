// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The STM32H750's limits as constants, shared by the desktop and firmware
//! builds (ADR 0013): a design that cannot run on the chip fails on both.

use core::iter::Sum;
use core::ops::{Add, Mul};

pub use chimera_hal::units::Cycles;
pub use chimera_hal::{BLOCK_SIZE, SAMPLE_RATE};
/// `SAMPLE_RATE` as f32: through `SampleRate`, so no cast of its own.
pub const SAMPLE_RATE_HZ: f32 = crate::dsp::drum::types::SampleRate::HW.hz();

pub const MAX_VOICES: usize = 12;
/// The pool before the twelve (ADR 0341): free voices are taken from these
/// round-robin, and only when all are taken from the rest, so a passage
/// the old pool held plays on the same voices (and the same filter chips,
/// one a slot) as it did.
pub const BASE_VOICES: usize = 8;
/// The voices a streamed TAPE note may take, 0..`STREAM_VOICES`: the
/// stream rings (SRAM4 and D2) are one a voice of these, and twelve would
/// not fit (ADR 0341). Pinned to 8, not to `MAX_VOICES`.
pub const STREAM_VOICES: usize = 8;
/// A DRUM kit's voice groups at most (ADR 0280): 8, not `MAX_VOICES`.
pub const DRUM_GROUPS: usize = 8;
const _: () =
    assert!(BASE_VOICES <= MAX_VOICES && STREAM_VOICES <= MAX_VOICES && DRUM_GROUPS <= MAX_VOICES);
pub const MAX_PARTS: usize = 6;
pub const DAC_PAIRS: usize = 3;
/// Voices the heaviest Sound must still allow (ADR 0026).
pub const FLOOR_VOICES: u32 = 4;
/// Voices a Sound with a formant operator must still allow (decided
/// 2026-10-12).
pub const FLOOR_VOICES_FORMANT: u32 = 3;

pub const CPU_HZ_REV_V: u32 = 480_000_000;
pub const CPU_HZ_REV_Y: u32 = 400_000_000;

/// The audio's share of a block that admission books: 80 % since each
/// sounding Part's first voice bills its fixed overhead (ADR 0343; 75 %
/// before, ADR 0124). The rest is the UI's, MIDI's and the interrupts'; the
/// unbilled block floor (about 160 cycles a sample, ADR 0262) runs in it.
/// Under a full load the UI loop runs about 1.5 times slower than at 75 %.
pub const AUDIO_BUDGET_PERCENT: u32 = 80;

// No `Default`: a rev Y chip must never silently get the 480 MHz budget.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SampleBudget(u32);

impl SampleBudget {
    pub const fn for_cpu(cpu_hz: u32) -> Self {
        Self((cpu_hz as u64 * AUDIO_BUDGET_PERCENT as u64 / (100 * SAMPLE_RATE as u64)) as u32)
    }

    pub const fn as_cost(self) -> Cost {
        Cost(self.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockBudget(u32);

impl BlockBudget {
    pub const fn for_cpu(cpu_hz: u32) -> Self {
        Self((cpu_hz as u64 * BLOCK_SIZE as u64 / SAMPLE_RATE as u64) as u32)
    }

    pub const fn block_cycles(self) -> u32 {
        self.0
    }

    pub const fn budget_cycles(self) -> u32 {
        (self.0 as u64 * AUDIO_BUDGET_PERCENT as u64 / 100) as u32
    }

    /// The render span past which a block sheds a voice (ADR 0273):
    /// `LOAD_SHED_PERCENT` of its deadline, rounded down, so a span over
    /// it is over the share.
    pub const fn shed_at(self) -> Cycles {
        Cycles::new((self.0 as u64 * LOAD_SHED_PERCENT / 100) as u32)
    }
}

/// The share of a block's deadline, in percent, past which a rendered
/// block sheds a voice (ADR 0273): above ADR 0262's worst billed block,
/// short of the overrun. Six Parts read about 89 % on rev V and about
/// 92 % on rev Y (the same overhead cycles over a smaller deadline):
/// about 6 points of margin on rev V, 3 on rev Y. Read through
/// `BlockBudget::shed_at`.
const LOAD_SHED_PERCENT: u64 = 95;

/// Memory regions, in bytes (STM32H750 map, RM0433 §2.3).
pub const AXI_SRAM: usize = 512 * 1024; // D1: framebuffer, UI, Performance, FX bus
pub const D2_SRAM: usize = 288 * 1024; // SRAM1+2+3 at 0x3000_0000: voices, DMA buffers
pub const DTCM: usize = 128 * 1024; // tables, audio stack
include!("itcm_geometry.rs");
const _: () = assert!(ITCM_ORIGIN + ITCM_STATE == 64 * 1024 && ITCM_MARGIN < ITCM_STATE);

/// D2 kept free, as one non-cacheable MPU region (8 KB, ADR 0341), for the
/// audio DMA rings (3 SAI × 2 halves × 64 frames × 2 ch × 4 B = 3 KB,
/// `chimera-stm32/src/audio/dma.rs`) and the card's staging (4,768 B):
/// 7,840 B used.
pub const D2_DMA_RESERVE: usize = 8 * 1024;
/// D3 SRAM4 at 0x3800_0000: the stream rings, but for their third slots.
pub const SRAM4: usize = 64 * 1024;
/// The UI's knob publisher: ITCM (ADR 0341), CPU only, beside the audio's
/// snapshots it publishes to (it was D2, ADR 0115).
pub const ITCM_KNOBS: usize = core::mem::size_of::<crate::dsp::knobs::KnobPublisher>();
/// The voices' formant views to the OP pages, a triple buffer: ITCM too
/// (ADR 0341).
pub const ITCM_FORMANT: usize =
    core::mem::size_of::<crate::triple::TripleBuffer<crate::dsp::algo::engine::FormantViews>>();
/// The stream rings' third slots, which SRAM4 has no room for: in D2.
pub const D2_THIRD_SLOTS: usize = core::mem::size_of::<crate::stream::ring::ThirdSlots>();
/// `[Voice; MAX_VOICES]` lives in D2 beside the DMA buffers and the third
/// slots.
pub const VOICE_RAM_BUDGET: usize = D2_SRAM - D2_DMA_RESERVE - D2_THIRD_SLOTS;
/// A `Voice` less its `EngineSlot`: the chain, modulators and bookkeeping
/// (ADR 0051, 2,048 B; ADR 0101 raises it to 2,112 for the 2040's state;
/// 2,176 for the formant operators' 13 glided settings in `AlgoLive`, which
/// ADR 0131 records; 2,240 for the played Sound's FX block, ADR 0155;
/// 2,336 for FUZZ's memory, one a place, 2 × 44 B, ADR 0156; 2,344 for
/// the played Sound's TAPE block, WALK's DIRECTION, TRON and DRIFT beside
/// SCRUB's KEY, ADR 0203; 2,360 with STRETCH LENGTH, GRAIN, SPRAY and END,
/// ADR 0204; 2,440 for the VCA's low-pass gate, 68 B and its padding, ADR
/// 0195, measured on the merged tree; 2,448 for the WHEEL and PRESSURE
/// sources' values and the voice's own pressure, private #514; 2,464 for TIMBRE's
/// value and the voice's own MPE bend and timbre, ADR 0252; 2,472 for the
/// played Sound's WIDTH, 4 B and its padding, ADR 0294; 2,480 for the
/// last block's OUT PAN and BASE, kept apart from what a retrigger
/// overwrites, ADR 0294).
pub const VOICE_CHAIN_BYTES: usize = 2480;

/// Framebuffer: 240 × 320 RGB565, one static in AXI (`chimera-board/src/display.rs`).
pub const FB_BYTES: usize = chimera_hal::FB_SIZE * 2; // 153_600
/// AXI for the card's `SdStore` (`chimera-board/src/sd.rs`, which asserts
/// it fits): a 512 B block buffer, the 512 B FAT sector cache and its tag,
/// the allocator hint and the SD driver's state. No heap, no handle table.
pub const STORE_RESERVE: usize = 2 * 1024;

/// AXI share for the FX bus (ADR 0014). `instrument.rs` asserts the sum of
/// everything placed in AXI.
pub const FX_BUS_BUDGET: usize = 256 * 1024; // 262_144

/// CPU cycles per sample (per voice for engines), measured on the chip with
/// the DWT cycle counter; each figure carries its bench date (ADR 0013).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Cost(pub u32);

impl Cost {
    pub const ZERO: Cost = Cost(0);

    /// The costlier of the two (`Ord::max`, in a const).
    pub const fn max(self, other: Cost) -> Cost {
        if other.0 > self.0 { other } else { self }
    }
}

impl Add for Cost {
    type Output = Cost;

    fn add(self, rhs: Cost) -> Cost {
        Cost(self.0 + rhs.0)
    }
}

/// `n` of the same cost: `PART_REST` a sounding Part (ADR 0343).
impl Mul<u32> for Cost {
    type Output = Cost;

    fn mul(self, times: u32) -> Cost {
        Cost(self.0 * times)
    }
}

impl Sum for Cost {
    fn sum<I: Iterator<Item = Cost>>(iter: I) -> Cost {
        iter.fold(Cost::ZERO, Add::add)
    }
}
