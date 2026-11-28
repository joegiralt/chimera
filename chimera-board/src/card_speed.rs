// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The console's `card` on the unit (bench builds): multi-block reads over
//! two test files' runs, each posted to the card IRQ (`BenchPort`) and
//! timed there by the cycle counter, from the UI loop while audio runs.
//! Every read keeps `SD_IDLE_MS` and the whole run `DEADLINE_MS`; audio,
//! MIDI and the watchdog's kicks run above it in interrupts throughout.
//!
//! `card dma` (B2–B10) runs on the streaming driver itself: each verb
//! starts a run that `CardBench::tick` moves on from every UI pass, timing
//! and moving bytes only; the console's `card` math holds the rest. All
//! of it only with bank 2: the other bench sets have no FLASH for it.

use core::mem::MaybeUninit;
use core::ptr::addr_of_mut;
use core::sync::atomic::{AtomicBool, Ordering};

use chimera_core::console::{
    CardFail, CardKind, DEADLINE_MS, DmaReport, Extents, FILE_BLOCKS, FILES, Histogram, Inject,
    RANDOM_READS, READ_BLOCKS,
};
use chimera_core::hw::STREAM_VOICES;
use chimera_core::note_queue::NoteProducer;
use chimera_core::storage::{HEADER_LEN, SOURCE_HEAD_LEN};
use chimera_core::stream::bench::{MAX_BED_CHUNKS, Ratio};
use chimera_core::stream::units::SourceRate;
use chimera_fat::Medium;
use chimera_hal::Ms;
use chimera_hal::store::{Dir, FileName, StoreError, VolumeId};
use chimera_hal::units::{BlockCount, Bytes, Micros, StreamCount};
use embedded_sdmmc::Block;

use crate::card_dma::{BenchPort, bench_port};
use crate::controls::now_ms;
use crate::sd::SdStore;

mod dma;
mod files;

const READ_RUN: BlockCount = match BlockCount::new(READ_BLOCKS) {
    Some(n) => n,
    None => panic!("READ_BLOCKS is 0"),
};
/// Audio counts as running if it renders a block within this.
const LIVE_MS: u32 = 10;
/// Kept back from a test file's write for deleting it if it fails.
const DELETE_RESERVE_MS: u32 = 3_000;
/// A test file's write starts only with this long left of the deadline.
const WRITE_MIN_MS: u32 = DELETE_RESERVE_MS + 1_000;
/// The chord's voices start before the loaded reads are timed.
const SETTLE_US: u32 = 100_000;
/// Eight voices on channel 1, an octave and a half of C major sevenths.
const CHORD: [u8; 8] = [48, 52, 55, 59, 60, 64, 67, 71];
/// Names `card clean` deletes per listing.
const CLEAN_BATCH: usize = 8;

/// The latency samples and the DMA benches' buffers: a static, not the
/// stack. All zero, so `.bss`.
struct Bufs {
    lat: [u32; RANDOM_READS],
    /// A B2 set's reads, for its p99.
    set: Histogram<SET_BUCKETS>,
    /// `BEDS.CHK`, read once a boot.
    table: [u8; TABLE_MAX],
    /// B5's 4 KB.
    write: [Block; WRITE_BLOCKS],
}

static mut BUFS: Bufs = Bufs {
    lat: [0; RANDOM_READS],
    set: Histogram::new(),
    table: [0; TABLE_MAX],
    write: [const {
        Block {
            contents: [0; Block::LEN],
        }
    }; WRITE_BLOCKS],
};
static BUFS_TAKEN: AtomicBool = AtomicBool::new(false);
// 10,004 B, NOLOAD in AXI (`.uninit`), whose bench margin holds it: D2
// is the UI's and the voices' (ADR 0306, private #1063). Built in place by `take`.
#[unsafe(link_section = ".uninit.card_speed.HIST")]
static mut HIST: MaybeUninit<Histogram<HIST_BUCKETS>> = MaybeUninit::uninit();
static mut DMA: MaybeUninit<Dma> = MaybeUninit::uninit();

