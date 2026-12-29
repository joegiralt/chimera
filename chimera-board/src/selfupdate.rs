// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Bank 1's self-update, the board's side (ADR 0344), all of it in bank 2
//! (`bank2.x`'s S4 group): `bank1`'s checks and answer, the handoff to the
//! flasher, and `status`'s lines (the bootloader's among them, ADR
//! 0422). Bank 1 reaches it only through `BoardDoor::self_update`.
//!
//! The handoff stops the instrument for good: interrupts, every DMA
//! stream, the SAIs and USB. It copies the
//! flasher (`chimera-flasher`, built and sealed by `build.rs`) into ITCM,
//! writes the plan there, and branches. Nothing returns: the flasher
//! resets the unit, or holds a red bar until the power goes.

use core::fmt::{self, Write};
use core::ptr::{
    read_volatile, with_exposed_provenance, with_exposed_provenance_mut, write_volatile,
};

use chimera_core::console::{
    Bank1Answer, Bank1Refusal, Bank1Unit, Bank1Verb, EdLine, SelfUpdateState,
    bank1_refused as refused, bank1_run, self_update_status,
};
use chimera_core::project::ProjectStatus;
use chimera_core::reset::SOFT_INTENT;
use chimera_core::ui::{UiState, installing, theme};
use chimera_hal::units::Hz;
use chimera_image::bank1::{BANK1_BASE, BackupReg, ImageCrc, ImageLen};
use chimera_image::crc::Crc32;
use chimera_image::flasher::{
    BarColours, ITCM_BLOB, ITCM_PLAN, ITCM_STACK_TOP, PLAN_LEN, PanelRgb565, blob_ok,
};
use chimera_image::regs::address;
use embedded_graphics::pixelcolor::IntoStorage;
use stm32h7xx_hal::pac;

use crate::dfu::INTENT;
use crate::sd::SdStore;

/// The flasher's ITCM image, sealed (`build.rs`).
static FLASHER: [u8; include_bytes!(concat!(env!("OUT_DIR"), "/flasher.bin")).len()] =
    *include_bytes!(concat!(env!("OUT_DIR"), "/flasher.bin"));

/// SPI2's kernel clock: PLL2P (`clocks.rs` asserts it).
const SPI_KERNEL: Hz = Hz::new(100_000_000);

/// The chip's 96-bit unique ID (RM0433 § 61.1).
const UID: u32 = 0x1FF1_E800;

/// The RTC's registers, for its backup ones (RTC_BKPxR, BKP0R at RTC + 0x50
/// on the H7).
fn rtc() -> &'static pac::rtc::RegisterBlock {
    // SAFETY: the RTC's fixed register block; only its backup registers
    // are used here, the ones `dfu` and `BackupReg` name.
    unsafe { &*pac::RTC::ptr() }
}

const MARK: usize = BackupReg::Mark.index();
const MARK_CRC: usize = BackupReg::MarkCrc.index();

/// The board's door table's part (`BoardDoor::self_update`).
#[repr(C)]
pub(crate) struct SelfUpdateDoor {
    pub(crate) answer: fn(&mut SdStore, &UiState, &EdLine, u32) -> Bank1Answer,
    pub(crate) handoff: fn(&mut crate::Display, &Bank1Answer) -> !,
    pub(crate) status: fn(&mut dyn Write) -> fmt::Result,
}

impl SelfUpdateDoor {
    pub(crate) const DOOR: SelfUpdateDoor = SelfUpdateDoor {
        answer,
        handoff,
        status,
    };
}

#[cfg(feature = "bank2-gate")]
mod gate {
    use core::sync::atomic::{AtomicU8, AtomicU32, Ordering};

    use chimera_core::console::Bank1Answer;
    use chimera_image::bank1::{BackupReg, GateCardFail};
    use chimera_image::flasher::PullAt;

    static PULL: AtomicU8 = AtomicU8::new(0);
    static CARD_FAIL: AtomicU32 = AtomicU32::new(0);

    /// The plan's code for `at`; 0 (`PullAt::None`) is disarmed.
    pub(super) fn arm_pull(at: PullAt) {
        PULL.store(at.code(), Ordering::Relaxed);
    }

