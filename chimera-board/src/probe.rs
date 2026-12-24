// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

#[cfg(feature = "perf-probe")]
pub use imp::*;
#[cfg(not(feature = "perf-probe"))]
pub use stub::*;

#[cfg(feature = "perf-probe")]
mod imp {
    use core::ptr::{addr_of, addr_of_mut};
    use core::sync::atomic::{AtomicBool, Ordering};

    use chimera_core::board::BoardId;
    use chimera_core::clock_plan::SiliconRev;
    use chimera_core::hw::BlockBudget;
    use chimera_core::perf::load::{AudioStats, Peaks};
    use chimera_core::perf::stack::{STACK_PAINT, untouched_words};
    use chimera_core::reset::ResetCause;
    use chimera_core::triple::{Reader, TripleBuffer, Writer};
    use cortex_m::peripheral::{DCB, DWT};

    use crate::clocks::Clocks;
    use crate::shared::{self, Cycles};

    const BLANK: AudioStats = AudioStats::new(
        SiliconRev::Unknown(0),
        BoardId::Unknown(0),
        0,
        ResetCause::Unknown,
    );
    const PAINT_MARGIN: usize = 256;

    static mut STATS_BUF: TripleBuffer<AudioStats> = TripleBuffer::new(BLANK, BLANK, BLANK);
    static mut STATS: AudioStats = BLANK;
    static mut WRITER: Option<Writer<AudioStats>> = None;
    static mut BUDGET: BlockBudget = BlockBudget::for_cpu(chimera_core::hw::CPU_HZ_REV_Y);
    static READY: AtomicBool = AtomicBool::new(false);
    static TAKEN: AtomicBool = AtomicBool::new(false);
    /// The console read the peaks: the next block starts them over.
    static PEAKS_READ: AtomicBool = AtomicBool::new(false);

    /// After the console's `stats`: the load and voice peaks start over,
    /// as the loop's does (private #995).
    #[cfg(feature = "usb-console")]
    pub fn restart_peaks() {
        PEAKS_READ.store(true, Ordering::Relaxed);
    }

    // Linker symbols: only their addresses mean anything. The stack between
    // them is not one Rust allocation (only the live frames in it are), so
    // pointers into it are built from the bare address, not from these
    // zero-sized statics.
    unsafe extern "C" {
        static _stack_start: [u32; 0];
        static _stack_end: [u32; 0];
    }

    fn stack_bottom() -> *mut u32 {
        core::ptr::with_exposed_provenance_mut((&raw const _stack_end).addr())
    }

    /// # Safety
    /// Before any interrupt is enabled: it writes below SP, where a
    /// preempting handler's frame would sit.
    pub unsafe fn paint_stack() {
        let bottom = stack_bottom();
        let limit = cortex_m::register::msp::read() as usize - PAINT_MARGIN;
        let mut p = bottom;
        while (p as usize) < limit {
            // SAFETY: [_stack_end, SP − margin) is DTCM stack below every live
            // frame (main's included), and nothing else runs yet (the
            // caller's contract).
            unsafe {
                p.write_volatile(STACK_PAINT);
                p = p.add(1);
            }
        }
    }

    pub fn stack_used() -> u32 {
        let bottom = stack_bottom().cast_const();
        let words = ((&raw const _stack_start).addr() - bottom.addr()) / 4;
        // SAFETY: volatile reads inside the linker's stack region; a read that
        // races an interrupt's frame only moves the mark by that word.
        let untouched =
            untouched_words((0..words).map(|i| unsafe { bottom.add(i).read_volatile() }));
        ((words - untouched) * 4) as u32
    }

