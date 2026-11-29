// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The card's DMA read path (spec § 4.2): SD multi-block reads over SPI2,
//! DMA2 stream 0 receiving and stream 1 sending 0xFF, run by one state
//! machine in `DMA2_STR0`. It fills the voices' stream rings and, in bench
//! builds, the console's timed reads. Every decision is host-tested
//! (`sd_proto`, `h7_spi`, `serve`, `ring`, `card_bus`); this shell runs
//! them on the registers.
//!
//! A transfer holds the bus as `Stream` from its take to its give. Only a
//! `Held`, made by `Held::take` and spent by `give`, reaches SPI2 and CS,
//! and only a `Held`'s `Staging` reads the DMA's buffer, so no view of it
//! outlives a burst's start.

mod held;
mod irq;

pub use chimera_hal::units::Hz;
use core::cell::UnsafeCell;
use core::marker::PhantomData;
use core::mem::{MaybeUninit, offset_of, replace};
use core::ptr::{addr_of, addr_of_mut};
use core::sync::atomic::{AtomicU32, Ordering};
use held::give;

use chimera_core::stream::layout::{Piece, RAW_CHUNK_BLOCKS, RAW_CHUNK_BYTES};
use chimera_core::stream::ring::{CardSide, Claim};
use chimera_core::stream::serve::{
    Attempt, ErrorStep, HeldRead, Parked, ReadError, Rot, Strikes, read_failed, readable,
};
use chimera_fat::h7_spi::{BurstLen, DmaEvent, Mbr, RegFault};
use chimera_fat::sd_proto::{
    BLOCK_BYTES, ProtoError, Reading, SCAN_BYTES, STREAM_BLOCK, TOKEN_TIMEOUT_MS,
};
use chimera_hal::Ms;
use chimera_hal::card_bus::{CardFault, Owner, Quiet, WATCHDOG_MS};
#[cfg(feature = "bench")]
use chimera_hal::units::{BlockCount, Lba};
use chimera_hal::units::{Bytes, BytesPerSec, Micros};
use cortex_m::peripheral::NVIC;
use stm32h7xx_hal::pac::{self, interrupt};

use crate::priority::{self, Priority};
use crate::sd::{BUS, CARD_ADDR, SD_FAST_HZ};
use crate::shared::{
    AUDIO_CYCLES, Cycles, MIDI_CYCLES, STREAM_STATS, Stamp, dwt, registry, rings, stamp,
};

/// The bound on any register poll.
pub const REG_WAIT_US: Micros = Micros::new(50);
/// The polled wait for a card not busy, before CMD18 and after CMD12:
/// about 20 µs at SCK.
const READY_BYTES: u32 = 64;

// Each burst renews the watchdog (`CardBus::renew`), so it bounds one
// burst, not a read whose every block may wait out a token (M2, private #761).
const _: () = assert!(WATCHDOG_MS.get() >= 2 * TOKEN_TIMEOUT_MS.get());

// DMAMUX1's channels 8 and 9 are DMA2's streams 0 and 1 (DMA1's are 0-7);
// SPI2's requests (RM0433, the PAC's `DMAREQ_ID_A`).
const RX_MUX: usize = 8;
const TX_MUX: usize = 9;
const SPI2_RX_DMA: u8 = 39;
const SPI2_TX_DMA: u8 = 40;
const RX: usize = 0;
const TX: usize = 1;

/// A raw chunk's blocks as the card clocks them, tokens and CRCs too: the
/// most a fill's bursts land past its start (`Reading::need`, I4).
const BLOCKS_LEN: usize = RAW_CHUNK_BLOCKS as usize * STREAM_BLOCK;

/// The busy drain's area, then the blocks, packed in place as they land:
/// the IRQ de-frames before it starts the next transfer, so one buffer is
/// enough.
#[repr(C, align(32))]
struct DmaBuf {
    scan: [u8; SCAN_BYTES],
    blocks: [u8; BLOCKS_LEN],
}

