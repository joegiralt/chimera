// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! SD card in SPI mode on SPI2, polled (spec § Card): SCK PA9, MISO PB14,
//! MOSI PB15, CS PE12. Every transaction checks the operation's deadline.
//! An acquire first asks whether a card is there (private #186), so an empty slot
//! fails in about a millisecond instead of at `SD_ACQUIRE_MS`; boot's first
//! acquire waits up to `BOOT_WINDOW` for it (ADR 0277).

use core::mem::{MaybeUninit, size_of};
use core::num::NonZeroU32;
use core::ptr::addr_of_mut;
use core::sync::atomic::{AtomicBool, Ordering};

use chimera_core::hw::STORE_RESERVE;
use chimera_fat::deadline::{Deadline, Over};
use chimera_fat::sd::{CMD0, NCR_BYTES, Presence, presence, r1_within_ncr};
use chimera_fat::sd_addr::CardAddr;
use chimera_fat::shared_card::{Hooks, SharedCard};
use chimera_fat::{BusPhase, FatStore, SdBus};
use chimera_hal::card_bus::CardBus;
use chimera_hal::units::{Cycles, Hz, Millis};
use cortex_m::peripheral::{DCB, DWT};
use embedded_hal::delay::DelayNs;
use embedded_hal::spi::{self as ehspi, ErrorKind, ErrorType, Operation, SpiDevice};
use embedded_sdmmc::SdCard;
use embedded_sdmmc::sdcard::spi::AcquireOpts;
use stm32h7xx_hal::gpio::{Output, PA9, PB14, PB15, PE12, PushPull, Speed};
use stm32h7xx_hal::hal::blocking::spi::{Transfer, Write};
use stm32h7xx_hal::pac::{self, SPI2};
use stm32h7xx_hal::prelude::*;
use stm32h7xx_hal::rcc::{CoreClocks, rec};
use stm32h7xx_hal::spi::{self, Enabled, Spi};
use stm32h7xx_hal::time::Hertz;

use crate::clocks;
use crate::ui_thread::UiThread;
#[cfg(not(feature = "sd-probe"))]
use crate::watchdog::ui_alive_now;

pub const SD_INIT_HZ: u32 = 400_000;
pub const SD_FAST_HZ: u32 = 25_000_000;
pub const SD_MODE: spi::Mode = spi::MODE_3;
pub const SD_ACQUIRE_RETRIES: u32 = 3;
pub const SD_ACQUIRE_MS: u32 = 1_500;
pub const SD_IDLE_MS: u32 = 600;
pub const SD_OP_CAP_MS: u32 = 10_000;

// Card work shows the UI alive at each take of the bus: every operation's
// own end comes first (ADR 0353).
#[cfg(not(feature = "sd-probe"))]
const _: () = {
    use chimera_core::audio_out::UI_HANG;
    assert!(SD_OP_CAP_MS < UI_HANG.get(), "an operation's cap");
    assert!(SD_ACQUIRE_MS < UI_HANG.get(), "an acquire");
    assert!(
        SD_IDLE_MS < UI_HANG.get(),
        "a block, and a wait for the bus"
    );
};

const _: () = assert!(SD_FAST_HZ <= 25_000_000 && SD_INIT_HZ <= 400_000);

/// A transaction moving a data block restarts the idle deadline.
const BLOCK: usize = 512;
/// ≥ 74 clocks with CS high.
const WAKE_BYTES: usize = 10;
/// SCK cycles in the shortest transaction (one byte).
const MIN_TRANSACTION_SCK: u32 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SdSpiError {
    Spi,
    Timeout,
}

impl ehspi::Error for SdSpiError {
    fn kind(&self) -> ErrorKind {
        ErrorKind::Other
    }
}