    pub fn init(
        dcb: &mut DCB,
        dwt: &mut DWT,
        clocks: Clocks,
        reset: ResetCause,
        board: BoardId,
    ) -> Option<Reader<AudioStats>> {
        if !crate::clocks::enable_cycle_counter(dcb, dwt) || TAKEN.swap(true, Ordering::AcqRel) {
            return None;
        }
        // SAFETY: the flag lets one caller past, before the audio interrupt is
        // unmasked, so nothing else touches these statics yet.
        unsafe {
            *addr_of_mut!(STATS) = AudioStats::new(clocks.rev, board, clocks.cpu_hz, reset);
            *addr_of_mut!(BUDGET) = BlockBudget::for_cpu(clocks.cpu_hz);
            let (w, r) = (&mut *addr_of_mut!(STATS_BUF)).split();
            *addr_of_mut!(WRITER) = Some(w);
            READY.store(true, Ordering::Release);
            Some(r)
        }
    }

    /// `render`, timed into the stats: the cycles it took.
    ///
    /// # Safety
    /// Only from the audio interrupt (`DMA1_STR0`), which does not re-enter:
    /// it is the stats' one writer.
    pub unsafe fn measure(render: impl FnOnce()) -> Cycles {
        let start = shared::dwt();
        render();
        let took = shared::dwt().since(start);
        if !READY.load(Ordering::Acquire) {
            return took;
        }
        let cycles = took.get();
        // SAFETY: the caller is the audio interrupt (this fn's contract),
        // which does not re-enter; `init` has run (READY).
        let (stats, budget, writer) = unsafe {
            (
                &mut *addr_of_mut!(STATS),
                *addr_of!(BUDGET),
                (*addr_of_mut!(WRITER)).as_mut(),
            )
        };
        let peaks = if PEAKS_READ.swap(false, Ordering::Relaxed) {
            Peaks::Restart
        } else {
            Peaks::Kept
        };
        stats.record(cycles, budget, peaks);
        stats.overruns = shared::OVERRUNS.load(Ordering::Relaxed);
        stats.load_sheds = shared::LOAD_SHEDS.load(Ordering::Relaxed);
        stats.desyncs = shared::DESYNCS.load(Ordering::Relaxed);
        stats.dma_errors = shared::DMA_ERRORS.load(Ordering::Relaxed);
        stats.fifo_errors = shared::FIFO_ERRORS.load(Ordering::Relaxed);
        let drops = shared::NOTES.drops();
        stats.drops[..drops.len()].copy_from_slice(&drops);
        #[cfg(feature = "midi-din")]
        {
            let din = &mut stats.drops[const { shared::source(shared::Port::Din) }.index()];
            *din = din.saturating_add(shared::MIDI_ERRORS.load(Ordering::Relaxed));
        }
        stats.sources = drops.len() as u8;
        stats.record_voices(
            shared::VOICES.load(Ordering::Relaxed),
            shared::COST_PCT.load(Ordering::Relaxed),
            peaks,
        );
        stats.reserve = shared::RESERVE.load(Ordering::Relaxed);
        if let Some(w) = writer {
            let s = *stats;
            w.publish(|out| *out = s);
        }
        took
    }
}

#[cfg(not(feature = "perf-probe"))]
mod stub {
    use chimera_core::perf::load::AudioStats;
    use chimera_core::reset::ResetCause;
    use chimera_core::triple::Reader;
    use cortex_m::peripheral::{DCB, DWT};

    use crate::clocks::Clocks;
    use crate::shared::{self, Cycles};

    /// # Safety
    /// As the probe build's: before any interrupt is enabled.
    pub unsafe fn paint_stack() {}

    pub fn stack_used() -> u32 {
        0
    }

    pub fn init(
        _: &mut DCB,
        _: &mut DWT,
        _: Clocks,
        _: ResetCause,
        _: chimera_core::board::BoardId,
    ) -> Option<Reader<AudioStats>> {
        None
    }

    /// `render`: the cycles it took.
    ///
    /// # Safety
    /// As the probe's: only from the audio interrupt.
    pub unsafe fn measure(render: impl FnOnce()) -> Cycles {
        let start = shared::dwt();
        render();
        shared::dwt().since(start)
    }

    #[cfg(feature = "usb-console")]
    pub fn restart_peaks() {}
}
