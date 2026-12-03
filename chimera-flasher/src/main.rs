// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The flasher's register shell (ADR 0344): linked alone at ITCM 0x0400,
//! entered from the firmware's handoff with interrupts off and DMA
//! stopped; it turns the caches and the MPU off itself. It reads the plan
//! at 0xE000 and runs `chimera_flasher::run` on SPI2 (the card), FLASH
//! bank 1, the IWDG, SPI1 (the screen) and RTC_BKP15R/16R (17R in a gate
//! build). Raw registers, RM0433's addresses: no PAC, nothing outside ITCM.
// No printing (chimera#3): `no_std` has no `println!` today; this guards
// a future std build.
#![deny(clippy::print_stdout, clippy::print_stderr)]
#![no_std]
// The M7's stack (chimera#3, thresholds in clippy.toml): no big local
// array, no big value copied into a call, no small one behind a pointer.
#![deny(
    clippy::large_stack_arrays,
    clippy::large_types_passed_by_value,
    clippy::trivially_copy_pass_by_ref
)]
#![no_main]
// A dependency linked twice is flash spent twice (chimera#3; clippy.toml
// lists the ones Chimera can't remove).
#![deny(clippy::multiple_crate_versions)]

mod regs;

use core::panic::PanicInfo;
use core::ptr::{
    read_volatile, with_exposed_provenance, with_exposed_provenance_mut, write_volatile,
};
use core::sync::atomic::{AtomicBool, Ordering};

use embedded_hal::delay::DelayNs;
use embedded_sdmmc::Block;

use chimera_fat::h7_spi::Mbr;
use chimera_flasher::screen::{Paint, Screen};
use chimera_flasher::sd::{Sd, SpiBus};
use chimera_flasher::{Bar, Clock, Flash, FlashPoll, Io, Marks, Outcome, run};
use chimera_hal::units::{Cycles, Hz};
use chimera_image::bank1::{
    AbortWhy, BANK1_BASE, BANK1_END, BackupReg, Bank1Mark, Bank1Sector, Bank1Word, FlashWordBytes,
};
use chimera_image::flasher::{
    BLOB_HEADER, Band, BarColours, FLASHER_STACK, ITCM_PLAN, ITCM_STACK_TOP, PLAN_LEN, PanelRgb565,
    Plan,
};
use chimera_image::regs::{
    CCR_CLEAR, CR_LOCK, CR_PG, CR_SER, CR_START, KEYS, SR_DBECCERR, SR_ERRORS, address, busy,
    erase_cr1, program_cr,
};

use regs::{Reg, backup, flash, gpio, iwdg, scb, spi};

const _: () = assert!(
    address(ITCM_STACK_TOP) - (address(ITCM_PLAN) + PLAN_LEN) >= address(FLASHER_STACK),
    "the flasher's stack runs into its plan"
);

/// The blob's first 64 bytes: 16 core vectors (all but SP and reset go to
/// `fault`), then the blob's header at 0x40.
#[repr(C)]
struct Vectors {
    stack_top: u32,
    reset: unsafe extern "C" fn() -> !,
    exceptions: [unsafe extern "C" fn() -> !; 14],
}

#[unsafe(link_section = ".vectors")]
#[used]
static VECTORS: Vectors = Vectors {
    stack_top: ITCM_STACK_TOP,
    reset: flasher_reset,
    exceptions: [fault; 14],
};

#[unsafe(link_section = ".blob_header")]
#[used]
static HEADER: [u8; 32] = BLOB_HEADER;

/// Set once `Writing` is marked: a fault then can't go back.
static WRITING: AtomicBool = AtomicBool::new(false);

/// Card blocks between the card and flash: 8 of them.
static mut BUFFER: [Block; 8] = [const {
    Block {
        contents: [0; Block::LEN],
    }
}; 8];