pub struct SdSpi {
    spi: Spi<SPI2, Enabled>,
    cs: PE12<Output<PushPull>>,
    clocks: CoreClocks,
    cpu: Hz,
    counting: bool,
    hz: Hertz,
    mode: spi::Mode,
    phase: BusPhase,
    deadline: Deadline,
    /// The deadline's units (cycles, or transactions) in a ms.
    per_ms: u64,
    /// Each operation's cap: `SD_OP_CAP_MS` but while the bench's `card` or
    /// a console `put` runs under its own deadline.
    cap_ms: u32,
    presence: Presence,
}

impl SdSpi {
    /// `counting`: the DWT cycle counter runs.
    pub fn new(
        spi: Spi<SPI2, Enabled>,
        cs: PE12<Output<PushPull>>,
        clocks: CoreClocks,
        cpu: Hz,
        counting: bool,
        hz: Hertz,
        mode: spi::Mode,
    ) -> Self {
        let mut s = Self {
            spi,
            cs,
            clocks,
            cpu,
            counting,
            hz,
            mode,
            phase: BusPhase::Acquire,
            deadline: Deadline::arm_transfers(0, 0),
            per_ms: 1,
            cap_ms: SD_OP_CAP_MS,
            presence: Presence::new(),
        };
        s.arm(SD_IDLE_MS);
        s
    }

    pub fn set_hz(&mut self, hz: Hertz) {
        if hz != self.hz {
            self.rebuild(hz, self.mode);
        }
    }

    /// The probe's mode search; the card runs at `SD_MODE`.
    #[cfg(feature = "sd-probe")]
    pub fn set_mode(&mut self, m: spi::Mode) {
        self.rebuild(self.hz, m);
    }

    fn rebuild(&mut self, hz: Hertz, mode: spi::Mode) {
        // SAFETY: the bitwise copy is overwritten below before `self.spi` is
        // used again, and nothing between can unwind (no_std panics halt), so
        // the peripheral never has two live owners. Neither type has `Drop`.
        let old = unsafe { core::ptr::read(&self.spi) };
        let (regs, rec) = old.disable().free();
        let new = regs.spi_unchecked(spi::Config::new(mode), hz, rec, &self.clocks);
        // SAFETY: `self.spi` holds the stale copy read above; writing over it
        // without dropping it is what ends that copy.
        unsafe { core::ptr::write(&mut self.spi, new) };
        (self.hz, self.mode) = (hz, mode);
    }

    /// Clocks with CS high, as the card needs before CMD0.
    pub fn wake(&mut self) {
        self.cs.set_high();
        // Nothing listens yet: a failed wake shows as a failed acquire.
        let _ = self.spi.write(&[0xFF; WAKE_BYTES]);
    }

    /// Starts an operation at the current clock: `idle_ms` without a block
    /// moved, or the cap (`SD_OP_CAP_MS`) in all, is a timeout.
    pub fn arm(&mut self, idle_ms: u32) {
        let (idle, cap) = (u64::from(idle_ms), u64::from(self.cap_ms));
        self.per_ms = if self.counting {
            u64::from(self.cpu.per_ms().map_or(0, NonZeroU32::get))
        } else {
            // Coarse. Each transaction counts as its shortest (one
            // byte at SCK), so this never times out early but runs long by
            // the per-transaction overhead; the DWT path is exact.
            u64::from(self.hz.raw() / MIN_TRANSACTION_SCK / 1_000)
        }
        .max(1);
        let per_ms = self.per_ms;
        self.deadline = if self.counting {
            Deadline::arm(DWT::cycle_count(), idle * per_ms, cap * per_ms)
        } else {
            Deadline::arm_transfers(idle * per_ms, cap * per_ms)
        };
    }

    pub fn timed_out(&self) -> bool {
        self.deadline.is_over()
    }

