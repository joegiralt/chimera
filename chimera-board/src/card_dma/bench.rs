// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use core::mem::MaybeUninit;
use core::ptr::{addr_of, addr_of_mut};
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering, fence};

use crate::shared::dwt;
use chimera_core::stream::bench::{BENCH, BenchBeds};
use chimera_core::stream::layout::ChunkIdx;
use chimera_core::voice_alloc::StreamVoice;
use chimera_fat::sd_proto::ProtoError;
use chimera_hal::card_bus::CardFault;
use chimera_hal::store::StoreError;
use chimera_hal::units::{BlockCount, Lba, Micros, Millis};

use chimera_core::console::Inject;

use super::{BUS, CARD_ADDR, Dest, Held, pend, unstick};
use crate::controls::now_ms;
use crate::sd::SD_IDLE_MS;

/// Fills that went Ready since boot: also the next index into `FILL_US`.
static FILLS: AtomicU32 = AtomicU32::new(0);
/// The fill ring's length: the UI drains it every pass, far more often.
pub const FILL_RING: u32 = 64;
/// Each fill's µs, from its last piece's CMD18 to its Ready.
static FILL_US: [AtomicU32; FILL_RING as usize] = [const { AtomicU32::new(0) }; FILL_RING as usize];

/// The IRQ's, the one writer: a fill went Ready in `us`.
pub(super) fn filled(us: Micros) {
    let i = FILLS.load(Ordering::Relaxed);
    FILL_US[(i % FILL_RING) as usize].store(us.get(), Ordering::Relaxed);
    FILLS.store(i.wrapping_add(1), Ordering::Release);
}

/// Fills since boot.
pub fn fills() -> u32 {
    FILLS.load(Ordering::Acquire)
}

/// Fill `i`'s time; `None` before it lands, or once the IRQ may be
/// writing its slot again (checked after the read).
pub fn fill_time(i: u32) -> Option<Micros> {
    let us = FILL_US[(i % FILL_RING) as usize].load(Ordering::Relaxed);
    // As a seqlock's reader: the slot is read before the count is.
    fence(Ordering::Acquire);
    (1..FILL_RING)
        .contains(&FILLS.load(Ordering::Relaxed).wrapping_sub(i))
        .then_some(Micros::new(us))
}

/// The fault armed for the next read burst: 0 none, else `Inject`'s.
static ARMED: AtomicU8 = AtomicU8::new(0);
const KINDS: [Inject; 3] = [Inject::Abort, Inject::Te, Inject::Modf];
/// DTCM's base: DMA2 has no path to it, so a burst aimed there is a
/// transfer error that writes nothing (RM0433 § 2.1).
const DTCM: u32 = 0x2000_0000;
/// CR1 with SPE and without SSI: MODF, as SSM = 1 (I3's bench breach).
const SPE_ONLY: u32 = 1;

/// B9's: the next read burst gets `i`.
pub fn inject(i: Inject) {
    let code = KINDS
        .iter()
        .position(|&k| k == i)
        .map_or(0, |p| p as u8 + 1);
    ARMED.store(code, Ordering::Release);
}

/// Any fault still armed, dropped.
pub fn clear_fault() {
    ARMED.store(0, Ordering::Release);
}

/// The armed fault, taken by this burst; a TE's burst aims at DTCM.
pub(super) fn aim(dest: Dest) -> (Dest, Option<Inject>) {
    let fault = match ARMED.swap(0, Ordering::AcqRel) {
        0 => None,
        c => KINDS.get(usize::from(c) - 1).copied(),
    };
    match fault {
        Some(Inject::Te) => (Dest { at: DTCM, ..dest }, fault),
        _ => (dest, fault),
    }
}

/// The burst just started: an abort asked, or CR1 without SSI.
pub(super) fn strike(fault: Option<Inject>, h: &Held) {
    match fault {
        Some(Inject::Abort) => {
            // The handler's own hold: nothing renews it under this.
            let _ = BUS.held().is_some_and(|h| BUS.ask_abort(h));
        }
        // SAFETY: CR1's bits as RM0433 lays them; the one write that
        // drops SSI, made only here, armed only by `card dma inject
        // modf`. The bus is this handler's (`Held`).
        Some(Inject::Modf) => h.spi().cr1.write(|w| unsafe { w.bits(SPE_ONLY) }),
        Some(Inject::Te) | None => {}
    }
}