pub const STAGING_BYTES: usize = size_of::<DmaBuf>();
const SCAN_AT: usize = offset_of!(DmaBuf, scan);
const BLOCKS_AT: usize = offset_of!(DmaBuf, blocks);
const _: () = assert!(SCAN_AT == 0 && BLOCKS_AT == SCAN_BYTES);
// A raw chunk's packed data fits; no burst passes the end (I4).
const _: () = assert!(RAW_CHUNK_BYTES == RAW_CHUNK_BLOCKS as usize * BLOCK_BYTES);
const _: () = assert!(BLOCKS_LEN <= u16::MAX as usize);

// NOLOAD in the non-cacheable DMA region: nothing in it is read before the
// DMA or the CPU writes it. Reached only by address (`staged`) while a
// stream may run; a view of it only through `Staging`.
#[unsafe(link_section = ".ram_d2.dma")]
static mut DMA_BUF: MaybeUninit<DmaBuf> = MaybeUninit::uninit();

/// TX's source, in AXI flash, which DMA2 reaches.
static FF: u8 = 0xFF;

fn staged(at: usize) -> *mut u8 {
    addr_of_mut!(DMA_BUF).cast::<u8>().wrapping_add(at)
}

/// The card IRQ's counters, for `stats`.
pub struct CardStats {
    pub aborts: AtomicU32,
    pub stop_errors: AtomicU32,
    /// The longest entry of `DMA2_STR0`, in µs, audio preemption and all.
    pub irq_us_max: AtomicU32,
    /// The longest entry less the audio's and MIDI DIN's cycles inside it.
    pub irq_own_us_max: AtomicU32,
    /// Card faults set: a read failed past its retry (`serve::on_error`),
    /// a busy that never drained, a stop never sent; and an `init` that
    /// found no SPI divider, or a keep that lost the bus (never, both).
    pub faults: AtomicU32,
    /// Entries of `DMA2_STR0`, pends too.
    pub entries: AtomicU32,
    /// Reads that ended well, and their bursts: a TC entry each.
    pub reads: AtomicU32,
    pub bursts: AtomicU32,
    /// The most bursts one read took.
    pub bursts_max: AtomicU32,
}

pub static STATS: CardStats = CardStats {
    aborts: AtomicU32::new(0),
    stop_errors: AtomicU32::new(0),
    irq_us_max: AtomicU32::new(0),
    irq_own_us_max: AtomicU32::new(0),
    faults: AtomicU32::new(0),
    entries: AtomicU32::new(0),
    reads: AtomicU32::new(0),
    bursts: AtomicU32::new(0),
    bursts_max: AtomicU32::new(0),
};

/// The card IRQ's cycles folded into 64 bits: the UI loop's alone.
#[cfg(feature = "usb-console")]
static IRQ_TOTAL: cortex_m::interrupt::Mutex<
    core::cell::Cell<chimera_core::stream::stats::IrqCycles>,
> = cortex_m::interrupt::Mutex::new(core::cell::Cell::new(
    chimera_core::stream::stats::IrqCycles::new(0),
));

/// The card IRQ's own cycles since boot, its u32 folded in: called every
/// UI pass (`Usb::service`), far inside its 8.9 s wrap.
#[cfg(feature = "usb-console")]
pub fn irq_cycles() -> u64 {
    cortex_m::interrupt::free(|cs| {
        let c = IRQ_TOTAL.borrow(cs);
        let mut f = c.get();
        let t = f.fold(STREAM_STATS.irq_cycles.load(Ordering::Relaxed));
        c.set(f);
        t
    })
}

/// The card IRQ's own cycles and the time when `stats` last read them.
#[cfg(feature = "usb-console")]
#[derive(Clone, Copy)]
pub struct IrqMark {
    cycles: u64,
    /// The wall clock's cycles then (`WallClock`).
    at: u64,
}

#[cfg(feature = "usb-console")]
impl IrqMark {
    pub fn new(wall: u64) -> IrqMark {
        IrqMark {
            cycles: irq_cycles(),
            at: wall,
        }
    }
}