    /// private #186: a burst of CMD0s with CS low (`presence`): the best R1 within
    /// NCR, idle first. About 0.3 ms a try at the init clock.
    fn card_r1(&mut self) -> Option<u8> {
        presence(|| {
            let mut r = [0xFF; NCR_BYTES];
            self.cs.set_low();
            let sent = self.spi.write(&CMD0).is_ok() && self.spi.transfer(&mut r).is_ok();
            self.cs.set_high();
            // A byte with CS high lets the card release DO.
            let _ = self.spi.write(&[0xFF]);
            if sent { r1_within_ncr(&r) } else { None }
        })
    }

    /// Time since `start` on the cycle counter; `ZERO` when it won't count.
    fn since(cpu: Hz, counting: bool, start: Cycles) -> Millis {
        match cpu.per_ms().filter(|_| counting) {
            Some(per_ms) => Cycles::new(DWT::cycle_count())
                .since(start)
                .as_millis(per_ms),
            None => Millis::ZERO,
        }
    }

    /// The longest time between blocks since `arm`, in µs (0 without the
    /// cycle counter).
    #[cfg(feature = "sd-probe")]
    pub fn max_gap_us(&self) -> u32 {
        (self.deadline.max_gap() * 1_000_000 / u64::from(self.cpu.get())) as u32
    }

    /// The kernel clock and the SCK it divides down to, in Hz.
    #[cfg(feature = "sd-probe")]
    pub fn sck_hz(&self) -> (u32, u32) {
        use stm32h7xx_hal::spi::HalSpi;
        let ker = Spi::<SPI2, Enabled>::kernel_clk_unwrap(&self.clocks).raw();
        let mbr = self.spi.inner().cfg1.read().mbr().bits();
        (ker, ker >> (mbr + 1))
    }

    #[cfg(feature = "sd-probe")]
    pub fn counts_cycles(&self) -> bool {
        self.counting
    }

    fn tick(&mut self, moved_block: bool) -> Result<(), SdSpiError> {
        self.deadline
            .tick(DWT::cycle_count(), moved_block)
            .map_err(|Over| SdSpiError::Timeout)
    }

    /// The bytes moved.
    fn run(&mut self, ops: &mut [Operation<'_, u8>]) -> Result<usize, SdSpiError> {
        let mut moved = 0;
        for op in ops {
            moved += match op {
                Operation::Read(buf) => {
                    buf.fill(0xFF);
                    self.spi.transfer(buf).map_err(|_| SdSpiError::Spi)?;
                    buf.len()
                }
                Operation::Write(buf) => {
                    self.spi.write(buf).map_err(|_| SdSpiError::Spi)?;
                    buf.len()
                }
                Operation::Transfer(read, write) => {
                    let n = read.len().min(write.len());
                    read[..n].copy_from_slice(&write[..n]);
                    read[n..].fill(0xFF);
                    self.spi.transfer(read).map_err(|_| SdSpiError::Spi)?;
                    self.spi.write(&write[n..]).map_err(|_| SdSpiError::Spi)?;
                    read.len().max(write.len())
                }
                Operation::TransferInPlace(buf) => {
                    self.spi.transfer(buf).map_err(|_| SdSpiError::Spi)?;
                    buf.len()
                }
                Operation::DelayNs(ns) => {
                    CycleDelay::new(self.cpu.get()).delay_ns(*ns);
                    0
                }
            };
        }
        Ok(moved)
    }
}

impl SdBus for SdSpi {
    fn wake(&mut self) {
        SdSpi::wake(self);
    }

    fn set_phase(&mut self, p: BusPhase) {
        self.set_hz(Hertz::from_raw(match p {
            BusPhase::Acquire => SD_INIT_HZ,
            BusPhase::Data => SD_FAST_HZ,
        }));
        self.phase = p;
    }

    fn phase(&self) -> BusPhase {
        self.phase
    }

