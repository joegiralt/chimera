// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use core::cell::RefCell;
use core::sync::atomic::{AtomicU8, Ordering};

use chimera_core::console::PullAt;
use chimera_core::ui::installing;
use chimera_hal::ChimeraDisplay;
use chimera_image::regs::ms_cycles;
use chimera_image::slot::SlotPlan;
use chimera_image::{
    Bank2Memory, Bank2Sector, Bank2Word, Flash, FlashFail, Header, ImageRead, InstallFail, Mark,
    Phase, Progress, ReadFail, Seal,
};
use cortex_m::peripheral::DWT;

use super::FlashBank2;

/// The build's marker, which release-bin greps for.
#[used]
static BANK2_GATE: [u8; 16] = *b"BANK2-GATE-BUILD";

/// The slot commands' marker (`bank2 slot-poke`, `erase slots`,
/// `ecc-read`, `pull`), which `check-no-gate` greps for.
#[used]
static SLOT_GATE: [u8; 15] = *b"SLOT-GATE-BUILD";

/// `bank2 pull`'s point for the next install: 0 none, else
/// `PullAt::ALL`'s index + 1. RAM only: the boot after a pull holds
/// nowhere.
static ARMED: AtomicU8 = AtomicU8::new(0);

/// The next install holds at `p`.
pub fn arm(p: PullAt) {
    core::hint::black_box(&SLOT_GATE);
    let i = PullAt::ALL.iter().position(|&a| a == p).unwrap_or(0);
    ARMED.store(i as u8 + 1, Ordering::Relaxed);
}

impl FlashBank2 {
    /// `data` programmed at `w` whatever the word holds: no erased
    /// check (`program`'s `held`). Gate 1b only: over a programmed word
    /// its whole point is a double ECC error there, which only an
    /// erase clears.
    pub(super) fn program_over(&mut self, w: Bank2Word, data: &[u8; 32]) -> Result<(), FlashFail> {
        self.ready()?;
        let u = super::Unlocked::new()?;
        super::clear_flags();
        u.set_cr(chimera_image::regs::program_cr(super::cr()));
        let (words, _) = data.as_chunks::<4>();
        for (a, &b) in (w.get()..).step_by(4).zip(words) {
            // SAFETY: as `program`'s stores: an aligned word of a flash
            // word in bank 2 (`Bank2Word`), region 2 `Write`
            // (`ready`), CR2.PG set. The word may already be
            // programmed: corrupting its ECC is this function's
            // purpose, and it touches no other word.
            unsafe { core::ptr::write_volatile(a as *mut u32, u32::from_le_bytes(b)) };
        }
        cortex_m::asm::dsb();
        super::wait(
            DWT::cycle_count(),
            ms_cycles(chimera_image::regs::WORD_TIMEOUT_MS, self.cpu_hz),
        )
    }
}

/// The armed point, disarmed.
fn take() -> Option<PullAt> {
    let i = ARMED.swap(0, Ordering::Relaxed);
    PullAt::ALL.get(usize::from(i).wrapping_sub(1)).copied()
}

/// `install_with` as the shipping build's, with the gate's holds: at
/// each mark (`hold`), and at the armed `bank2 pull` point
/// (`Pulling`). The screen is shared by the two.
pub fn install<D: ChimeraDisplay>(
    flash: &mut FlashBank2,
    staged: &mut impl ImageRead,
    display: &mut D,
    seal: &Seal,
    buf: &mut [u8; chimera_image::READ_LEN],
    plan: SlotPlan,
) -> Result<Header, InstallFail> {
    let cpu_hz = flash.cpu_hz;
    let d = RefCell::new(display);
    let mut pulling = Pulling {
        flash,
        d: &d,
        armed: take(),
        marker: false,
    };
    let mut shown = Shown {
        d: &d,
        at: Phase::Erasing,
        cpu_hz,
    };
    chimera_image::install_with(&mut pulling, staged, seal, buf, &mut shown, &plan)
}

/// The phase under DON'T POWER OFF, held at each mark.
struct Shown<'a, 'd, D> {
    d: &'a RefCell<&'d mut D>,
    at: Phase,
    cpu_hz: u32,
}

impl<D: ChimeraDisplay> Progress for Shown<'_, '_, D> {
    fn phase(&mut self, p: Phase) {
        self.at = p;
        installing::phase(&mut **self.d.borrow_mut(), p);
    }

