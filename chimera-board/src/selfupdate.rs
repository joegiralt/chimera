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
    Bank1Answer, Bank1Ask, Bank1Refusal, Bank1Verb, EdLine, NotRun, Pairing, SelfUpdateState,
    bank1_answer, bank1_check, bank1_ready, bank1_refusal, self_update_status,
};
use chimera_core::project::ProjectStatus;
use chimera_core::reset::SOFT_INTENT;
use chimera_core::ui::{UiState, draw, installing, theme};
use chimera_hal::ChimeraDisplay;
use chimera_image::bank1::{BANK1_BASE, ImageLen};
use chimera_image::crc::Crc32;
use chimera_image::flasher::{
    BarSpec, ITCM_BLOB, ITCM_PLAN, ITCM_STACK_TOP, Mode, PLAN_LEN, Plan, blob_ok,
};
use embedded_graphics::pixelcolor::IntoStorage;
use embedded_graphics_core::draw_target::DrawTarget;

use crate::sd::SdStore;

/// The flasher's ITCM image, sealed (`build.rs`).
static FLASHER: [u8; include_bytes!(concat!(env!("OUT_DIR"), "/flasher.bin")).len()] =
    *include_bytes!(concat!(env!("OUT_DIR"), "/flasher.bin"));

/// SPI2's kernel clock: PLL2P (`clocks.rs` asserts it).
const SPI_KERNEL_HZ: u32 = 100_000_000;

/// The bar's band, under the install screen's phase line.
const BAR: (u16, u16, u16, u16) = (20, 272, 200, 8);

/// The chip's 96-bit unique ID (RM0433 § 61.1).
const UID: u32 = 0x1FF1_E800;

/// The backup registers this module uses (the flasher's `regs::rtc` names
/// the same): the soft-reset intent the next boot reads (`dfu`), the
/// flasher's mark and its CRC, and the breadcrumbs.
const INTENT: usize = 13;
const MARK: usize = 15;
const MARK_CRC: usize = 16;
const STEP: usize = 17;