    pub(super) fn arm_card_fail(how: GateCardFail) {
        CARD_FAIL.store(how.word(), Ordering::Relaxed);
    }

    /// The armed hold, spent by this install's plan; a refused install
    /// drops both armings, so neither outlives the install it was for.
    pub(super) fn spend(mut out: Bank1Answer) -> Bank1Answer {
        let pull = PullAt::from_code(PULL.swap(0, Ordering::Relaxed));
        match (out.plan, pull) {
            (Some(plan), Some(pull)) => out.plan = Some(plan.with_pull(pull)),
            (Some(_), None) => {}
            (None, _) => CARD_FAIL.store(0, Ordering::Relaxed),
        }
        out
    }

    /// The armed card fault, spent: into BKP17R for the gate's flasher.
    pub(super) fn hand_card_fail() {
        const CARD_FAIL_AT: usize = BackupReg::GateCardFail.index();
        let how = CARD_FAIL.swap(0, Ordering::Relaxed);
        super::backup_write(&super::rtc().bkpr[CARD_FAIL_AT], how);
    }
}

/// CRC-32 of bank 1's first `len` bytes, as flash holds them.
fn flash_crc(len: ImageLen) -> ImageCrc {
    let base = with_exposed_provenance(address(BANK1_BASE));
    // SAFETY: bank 1's firmware area, readable flash this firmware runs
    // from, `len` at most its size.
    let bytes = unsafe { core::slice::from_raw_parts(base, address(len.get())) };
    let mut crc = Crc32::new();
    crc.update(bytes);
    ImageCrc::of(&crc)
}

/// The bar's track, fill and failure colours and the background, as the
/// panel takes them: through the palette's `map_into`, which every flush
/// already runs.
fn bar_colours(display: &crate::Display) -> BarColours {
    let canonical = [theme::ACCENT_SOFT, theme::ACCENT, theme::ALERT, theme::BG]
        .map(|colour| colour.into_storage());
    let mut pairs = [[0u8; 2]; 4];
    let panel = display.frame().palette;
    panel.map_into(&canonical, pairs.as_flattened_mut());
    let [track, fill, alert, bg] = pairs.map(|pair| PanelRgb565(u16::from_be_bytes(pair)));
    BarColours {
        track,
        fill,
        alert,
        bg,
    }
}

/// `bank1`'s whole answer, before it starts: the checks, and the plan the
/// handoff takes once it is out.
fn answer(store: &mut SdStore, ui: &UiState, line: &EdLine, cpu_hz: u32) -> Bank1Answer {
    let arg = match Bank1Verb::parse(line.words()) {
        Some(Bank1Verb::Run(arg)) => arg,
        #[cfg(feature = "bank2-gate")]
        Some(Bank1Verb::Pull(at)) => {
            gate::arm_pull(at);
            return chimera_core::console::bank1_said("OK bank1 pull armed\n");
        }
        #[cfg(feature = "bank2-gate")]
        Some(Bank1Verb::CardFail(how)) => {
            gate::arm_card_fail(how);
            return chimera_core::console::bank1_said("OK bank1 card-fail armed\n");
        }
        None => return refused(Bank1Refusal::Usage),
    };
    let unit = Bank1Unit {
        busy: ui.card_pending(),
        unsaved: ui.project_status() == ProjectStatus::Modified,
        installed: crate::bank2_seal(),
        cpu: Hz::new(cpu_hz),
        spi_kernel: SPI_KERNEL,
    };
    let out = bank1_run(store, &arg, &unit, flash_crc);
    #[cfg(feature = "bank2-gate")]
    let out = gate::spend(out);
    out
}

/// The install screen (bank 1's `installing`, the bar's band left clear
/// for the flasher), then the instrument stopped and the flasher run.
/// Never returns.
fn handoff(display: &mut crate::Display, answer: &Bank1Answer) -> ! {
    let Some(plan) = answer.plan else {
        soft_reset();
    };
    let colours = bar_colours(display);
    let version = answer.title.as_ref().map_or("", |title| title.as_str());
    installing::draw(display, version);
    stop_and_jump(&plan.encode(colours))
}