/// `stats`' stream lines at `wall` (`WallClock`'s cycles): the IRQ's
/// share since `mark`, which moves to now.
#[cfg(feature = "usb-console")]
pub fn tally(mark: &mut IrqMark, wall: u64) -> chimera_core::console::StreamTally {
    use chimera_core::console::{PerMille, StreamTally};
    use chimera_hal::units::Millis;
    let ld = |a: &AtomicU32| a.load(Ordering::Relaxed);
    let s = &STREAM_STATS;
    let then = replace(mark, IrqMark::new(wall));
    let own = mark.cycles.saturating_sub(then.cycles);
    let wall = wall.saturating_sub(then.at);
    StreamTally {
        underruns: ld(&s.underruns),
        cold: ld(&s.cold),
        unplanned: ld(&s.unplanned),
        card_faults: ld(&STATS.faults),
        frame_errors: ld(&s.frame_errors),
        unreadable: ld(&s.unreadable),
        held_at_cap: ld(&s.held_at_cap),
        late_refused: ld(&s.late_refused),
        quiet_ms_max: Millis::new(ld(&s.quiet_ms_max)),
        quiets: ld(&s.quiets),
        irq_us_max: Micros::new(ld(&STATS.irq_us_max)),
        irq_own_us_max: Micros::new(ld(&STATS.irq_own_us_max)),
        irq_share: PerMille::of(own, wall),
    }
}

/// Wakes the card IRQ.
pub fn pend() {
    NVIC::pend(pac::Interrupt::DMA2_STR0);
}

/// `fault card`'s fills still to fail a CRC.
#[cfg(feature = "fault-inject")]
static FAIL: AtomicU32 = AtomicU32::new(0);

/// `fault card`: the next `n` fills' transfers fail a CRC at their first
/// burst; two are the retry, then the read fault.
#[cfg(feature = "fault-inject")]
pub fn fail_next(n: u32) {
    FAIL.store(n, Ordering::Release);
}

/// The wants `serve_step` found it can't read: no wake for them.
static PARKED: Parked = Parked::new();

/// A Wanted slot this IRQ can read: its ring names a registry row, and
/// its chunk isn't parked (`serve::readable`).
fn wanted() -> bool {
    filling()
        && rings()
            .zip(registry())
            .is_some_and(|(r, reg)| readable(r, reg, &PARKED).next().is_some())
}

/// No write's quiet: under one, the fill in flight finishes and no new one
/// starts (decision 8).
fn filling() -> bool {
    BUS.quiet() == Quiet::Off
}

/// The UI loop's, each pass (`watch_in`): bank 2's with `bank2`, nothing
/// closed, where no stream plays.
pub fn watch(now: Ms) {
    // Closed with a stream still on the bus (a gate build's erase whose
    // wait ran out): the interrupt's `closed` grounds it and gives the bus
    // back, so the UI's card isn't lost till a reboot.
    #[cfg(feature = "bank2")]
    if crate::bank2::board_door(|d| (d.card.watch)(now)).is_none() && BUS.owner() == Owner::Stream {
        pend();
    }
    #[cfg(not(feature = "bank2"))]
    watch_in(now);
}

/// `watch`, and the panel's health check through the same door (ADR
/// 0326): the UI loop's, once a pass, between frames.
#[cfg(not(feature = "sd-probe"))]
pub fn watch_and_tend(now: Ms, display: &mut crate::Display) {
    #[cfg(feature = "bank2")]
    if crate::bank2::board_door(|d| {
        (d.card.watch)(now);
        (d.panel)(display);
    })
    .is_none()
        && BUS.owner() == Owner::Stream
    {
        pend();
    }
    #[cfg(not(feature = "bank2"))]
    {
        let _ = display;
        watch_in(now);
    }
}

/// A transfer stuck past `WATCHDOG_MS` (a TE, a MODF, a lost TC) is asked
/// to abort. A want left with the bus free (a failed fill requeued, or
/// one whose look found the bus the UI's) is woken here; a parked one,
/// whose chunk can't be read, is not.
fn watch_in(now: Ms) {
    if !unstick(now) && BUS.owner() == Owner::Free && serving() && wanted() {
        pend();
    }
}