/// RTC_BKPxR `index`, through the PAC (BKP0R is at RTC + 0x50 on the H7).
fn backup(index: usize) -> *mut u32 {
    // SAFETY: the RTC's fixed register block; only its address is taken.
    let rtc = unsafe { &*stm32h7xx_hal::pac::RTC::ptr() };
    rtc.bkpr[index].as_ptr()
}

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

    use chimera_image::flasher::{CardFail, PullAt};

    static PULL: AtomicU8 = AtomicU8::new(0);
    static CARD_FAIL: AtomicU8 = AtomicU8::new(0);

    pub(super) fn arm_pull(at: PullAt) {
        PULL.store(at as u8 + 1, Ordering::Relaxed);
    }

    pub(super) fn arm_card_fail(how: CardFail) {
        CARD_FAIL.store(how as u8 + 1, Ordering::Relaxed);
    }

    /// The armed holds, spent by this plan.
    pub(super) fn take(plan: &mut chimera_image::flasher::Plan) {
        plan.pull = match PULL.swap(0, Ordering::Relaxed) {
            1 => PullAt::None,
            2 => PullAt::Erased,
            3 => PullAt::Mid,
            4 => PullAt::Vectors,
            _ => plan.pull,
        };
        plan.card_fail = match CARD_FAIL.swap(0, Ordering::Relaxed) {
            2 => CardFail::Once,
            3 => CardFail::Always,
            _ => plan.card_fail,
        };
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
fn flash_crc(len: ImageLen) -> u32 {
    // SAFETY: bank 1's firmware area, readable flash this firmware runs
    // from, `len` at most its size.
    let bytes = unsafe { core::slice::from_raw_parts(BANK1_BASE as *const u8, len.get() as usize) };
    let mut crc = Crc32::new();
    crc.update(bytes);
    crc.finish()
}

/// The bar's track, fill and failure colours as the panel takes them:
/// through the palette's `map_into`, which every flush already runs.
fn bar_colours(display: &crate::Display) -> [u16; 3] {
    let canonical =
        [theme::ACCENT_SOFT, theme::ACCENT, theme::ALERT].map(|colour| colour.into_storage());
    let mut bytes = [0u8; 6];
    display.frame().palette.map_into(&canonical, &mut bytes);
    [0, 1, 2].map(|index| u16::from_be_bytes([bytes[2 * index], bytes[2 * index + 1]]))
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
    let mode = match arg.ask {
        Bank1Ask::Install => Mode::Install,
        Bank1Ask::Dry => Mode::Dry,
    };
    let (x, y, width, height) = BAR;
    // The colours are the handoff's to fill: it holds the display.
    let bar = BarSpec {
        x,
        y,
        width,
        height,
        track: 0,
        fill: 0,
        alert: 0,
    };
    let Some(plan) = Plan::new(
        mode,
        checked.len,
        checked.crc,
        cpu_hz,
        SPI_KERNEL_HZ,
        bar,
        checked.runs(),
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
    step(0x09);
    let mut out = bank1_answer();
    let _ = bank1_ready(&arg, &mut out);
    out.plan = Some(plan.encode());
    out.title = version;
    out
}

/// The install screen (bank 1's `installing` layout, its bar's band left
/// for the flasher), then the instrument stopped and the flasher run.
/// Never returns.
fn handoff(display: &mut crate::Display, answer: &Bank1Answer) -> ! {
    step(0x0A);
    let Some(bytes) = answer.plan else {
        step(0x0D);
        soft_reset();
    };
    let Ok(mut plan) = Plan::decode(&bytes) else {
        step(0x0E);
        soft_reset();
    };
    step(0x0B);
    [plan.bar.track, plan.bar.fill, plan.bar.alert] = bar_colours(display);
    let centre = theme::SCREEN_W / 2;
    let _ = display.clear(theme::BG);
    for (words, y) in ["DON'T", "POWER OFF"].into_iter().zip(installing::WARN_Y) {
        draw::text_center(
            display,
            &theme::FONT_FOCUS,
            words,
            centre,
            y,
            theme::WARN,
            0,
        );
    }
    let version = answer.title.as_ref().map_or("", |title| title.as_str());
    let title = installing::line(version);
    draw::text_center(
        display,
        &theme::FONT_VALUE,
        title.as_str(),
        centre,
        installing::LINE_Y,
        theme::INK,
        theme::LABEL_TRACKING,
    );
    display.flush();
    step(0x0C);
    stop_and_jump(&plan.encode())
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
        backup_write(STEP, 1);
        quiesce();
        backup_write(STEP, 2);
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
        backup_write(STEP, 3);
        let place = ITCM_PLAN as *mut u8;
        for (index, &byte) in plan.iter().enumerate() {
            write_volatile(place.add(index), byte);
        }
        backup_write(INTENT, SOFT_INTENT);
        cortex_m::asm::dsb();
        cortex_m::asm::isb();
        backup_write(STEP, 4);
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
    let poke = |addr: u32, change: &dyn Fn(u32) -> u32| {
        // SAFETY: the caller's: fixed registers of this chip.
        unsafe { write_volatile(addr as *mut u32, change(read_volatile(addr as *const u32))) };
    };
    poke(0xE000_E010, &|_| 0); // SYST_CSR
    for bank in 0..8 {
        poke(0xE000_E180 + 4 * bank, &|_| u32::MAX); // NVIC_ICER
        poke(0xE000_E280 + 4 * bank, &|_| u32::MAX); // NVIC_ICPR
    }
    // SAI1-4, blocks A and B: SAIEN off.
    for sai in [0x4001_5800, 0x4001_5C00, 0x4001_6000, 0x5800_5400u32] {
        for block in [0x04, 0x24] {
            poke(sai + block, &|value| value & !(1 << 16));
        }
    }
    // DMA1 and DMA2: eight streams each, SxCR.EN off.
    for dma in [0x4002_0000u32, 0x4002_0400] {
        for stream in 0..8 {
            poke(dma + 0x10 + 0x18 * stream, &|value| value & !1);
        }
    }
    // BDMA: eight channels, CCRx.EN off. MDMA: sixteen, CxCR.EN off.
    for channel in 0..8 {
        poke(0x5802_5408 + 0x14 * channel, &|value| value & !1);
    }
    for channel in 0..16 {
        poke(0x5200_004C + 0x40 * channel, &|value| value & !1);
    }
    // SPI2: no more DMA requests (the flasher re-sets it up polled).
    poke(0x4000_3808, &|value| value & !((1 << 14) | (1 << 15)));
    // RCC_AHB1RSTR: OTG1 HS (bit 25) and OTG2 FS (bit 27) through reset.
    poke(0x5802_4480, &|value| value | (1 << 25) | (1 << 27));
    poke(0x5802_4480, &|value| value & !((1 << 25) | (1 << 27)));
}

/// `status`'s lines.
fn status(out: &mut dyn Write) -> fmt::Result {
    // SAFETY: the backup registers and the unique ID, read only.
    let state = unsafe {
        SelfUpdateState {
            mark: read_volatile(backup(MARK)),
            crc: read_volatile(backup(MARK_CRC)),
            step: read_volatile(backup(STEP)),
            uid: [
                read_volatile(UID as *const u32),
                read_volatile((UID + 4) as *const u32),
                read_volatile((UID + 8) as *const u32),
            ],
        }
    };
    self_update_status(&state, out)
}

/// RTC_BKP17R's breadcrumb: where the handoff got to, for the gate.
fn step(at: u32) {
    backup_write(STEP, at);
}

/// Read-backs of a backup register before giving up: its write crosses
/// into the RTC's domain, and a reset right after one loses it.
const BACKUP_POLLS: u32 = 100_000;

/// Backup register `index` written and read back until it holds, the
/// watchdog fed while it waits.
fn backup_write(index: usize, value: u32) {
    // SAFETY: one of this module's backup registers (`backup`), and IWDG1's
    // key register written its refresh key.
    unsafe {
        write_volatile(backup(index), value);
        let _ = (0..BACKUP_POLLS).any(|_| {
            write_volatile(IWDG_KR as *mut u32, IWDG_REFRESH);
            read_volatile(backup(index)) == value
        });
    }
}

/// IWDG1's key register and its refresh key (RM0433 § 47).
const IWDG_KR: u32 = 0x5800_4800;
const IWDG_REFRESH: u32 = 0xAAAA;

/// A reset with the soft intent set: the old firmware, untouched.
fn soft_reset() -> ! {
    backup_write(INTENT, SOFT_INTENT);
    cortex_m::peripheral::SCB::sys_reset()
}