    /// An acquire on an empty slot starts with its deadline passed: the
    /// driver's first transaction fails, and `FatStore` reads `NoCard`.
    /// Boot's first asks for up to `BOOT_WINDOW` (`Presence`).
    fn start_op(&mut self) {
        match self.phase {
            BusPhase::Data => self.arm(SD_IDLE_MS),
            // Only an acquire asks: CMD0 would reset a mounted card.
            BusPhase::Acquire => {
                let (cpu, counting, mut p) = (self.cpu, self.counting, self.presence);
                let start = Cycles::new(DWT::cycle_count());
                let there = p.ask(
                    || {
                        self.wake();
                        self.card_r1()
                    },
                    |ms| clocks::delay_us(cpu.get(), ms.get().as_micros().get()),
                    || Self::since(cpu, counting, start),
                );
                if p.boot() != self.presence.boot() {
                    chimera_core::console::BOOT_CARD.store(p.boot());
                }
                self.presence = p;
                if there {
                    self.arm(SD_ACQUIRE_MS);
                } else {
                    self.deadline = Deadline::passed();
                }
            }
        }
    }

    fn timed_out(&self) -> bool {
        SdSpi::timed_out(self)
    }

    fn set_cap(&mut self, ms: Option<u32>) {
        self.cap_ms = ms.unwrap_or(SD_OP_CAP_MS);
    }

    fn elapsed_ms(&self) -> u32 {
        (self.deadline.elapsed() / self.per_ms) as u32
    }
}

impl ErrorType for SdSpi {
    type Error = SdSpiError;
}

impl SpiDevice<u8> for SdSpi {
    fn transaction(&mut self, ops: &mut [Operation<'_, u8>]) -> Result<(), SdSpiError> {
        self.tick(false)?;
        self.cs.set_low();
        let moved = self.run(ops);
        self.cs.set_high();
        if moved? >= BLOCK {
            self.tick(true)?;
        }
        Ok(())
    }
}

pub struct CycleDelay {
    cpu_hz: u32,
}

impl CycleDelay {
    pub const fn new(cpu_hz: u32) -> Self {
        Self { cpu_hz }
    }
}

impl DelayNs for CycleDelay {
    fn delay_ns(&mut self, ns: u32) {
        clocks::delay_us(self.cpu_hz, ns.div_ceil(1_000));
    }

    fn delay_us(&mut self, us: u32) {
        clocks::delay_us(self.cpu_hz, us);
    }