/// What bank 1 may call of the card interrupt's work (ADR 0175): with
/// `bank2`, `IrqState`'s steps, the reads, the stops and the de-framing
/// are bank 2's (`bank2.x`'s `card_dma` globs). Bank 1 keeps `init`, the
/// handler's shim (its clocks and counters, the flags, `closed`) and the
/// ground and give a closed door still needs.
#[cfg(feature = "bank2")]
#[repr(C)]
pub(crate) struct CardDoor {
    step: fn(&mut IrqState, DmaEvent, Abort),
    watch: fn(Ms),
}

#[cfg(feature = "bank2")]
impl CardDoor {
    pub(crate) const DOOR: CardDoor = CardDoor {
        step: IrqState::step,
        watch: watch_in,
    };
}

/// A stuck transfer asked to abort; true if one was.
fn unstick(now: Ms) -> bool {
    let asked = BUS.stuck(now).is_some_and(|h| BUS.ask_abort(h));
    if asked {
        pend();
    }
    asked
}

/// A card is mounted and not faulted.
fn serving() -> bool {
    CARD_ADDR.get().is_some() && BUS.fault() == CardFault::Clear
}

/// Why a transfer stopped early.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Why {
    Proto(ProtoError),
    Reg(RegFault),
    /// A poll passed its bound.
    Bound,
    /// The card still busy before CMD18 (`READY_BYTES`).
    Busy,
    /// The watchdog asked.
    Asked,
    /// A DMA transfer error.
    Dma,
    Unmounted,
    /// No command argument for the block (an SDSC card past 4 GiB).
    Range,
}

impl Why {
    /// A failure the protocol doesn't name, which `Rot` can't blame on a
    /// chunk: counted toward `Strikes`. No card, or a block past an SDSC
    /// card's reach, is not the card's.
    fn strikes(self) -> bool {
        match self {
            Why::Reg(_) | Why::Bound | Why::Busy | Why::Asked | Why::Dma => true,
            Why::Proto(_) | Why::Unmounted | Why::Range => false,
        }
    }
}

/// What the IRQ runs on: the SPI clock it set and its bounds.
struct Line {
    mbr: Mbr,
    /// Bytes a second at the real SCK (M5).
    clock: BytesPerSec,
    /// `REG_WAIT_US` in cycles.
    reg_wait: Cycles,
    /// `TOKEN_TIMEOUT_MS` of bytes at SCK: the busy drain's bound.
    drain_bytes: Bytes,
    cycles_per_us: Cycles,
}

impl Line {
    fn us(&self, cycles: Cycles) -> Micros {
        Micros::new(cycles.get() / self.cycles_per_us.get())
    }
}

/// Polls `ready` for at most `cycles` cycles and `cycles` tries, so a
/// cycle counter that doesn't count still ends it.
fn wait(cycles: Cycles, mut ready: impl FnMut() -> bool) -> bool {
    let t0 = dwt();
    for _ in 0..cycles.get() {
        if ready() {
            return true;
        }
        if dwt().since(t0) > cycles {
            break;
        }
    }
    ready()
}

fn dma2() -> &'static pac::dma1::RegisterBlock {
    // SAFETY: DMA2 is this file's alone (the audio's streams are DMA1's),
    // touched only by `init`, before `DMA2_STR0` is unmasked, and by that
    // handler, which doesn't nest with itself. The block is always mapped.
    unsafe { &*pac::DMA2::ptr() }
}

/// LISR's flags of streams 0 and 1 (LIFCR's bits sit where they do).
const STREAMS_0_1: u32 = 0x0F7D;

/// LISR's flags for streams 0 and 1, read, then cleared: only those read,
/// so a TC landing between the two is seen next entry. FEIF is ignored:
/// spurious in direct mode.
fn events() -> DmaEvent {
    let d = dma2();
    let isr = d.lisr.read();
    let ev = DmaEvent::of(
        isr.tcif0().is_complete(),
        isr.teif0().is_error() || isr.teif1().is_error(),
    );
    // SAFETY: LIFCR's clear bits for flags LISR showed set.
    d.lifcr
        .write(|w| unsafe { w.bits(isr.bits() & STREAMS_0_1) });
    ev
}