// Linker symbols: only their addresses mean anything. .bss holds several
// statics, not one Rust allocation, so each word is written from its bare
// address: no pointer stepped out of bounds for LLVM to exploit. Those
// statics never expose their provenance, so the writes still sit outside
// Rust's model; only asm would be wholly inside it.
unsafe extern "C" {
    static __sbss: [u32; 0];
    static __ebss: [u32; 0];
}

/// # Safety
/// Entered once, by the handoff's branch (or the reset vector), with the
/// blob copied whole and nothing else running.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn flasher_reset() -> ! {
    let end = (&raw const __ebss).addr();
    let mut at = (&raw const __sbss).addr();
    while at < end {
        // SAFETY: between the linker's .bss bounds, word aligned, inside
        // ITCM and this blob's own; nothing has read .bss yet.
        unsafe { write_volatile(with_exposed_provenance_mut::<u32>(at), 0) };
        at += size_of::<u32>();
    }
    regs::caches_and_mpu_off();
    regs::cycle_counter_on();
    // SAFETY: the plan the handoff wrote at its fixed address, read as
    // bytes; `decode` checks every one.
    let bytes: [u8; PLAN_LEN] =
        unsafe { read_volatile(with_exposed_provenance(address(ITCM_PLAN))) };
    let Some((plan, colours)) = Plan::decode(&bytes) else {
        backup_mark(Bank1Mark::Aborted(AbortWhy::Plan));
        reset();
    };
    // SAFETY: the one write, before anything reads it.
    unsafe { COLOURS = Some(colours) };
    let mut clock = Dwt;
    let card = Sd::new(Spi2::new(plan.spi_kernel()), Delay::at(plan.cpu()));
    #[cfg(feature = "gate")]
    let mut card = gate::Faulty::armed(card, &plan);
    #[cfg(not(feature = "gate"))]
    let mut card = card;
    let mut bank = BankOne;
    let mut bar = Screen::new(Panel, colours);
    let mut marks = Backup;
    let place = &raw mut BUFFER;
    // SAFETY: the one reference to `BUFFER`, made once here.
    let buffer = unsafe { &mut *place };
    let outcome = run(
        &plan,
        Io {
            card: &mut card,
            flash: &mut bank,
            bar: &mut bar,
            marks: &mut marks,
            clock: &mut clock,
            buffer,
        },
    );
    match outcome {
        // The run painted the failure already.
        Outcome::Failed => kick_until_power_off(),
        Outcome::Done | Outcome::Dry | Outcome::Aborted(_) => reset(),
    }
}

/// Every exception: before the first erase, a mark and a reset into the
/// old firmware; after it, the red bar and a halt.
unsafe extern "C" fn fault() -> ! {
    if WRITING.load(Ordering::Relaxed) {
        halt();
    }
    backup_mark(Bank1Mark::Aborted(AbortWhy::Fault));
    reset();
}

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    // SAFETY: as an exception would: never returns.
    unsafe { fault() }
}

/// The bar's colours, kept for `halt`; `None` until the plan is read: no
/// bar.
static mut COLOURS: Option<BarColours> = None;

/// Bank 1 is partly written: the bar red and DON'T POWER OFF blanked, the
/// watchdog fed until the power goes. The bootloader menu's FLASH recovers
/// it.
fn halt() -> ! {
    // SAFETY: written once in `flasher_reset` before `run`; read here only,
    // after it, on one thread.
    if let Some(colours) = unsafe { COLOURS } {
        Screen::new(Panel, colours).failed();
    }
    kick_until_power_off()
}

fn kick_until_power_off() -> ! {
    loop {
        Dwt.kick();
    }
}

fn reset() -> ! {
    regs::write(scb::AIRCR, scb::SYSRESETREQ);
    loop {
        Dwt.kick();
    }
}

fn backup_mark(mark: Bank1Mark) {
    backup_write(backup(BackupReg::MarkCrc), mark.crc_word());
    backup_write(backup(BackupReg::Mark), mark.word());
}

