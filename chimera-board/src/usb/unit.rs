// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_core::board::BoardId;
use chimera_core::boot::{BootSeen, UsbRegs};
use chimera_core::console::{
    Bank2Answer, BankRegs, CardAnswer, FlashPeek, FlashRegs, Frame, Hands, PEEK_AT, Stats,
    SweepAsk, Unit,
};
use chimera_core::ui::UiState;
use chimera_hal::store::SweepRun;
use stm32h7xx_hal::pac;

use super::{ChipUnit, regs};
#[cfg(all(feature = "card-put", not(feature = "bench")))]
use crate::sd::SdStore;
use chimera_hal::units::Cycles;

impl Unit for ChipUnit<'_> {
    fn ui(&self) -> &UiState {
        self.ui
    }

    /// `None` without `perf-probe`: no reader.
    fn stats(&mut self) -> Option<Stats> {
        let audio = crate::audio_stats(self.stats.as_deref_mut())?;
        crate::probe::restart_peaks();
        let (loop_avg_us, loop_peak_us) = self.timer.take();
        let wall = self.wall.fold(
            crate::shared::dwt(),
            crate::controls::now_ms(),
            Cycles::new(self.cycles_per_us * 1_000),
        );
        #[cfg(feature = "bank2")]
        let streams = chimera_core::stream::STREAMS
            .then(|| crate::bank2::board_door(|d| (d.tally)(self.irq, wall)))
            .flatten();
        #[cfg(not(feature = "bank2"))]
        let streams = chimera_core::stream::STREAMS.then(|| crate::card_dma::tally(self.irq, wall));
        Some(Stats {
            audio,
            loop_avg_us,
            loop_peak_us,
            streams,
            #[cfg(feature = "midi-usb")]
            usb: Some(self.usb_irq.tally(wall)),
            #[cfg(not(feature = "midi-usb"))]
            usb: None,
            #[cfg(feature = "bank2")]
            panel: crate::bank2::board_door(|d| d.panel_stats),
            #[cfg(not(feature = "bank2"))]
            panel: None,
        })
    }

    fn bench(&self) -> Option<&str> {
        self.bench
    }

    /// `None` outright in the builds without the card bench (`lib.rs`), so
    /// their answer links none of `card`'s text.
    fn card(&mut self) -> Option<CardAnswer> {
        if !crate::CARD_BENCH {
            return None;
        }
        self.card
    }

    fn frame(&self) -> Frame<'_> {
        self.frame
    }

    fn dfu(&mut self) -> Option<()> {
        self.dfu = true;
        Some(())
    }

    #[cfg(feature = "fault-inject")]
    fn fault_dump(&mut self) -> Option<[chimera_core::console::StreamSnap; 3]> {
        Some(crate::fault::dump())
    }

    #[cfg(feature = "fault-inject")]
    fn fault(&mut self, arg: chimera_core::console::FaultArg) -> Option<()> {
        match arg {
            chimera_core::console::FaultArg::Dma(n) => crate::fault::dma_transfer_error(n),
            chimera_core::console::FaultArg::Ndtr => None,
            chimera_core::console::FaultArg::Card => {
                crate::card_dma::fail_next(2);
                Some(())
            }
        }
    }

    fn boot(&self) -> Option<BootSeen> {
        Some(self.boot)
    }

    fn sweep(&self) -> Option<SweepRun> {
        self.sweep
    }

    fn board(&self) -> Option<BoardId> {
        Some(self.board)
    }

    fn request_sweep(&mut self) -> Option<SweepAsk> {
        self.sweep_ask
    }

    #[cfg(feature = "midi-din")]
    fn midi(&self) -> Option<chimera_core::console::MidiStats> {
        use crate::shared::{MIDI_CTRL_DROPS, MIDI_DROPS, MIDI_FAULTS};
        use core::sync::atomic::Ordering;
        Some(chimera_core::console::MidiStats {
            faults: MIDI_FAULTS.load(Ordering::Relaxed),
            drops: MIDI_DROPS.load(Ordering::Relaxed),
            ctrl_drops: MIDI_CTRL_DROPS.load(Ordering::Relaxed),
            #[cfg(feature = "midi-usb")]
            usb_drops: self.usb_irq.seen.pipe_drops,
            #[cfg(not(feature = "midi-usb"))]
            usb_drops: 0,
        })
    }

    fn usb_regs(&self) -> Option<UsbRegs> {
        Some(regs())
    }

    fn flash_regs(&self) -> Option<FlashRegs> {
        Some(flash_regs())
    }

    /// `None` while region 2 is `Closed`: the load would fault.
    fn flash_peek(&self) -> Option<FlashPeek> {
        crate::bank2::mpu().readable().then(flash_peek)
    }

    fn forget_library(&mut self) {
        self.forget = true;
    }

    fn ed(&mut self) -> (&UiState, Option<&mut chimera_core::console::EdState>) {
        (self.ui, self.ed.as_deref_mut())
    }

    fn hands(&mut self) -> Option<&mut Hands> {
        Some(&mut *self.hands)
    }

    #[cfg(feature = "bank2")]
    fn bank2_seal(&self) -> Option<chimera_core::bank2::Seal> {
        crate::bank2_seal()
    }

    fn bank2_install(&mut self) -> Option<Bank2Answer> {
        self.bank2
    }

    fn bank1(&self) -> Option<&chimera_core::console::Bank1Answer> {
        self.bank1.as_ref()
    }

    #[cfg(all(feature = "bank2", feature = "card-put"))]
    fn self_update(&self, out: &mut dyn core::fmt::Write) -> core::fmt::Result {
        crate::bank2::board_door(|door| (door.self_update.status)(out)).unwrap_or(Ok(()))
    }

    #[cfg(all(feature = "card-put", not(feature = "bench")))]
    type Files = SdStore;
    #[cfg(not(all(feature = "card-put", not(feature = "bench"))))]
    type Files = chimera_core::console::NoCard;

    #[cfg(all(feature = "card-put", not(feature = "bench")))]
    fn files(&mut self) -> Option<&mut SdStore> {
        Some(&mut *self.files)
    }

    /// Bank 2's (`BoardDoor::rm_source`); closed, none.
    #[cfg(all(feature = "card-put", not(feature = "bench")))]
    fn rm_source(
        &mut self,
        stem: chimera_core::storage::Stem,
        out: &mut dyn core::fmt::Write,
    ) -> Option<core::fmt::Result> {
        let (files, ui) = (&mut *self.files, self.ui);
        crate::bank2::board_door(|door| (door.rm_source)(files, ui, stem, out))
    }

    /// `ls` and `put` are not in this build: no `card-put`, or a bench
    /// build.
    #[cfg(not(all(feature = "card-put", not(feature = "bench"))))]
    fn files(&mut self) -> Option<&mut Self::Files> {
        None
    }
}