/// The beds' cell, written once a boot: Empty → Writing (the UI, by
/// CAS) → Ready, after which nothing writes it, so the IRQ and the
/// audio read it freely. A new `BEDS.CHK` needs a reboot.
const EMPTY: u8 = 0;
const WRITING: u8 = 1;
const READY: u8 = 2;
static BEDS_STATE: AtomicU8 = AtomicU8::new(EMPTY);
#[expect(
    clippy::unnecessary_safety_comment,
    reason = "the SAFETY text is the unsafe link_section's"
)]
// SAFETY: 8.5 KiB, NOLOAD in D2 beside the UI: garbage at boot, which
// is sound as it is `MaybeUninit`, reached only by address, and read
// only once Ready, after `fill_beds` built it in place.
#[unsafe(link_section = ".ram_d2")]
static mut BEDS: MaybeUninit<BenchBeds> = MaybeUninit::uninit();

/// The beds, once `fill_beds` has set them.
pub fn beds() -> Option<&'static BenchBeds> {
    // SAFETY: Ready only after `fill_beds` wrote the whole value (its
    // `Release`, this `Acquire`), and nothing writes it again.
    (BEDS_STATE.load(Ordering::Acquire) == READY)
        .then(|| unsafe { (*addr_of!(BEDS)).assume_init_ref() })
}

/// The UI's, once a boot: the beds built in place, then `fill` sets
/// them. False if they're set already, or `fill` refuses (the cell
/// is left Empty for another try).
pub fn fill_beds(fill: impl FnOnce(&mut BenchBeds) -> bool) -> bool {
    if BEDS_STATE
        .compare_exchange(EMPTY, WRITING, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return false;
    }
    // SAFETY: the CAS lets one caller into Writing, and no reader
    // forms a reference before Ready, so this is the only one.
    let beds = BenchBeds::init_in_place(unsafe { &mut *addr_of_mut!(BEDS) });
    let ok = fill(beds);
    BEDS_STATE.store(if ok { READY } else { EMPTY }, Ordering::Release);
    ok
}

/// A fill's de-framed chunk against its bed's table (I7).
/// `check`'s cycles, which `DMA2_STR0` takes out of its own.
pub(super) static CHECK_CYCLES: AtomicU32 = AtomicU32::new(0);