/// Polls of a backup register's read-back: its write crosses into the RTC's
/// domain, and a reset right after one loses it (seen on the unit).
const BACKUP_POLLS: u32 = 100_000;

/// A backup register written and read back until it holds, so the reset
/// after it can't lose it.
fn backup_write(reg: Reg, value: u32) {
    regs::write(reg, value);
    let _: bool = (0..BACKUP_POLLS).any(|_| {
        Dwt.kick();
        regs::read(reg) == value
    });
}

/// The DWT cycle counter, and IWDG1's KR.
struct Dwt;

impl Clock for Dwt {
    fn now(&mut self) -> Cycles {
        Cycles::new(regs::read(regs::DWT_CYCCNT))
    }

    fn kick(&mut self) {
        regs::write(iwdg::KR, iwdg::REFRESH);
    }
}

/// `embedded_sdmmc`'s waits, on the cycle counter at the core clock,
/// kicking.
struct Delay(Hz);

impl Delay {
    fn at(cpu: Hz) -> Self {
        Delay(cpu)
    }
}

impl DelayNs for Delay {
    fn delay_ns(&mut self, ns: u32) {
        let start = Dwt.now();
        let per_us = self.0.get() / 1_000_000;
        let span = Cycles::new(ns.div_ceil(1_000).saturating_mul(per_us));
        while Dwt.now().since(start) < span {
            Dwt.kick();
        }
    }
}

struct Backup;

impl Marks for Backup {
    fn set(&mut self, mark: Bank1Mark) {
        if mark == Bank1Mark::Writing {
            WRITING.store(true, Ordering::Relaxed);
        }
        backup_mark(mark);
    }
}

/// Polls of one SPI flag before a byte gives up (and reads 0xFF): a byte
/// at the init clock is ~20 µs, ~10k cycles.
const SPI_POLLS: u32 = 200_000;

/// Kicks the IWDG on every poll: a bus that never answers ends in a
/// timeout (and an `Aborted` mark), never in a watchdog reset.
fn wait_set(reg: Reg, bit: u32) -> bool {
    (0..SPI_POLLS).any(|_| {
        Dwt.kick();
        regs::read(reg) & bit != 0
    })
}

/// SPI2 and the card's CS (PE12), polled, 8-bit frames, an endless
/// transfer (TSIZE 0).
struct Spi2 {
    slow: Mbr,
    fast: Mbr,
}

impl Spi2 {
    fn new(kernel: Hz) -> Self {
        Spi2 {
            slow: mbr_at_most(kernel, Hz::new(400_000)),
            fast: mbr_at_most(kernel, Hz::new(25_000_000)),
        }
    }

    /// SPE off (suspending a started transfer first), DMA requests off,
    /// MBR set, 8-bit frames in the card's mode (the firmware's `SD_MODE`:
    /// CPOL 1, CPHA 1, MSB first, full duplex, software CS), master with
    /// its pins held, then on and started. Nothing is taken from what the
    /// firmware left set.
    fn configure(&mut self, mbr: Mbr) {
        let base = spi::SPI2;
        if regs::read(base + spi::CR1) & spi::CSTART != 0 {
            regs::modify(base + spi::CR1, |value| value | spi::CSUSP);
            wait_set(base + spi::SR, spi::SUSP);
        }
        regs::write(base + spi::IFCR, spi::IFCR_ALL);
        regs::write(base + spi::CR1, spi::SSI);
        regs::modify(base + spi::CFG1, |value| {
            let cleared = value & !(spi::RXDMAEN | spi::TXDMAEN | spi::MBR_MASK | spi::DSIZE_MASK);
            cleared | (u32::from(mbr.bits()) << 28_u32) | spi::DSIZE_8
        });
        regs::modify(base + spi::CFG2, |value| {
            let cleared = value & !(spi::LSBFRST | spi::COMM_MASK);
            cleared | spi::AFCNTR | spi::MASTER | spi::SSM | spi::CPOL | spi::CPHA
        });
        regs::modify(base + spi::CR2, |value| value & !0xFFFF);
        regs::write(base + spi::CR1, spi::SSI | spi::SPE);
        regs::modify(base + spi::CR1, |value| value | spi::CSTART);
    }
}