/// The flash controller's registers, read only: nothing here writes,
/// unlocks or touches the option bytes.
fn flash_regs() -> FlashRegs {
    // SAFETY: plain reads of FLASH's fixed registers; none has a read side
    // effect (the SR flags clear only through CCR writes).
    let f = unsafe { &*pac::FLASH::ptr() };
    let bank = |b: &pac::flash::BANK| BankRegs {
        cr: b.cr.read().bits(),
        sr: b.sr.read().bits(),
        prar_cur: b.prar_cur.read().bits(),
        scar_cur: b.scar_cur.read().bits(),
        wpsn_cur: b.wpsn_curr.read().bits(),
    };
    FlashRegs {
        acr: f.acr.read().bits(),
        optcr: f.optcr().read().bits(),
        optsr_cur: f.optsr_cur().read().bits(),
        boot_cur: f.boot_curr().read().bits(),
        banks: [bank(f.bank1()), bank(f.bank2())],
    }
}

/// `PEEK_AT`'s first 32 bytes, then SR1 and SR2: an ECC error the reads
/// raised shows there.
fn flash_peek() -> FlashPeek {
    let mut words = [0u32; 8];
    for (k, w) in (0u32..).zip(words.iter_mut()) {
        // SAFETY: an aligned word of bank-2 sector 0, which MPU region 2
        // maps readable (the caller checked `bank2::mpu()`); a load never
        // programs or erases it.
        *w = unsafe { core::ptr::read_volatile((PEEK_AT + 4 * k) as *const u32) };
    }
    let r = flash_regs();
    FlashPeek {
        words,
        sr_after: r.banks.map(|b| b.sr),
    }
}