fn clear_streams(d: &pac::dma1::RegisterBlock) {
    d.lifcr.write(|w| {
        w.ctcif0()
            .clear()
            .chtif0()
            .clear()
            .cteif0()
            .clear()
            .cdmeif0()
            .clear()
            .cfeif0()
            .clear();
        w.ctcif1()
            .clear()
            .chtif1()
            .clear()
            .cteif1()
            .clear()
            .cdmeif1()
            .clear()
            .cfeif1()
            .clear()
    });
}

/// The bus, held as `Stream` by this handler, both streams off. Made only
/// by `take`, spent only by `give`: the one way to SPI2 and CS.
struct Held {
    /// The HAL's CFG1, put back at the give.
    cfg1: u32,
}

/// A burst in flight: the DMA may write the staging.
struct Flying(Held);

/// The DMA buffer while both streams are off. Each view covers only bytes
/// the transfer under way wrote, and is formed right after the burst or
/// the read that wrote them.
struct Staging<'h>(PhantomData<&'h mut Held>);

const SCAN_LEN: BurstLen = match BurstLen::new(SCAN_BYTES) {
    Some(n) => n,
    None => panic!(),
};

/// A burst's target in the staging.
struct Dest {
    at: u32,
    n: BurstLen,
}

impl Dest {
    /// A busy drain's.
    fn scan() -> Dest {
        Dest {
            at: staged(SCAN_AT) as u32,
            n: SCAN_LEN,
        }
    }

    /// The next burst of a read whose data ends at `end`: what it still
    /// needs, landed after the data; `None` past the staging (I4).
    fn of(r: &Reading, kind: &Kind, end: usize) -> Option<Dest> {
        let from = kind.landing(end);
        let need = usize::try_from(r.need().get()).ok()?;
        let n = match kind {
            Kind::Fill(_) => need,
            // A bench read longer than the staging lands it over and over.
            #[cfg(feature = "bench")]
            Kind::Bench => need.min(BLOCKS_LEN),
        };
        // `Reading::need` and `ChunkRead`'s pieces keep a fill inside; this
        // keeps the DMA so.
        (from + n <= BLOCKS_LEN).then_some(())?;
        Some(Dest {
            at: staged(BLOCKS_AT + from) as u32,
            n: BurstLen::new(n)?,
        })
    }
}

/// Whether the handler's entry found an abort asked (`CardBus::ask_abort`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Abort {
    Asked,
    Unasked,
}

/// A slot's fill: one job, however many CMD18s its chunk takes.
struct Fill {
    /// The one `Claim` (Task 5) of the slot.
    claim: Claim,
    /// Its file's registry row, held until the fill drops (private #597), and
    /// the chunk's read on it.
    row: HeldRead<'static>,
    /// The piece under way.
    piece: Piece,
    /// Its piece's first read, or the retry (`serve::on_error`).
    attempt: Attempt,
}

/// What a transfer is for.
enum Kind {
    Fill(Fill),
    #[cfg(feature = "bench")]
    Bench,
}

impl Kind {
    /// Where a burst lands, the data so far ending at `end`: a fill's after
    /// it, so a chunk's blocks lie whole for `deframe`; a bench read's,
    /// only CRC-checked, at the start each time.
    fn landing(&self, end: usize) -> usize {
        match self {
            Kind::Fill(_) => end,
            #[cfg(feature = "bench")]
            Kind::Bench => 0,
        }
    }

    /// Where a read's data starts: a piece's after the pieces before it.
    fn start(&self) -> usize {
        match self {
            Kind::Fill(f) => f.piece.at as usize * BLOCK_BYTES,
            #[cfg(feature = "bench")]
            Kind::Bench => 0,
        }
    }
}