/// The fastest divider whose SCK is at most `sck`, else /256, the slowest.
fn mbr_at_most(kernel: Hz, sck: Hz) -> Mbr {
    Mbr::fastest(kernel.get(), sck.get()).unwrap_or(Mbr::SLOWEST)
}

impl SpiBus for Spi2 {
    fn exchange(&mut self, out: u8) -> u8 {
        let base = spi::SPI2;
        if !wait_set(base + spi::SR, spi::TXP) {
            return 0xFF;
        }
        regs::write_byte(base + spi::TXDR, out);
        if !wait_set(base + spi::SR, spi::RXP) {
            return 0xFF;
        }
        regs::read_byte(base + spi::RXDR)
    }

    fn select(&mut self, on: bool) {
        regs::write(
            gpio::GPIOE + gpio::BSRR,
            if on { 1 << (12 + 16) } else { 1 << 12 },
        );
    }

    fn fast(&mut self, on: bool) {
        let mbr = if on { self.fast } else { self.slow };
        self.configure(mbr);
    }
}

/// FLASH bank 1: KEYR1, CR1, SR1 and CCR1, the same bits as bank 2's.
struct BankOne;

impl Flash for BankOne {
    fn unlock(&mut self) -> bool {
        if regs::read(flash::CR1) & CR_LOCK != 0 {
            for key in KEYS {
                regs::write(flash::KEYR1, key);
            }
        }
        regs::read(flash::CR1) & CR_LOCK == 0
    }

    fn start_erase(&mut self, sector: Bank1Sector) {
        regs::write(flash::CCR1, CCR_CLEAR);
        let cr = erase_cr1(regs::read(flash::CR1), sector);
        regs::write(flash::CR1, cr);
        regs::write(flash::CR1, cr | CR_START);
    }

    fn start_program(&mut self, word: Bank1Word, data: &FlashWordBytes) {
        // `Bank1Word` is in S1..S7 by construction; asserted again where the
        // bytes go out (a panic before `Writing` resets, after it halts).
        assert!(word.get() >= BANK1_BASE && word.get() + 32 <= BANK1_END);
        regs::write(flash::CCR1, CCR_CLEAR);
        regs::write(flash::CR1, program_cr(regs::read(flash::CR1)));
        regs::program(word, data);
        regs::barrier();
    }

    fn poll(&mut self) -> FlashPoll {
        let status = regs::read(flash::SR1);
        if status & SR_ERRORS != 0 {
            FlashPoll::Failed
        } else if busy(status) {
            FlashPoll::Busy
        } else {
            FlashPoll::Done
        }
    }

    fn finish(&mut self) {
        regs::modify(flash::CR1, |value| value & !(CR_PG | CR_SER | CR_START));
        regs::write(flash::CCR1, CCR_CLEAR);
    }

    fn read(&mut self, word: Bank1Word) -> Option<FlashWordBytes> {
        regs::write(flash::CCR1, CCR_CLEAR);
        let data = regs::masked_read(word);
        let bad = regs::read(flash::SR1) & SR_DBECCERR != 0;
        regs::write(flash::CCR1, CCR_CLEAR);
        (!bad).then_some(data)
    }
}

/// The install screen's panel on SPI1, transmit-only as the firmware runs
/// it: CS PD10, DC PD8.
struct Panel;

impl Panel {
    fn put(bytes: &[u8]) {
        let base = spi::SPI1;
        for &byte in bytes {
            if !wait_set(base + spi::SR, spi::TXP) {
                return;
            }
            regs::write_byte(base + spi::TXDR, byte);
            if regs::read(base + spi::CR1) & spi::CSTART == 0 {
                regs::modify(base + spi::CR1, |value| value | spi::CSTART);
            }
        }
        wait_set(base + spi::SR, spi::TXC);
    }