pub(super) fn check(v: StreamVoice, c: ChunkIdx, bytes: &[u8]) {
    let t0 = dwt();
    if let Some(b) = beds().and_then(|b| b.check(v))
        && !b.verify(c, bytes)
    {
        BENCH.check_failed(v);
    }
    CHECK_CYCLES.fetch_add(dwt().since(t0).get(), Ordering::Relaxed);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadFail {
    Proto(ProtoError),
    Unmounted,
    /// No answer within `SD_IDLE_MS`.
    Busy,
    Aborted,
    Fault,
    /// No command argument for the block.
    Range,
}

impl From<ReadFail> for StoreError {
    fn from(f: ReadFail) -> StoreError {
        match f {
            ReadFail::Proto(ProtoError::Timeout) => StoreError::Timeout,
            ReadFail::Unmounted => StoreError::NoCard,
            ReadFail::Busy => StoreError::Busy,
            ReadFail::Proto(_) | ReadFail::Aborted | ReadFail::Fault | ReadFail::Range => {
                StoreError::Io
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum State {
    Empty = 0,
    Queued = 1,
    /// The IRQ took it.
    Running = 2,
    Done = 3,
}

/// One read at a time: Empty → Queued (the thread) → Running → Done
/// (the IRQ) → Empty (the thread). The fields beside the state are
/// written before its `Release` and read after its `Acquire`.
pub(super) struct Mailbox {
    state: AtomicU8,
    lba: AtomicU32,
    blocks: AtomicU32,
    /// 0 for `Ok`, else the failure; then its µs or byte.
    fail: AtomicU8,
    value: AtomicU32,
}

pub(super) static MAIL: Mailbox = Mailbox {
    state: AtomicU8::new(State::Empty as u8),
    lba: AtomicU32::new(0),
    blocks: AtomicU32::new(1),
    fail: AtomicU8::new(0),
    value: AtomicU32::new(0),
};

impl Mailbox {
    fn state(&self) -> State {
        match self.state.load(Ordering::Acquire) {
            1 => State::Queued,
            2 => State::Running,
            3 => State::Done,
            _ => State::Empty,
        }
    }

    fn step(&self, from: State, to: State) -> bool {
        self.state
            .compare_exchange(from as u8, to as u8, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    /// A read is waiting.
    pub(super) fn queued(&self) -> bool {
        self.state() == State::Queued
    }

    /// The IRQ's: Queued → Running, the request.
    pub(super) fn claim(&self) -> Option<(Lba, BlockCount)> {
        if !self.step(State::Queued, State::Running) {
            return None;
        }
        let n = BlockCount::new(self.blocks.load(Ordering::Relaxed)).unwrap_or(BlockCount::ONE);
        Some((Lba::new(self.lba.load(Ordering::Relaxed)), n))
    }

    /// The IRQ's: Running → Done.
    pub(super) fn answer(&self, r: Result<Micros, ReadFail>) {
        let (fail, value) = match r {
            Ok(us) => (0, us.get()),
            Err(ReadFail::Proto(ProtoError::Crc)) => (1, 0),
            Err(ReadFail::Proto(ProtoError::ErrorToken(b))) => (2, u32::from(b)),
            Err(ReadFail::Proto(ProtoError::Timeout)) => (3, 0),
            Err(ReadFail::Proto(ProtoError::R1(b))) => (4, u32::from(b)),
            Err(ReadFail::Unmounted) => (5, 0),
            Err(ReadFail::Busy) => (6, 0),
            Err(ReadFail::Aborted) => (7, 0),
            Err(ReadFail::Fault) => (8, 0),
            Err(ReadFail::Range) => (9, 0),
        };
        self.fail.store(fail, Ordering::Relaxed);
        self.value.store(value, Ordering::Relaxed);
        self.step(State::Running, State::Done);
    }

    /// The thread's, after `Done`.
    fn result(&self) -> Result<Micros, ReadFail> {
        let v = self.value.load(Ordering::Relaxed);
        let b = u8::try_from(v).unwrap_or(0);
        Err(match self.fail.load(Ordering::Relaxed) {
            0 => return Ok(Micros::new(v)),
            1 => ReadFail::Proto(ProtoError::Crc),
            2 => ReadFail::Proto(ProtoError::ErrorToken(b)),
            3 => ReadFail::Proto(ProtoError::Timeout),
            4 => ReadFail::Proto(ProtoError::R1(b)),
            5 => ReadFail::Unmounted,
            6 => ReadFail::Busy,
            8 => ReadFail::Fault,
            9 => ReadFail::Range,
            _ => ReadFail::Aborted,
        })
    }
}

/// The thread's side of the mailbox. Not `Clone`: from `bench_port`,
/// once.
pub struct BenchPort(());

static TAKEN: AtomicBool = AtomicBool::new(false);

pub fn bench_port() -> Option<BenchPort> {
    (!TAKEN.swap(true, Ordering::AcqRel)).then_some(BenchPort(()))
}

impl BenchPort {
    /// `n` blocks from `lba` through the staging, only their CRCs
    /// checked: the µs from CMD18 to the stop.
    pub fn read(&mut self, lba: Lba, n: BlockCount) -> Result<Micros, ReadFail> {
        if CARD_ADDR.get().is_none() {
            return Err(ReadFail::Unmounted);
        }
        if BUS.fault() != CardFault::Clear {
            return Err(ReadFail::Fault);
        }
        match MAIL.state() {
            // A read that timed out here still runs: busy until it ends.
            State::Queued | State::Running => return Err(ReadFail::Busy),
            State::Done => MAIL.state.store(State::Empty as u8, Ordering::Release),
            State::Empty => {}
        }
        MAIL.lba.store(lba.get(), Ordering::Relaxed);
        MAIL.blocks.store(n.get(), Ordering::Relaxed);
        MAIL.state.store(State::Queued as u8, Ordering::Release);
        pend();
        let start = now_ms();
        let mut asked = false;
        loop {
            if MAIL.state() == State::Done {
                let r = MAIL.result();
                MAIL.state.store(State::Empty as u8, Ordering::Release);
                return r;
            }
            let now = now_ms();
            // As `SharedCard`'s spin: a stuck transfer is asked once.
            if !asked {
                asked = unstick(now);
            }
            if now.elapsed_since(start) > Millis::new(SD_IDLE_MS) {
                // Never started: withdrawn. Running: left to end.
                MAIL.step(State::Queued, State::Empty);
                return Err(ReadFail::Busy);
            }
        }
    }
}