/// The bench's answer still owed when the bus is given; nothing outside
/// bench builds.
#[derive(Default)]
struct Owed(#[cfg(feature = "bench")] Option<ReadFail>);

/// A read's end, after its busy drained.
enum Then {
    /// It ended well: the next pick.
    Next {
        done: Done,
        /// Cycles at CMD18.
        t0: Cycles,
    },
    /// An abort: the bus goes back, then the answer.
    Give(Owed),
    /// A fill's piece read: the next piece's CMD18, on the bus held.
    More(Fill),
    /// A piece's transfer failed once: the bus back, then the piece again
    /// on the next entry.
    Retry(Fill),
}

/// What a good read leaves to answer.
enum Done {
    /// The chunk is already in its slot.
    Filled,
    #[cfg(feature = "bench")]
    Bench,
}

enum Phase {
    /// A CMD18's bursts.
    Read {
        walk: Reading,
        /// Cycles at CMD18.
        t0: Cycles,
        kind: Kind,
        /// Where the read's packed data ends, and where the burst's bytes.
        end: usize,
        upto: usize,
    },
    /// After CMD12: a 0xFF burst into `scan` while the card is busy, at
    /// most `left` bytes more.
    Drain { left: u32, then: Then },
}

/// A burst under way.
struct Transfer {
    bus: Flying,
    phase: Phase,
}

enum Job {
    Idle,
    Read(Transfer),
}

struct IrqState {
    side: CardSide<'static>,
    job: Job,
    line: Line,
    /// Bursts of the read under way.
    bursts: u32,
    /// A fill to read again (`Then::Retry`): first at the next look.
    retry: Option<Fill>,
    /// The chunks that didn't de-frame: a card's once, a file's after.
    rot: Rot,
    /// Fills failed in a row for a reason the protocol doesn't name
    /// (`Why::strikes`).
    strikes: Strikes,
}

/// A cell only `DMA2_STR0` opens.
struct IrqOnly<T>(UnsafeCell<MaybeUninit<T>>);

// SAFETY: the value is reached only by `set` and `get`, whose contracts
// keep one access at a time: `set` once by `init` before `DMA2_STR0` is
// unmasked, then `get` at that handler's top, which doesn't nest with
// itself.
unsafe impl<T: Send> Sync for IrqOnly<T> {}

impl<T> IrqOnly<T> {
    const fn new() -> Self {
        Self(UnsafeCell::new(MaybeUninit::uninit()))
    }

    /// # Safety
    /// Once, by `init`, before `DMA2_STR0` is unmasked.
    unsafe fn set(&self, v: T) {
        // SAFETY: per the contract, nothing else reaches the cell yet.
        unsafe { (*self.0.get()).write(v) };
    }

    /// # Safety
    /// Only at the top of `DMA2_STR0`, its one call site, after `set`; the
    /// reference is dropped before the handler returns.
    #[expect(
        clippy::mut_from_ref,
        reason = "the handler's one reference, as the SAFETY comment says"
    )]
    unsafe fn get(&self) -> &mut T {
        // SAFETY: set before the handler could run, and the handler doesn't
        // nest, so this is the one reference.
        unsafe { (*self.0.get()).assume_init_mut() }
    }
}

static IRQ: IrqOnly<IrqState> = IrqOnly::new();