/// The bus masters and interrupts stopped, the flasher and its plan in
/// ITCM, and the branch.
fn stop_and_jump(plan: &[u8; PLAN_LEN]) -> ! {
    cortex_m::interrupt::disable();
    // From here this function owns the chip: interrupts are off, and every
    // register written is a fixed one of RM0433's map, written to stop what
    // it drives. Nothing returns to the firmware.
    //
    // The last run's outcome goes: a run that ends with no mark (a lock-up,
    // a reset before the flasher's first write) then reads as none, never
    // as the run before it.
    backup_write(&rtc().bkpr[MARK], 0);
    backup_write(&rtc().bkpr[MARK_CRC], 0);
    #[cfg(feature = "bank2-gate")]
    gate::hand_card_fail();
    // SAFETY: interrupts off, and nothing returns to the firmware.
    unsafe { quiesce() };
    // SAFETY: as above: this function owns the chip.
    let core = unsafe { cortex_m::Peripherals::steal() };
    // The caches and the MPU are the flasher's to turn off: ITCM is
    // neither cached nor behind the MPU's regions.
    // ITCM's ECC word is 64 bits (ADR 0286): the blob's and the plan's
    // byte stores and the flasher's stack are sub-word writes, and the
    // boot zeroed only the firmware's own state (`zero_itcm`), short of the
    // plan and the stack. All of it zeroed first, in whole words.
    let mut at = address(ITCM_BLOB);
    while at < address(ITCM_STACK_TOP) {
        // SAFETY: ITCM from the blob to its end, 8-byte aligned, CPU-only;
        // its resident state is dead now.
        unsafe { write_volatile(with_exposed_provenance_mut::<u64>(at), 0) };
        at += size_of::<u64>();
    }
    let itcm = with_exposed_provenance_mut::<u8>(address(ITCM_BLOB));
    for (index, &byte) in FLASHER.iter().enumerate() {
        // SAFETY: inside ITCM's blob area (`BLOB_MAX`, under the plan),
        // whose resident state is dead now.
        unsafe { write_volatile(itcm.wrapping_add(index), byte) };
    }
    // SAFETY: the bytes just written, nothing writing them after.
    let copied = unsafe { core::slice::from_raw_parts(itcm, FLASHER.len()) };
    if !blob_ok(copied) {
        backup_write(&rtc().bkpr[MARK_CRC], 0);
        backup_write(
            &rtc().bkpr[MARK],
            chimera_image::bank1::Bank1Mark::Aborted(chimera_image::bank1::AbortWhy::Blob).word(),
        );
        soft_reset();
    }
    let place = with_exposed_provenance_mut::<u8>(address(ITCM_PLAN));
    for (index, &byte) in plan.iter().enumerate() {
        // SAFETY: the plan's `PLAN_LEN` bytes of ITCM, above the blob and
        // under the flasher's stack; their resident state is dead now.
        unsafe { write_volatile(place.wrapping_add(index), byte) };
    }
    backup_write(&rtc().bkpr[INTENT], SOFT_INTENT);
    cortex_m::asm::dsb();
    cortex_m::asm::isb();
    // SAFETY: interrupts off; the blob's own vector table, 1 KB aligned.
    unsafe { core.SCB.vtor.write(ITCM_BLOB) };
    // SAFETY: the blob's reset vector, just copied and checked.
    let entry = unsafe { read_volatile(with_exposed_provenance::<u32>(address(ITCM_BLOB + 4))) };
    let stack = with_exposed_provenance(address(ITCM_STACK_TOP));
    let entry = with_exposed_provenance(address(entry));
    // SAFETY: ITCM's end as the stack, the checked blob's reset handler as
    // the entry; nothing returns.
    unsafe { cortex_m::asm::bootstrap(stack, entry) }
}

