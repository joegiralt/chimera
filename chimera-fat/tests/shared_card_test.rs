// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

#[path = "common/image.rs"]
mod image;

use chimera_core::stream::stats::StreamStats;
use chimera_fat::sd_addr::{AddrMode, CardAddr};
use chimera_fat::shared_card::{Hooks, SharedCard, SharedError};
use chimera_fat::{FatStore, Medium};
use chimera_hal::Ms;
use chimera_hal::card_bus::{
    CardBus, CardFault, Owner, Quiet, Taker, Took, UI_TURN_MS, WATCHDOG_MS,
};
use chimera_hal::store::{Dir, FileName, ReadSink, Store, StoreError};
use chimera_hal::units::{Millis, StreamCount};
use core::cell::{Cell, RefCell};
use core::ops::ControlFlow;
use embedded_sdmmc::{Block, BlockCount, BlockDevice, BlockIdx};
use image::{DiskError, RamDisk, fat16};

const TAKE: Millis = Millis::new(600);

thread_local! {
    /// The stepping clock: each `now` is 1 ms past the last.
    static CLOCK: Cell<u32> = const { Cell::new(0) };
    /// The stream's take, at this ms.
    static TAKE_AT: Cell<Option<(u32, &'static CardBus)>> = const { Cell::new(None) };
    /// The stream's give, at this ms.
    static GIVE_AT: Cell<Option<(u32, &'static CardBus)>> = const { Cell::new(None) };
    /// The audio's quiet answer, at this ms.
    static ANSWER_AT: Cell<Option<(u32, &'static CardBus)>> = const { Cell::new(None) };
    /// The bus's quiet at each device write.
    static WROTE: RefCell<Vec<Quiet>> = const { RefCell::new(Vec::new()) };
    static PENDS: Cell<u32> = const { Cell::new(0) };
    /// A card IRQ the streams saturate: it holds the bus `SATURATE_HOLD`
    /// ms a fill and takes it again at once, as `keep` does (private #569).
    static SATURATE: Cell<Option<(&'static CardBus, u32)>> = const { Cell::new(None) };
    /// Every device call and the stream's give, with the bus's owner then.
    static LOG: RefCell<Vec<(&'static str, Owner)>> = const { RefCell::new(Vec::new()) };
}

/// Tests may share a thread: each starts from a fresh clock and log.
fn fresh() {
    CLOCK.set(0);
    TAKE_AT.set(None);
    GIVE_AT.set(None);
    ANSWER_AT.set(None);
    WROTE.with_borrow_mut(Vec::clear);
    PENDS.set(0);
    LOG.with_borrow_mut(Vec::clear);
    SATURATE.set(None);
}

/// Fills of this many ms, back to back.
const SATURATE_HOLD: u32 = 5;

fn now() -> Ms {
    let t = CLOCK.get();
    CLOCK.set(t + 1);
    if let Some((at, bus)) = TAKE_AT.get()
        && t == at
    {
        assert!(bus.try_take(Taker::Stream, Ms(t)));
    }
    if let Some((at, bus)) = GIVE_AT.get()
        && t == at
    {
        bus.give();
        note("give", bus);
    }
    if let Some((at, bus)) = ANSWER_AT.get()
        && t == at
    {
        bus.answer_quiet(Ms(t));
    }
    if let Some((bus, since)) = SATURATE.get() {
        let due = t.wrapping_sub(since) >= SATURATE_HOLD;
        if bus.owner() == Owner::Stream && due {
            bus.give();
        }
        if bus.owner() == Owner::Free && bus.take_or_want(Ms(t)) == Took::Taken {
            SATURATE.set(Some((bus, t)));
        }
    }
    Ms(t)
}

fn pend() {
    PENDS.set(PENDS.get() + 1);
}

fn note(name: &'static str, bus: &CardBus) {
    LOG.with_borrow_mut(|l| l.push((name, bus.owner())));
}

fn log() -> Vec<(&'static str, Owner)> {
    LOG.with_borrow(Clone::clone)
}

/// A card that logs every call by name; `want`: each read marks the bus
/// wanted, as the card IRQ's take does.
struct Fake {
    disk: &'static RamDisk,
    bus: &'static CardBus,
    want: bool,
}

impl BlockDevice for Fake {
    type Error = DiskError;

    fn read(&self, blocks: &mut [Block], start: BlockIdx) -> Result<(), DiskError> {
        note("read", self.bus);
        if self.want {
            self.bus.take_or_want(Ms(0));
        }
        self.disk.read(blocks, start)
    }

    fn write(&self, blocks: &[Block], start: BlockIdx) -> Result<(), DiskError> {
        note("write", self.bus);
        WROTE.with_borrow_mut(|w| w.push(self.bus.quiet()));
        self.disk.write(blocks, start)
    }

    fn num_blocks(&self) -> Result<BlockCount, DiskError> {
        note("num_blocks", self.bus);
        self.disk.num_blocks()
    }
}

impl Medium for Fake {
    fn start_op(&self) {
        note("start_op", self.bus);
    }

    fn reinit(&self) -> Result<(), StoreError> {
        note("reinit", self.bus);
        Ok(())
    }

    fn mounted(&self) -> Result<(), StoreError> {
        note("mounted", self.bus);
        FAULT_AT_MOUNTED.set(Some(self.bus.fault()));
        Ok(())
    }

    fn addr_mode(&self) -> Option<AddrMode> {
        Some(AddrMode::Block)
    }
}

thread_local! {
    /// The read fault as `mounted` (which publishes the card's address)
    /// found it.
    static FAULT_AT_MOUNTED: Cell<Option<CardFault>> = const { Cell::new(None) };
}

fn leak<T>(t: T) -> &'static T {
    Box::leak(Box::new(t))
}

fn card(want: bool) -> (SharedCard<Fake>, &'static CardBus, &'static CardAddr) {
    card_on(leak(fat16(16_384, 7)), want)
}

fn card_on(
    disk: &'static RamDisk,
    want: bool,
) -> (SharedCard<Fake>, &'static CardBus, &'static CardAddr) {
    fresh();
    let (bus, addr) = (leak(CardBus::new()), leak(CardAddr::new()));
    let fake = Fake { disk, bus, want };
    let hooks = Hooks {
        pend,
        alive_now: |()| now(),
        thread: (),
    };
    (SharedCard::new(fake, bus, addr, hooks, TAKE), bus, addr)
}

fn read(c: &SharedCard<Fake>) -> Result<(), SharedError<DiskError>> {
    c.read(&mut [Block::new()], BlockIdx(0))
}

fn write(c: &SharedCard<Fake>) -> Result<(), SharedError<DiskError>> {
    c.write(&[Block::new()], BlockIdx(0))
}

fn wrote() -> Vec<Quiet> {
    WROTE.with_borrow(Clone::clone)
}

/// Decision 8: with streams playing, a write asks them quiet and waits for
/// the audio to hold it.
#[test]
fn write_quiets_when_streams_active() {
    let (c, bus, _) = card(false);
    bus.set_streams_active(StreamCount::new(2));
    ANSWER_AT.set(Some((12, bus)));
    assert_eq!(write(&c), Ok(()));
    assert_eq!(wrote(), [Quiet::Held]);
    assert!(CLOCK.get() > 12);
    assert_eq!(bus.owner(), Owner::Free);
}

#[test]
fn write_without_streams_does_not_quiet() {
    let (c, bus, _) = card(false);
    assert_eq!(write(&c), Ok(()));
    assert_eq!(wrote(), [Quiet::Off]);
    assert_eq!(bus.quiet(), Quiet::Off);
    assert!(CLOCK.get() < 5, "no spin: {}", CLOCK.get());
}

/// The audio never answers: the write runs after 50 ms, never `Busy`
/// (C1), and the quiet's length, once it settles, reaches the stats.
#[test]
fn quiet_spin_gives_up_after_50ms() {
    let (c, bus, _) = card(false);
    bus.set_streams_active(StreamCount::new(1));
    assert_eq!(write(&c), Ok(()));
    assert_eq!(wrote(), [Quiet::Asked]);
    let spun = CLOCK.get();
    assert!((50..TAKE.get()).contains(&spun), "{spun}");
    // A late answer: held, then settled 20 ms after it.
    bus.answer_quiet(Ms(90));
    assert_eq!(bus.settle(Ms(109)), None);
    let len = bus.settle(Ms(110)).expect("settles");
    assert!(len >= Millis::new(50), "{len:?}");
    let stats = StreamStats::new();
    stats.note_quiet(len);
    assert_eq!(
        stats
            .quiet_ms_max
            .load(core::sync::atomic::Ordering::Relaxed),
        len.get()
    );
    assert_eq!(stats.quiets.load(core::sync::atomic::Ordering::Relaxed), 1);
}

/// A save's many writes, reads between: one ask, one spin, the quiet held
/// throughout; it settles once 20 ms pass without a write.
#[test]
fn quiet_holds_across_a_burst_and_settles() {
    let (c, bus, _) = card(false);
    bus.set_streams_active(StreamCount::new(1));
    ANSWER_AT.set(Some((5, bus)));
    assert_eq!(write(&c), Ok(()));
    for _ in 0..8 {
        assert_eq!(read(&c), Ok(()));
        let t = CLOCK.get();
        assert_eq!(write(&c), Ok(()));
        assert!(CLOCK.get() - t < 10, "no second spin");
        assert_eq!(bus.settle(Ms(CLOCK.get())), None, "mid-burst");
    }
    assert_eq!(wrote(), [Quiet::Held; 9]);
    let last = CLOCK.get();
    assert_eq!(bus.settle(Ms(last + 10)), None);
    let len = bus.settle(Ms(last + 20)).expect("settles");
    assert_eq!(len, Millis::new(last + 20), "from the ask at 0");
    assert_eq!(bus.quiet(), Quiet::Off);
}

#[test]
fn ui_call_takes_and_gives_the_bus() {
    let (c, bus, _) = card(false);
    assert_eq!(read(&c), Ok(()));
    assert_eq!(log(), [("read", Owner::Ui)]);
    assert_eq!(bus.owner(), Owner::Free);
    assert_eq!(PENDS.get(), 0);
}

#[test]
fn ui_call_pends_when_wanted() {
    let (c, bus, _) = card(true);
    assert_eq!(read(&c), Ok(()));
    assert_eq!(bus.owner(), Owner::Free);
    assert_eq!(PENDS.get(), 1);
}

#[test]
fn ui_waits_for_stream_then_proceeds() {
    let (c, bus, _) = card(false);
    assert!(bus.try_take(Taker::Stream, Ms(0)));
    GIVE_AT.set(Some((5, bus)));
    assert_eq!(read(&c), Ok(()));
    assert_eq!(log(), [("give", Owner::Free), ("read", Owner::Ui)]);
}

#[test]
fn ui_times_out_busy_untouched() {
    let (c, bus, _) = card(false);
    assert!(bus.try_take(Taker::Stream, Ms(0)));
    assert_eq!(read(&c), Err(SharedError::Busy));
    assert!(CLOCK.get() > TAKE.get());
    assert_eq!(log(), []);
    assert_eq!(bus.owner(), Owner::Stream);
}

struct Drain;

impl ReadSink for Drain {
    fn begin(&mut self, _len: u32) -> ControlFlow<()> {
        ControlFlow::Continue(())
    }

    fn chunk(&mut self, _bytes: &[u8]) -> ControlFlow<()> {
        ControlFlow::Continue(())
    }
}

#[test]
fn fat_store_over_a_held_bus_never_reinits() {
    let (c, bus, _) = card(false);
    let mut store = FatStore::new(c);
    let vol = store.mount().unwrap();
    LOG.with_borrow_mut(Vec::clear);
    assert!(bus.try_take(Taker::Stream, Ms(CLOCK.get())));
    assert_eq!(store.mount(), Err(StoreError::Busy));
    let file = FileName::new(Dir::Chimera, b"TEST", b"BIN").unwrap();
    assert_eq!(store.read(vol, file, &mut Drain), Err(StoreError::Busy));
    assert_eq!(log(), []);
}

#[test]
fn a_mount_the_stream_interrupts_is_busy_not_reinit() {
    let (c, bus, _) = card(false);
    let mut store = FatStore::new(c);
    // start_op and the MBR's read take two ms each; the boot sector's
    // read waits out `take`, and the stream gives after it.
    TAKE_AT.set(Some((4, bus)));
    GIVE_AT.set(Some((TAKE.get() + 100, bus)));
    assert_eq!(store.mount(), Err(StoreError::Busy));
    let calls: Vec<_> = log().into_iter().map(|(name, _)| name).collect();
    assert_eq!(calls, ["start_op", "read"]);
}

#[test]
fn a_stream_between_identify_and_mounted_makes_the_mount_busy() {
    let (c, bus, addr) = card(false);
    let mut store = FatStore::new(c);
    // start_op, the MBR's read and the boot sector's read take two ms
    // each: the stream takes the bus as `mounted` asks for it.
    TAKE_AT.set(Some((6, bus)));
    assert_eq!(store.mount(), Err(StoreError::Busy));
    assert_eq!(addr.get(), None);
    let calls: Vec<_> = log().into_iter().map(|(name, _)| name).collect();
    assert_eq!(calls, ["start_op", "read", "read"]);
    bus.give();
    assert!(store.mount().is_ok());
    assert_eq!(addr.get(), Some(AddrMode::Block));
}

/// The card IRQ's read fault reaches the store; its recovery re-inits
/// under the bus, then mounts, and leaves the fault for the UI to clear
/// once it has dropped another card's rows (private #610).
#[test]
fn recover_reinits_under_the_bus_and_clears_the_fault() {
    let (c, bus, _) = card(false);
    let mut store = FatStore::new(c);
    bus.set_fault(CardFault::Read);
    assert_eq!(store.read_fault(), CardFault::Read);
    assert!(store.recover().is_ok());
    assert_eq!(store.read_fault(), CardFault::Read);
    store.clear_read_fault();
    assert_eq!(store.read_fault(), CardFault::Clear);
    let calls: Vec<_> = log().into_iter().take(3).collect();
    assert_eq!(
        calls,
        [
            ("start_op", Owner::Ui),
            ("reinit", Owner::Ui),
            ("start_op", Owner::Ui)
        ]
    );
}

#[test]
fn every_medium_io_call_takes_the_bus() {
    let (c, bus, _) = card(false);
    assert!(bus.try_take(Taker::Stream, Ms(0)));
    // Before `start_op`: each waits out the bus itself.
    assert_eq!(c.reinit(), Err(StoreError::Busy));
    assert_eq!(c.mounted(), Err(StoreError::Busy));
    c.start_op();
    assert!(c.with_device(|_| ()).is_err());
    assert_eq!(log(), []);
    bus.give();
    c.start_op();
    assert_eq!(c.reinit(), Ok(()));
    assert_eq!(c.mounted(), Ok(()));
    assert_eq!(c.with_device(|_| bus.owner()).ok(), Some(Owner::Ui));
    assert_eq!(
        log(),
        [
            ("start_op", Owner::Ui),
            ("reinit", Owner::Ui),
            ("mounted", Owner::Ui)
        ]
    );
    assert_eq!(bus.owner(), Owner::Free);
}

/// A re-init the stream's hold makes busy never ran: the card's address
/// mode stays, so the card IRQ doesn't see it unmounted for nothing.
#[test]
fn a_busy_reinit_keeps_the_card_addr() {
    let (c, bus, addr) = card(false);
    assert_eq!(c.mounted(), Ok(()));
    assert!(bus.try_take(Taker::Stream, Ms(0)));
    assert_eq!(c.reinit(), Err(StoreError::Busy));
    assert_eq!(addr.get(), Some(AddrMode::Block));
    bus.give();
    assert_eq!(c.reinit(), Ok(()));
    assert_eq!(addr.get(), None);
}

#[test]
fn mounted_publishes_the_card_addr_and_reinit_clears_it() {
    let (c, bus, addr) = card(false);
    bus.set_fault(CardFault::Read);
    assert_eq!(c.mounted(), Ok(()));
    assert_eq!(addr.get(), Some(AddrMode::Block));
    // private #610: the mount leaves the read fault for the UI to clear.
    assert_eq!(bus.fault(), CardFault::Read);
    c.clear_read_fault();
    assert_eq!(bus.fault(), CardFault::Clear);
    assert_eq!(c.reinit(), Ok(()));
    assert_eq!(addr.get(), None);
}

#[test]
fn a_stuck_stream_is_asked_to_abort() {
    const _: () = assert!(TAKE.get() > WATCHDOG_MS.get());
    let (c, bus, _) = card(false);
    assert!(bus.try_take(Taker::Stream, Ms(0)));
    assert_eq!(read(&c), Err(SharedError::Busy));
    assert!(bus.take_abort());
    // The abort's pend, then the turn the UI gave up on (private #569).
    assert_eq!(PENDS.get(), 2);
    assert!(!bus.turn_asked(), "a UI that gave up leaves no turn");
}

/// private #569: streams that always want the card no longer starve a UI read
/// into `Busy`: after `UI_TURN_MS` it asks a turn and gets the bus at the
/// next give, slower but never failing.
#[test]
fn a_saturated_stream_load_gives_the_ui_a_turn() {
    let (c, bus, _) = card(false);
    assert!(bus.try_take(Taker::Stream, Ms(0)));
    SATURATE.set(Some((bus, 0)));
    assert_eq!(read(&c), Ok(()));
    let took = CLOCK.get();
    assert!(took >= UI_TURN_MS.get(), "the streams first: {took} ms");
    assert!(
        took <= UI_TURN_MS.get() + 2 * SATURATE_HOLD,
        "then the next give: {took} ms"
    );
    assert!(!bus.turn_asked());
    assert_eq!(PENDS.get(), 1, "the UI's give woke the streams");
}

/// private #1083: a mount that finds another volume than the last one stops the
/// card IRQ (`CardFault::Moved`) until the UI has dropped the old card's
/// stream rows and clears it; the same volume again raises nothing.
#[test]
fn a_mount_on_another_volume_stops_the_streams() {
    let disk = leak(fat16(16_384, 7));
    let (c, bus, _) = card_on(disk, false);
    let mut store = FatStore::new(c);
    let flip = || disk.0.borrow_mut()[image::PART_LBA as usize][0x27] ^= 1;
    let first = store.mount().unwrap();
    assert_eq!(
        bus.fault(),
        CardFault::Clear,
        "the first mount knows no last"
    );
    assert_eq!(store.mount(), Ok(first));
    assert_eq!(bus.fault(), CardFault::Clear, "the same volume");
    flip();
    assert_ne!(store.mount().unwrap(), first);
    assert_eq!(bus.fault(), CardFault::Moved, "another volume");
    store.clear_read_fault();
    flip();
    assert_eq!(store.mount(), Ok(first));
    assert_eq!(bus.fault(), CardFault::Moved, "and back");
}

/// I2 (private #1086's review): a mount on another volume stops the streams before
/// the card's address is published, never after: no IRQ window between.
/// And a pending read fault stays `Read` (its re-init still runs).
#[test]
fn moved_is_raised_before_the_address_and_never_over_a_read_fault() {
    let disk = leak(fat16(16_384, 7));
    let (c, bus, _) = card_on(disk, false);
    let mut store = FatStore::new(c);
    store.mount().unwrap();
    disk.0.borrow_mut()[image::PART_LBA as usize][0x27] ^= 1;
    store.mount().unwrap();
    assert_eq!(
        FAULT_AT_MOUNTED.get(),
        Some(CardFault::Moved),
        "before the address"
    );
    store.clear_read_fault();
    bus.set_fault(CardFault::Read);
    disk.0.borrow_mut()[image::PART_LBA as usize][0x27] ^= 1;
    store.mount().unwrap();
    assert_eq!(bus.fault(), CardFault::Read, "a read fault stays");
}
