// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Bank 1's self-update, the board's side (ADR 0344), all of it in bank 2
//! (`bank2.x`'s S4 group): `bank1`'s checks and answer, the handoff to the
//! flasher, and `status`'s lines. Bank 1 reaches it only through
//! `BoardDoor::self_update`.
//!
//! The handoff stops the instrument for good: interrupts, every DMA
//! stream, the SAIs and USB. It copies the
//! flasher (`chimera-flasher`, built and sealed by `build.rs`) into ITCM,
//! writes the plan there, and branches. Nothing returns: the flasher
//! resets the unit, or holds a red bar until the power goes.

use core::fmt::{self, Write};
use core::ptr::{read_volatile, write_volatile};

use chimera_core::console::{
    Bank1Answer, Bank1Refusal, Bank1Verb, EdLine, NotRun, Pairing, SelfUpdateState, bank1_answer,
    bank1_check, bank1_ready, bank1_refusal, self_update_status,
};
use chimera_core::project::ProjectStatus;
use chimera_core::reset::SOFT_INTENT;
use chimera_core::ui::{UiState, installing, theme};
use chimera_hal::units::Hz;
use chimera_image::bank1::{BANK1_BASE, BackupReg, ImageCrc, ImageLen};
use chimera_image::crc::Crc32;
use chimera_image::flasher::{
    BarColours, ITCM_BLOB, ITCM_PLAN, ITCM_STACK_TOP, PLAN_LEN, PanelRgb565, Plan, blob_ok,
};
use embedded_graphics::pixelcolor::IntoStorage;
use stm32h7xx_hal::pac;

use crate::sd::SdStore;

/// The flasher's ITCM image, sealed (`build.rs`).
static FLASHER: [u8; include_bytes!(concat!(env!("OUT_DIR"), "/flasher.bin")).len()] =
    *include_bytes!(concat!(env!("OUT_DIR"), "/flasher.bin"));

/// SPI2's kernel clock: PLL2P (`clocks.rs` asserts it).
const SPI_KERNEL: Hz = Hz::new(100_000_000);

/// The chip's 96-bit unique ID (RM0433 § 61.1).
const UID: u32 = 0x1FF1_E800;

/// The soft-reset intent the next boot reads (`dfu`'s BKP13R).
const INTENT: usize = 13;

/// RTC_BKPxR `index`, through the PAC (BKP0R is at RTC + 0x50 on the H7).
fn backup(index: usize) -> *mut u32 {
    // SAFETY: the RTC's fixed register block; only its address is taken.
    let rtc = unsafe { &*pac::RTC::ptr() };
    rtc.bkpr[index].as_ptr()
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
    use core::sync::atomic::{AtomicU8, Ordering};

    use chimera_image::bank1::{BackupReg, GateCardFail};
    use chimera_image::flasher::PullAt;

    static PULL: AtomicU8 = AtomicU8::new(0);
    static CARD_FAIL: AtomicU8 = AtomicU8::new(0);

    pub(super) fn arm_pull(at: PullAt) {
        PULL.store(at as u8 + 1, Ordering::Relaxed);
    }

    pub(super) fn arm_card_fail(how: GateCardFail) {
        CARD_FAIL.store(how as u8, Ordering::Relaxed);
    }

    /// The armed hold, spent by this plan.
    pub(super) fn take(plan: &mut chimera_image::flasher::Plan) {
        plan.pull = match PULL.swap(0, Ordering::Relaxed) {
            1 => PullAt::None,
            2 => PullAt::Erased,
            3 => PullAt::Mid,
            4 => PullAt::Vectors,
            _ => plan.pull,
        };
    }

    /// The armed card fault, spent: into BKP17R for the gate's flasher.
    pub(super) fn hand_card_fail() {
        let how = u32::from(CARD_FAIL.swap(0, Ordering::Relaxed));
        super::backup_write(BackupReg::GateCardFail.index(), how);
    }
}

fn refused(refusal: Bank1Refusal) -> Bank1Answer {
    let mut out = bank1_answer();
    let _ = bank1_refusal(&refusal, &mut out);
    out
}

fn said(text: &str) -> Bank1Answer {
    let mut out = bank1_answer();
    let _ = out.write_str(text);
    out
}