/// DMA2's streams for SPI2, then the IRQ's state, then `DMA2_STR0` at
/// `Priority::CARD`, unmasked last. `spi_ker` is SPI2's kernel clock
/// (`Spi::<SPI2, _>::kernel_clk_unwrap`). False, the IRQ left masked and
/// counted a fault, if no divider brings that clock to `SD_FAST_HZ`: then
/// nothing streams (the boot lends the registry no rows).
#[must_use]
pub fn init(nvic: &mut NVIC, side: CardSide<'static>, spi_ker: Hz, cpu: Hz) -> bool {
    let Some(mbr) = Mbr::fastest(spi_ker.get(), SD_FAST_HZ) else {
        STATS.faults.fetch_add(1, Ordering::Relaxed);
        return false;
    };
    // SAFETY: before `DMA2_STR0` is unmasked, in thread mode, as the audio's
    // DMA1 enable is; DMAMUX1's channels 8 and 9 are this file's alone.
    let (rcc, mux) = unsafe { (&*pac::RCC::ptr(), &*pac::DMAMUX1::ptr()) };
    rcc.ahb1enr.modify(|_, w| w.dma2en().set_bit());
    let _ = rcc.ahb1enr.read();
    // SAFETY: 39 and 40 are SPI2's RX and TX requests in RM0433's DMAMUX1
    // table; channels 8 and 9 are DMA2's streams 0 and 1, this file's alone.
    unsafe {
        mux.ccr[RX_MUX].modify(|_, w| w.dmareq_id().bits(SPI2_RX_DMA));
        mux.ccr[TX_MUX].modify(|_, w| w.dmareq_id().bits(SPI2_TX_DMA));
    }
    let d = dma2();
    // SAFETY: SPI2's block is always mapped; only its data registers'
    // addresses are taken.
    let spi = unsafe { &*pac::SPI2::ptr() };
    let (rx, tx) = (&d.st[RX], &d.st[TX]);
    rx.cr.modify(|_, w| w.en().disabled());
    tx.cr.modify(|_, w| w.en().disabled());
    // SAFETY: the SPI's data registers, which the streams move bytes at.
    unsafe {
        rx.par.write(|w| w.pa().bits(addr_of!(spi.rxdr) as u32));
        tx.par.write(|w| w.pa().bits(addr_of!(spi.txdr) as u32));
    }
    rx.cr.write(|w| {
        w.dir()
            .peripheral_to_memory()
            .minc()
            .incremented()
            .pinc()
            .fixed();
        w.psize().bits8().msize().bits8().pl().high();
        w.tcie().enabled().teie().enabled()
    });
    tx.cr.write(|w| {
        w.dir().memory_to_peripheral().minc().fixed().pinc().fixed();
        w.psize().bits8().msize().bits8().pl().high()
    });
    // Direct mode: no FIFO, so FEIF means nothing.
    rx.fcr.write(|w| w.dmdis().enabled());
    tx.fcr.write(|w| w.dmdis().enabled());
    clear_streams(d);
    let cycles_per_us = Cycles::new((cpu.get() / 1_000_000).max(1));
    let clock = BytesPerSec::spi(mbr.sck_hz(spi_ker.get()));
    let line = Line {
        mbr,
        clock,
        reg_wait: Cycles::new(REG_WAIT_US.get() * cycles_per_us.get()),
        drain_bytes: clock.bytes_in(TOKEN_TIMEOUT_MS),
        cycles_per_us,
    };
    let st = IrqState {
        side,
        job: Job::Idle,
        line,
        bursts: 0,
        retry: None,
        rot: Rot::new(),
        strikes: Strikes::new(),
    };
    // SAFETY: once (`side` exists once: `Rings::sides`), before the unmask.
    unsafe { IRQ.set(st) };
    priority::set_irq(nvic, pac::Interrupt::DMA2_STR0, Priority::CARD);
    // SAFETY: the state is set; the handler touches DMA2, SPI2 and CS only
    // as above.
    unsafe { NVIC::unmask(pac::Interrupt::DMA2_STR0) };
    true
}

/// RX's transfer complete or error, or a pend (a want, a give, an abort):
/// one step of the job. A pend mid-transfer is ignored (I6).
#[interrupt]
fn DMA2_STR0() {
    let enter = clocks();
    STATS.entries.fetch_add(1, Ordering::Relaxed);
    // SAFETY: `IRQ`'s one `get`: `init` set it before unmasking this
    // handler, which doesn't nest with itself.
    let st = unsafe { IRQ.get() };
    let ev = events();
    let asked = if BUS.take_abort() {
        Abort::Asked
    } else {
        Abort::Unasked
    };
    // Bank 2's work through the door; closed, no stream plays.
    #[cfg(feature = "bank2")]
    if crate::bank2::board_door(|d| (d.card.step)(st, ev, asked)).is_none() {
        closed(st);
    }
    #[cfg(not(feature = "bank2"))]
    st.step(ev, asked);
    let leave = clocks();
    let wall = leave.at.since(enter.at);
    let own = wall
        .get()
        .saturating_sub(leave.over.since(enter.over).get());
    // The bench's check is no streaming cost.
    #[cfg(feature = "bench")]
    let own = own.saturating_sub(bench::CHECK_CYCLES.swap(0, Ordering::Relaxed));
    let own_us = st.line.us(Cycles::new(own)).get();
    STATS
        .irq_us_max
        .fetch_max(st.line.us(wall).get(), Ordering::Relaxed);
    STATS.irq_own_us_max.fetch_max(own_us, Ordering::Relaxed);
    // CARD IRQ: the streams' own share of the CPU.
    STREAM_STATS.irq_cycles.fetch_add(own, Ordering::Relaxed);
}