/// SysTick and every NVIC line off; the SAIs, every DMA, BDMA and MDMA
/// stream, SPI2's DMA requests; USB OTG reset, so the host sees it leave.
///
/// # Safety
/// Interrupts off; nothing returns to the firmware after.
unsafe fn quiesce() {
    /// A register's bits with `bits` cleared (an `EN`, `SAIEN`, DMA request).
    macro_rules! clear {
        ($reg:expr, $bits:expr) => {
            // SAFETY: the caller's: every register here is stopped for
            // good, and the cleared bits only stop what it drives.
            $reg.modify(|value, bits| unsafe { bits.bits(value.bits() & !$bits) })
        };
    }
    // SAFETY: the caller's: the instrument is stopped, and these blocks
    // are only written to stop it.
    let core = unsafe { cortex_m::Peripherals::steal() };
    // SAFETY: as above.
    let dp = unsafe { pac::Peripherals::steal() };
    // SAFETY: SysTick off, as the caller's: nothing is served again.
    unsafe { core.SYST.csr.write(0) };
    for (disable, unpend) in core.NVIC.icer.iter().zip(&core.NVIC.icpr).take(8) {
        // SAFETY: as above: 32 NVIC lines disabled.
        unsafe { disable.write(u32::MAX) };
        // SAFETY: as above: the same lines unpended.
        unsafe { unpend.write(u32::MAX) };
    }
    const EN: u32 = 1;
    const SAIEN: u32 = 1 << 16;
    for sai in [&dp.SAI1.ch, &dp.SAI2.ch, &dp.SAI3.ch, &dp.SAI4.ch] {
        for block in sai {
            clear!(block.cr1, SAIEN);
        }
    }
    for dma in [&dp.DMA1.st, &dp.DMA2.st] {
        for stream in dma {
            clear!(stream.cr, EN);
        }
    }
    for channel in &dp.BDMA.ch {
        clear!(channel.cr, EN);
    }
    let mdma = &dp.MDMA;
    for channel in [
        &mdma.ch0, &mdma.ch1, &mdma.ch2, &mdma.ch3, &mdma.ch4, &mdma.ch5, &mdma.ch6, &mdma.ch7,
        &mdma.ch8, &mdma.ch9, &mdma.ch10, &mdma.ch11, &mdma.ch12, &mdma.ch13, &mdma.ch14,
        &mdma.ch15,
    ] {
        clear!(channel.cr, EN);
    }
    // SPI2: no more DMA requests (the flasher sets it up again, polled).
    dp.SPI2
        .cfg1
        .modify(|_, bits| bits.rxdmaen().clear_bit().txdmaen().clear_bit());
    // OTG1 HS and OTG2 FS through reset: the host sees the detach at once.
    dp.RCC
        .ahb1rstr
        .modify(|_, bits| bits.usb1otgrst().set_bit().usb2otgrst().set_bit());
    dp.RCC
        .ahb1rstr
        .modify(|_, bits| bits.usb1otgrst().clear_bit().usb2otgrst().clear_bit());
}

/// `status`'s lines: the self-update's, then the bootloader's.
fn status(out: &mut dyn Write) -> fmt::Result {
    // SAFETY: one of the unique ID's three words, read only.
    let uid = |at: u32| unsafe { read_volatile(with_exposed_provenance(address(at))) };
    let state = SelfUpdateState {
        mark: rtc().bkpr[MARK].read().bits(),
        crc: rtc().bkpr[MARK_CRC].read().bits(),
        uid: [uid(UID), uid(UID + 4), uid(UID + 8)],
    };
    self_update_status(&state, out)?;
    crate::sector0::write_bootloader(out)
}

/// Read-backs of a backup register before giving up: its write crosses
/// into the RTC's domain, and a reset right after one loses it.
const BACKUP_POLLS: u32 = 100_000;

/// Backup register `reg` written and read back until it holds, the
/// watchdog fed while it waits.
fn backup_write(reg: &pac::rtc::BKPR, value: u32) {
    // SAFETY: IWDG1's key register, written only its refresh key.
    let iwdg = unsafe { &*pac::IWDG::ptr() };
    reg.write(|bits| bits.bits(value));
    let _: bool = (0..BACKUP_POLLS).any(|_| {
        // SAFETY: the refresh key, the one key written.
        iwdg.kr.write(|key| unsafe { key.key().bits(IWDG_REFRESH) });
        reg.read().bits() == value
    });
}

/// IWDG1's refresh key (RM0433 § 47).
const IWDG_REFRESH: u16 = 0xAAAA;

/// A reset with the soft intent set: the old firmware, untouched.
fn soft_reset() -> ! {
    backup_write(&rtc().bkpr[INTENT], SOFT_INTENT);
    cortex_m::peripheral::SCB::sys_reset()
}