pub struct CardBench {
    bufs: &'static mut Bufs,
    /// The run's histogram: every verb's timed operation.
    hist: &'static mut Histogram<HIST_BUCKETS>,
    dma: &'static mut Dma,
    port: BenchPort,
    notes: NoteProducer<'static>,
    cpu_hz: u32,
}

/// The one `CardBench`, over the `CARD` note source and the card IRQ's
/// bench port.
pub fn take(notes: NoteProducer<'static>, cpu_hz: u32) -> Option<CardBench> {
    if BUFS_TAKEN.swap(true, Ordering::AcqRel) {
        return None;
    }
    let port = bench_port()?;
    // SAFETY: the flag lets exactly one caller past, so these are the only
    // references to `BUFS`, `HIST` and `DMA` ever made.
    let (bufs, hist, dma) = unsafe {
        (
            &mut *addr_of_mut!(BUFS),
            Histogram::init_in_place(&mut *addr_of_mut!(HIST)),
            (*addr_of_mut!(DMA)).write(Dma::new()),
        )
    };
    Some(CardBench {
        bufs,
        hist,
        dma,
        port,
        notes,
        cpu_hz,
    })
}

fn test_file(i: usize) -> FileName {
    let stem = [b"CARD0", b"CARD1"][i % FILES];
    FileName::new(Dir::Bench, stem, b"BIN").expect("an 8.3 name")
}

/// The run's one deadline, on the ms clock (no wrap in 49 days).
struct Deadline(Ms);

impl Deadline {
    fn left_ms(&self) -> u32 {
        DEADLINE_MS.saturating_sub(now_ms().since(self.0))
    }

    /// The next card operation's cap: what is left, less `reserve_ms`
    /// kept for what must follow it. `Timeout` if nothing is.
    fn arm(&self, store: &SdStore, reserve_ms: u32) -> Result<(), CardFail> {
        let left = self.left_ms().saturating_sub(reserve_ms);
        if left == 0 {
            return Err(CardFail::Timeout);
        }
        store.device().cap(Some(left));
        Ok(())
    }

    /// `f`, one card operation, under `arm(0)`: a card timeout once the
    /// deadline is spent is the deadline's.
    fn op<T>(
        &self,
        store: &mut SdStore,
        f: impl FnOnce(&mut SdStore) -> Result<T, StoreError>,
    ) -> Result<T, CardFail> {
        self.arm(store, 0)?;
        f(store).map_err(|e| match e {
            StoreError::Timeout if self.left_ms() == 0 => CardFail::Timeout,
            e => CardFail::Store(e),
        })
    }
}

/// B2's sizes, in blocks: 1, 2, 4, 8 and 16 KB.
const B2_BLOCKS: [u32; 5] = [2, 4, 8, 16, 32];
/// B2's sets: each size idle, then each with the chord.
const B2_SETS: usize = 2 * B2_BLOCKS.len();
const B2_READS: u32 = 20_000;
const BURSTS: u32 = 1_000;
/// B7's reads each way.
const BACK_READS: u32 = 20_000;
/// B4's length; B6, B8 and B10 run as long.
const SUSTAIN_MS: u32 = 600_000;
const STALL_MS: u32 = 1_800_000;
const INJECT_MS: u32 = 120_000;
const INJECTIONS: u32 = 100;
const INJECT_EVERY_MS: u32 = 1_000;
/// B9's UI read, this long after its injection.
const INJECT_READ_MS: u32 = 10;
const WAKE_EVERY_MS: u32 = 50;
const WRITE_EVERY_MS: u32 = 1_000;
const SAVE_EVERY_MS: u32 = 60_000;
/// A tick's reads stop past this, so the UI loop runs between them.
const TICK_MS: u32 = 5;
/// B3's heads prime before its first burst.
const PRIME_MS: u32 = 1_000;
/// A burst not landed in this is recorded past the histogram.
const BURST_GIVE_UP_MS: u32 = 1_000;
/// B3 holds the heads all but still, so only its bursts read.
const STILL: Ratio = match Ratio::from_milli(1) {
    Some(r) => r,
    None => panic!(),
};
/// B4 reads each stream at 1.2×, the spec's worst read rate (§ 2), so the
/// budget's 0.8 is taken off a rate actually run.
const SUSTAIN_SPEED: Ratio = match Ratio::from_milli(1_200) {
    Some(r) => r,
    None => panic!(),
};
/// B3's burst: a read for every stream.
const BURST_READS: u32 = StreamCount::MAX.get() as u32;
const B9_STREAMS: StreamCount = match StreamCount::new(2) {
    Some(n) => n,
    None => panic!(),
};
const HIST_BUCKETS: usize = 2_500;
/// A B2 set's p99 past 100 ms drops its point from the fit.
const SET_BUCKETS: usize = 1_000;
/// `BEDS.CHK`'s cap, as `put`'s.
const TABLE_MAX: usize = 9 * 1024;
const _: () = assert!(5 + 8 * (6 + 4 * MAX_BED_CHUNKS) <= TABLE_MAX);
/// A source's head record: after the file's header, its tag and length.
const HEAD_AT: usize = HEADER_LEN + 4;
const HEAD_END: usize = HEAD_AT + SOURCE_HEAD_LEN;
const WRITE_BLOCKS: usize = 8;
const FOUR_K: BlockCount = match BlockCount::new(WRITE_BLOCKS as u32) {
    Some(n) => n,
    None => panic!(),
};
const _: () = assert!(FILE_BLOCKS.is_multiple_of(WRITE_BLOCKS as u32));