/// The cycle counter and the cycles of the interrupts over this one (the
/// audio's and the MIDI level's, DIN's and USB's) as one pair.
#[inline(always)]
fn clocks() -> Stamp {
    stamp(|| {
        AUDIO_CYCLES
            .load(Ordering::Relaxed)
            .wrapping_add(MIDI_CYCLES.load(Ordering::Relaxed))
    })
}

/// An entry with bank 2 closed: nothing is read. Only a gate build's
/// `bank2 erase` closes a live door, once the bus is free of streams
/// (`close_tape`, which asks an abort first, so bank 2's stop sends CMD12
/// while the door is open). A burst still in flight even then (the IRQ
/// wedged past both waits) is grounded, CS high, the bus given back and
/// its claim requeued, with no CMD12 (bank 2's): the UI's next command
/// finds the card mid-read and recovers it as any failed command. A bench
/// read in flight is answered `Fault`. The flags were cleared (`events`).
#[cfg(feature = "bank2")]
#[inline(never)]
fn closed(st: &mut IrqState) {
    if let Some(f) = st.retry.take() {
        st.side.requeue(f.claim);
    }
    let Job::Read(Transfer { bus, phase }) = replace(&mut st.job, Job::Idle) else {
        return;
    };
    let h = bus.ground(&st.line);
    h.deselect();
    give(h, &st.line);
    match phase {
        Phase::Read {
            kind: Kind::Fill(f),
            ..
        }
        | Phase::Drain {
            then: Then::More(f) | Then::Retry(f),
            ..
        } => st.side.requeue(f.claim),
        // The bench's read, read or stopping: its mailbox answered, so a
        // later read isn't `Busy` for good.
        #[cfg(feature = "bench")]
        Phase::Read {
            kind: Kind::Bench, ..
        }
        | Phase::Drain {
            then: Then::Next {
                done: Done::Bench, ..
            },
            ..
        } => MAIL.answer(Err(ReadFail::Fault)),
        Phase::Drain {
            then: Then::Give(owed),
            ..
        } => settle(owed),
        // A fill read whole: in its slot already.
        Phase::Drain {
            then: Then::Next { .. },
            ..
        } => {}
    }
}

/// The work chosen, claimed with the bus held.
enum Work {
    Fill(Fill),
    /// The bench's mailbox read.
    #[cfg(feature = "bench")]
    Bench(Lba, BlockCount),
    Nothing,
}

/// The read fault: nothing starts until the UI's re-init and mount clear
/// it. Counted once (`counted`).
fn set_fault() {
    let was = BUS.fault();
    BUS.set_fault(CardFault::Read);
    counted(was);
}

/// A fault just set from `was`: counted if it is a new one, so a decided
/// fault whose CMD12 then fails (`abort` → `stop` → `fault`) counts once.
fn counted(was: CardFault) {
    if was == CardFault::Clear && BUS.fault() == CardFault::Read {
        STATS.faults.fetch_add(1, Ordering::Relaxed);
    }
}

/// A fill's read error, decided (`serve::read_failed`, which sets the
/// fault and counts a frame error), its fault counted.
fn failed(err: ReadError) -> ErrorStep {
    let was = BUS.fault();
    let step = read_failed(err, &BUS, &STREAM_STATS);
    counted(was);
    step
}

/// A bench answer owed, given once the bus is.
fn settle(owed: Owed) {
    #[cfg(feature = "bench")]
    if let Owed(Some(f)) = owed {
        MAIL.answer(Err(f));
    }
    #[cfg(not(feature = "bench"))]
    let Owed() = owed;
}

#[cfg(feature = "bench")]
use bench::MAIL;
#[cfg(feature = "bench")]
pub use bench::{
    BenchPort, FILL_RING, ReadFail, beds, bench_port, clear_fault, fill_beds, fill_time, fills,
    inject,
};

/// The console's timed reads (I6): the thread posts one and polls for its
/// answer; the IRQ runs it as a job of its own. The thread never takes the
/// bus, so nothing waits on its own interrupt.
#[cfg(feature = "bench")]
mod bench;