    fn mark(&mut self, _: Mark) {
        hold(&mut **self.d.borrow_mut(), self.at, self.cpu_hz);
    }
}

/// `FlashBank2` with `bank2 pull`'s hold: the armed slot's entry
/// sector, erased after its marker word, is re-erased back to back for
/// 3 s under PULL NOW; or 3 s held after its tag word. A plan that
/// erases the entry sector before the marker (a torn tag) or not at
/// all (read erased) never holds there: no PULL NOW shows.
struct Pulling<'a, 'd, D> {
    flash: &'a mut FlashBank2,
    d: &'a RefCell<&'d mut D>,
    armed: Option<PullAt>,
    /// The armed slot's marker word programmed this install.
    marker: bool,
}

impl<D: ChimeraDisplay> Pulling<'_, '_, D> {
    /// `s` erased again and again until 3 s have passed, PULL NOW
    /// counting down a second at a time; at least once, at most
    /// `TEAR_ERASES` times (the sector's endurance).
    fn tear_erase(&mut self, s: Bank2Sector) -> Result<(), FlashFail> {
        const TEAR_ERASES: u32 = 8;
        let second = ms_cycles(1000, self.flash.cpu_hz);
        let t = DWT::cycle_count();
        let mut shown = 0;
        for _ in 0..TEAR_ERASES {
            let gone = DWT::cycle_count().wrapping_sub(t) / second;
            let left = HOLD_S.saturating_sub(gone) as u8;
            if left == 0 {
                break;
            }
            if left != shown {
                installing::hold(&mut **self.d.borrow_mut(), Phase::Erasing, left);
                shown = left;
            }
            self.flash.erase(s)?;
        }
        installing::phase(&mut **self.d.borrow_mut(), Phase::Erasing);
        Ok(())
    }
}

impl<D> ImageRead for Pulling<'_, '_, D> {
    fn read(&mut self, off: u32, buf: &mut [u8]) -> Result<(), ReadFail> {
        self.flash.read(off, buf)
    }
}

// SAFETY: `read` is `FlashBank2`'s, unchanged.
unsafe impl<D> Bank2Memory for Pulling<'_, '_, D> {}

// SAFETY: every erase and program is `FlashBank2`'s, on the sector or
// word named; the hold only repeats an erase of the same sector and
// returns its last result.
unsafe impl<D: ChimeraDisplay> Flash for Pulling<'_, '_, D> {
    fn erase(&mut self, s: Bank2Sector) -> Result<(), FlashFail> {
        match self.armed {
            Some(p) if p.erase() && self.marker && p.slot().sectors().0 == s => {
                self.armed = None;
                self.tear_erase(s)
            }
            _ => self.flash.erase(s),
        }
    }

    fn program(&mut self, w: Bank2Word, data: &[u8; 32]) -> Result<(), FlashFail> {
        self.flash.program(w, data)?;
        if let Some(p) = self.armed {
            let slot = p.slot();
            if w.get() == slot.marker_addr() {
                self.marker = true;
            } else if !p.erase() && w.get() == slot.tag_addr() {
                self.armed = None;
                hold(
                    &mut **self.d.borrow_mut(),
                    Phase::Erasing,
                    self.flash.cpu_hz,
                );
            }
        }
        Ok(())
    }
}

/// PULL NOW's seconds.
const HOLD_S: u32 = 3;
// An erase after a hold ends before the UI reads as hung (ADR 0353).
const _: () = assert!(
    HOLD_S * 1_000 + chimera_image::regs::ERASE_TIMEOUT_MS < chimera_core::audio_out::UI_HANG.get(),
    "a hold and an erase"
);

/// `PULL NOW 3`, `2`, `1`, a second each, then the phase again. A busy
/// wait on the cycle counter, interrupts on: the audio plays and the
/// tick runs. Without a counting DWT, no hold.
pub fn hold(d: &mut impl chimera_hal::ChimeraDisplay, p: Phase, cpu_hz: u32) {
    core::hint::black_box(&BANK2_GATE);
    if !crate::clocks::counting() {
        return;
    }
    let second = ms_cycles(1000, cpu_hz);
    for left in (1..=HOLD_S).rev() {
        installing::hold(d, p, u8::try_from(left).unwrap_or(0));
        let t = DWT::cycle_count();
        while DWT::cycle_count().wrapping_sub(t) < second {}
    }
    installing::phase(d, p);
}