/// What the UI loop does for a run this pass.
#[derive(Clone, Copy, Debug, Default)]
pub struct Ask {
    /// B6: every row redrawn.
    pub redraw: bool,
    /// B6: the project saved, then `saved`.
    pub save: bool,
}

/// The card IRQ's and the audio's counters at a run's start.
#[derive(Clone, Copy)]
struct Counts {
    overruns: u32,
    aborts: u32,
    stop_errors: u32,
    faults: u32,
    entries: u32,
    reads: u32,
    bursts: u32,
    /// The card IRQ's own cycles (CARD IRQ's share), folded.
    irq_cycles: u64,
}

/// What a streaming run does besides its streams.
enum Side {
    /// B4, B8.
    Plain,
    /// B5: `writes` so far, into `Dma::stall`.
    Stall { writes: u32, errors: u32 },
    /// B6.
    Ui {
        last: Ms,
        window: Ms,
        passes: u32,
        fps_min: u32,
        frozen_ms: u32,
        saves: u32,
        save_ok: bool,
    },
    /// B9 with a fault, B10 without: `done` injections or reads asked.
    Reads {
        fault: Option<Inject>,
        done: u32,
        read_at: Option<Ms>,
        reads: u32,
        ok: u32,
    },
}

enum Work {
    /// B2: `done` reads of set `set`; each set's p99 a point.
    Chunk {
        set: usize,
        done: u32,
        points: [Option<(Bytes, Micros)>; B2_SETS],
        rng: u64,
    },
    Burst {
        done: u32,
    },
    /// B7: backward first, then forward; µs summed each way.
    Back {
        done: u32,
        at: (usize, u32),
        sums: [u64; 2],
        rng: u64,
    },
    /// `seen`: the fills drained into the histogram; `lost`: those the
    /// ring had moved past.
    Streams {
        n: StreamCount,
        ms: u32,
        seen: u32,
        lost: u32,
        side: Side,
    },
}

struct Run {
    began: Ms,
    card: (CardKind, u32),
    counts: Counts,
    work: Work,
}

/// `card dma`'s state: a static.
struct Dma {
    run: Option<Run>,
    last: Option<DmaReport>,
    /// The beds' volume, bed 0 for the UI reads, and the beds' rate.
    vol: Option<VolumeId>,
    bed0: Option<FileName>,
    rate: Option<SourceRate>,
    /// B5's test file's runs.
    stall: Option<Extents>,
    /// Each bed's runs on the card.
    runs: [u32; STREAM_VOICES],
}

/// A whole small file into `buf`; `over` if it doesn't fit.
struct Fill<'a> {
    buf: &'a mut [u8],
    n: usize,
    over: bool,
}

/// A source's first `HEAD_END` bytes.
struct Head {
    buf: [u8; HEAD_END],
    n: usize,
}

/// The first chunk of a read, then a break.
struct First;