    fn delay_ms(&mut self, ms: u32) {
        // One ms at a time: `delay_us` holds ~8.9 s of cycles at 480 MHz.
        for _ in 0..ms {
            clocks::delay_us(self.cpu_hz, 1_000);
        }
    }
}

pub type SdDevice = SdCard<SdSpi, CycleDelay>;

/// Who owns SPI2 and the card: the UI or the streaming IRQ.
pub static BUS: CardBus = CardBus::new();
/// The mounted card's address mode, for the streaming IRQ.
pub static CARD_ADDR: CardAddr = CardAddr::new();

/// The card behind `Store`: our FAT layer over the SD driver (ADR 0048),
/// every touch through the bus.
pub type SdStore = FatStore<SharedCard<SdDevice, UiThread>>;

const _: () = assert!(size_of::<SdStore>() <= STORE_RESERVE);

static mut STORE: MaybeUninit<SdStore> = MaybeUninit::uninit();
static STORE_TAKEN: AtomicBool = AtomicBool::new(false);

/// The one `SdStore`, an AXI static (`STORE_RESERVE`), over `dev`.
pub fn take_store(dev: SdDevice, thread: UiThread) -> Option<&'static mut SdStore> {
    if STORE_TAKEN.swap(true, Ordering::AcqRel) {
        return None;
    }
    // The card's clock: every take of the bus reads it, so card work shows
    // the UI alive as it goes (ADR 0353).
    let hooks = Hooks {
        pend,
        alive_now: ui_alive_now,
        thread,
    };
    let dev = SharedCard::new(dev, &BUS, &CARD_ADDR, hooks, Millis::new(SD_IDLE_MS));
    // SAFETY: the flag lets exactly one caller past, so this is the only
    // reference to `STORE` ever made.
    let store = unsafe { &mut *addr_of_mut!(STORE) }.write(FatStore::new(dev));
    // A stem the streams read is never deleted or replaced under them,
    // `card clean` included. The probe has no streams.
    #[cfg(not(feature = "sd-probe"))]
    store.guard_streamed(|f| crate::shared::registry().is_some_and(|r| r.streams(f)));
    Some(store)
}

/// The probe runs no SysTick and no streams: each call counts a ms, so a
/// wait for the bus still ends.
#[cfg(feature = "sd-probe")]
fn ui_alive_now(_: UiThread) -> chimera_hal::Ms {
    use core::sync::atomic::AtomicU32;
    static CALLS: AtomicU32 = AtomicU32::new(0);
    chimera_hal::Ms(CALLS.fetch_add(1, Ordering::Relaxed))
}

/// Before a request is answered (`make_room`).
#[cfg(all(feature = "bank2", feature = "card-put"))]
pub(crate) type MakeRoom =
    fn(&mut SdStore, &Result<chimera_core::console::Request, chimera_core::console::Refusal>);

/// A TAPE source's `put`: `FatStore::make_room` on the mounted card, unless
/// the source is there already, sealed. A card that fails says so to the
/// `put`. Bank 2's (`BoardDoor::make_room`).
#[cfg(all(feature = "bank2", feature = "card-put"))]
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_board.make_room"))]
pub(crate) fn make_room(
    store: &mut SdStore,
    request: &Result<chimera_core::console::Request, chimera_core::console::Refusal>,
) {
    use chimera_core::console::Request;
    use chimera_hal::store::{Seal, Store};
    if let Ok(Request::Put(put)) = request
        && let Some((file, bytes)) = put.new_source()
        && let Ok(vol) = store.mount()
        && !Store::runs(store, vol, file).is_ok_and(|there| there.seal == Seal::Sealed)
    {
        store.make_room(vol, bytes).unwrap_or(());
    }
}

/// Wakes the card IRQ. It stays masked until the streaming DMA's init, so
/// a pend before that only waits.
fn pend() {
    cortex_m::peripheral::NVIC::pend(pac::Interrupt::DMA2_STR0);
}

/// What the card needs from `boot`.
pub struct SdParts {
    pub spi2: SPI2,
    pub rec: rec::Spi2,
    pub sck: PA9,
    pub miso: PB14,
    pub mosi: PB15,
    pub cs: PE12,
}

/// The card on SPI2, not yet acquired: MISO pulled up, CS high, `SD_MODE`
/// at `SD_INIT_HZ`, then the wake clocks.
pub fn init(
    parts: SdParts,
    dcb: &mut DCB,
    dwt: &mut DWT,
    clocks: &CoreClocks,
    cpu_hz: u32,
) -> SdDevice {
    let counting = clocks::enable_cycle_counter(dcb, dwt);
    let mut cs = parts.cs.into_push_pull_output();
    cs.set_high();
    cs.set_speed(Speed::High);
    // SD drives DO open-drain until selected, and a floating MISO makes the
    // no-card path random.
    let _sck = parts.sck.into_alternate::<5>().speed(Speed::High);
    let _miso = parts
        .miso
        .into_alternate::<5>()
        .speed(Speed::High)
        .internal_pull_up(true);
    let _mosi = parts.mosi.into_alternate::<5>().speed(Speed::High);
    let hz = SD_INIT_HZ.Hz();
    let spi = parts
        .spi2
        .spi_unchecked(spi::Config::new(SD_MODE), hz, parts.rec, clocks);
    let mut sd = SdSpi::new(spi, cs, *clocks, Hz::new(cpu_hz), counting, hz, SD_MODE);
    sd.wake();
    SdCard::new_with_options(
        sd,
        CycleDelay::new(cpu_hz),
        AcquireOpts {
            use_crc: true,
            acquire_retries: SD_ACQUIRE_RETRIES,
        },
    )
}