    fn send(command: bool, bytes: &[u8]) {
        let pins = gpio::GPIOD + gpio::BSRR;
        regs::write(pins, if command { 1 << (8 + 16) } else { 1 << 8 });
        regs::write(pins, 1 << (10 + 16));
        Self::put(bytes);
        regs::write(pins, 1 << 10);
    }
}

impl Paint for Panel {
    /// CASET, PASET, then RAMWR of `colour`, kicking every 32 pixels.
    fn fill(&mut self, band: Band, colour: PanelRgb565) {
        if band.width == 0 || band.height == 0 {
            return;
        }
        let [xh, xl] = band.x.to_be_bytes();
        let [eh, el] = (band.x + band.width - 1).to_be_bytes();
        let [yh, yl] = band.y.to_be_bytes();
        let [zh, zl] = (band.y + band.height - 1).to_be_bytes();
        Self::send(true, &[0x2A]);
        Self::send(false, &[xh, xl, eh, el]);
        Self::send(true, &[0x2B]);
        Self::send(false, &[yh, yl, zh, zl]);
        Self::send(true, &[0x2C]);
        let pixels = usize::from(band.width) * usize::from(band.height);
        let pins = gpio::GPIOD + gpio::BSRR;
        regs::write(pins, 1 << 8);
        regs::write(pins, 1 << (10 + 16));
        let pair = colour.0.to_be_bytes();
        let mut row = [0u8; 64];
        for chunk in row.as_chunks_mut::<2>().0 {
            *chunk = pair;
        }
        let mut left = pixels;
        while left > 0 {
            let count = left.min(32);
            if let Some(bytes) = row.get(..2 * count) {
                Self::put(bytes);
            }
            left -= count;
            Dwt.kick();
        }
        regs::write(pins, 1 << 10);
    }
}

/// The owner's gate G6 (`bank1 card-fail`, a gate build's flasher only):
/// the arming the handoff left in RTC_BKP17R, read once and cleared. Once
/// the dry run has read sector 3's first block, the next read of it fails,
/// or every read does. The run and the plan know nothing of it.
#[cfg(feature = "gate")]
mod gate {
    use chimera_flasher::{Card, CardError};
    use chimera_hal::units::Lba;
    use chimera_image::bank1::GateCardFail;
    use chimera_image::flasher::Plan;
    use embedded_sdmmc::Block;

    use super::{BackupReg, backup, backup_write, regs};

    pub(super) struct Faulty<C> {
        card: C,
        how: GateCardFail,
        lba: Option<Lba>,
        hits: u32,
    }

    impl<C: Card> Faulty<C> {
        pub(super) fn armed(card: C, plan: &Plan) -> Self {
            let how = GateCardFail::read(regs::read(backup(BackupReg::GateCardFail)));
            backup_write(backup(BackupReg::GateCardFail), GateCardFail::None.word());
            Faulty {
                card,
                how,
                lba: plan.ext().locate(GateCardFail::BLOCK).map(|(lba, _)| lba),
                hits: 0,
            }
        }
    }

    impl<C: Card> Card for Faulty<C> {
        fn init(&mut self) -> Result<(), CardError> {
            self.card.init()
        }

        fn read(&mut self, lba: Lba, blocks: &mut [Block]) -> Result<(), CardError> {
            let ends = lba.get() + regs::offset(blocks.len());
            if self
                .lba
                .is_some_and(|at| (lba.get()..ends).contains(&at.get()))
            {
                self.hits += 1;
                let fails = match self.how {
                    GateCardFail::None => false,
                    GateCardFail::Once => self.hits == 2,
                    GateCardFail::Always => self.hits >= 2,
                };
                if fails {
                    return Err(CardError);
                }
            }
            self.card.read(lba, blocks)
        }
    }
}