/// CRC-32 of bank 1's first `len` bytes, as flash holds them.
fn flash_crc(len: ImageLen) -> ImageCrc {
    // SAFETY: bank 1's firmware area, readable flash this firmware runs
    // from, `len` at most its size.
    let bytes = unsafe { core::slice::from_raw_parts(BANK1_BASE as *const u8, len.get() as usize) };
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
    let mut bytes = [0u8; 8];
    display.frame().palette.map_into(&canonical, &mut bytes);
    let [track, fill, alert, bg] = [0, 1, 2, 3]
        .map(|index| PanelRgb565(u16::from_be_bytes([bytes[2 * index], bytes[2 * index + 1]])));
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
            return said("OK bank1 pull armed\n");
        }
        #[cfg(feature = "bank2-gate")]
        Some(Bank1Verb::CardFail(how)) => {
            gate::arm_card_fail(how);
            return said("OK bank1 card-fail armed\n");
        }
        None => return refused(Bank1Refusal::Usage),
    };
    if ui.card_pending() {
        return refused(Bank1Refusal::Busy);
    }
    if ui.project_status() == ProjectStatus::Modified {
        return refused(Bank1Refusal::Unsaved);
    }
    let checked = match bank1_check(store, &arg, crate::bank2_seal(), flash_crc) {
        Ok(checked) => checked,
        Err(NotRun::Already) => return said("OK already installed\n"),
        Err(NotRun::Refused(refusal)) => return refused(refusal),
    };
    let Some(plan) = Plan::new(
        arg.ask,
        checked.len,
        checked.crc,
        Hz::new(cpu_hz),
        SPI_KERNEL,
        checked.ext,
    ) else {
        return refused(Bank1Refusal::Card(chimera_hal::store::StoreError::Corrupt));
    };
    #[cfg(feature = "bank2-gate")]
    let plan = {
        let mut plan = plan;
        gate::take(&mut plan);
        plan
    };
    let version = match checked.pairing {
        Pairing::Staged(version) => Some(version),
        Pairing::Installed => match ui.bank2() {
            Some(chimera_core::bank2::Bank2Status::Open { version, .. }) => Some(version),
            _ => None,
        },
    };
    let mut out = bank1_answer();
    let _ = bank1_ready(&arg, &mut out);
    out.plan = Some(plan);
    out.title = version;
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
    // SAFETY: from here this function owns the chip: interrupts are off,
    // and every register written is a fixed one of RM0433's map, written
    // to stop what it drives. Nothing returns to the firmware.
    unsafe {
        // The last run's outcome goes: a run that ends with no mark (a
        // lock-up, a reset before the flasher's first write) then reads as
        // none, never as the run before it.
        backup_write(MARK, 0);
        backup_write(MARK_CRC, 0);
        #[cfg(feature = "bank2-gate")]
        gate::hand_card_fail();
        quiesce();
        let core = cortex_m::Peripherals::steal();
        // The caches and the MPU are the flasher's to turn off: ITCM is
        // neither cached nor behind the MPU's regions.
        let itcm = ITCM_BLOB as *mut u8;
        for (index, &byte) in FLASHER.iter().enumerate() {
            write_volatile(itcm.add(index), byte);
        }
        let copied = core::slice::from_raw_parts(ITCM_BLOB as *const u8, FLASHER.len());
        if !blob_ok(copied) {
            backup_write(MARK_CRC, 0);
            backup_write(
                MARK,
                chimera_image::bank1::Bank1Mark::Aborted(chimera_image::bank1::AbortWhy::Blob)
                    .word(),
            );
            soft_reset();
        }
        let place = ITCM_PLAN as *mut u8;
        for (index, &byte) in plan.iter().enumerate() {
            write_volatile(place.add(index), byte);
        }
        backup_write(INTENT, SOFT_INTENT);
        cortex_m::asm::dsb();
        cortex_m::asm::isb();
        core.SCB.vtor.write(ITCM_BLOB);
        let entry = read_volatile((ITCM_BLOB + 4) as *const u32);
        cortex_m::asm::bootstrap(ITCM_STACK_TOP as *const u32, entry as *const u32)
    }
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
    let (core, dp) = unsafe { (cortex_m::Peripherals::steal(), pac::Peripherals::steal()) };
    // SAFETY: SysTick off and every NVIC line disabled and unpended, as the
    // caller's: nothing is served again.
    unsafe {
        core.SYST.csr.write(0);
        for bank in 0..8 {
            core.NVIC.icer[bank].write(u32::MAX);
            core.NVIC.icpr[bank].write(u32::MAX);
        }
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

/// `status`'s lines.
fn status(out: &mut dyn Write) -> fmt::Result {
    // SAFETY: the backup registers and the unique ID, read only.
    let state = unsafe {
        SelfUpdateState {
            mark: read_volatile(backup(MARK)),
            crc: read_volatile(backup(MARK_CRC)),
            uid: [
                read_volatile(UID as *const u32),
                read_volatile((UID + 4) as *const u32),
                read_volatile((UID + 8) as *const u32),
            ],
        }
    };
    self_update_status(&state, out)
}

/// Read-backs of a backup register before giving up: its write crosses
/// into the RTC's domain, and a reset right after one loses it.
const BACKUP_POLLS: u32 = 100_000;

/// Backup register `index` written and read back until it holds, the
/// watchdog fed while it waits.
fn backup_write(index: usize, value: u32) {
    // SAFETY: IWDG1's key register, written only its refresh key.
    let iwdg = unsafe { &*pac::IWDG::ptr() };
    // SAFETY: one of this module's backup registers (`backup`).
    unsafe {
        write_volatile(backup(index), value);
        let _ = (0..BACKUP_POLLS).any(|_| {
            iwdg.kr.write(|key| key.key().bits(IWDG_REFRESH));
            read_volatile(backup(index)) == value
        });
    }
}

/// IWDG1's refresh key (RM0433 § 47).
const IWDG_REFRESH: u16 = 0xAAAA;

/// A reset with the soft intent set: the old firmware, untouched.
fn soft_reset() -> ! {
    backup_write(INTENT, SOFT_INTENT);
    cortex_m::peripheral::SCB::sys_reset()
}
