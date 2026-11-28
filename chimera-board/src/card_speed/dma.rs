// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use core::hint::black_box;
use core::ops::ControlFlow;
use core::sync::atomic::Ordering;

use chimera_core::Velocity;
use chimera_core::console::{
    CardFail, CardKind, DmaAnswer, DmaOwn, DmaRefusal, DmaReport, DmaVerb, Extents, FILE_BLOCKS,
    Inject, IrqCounts, PerMille, Percentile, StreamLines, fit_line, xorshift64,
};
use chimera_core::dsp::tape_engine::read::Shape;
use chimera_core::hw::STREAM_VOICES;
use chimera_core::note_queue::NoteKind;
use chimera_core::perf::load::AudioStats;
use chimera_core::storage::{
    HEADER_LEN, RecordTag, SOURCE_HEAD_LEN, SourceHead, SourceLayout, Stem, source_name,
};
use chimera_core::stream::bench::{ArmError, BENCH, BedCheck, BedTable, Listen, Ratio, bed_id};
use chimera_core::stream::layout::{ChunkIdx, StreamFile};
use chimera_core::stream::registry::StreamRegistry;
use chimera_core::stream::units::SourceRate;
use chimera_core::triple::Reader;
use chimera_core::voice_alloc::StreamVoice;
use chimera_fat::Medium;
use chimera_fat::sd_addr::AddrMode;
use chimera_fat::sd_proto::crc16;
use chimera_hal::Ms;
use chimera_hal::store::{Dir, FileName, ReadSink, Store, StoreError, VolumeId};
use chimera_hal::units::{BlockCount, Bytes, FileBlock, Lba, Micros, Millis, StreamCount};
use cortex_m::peripheral::DWT;
use embedded_sdmmc::{Block, BlockDevice, BlockIdx};

use super::files::{chord, load, test_files};
use super::{
    Ask, B2_BLOCKS, B2_READS, B2_SETS, B9_STREAMS, BACK_READS, BURST_GIVE_UP_MS, BURST_READS,
    BURSTS, CardBench, Counts, Deadline, Dma, FOUR_K, Fill, First, HEAD_AT, HEAD_END, Head,
    INJECT_EVERY_MS, INJECT_MS, INJECT_READ_MS, INJECTIONS, PRIME_MS, Run, SAVE_EVERY_MS,
    SETTLE_US, STALL_MS, STILL, SUSTAIN_MS, SUSTAIN_SPEED, Side, TICK_MS, WAKE_EVERY_MS,
    WRITE_BLOCKS, WRITE_EVERY_MS, Work,
};
use crate::card_dma::{self, FILL_RING, STATS};
use crate::controls::now_ms;
use crate::sd::SdStore;
use crate::shared::{OVERRUNS, registry};

impl Counts {
    fn now() -> Counts {
        let get = |a: &core::sync::atomic::AtomicU32| a.load(Ordering::Relaxed);
        Counts {
            overruns: get(&OVERRUNS),
            aborts: get(&STATS.aborts),
            stop_errors: get(&STATS.stop_errors),
            faults: get(&STATS.faults),
            entries: get(&STATS.entries),
            reads: get(&STATS.reads),
            bursts: get(&STATS.bursts),
            irq_cycles: card_dma::irq_cycles(),
        }
    }

    /// A run's start: the counts, the bursts' max restarted.
    fn start() -> Counts {
        STATS.bursts_max.store(0, Ordering::Relaxed);
        Counts::now()
    }

    fn since(self, then: Counts) -> Counts {
        Counts {
            overruns: self.overruns.wrapping_sub(then.overruns),
            aborts: self.aborts.wrapping_sub(then.aborts),
            stop_errors: self.stop_errors.wrapping_sub(then.stop_errors),
            faults: self.faults.wrapping_sub(then.faults),
            entries: self.entries.wrapping_sub(then.entries),
            reads: self.reads.wrapping_sub(then.reads),
            bursts: self.bursts.wrapping_sub(then.bursts),
            irq_cycles: self.irq_cycles.saturating_sub(then.irq_cycles),
        }
    }
}

impl Dma {
    pub(super) const fn new() -> Dma {
        Dma {
            run: None,
            last: None,
            vol: None,
            bed0: None,
            rate: None,
            stall: None,
            runs: [0; STREAM_VOICES],
        }
    }
}

/// A cycle-counter span in µs.
fn cycles_us(cpu_hz: u32, cycles: u32) -> Micros {
    Micros::new(cycles / (cpu_hz / 1_000_000).max(1))
}

/// The beds' files, once set: the registry's bed rows.
fn loaded_beds() -> impl Iterator<Item = &'static StreamFile> {
    let reg = card_dma::beds().and(registry());
    StreamVoice::ALL
        .into_iter()
        .filter_map(move |v| reg?.get(bed_id(v)))
}

/// Chunk `c`'s first device block in loaded bed `k`.
fn chunk_lba(k: usize, c: u32) -> Option<Lba> {
    let bed = loaded_beds().nth(k)?;
    Some(bed.chunk_read(ChunkIdx::new(c)?)?.first()?.lba)
}

/// A random chunk's first block, of a random bed.
fn somewhere(rng: &mut u64) -> Option<Lba> {
    let k = xorshift64(rng) as usize % loaded_beds().count().max(1);
    let last = loaded_beds().nth(k)?.last_chunk().get();
    chunk_lba(k, xorshift64(rng) % (last + 1))
}

impl CardBench {
    /// A `card dma` verb's answer, at once.
    pub(super) fn dma(
        &mut self,
        verb: DmaVerb,
        store: &mut SdStore,
        stats: Option<&mut Reader<AudioStats>>,
    ) -> DmaAnswer {
        match verb {
            DmaVerb::Report => match (&self.dma.run, &self.dma.last) {
                (Some(r), _) => DmaAnswer::Running(r.pct(now_ms())),
                (None, Some(r)) => DmaAnswer::Report(*r),
                (None, None) => DmaAnswer::Refused(DmaRefusal::NoRun),
            },
            DmaVerb::Stop => {
                self.finish(stats);
                DmaAnswer::Stopped
            }
            _ if self.dma.run.is_some() => DmaAnswer::Refused(DmaRefusal::Busy),
            _ => match self.start(verb, store) {
                Ok(()) => DmaAnswer::Started(verb),
                Err(e) => DmaAnswer::Refused(e),
            },
        }
    }

    fn start(&mut self, verb: DmaVerb, store: &mut SdStore) -> Result<(), DmaRefusal> {
        let card = |e: StoreError| DmaRefusal::Card(CardFail::Store(e));
        let vol = store.mount().map_err(card)?;
        let bytes = store
            .device()
            .with_device(|dev| {
                dev.start_op();
                dev.num_bytes().map_err(|e| dev.classify(&e))
            })
            .map_err(|b| card(b.into()))?
            .map_err(card)?;
        let block_addressed = store.device().addr_mode() == Some(AddrMode::Block);
        self.load_beds(store, vol)?;
        let (Some(reg), Some(rate)) = (card_dma::beds().and(registry()), self.dma.rate) else {
            return Err(DmaRefusal::Beds);
        };
        let arm = |n, speed, listen| {
            BENCH
                .arm(reg, rate, n, speed, listen)
                .map_err(|ArmError::Beds| DmaRefusal::Beds)
        };
        let streams = |n, ms, side| Work::Streams {
            n,
            ms,
            seen: card_dma::fills(),
            lost: 0,
            side,
        };
        let now = now_ms();
        let work = match verb {
            DmaVerb::Chunk => {
                BENCH.disarm();
                Work::Chunk {
                    set: 0,
                    done: 0,
                    points: [None; B2_SETS],
                    rng: 1 << 32 | u64::from(DWT::cycle_count()),
                }
            }
            DmaVerb::Burst => {
                arm(StreamCount::MAX, STILL, Listen::Off)?;
                Work::Burst { done: 0 }
            }
            DmaVerb::Back => {
                BENCH.disarm();
                Work::Back {
                    done: 0,
                    at: (0, loaded_beds().next().map_or(0, |b| b.last_chunk().get())),
                    sums: [0; 2],
                    rng: 1 << 32 | u64::from(DWT::cycle_count()),
                }
            }
            DmaVerb::Sustain(n) => {
                arm(n, SUSTAIN_SPEED, Listen::Off)?;
                streams(n, SUSTAIN_MS, Side::Plain)
            }
            DmaVerb::Listen(n) => {
                arm(n, Ratio::ONE, Listen::Stream0)?;
                streams(n, SUSTAIN_MS, Side::Plain)
            }
            DmaVerb::Stall(n) => {
                let due = Deadline(now);
                let ext = test_files(store, vol, &due).map(|(ext, ..)| ext[0]);
                store.device().cap(None);
                self.dma.stall = Some(ext.map_err(DmaRefusal::Card)?);
                arm(n, Ratio::ONE, Listen::Off)?;
                streams(
                    n,
                    STALL_MS,
                    Side::Stall {
                        writes: 0,
                        errors: 0,
                    },
                )
            }
            DmaVerb::Ui(n) => {
                arm(n, Ratio::ONE, Listen::Off)?;
                let side = Side::Ui {
                    last: now,
                    window: now,
                    passes: 0,
                    fps_min: u32::MAX,
                    frozen_ms: 0,
                    saves: 0,
                    save_ok: true,
                };
                streams(n, SUSTAIN_MS, side)
            }
            DmaVerb::Wake(n) => {
                arm(n, Ratio::ONE, Listen::Off)?;
                streams(n, SUSTAIN_MS, reads(None))
            }
            DmaVerb::Inject(k) => {
                arm(B9_STREAMS, Ratio::ONE, Listen::Off)?;
                streams(B9_STREAMS, INJECT_MS, reads(Some(k)))
            }
            DmaVerb::Report | DmaVerb::Stop => return Err(DmaRefusal::NoRun),
        };
        self.hist.clear();
        self.bufs.set.clear();
        if !matches!(work, Work::Chunk { .. }) {
            self.chord(NoteKind::On(Velocity::DEFAULT));
        }
        self.dma.run = Some(Run {
            began: now,
            card: (
                CardKind::of(block_addressed, bytes),
                u32::try_from(bytes / 1_000_000).unwrap_or(u32::MAX),
            ),
            counts: Counts::start(),
            work,
        });
        Ok(())
    }

    /// `BEDS.CHK` and every bed it lists, once a boot: bed k built in
    /// place from its source's runs and head.
    fn load_beds(&mut self, store: &mut SdStore, vol: VolumeId) -> Result<(), DmaRefusal> {
        if card_dma::beds().is_some() {
            return Ok(());
        }
        let name = FileName::new(Dir::Bench, b"BEDS", b"CHK").ok_or(DmaRefusal::Beds)?;
        let mut sink = Fill {
            buf: &mut self.bufs.table,
            n: 0,
            over: false,
        };
        let read = store.read(vol, name, &mut sink);
        let (n, over) = (sink.n, sink.over);
        if read.is_err() || over {
            return Err(DmaRefusal::Beds);
        }
        let table = BedTable::parse(&self.bufs.table[..n]).map_err(|_| DmaRefusal::Beds)?;
        let reg = registry().ok_or(DmaRefusal::Beds)?;
        let mut first = None;
        let mut runs = [0; STREAM_VOICES];
        let ok = card_dma::fill_beds(|beds| {
            table.count() > 0
                && beds
                    .slots()
                    .iter_mut()
                    .enumerate()
                    .take(table.count())
                    .zip(&mut runs)
                    .all(|((k, slot), runs)| {
                        let Some((name, rate, n)) = place(store, vol, &table, k, reg, slot) else {
                            return false;
                        };
                        *runs = n;
                        if k == 0 {
                            first = Some((name, rate));
                        }
                        true
                    })
        });
        if !ok {
            for v in StreamVoice::ALL {
                // SAFETY: the beds were never Ready, so the bench was never
                // armed: no want names a bed, and neither the audio nor the
                // IRQ (`card_dma::bed`) has read a bed's row.
                let _ = unsafe { reg.clear(bed_id(v)) };
            }
            return Err(DmaRefusal::Beds);
        }
        let (bed0, rate) = first.ok_or(DmaRefusal::Beds)?;
        (self.dma.vol, self.dma.bed0, self.dma.rate) = (Some(vol), Some(bed0), Some(rate));
        self.dma.runs = runs;
        Ok(())
    }

    /// B6's save, done: one that failed fails the run's `save_ok`.
    pub fn saved(&mut self, ok: bool) {
        if let Some(Run {
            work:
                Work::Streams {
                    side: Side::Ui { save_ok, .. },
                    ..
                },
            ..
        }) = &mut self.dma.run
        {
            *save_ok &= ok;
        }
    }

    /// The UI loop's, every pass: the run moved on, ended when done.
    pub fn tick(
        &mut self,
        now: Ms,
        store: &mut SdStore,
        stats: Option<&mut Reader<AudioStats>>,
    ) -> Ask {
        let mut ask = Ask::default();
        let Dma {
            run,
            vol,
            bed0,
            stall,
            ..
        } = &mut *self.dma;
        let Some(run) = run else {
            return ask;
        };
        let since = now.since(run.began);
        let done = match &mut run.work {
            Work::Chunk {
                set,
                done,
                points,
                rng,
            } => {
                while *set < B2_SETS && now_ms().since(now) < TICK_MS {
                    let blocks = B2_BLOCKS[*set % B2_BLOCKS.len()];
                    if *set == B2_BLOCKS.len() && *done == 0 {
                        chord(&mut self.notes, NoteKind::On(Velocity::DEFAULT));
                        crate::clocks::delay_us(self.cpu_hz, SETTLE_US);
                    }
                    let n = BlockCount::new(blocks).unwrap_or(BlockCount::ONE);
                    if let Some(us) = somewhere(rng).and_then(|lba| self.port.read(lba, n).ok()) {
                        self.hist.record(us);
                        self.bufs.set.record(us);
                    }
                    *done += 1;
                    if *done == B2_READS {
                        points[*set] = match self.bufs.set.percentile(990) {
                            Percentile::Within(us) => Some((n.bytes(), us)),
                            Percentile::Over => None,
                        };
                        self.bufs.set.clear();
                        (*set, *done) = (*set + 1, 0);
                    }
                }
                *set == B2_SETS
            }
            Work::Burst { done } => {
                if since >= PRIME_MS {
                    let f0 = card_dma::fills();
                    let t0 = DWT::cycle_count();
                    BENCH.queue_burst();
                    let landed = loop {
                        if card_dma::fills().wrapping_sub(f0) >= BURST_READS {
                            break true;
                        }
                        let t = now_ms();
                        card_dma::watch(t);
                        if t.since(now) > BURST_GIVE_UP_MS {
                            break false;
                        }
                    };
                    let took = DWT::cycle_count().wrapping_sub(t0);
                    self.hist.record(if landed {
                        cycles_us(self.cpu_hz, took)
                    } else {
                        Micros::new(u32::MAX)
                    });
                    *done += 1;
                }
                *done >= BURSTS
            }
            Work::Back {
                done,
                at,
                sums,
                rng,
            } => {
                while *done < 2 * BACK_READS && now_ms().since(now) < TICK_MS {
                    let back = *done < BACK_READS;
                    let lba = if back {
                        let lba = chunk_lba(at.0, at.1);
                        *at = match at.1.checked_sub(1) {
                            Some(c) => (at.0, c),
                            None => {
                                let k = (at.0 + 1) % loaded_beds().count().max(1);
                                let last = loaded_beds().nth(k).map_or(0, |b| b.last_chunk().get());
                                (k, last)
                            }
                        };
                        lba
                    } else {
                        somewhere(rng)
                    };
                    if let Some(us) = lba.and_then(|lba| self.port.read(lba, FOUR_K).ok()) {
                        if back {
                            self.hist.record(us);
                        }
                        sums[usize::from(!back)] += u64::from(us.get());
                    }
                    *done += 1;
                }
                *done >= 2 * BACK_READS
            }
            Work::Streams {
                ms,
                seen,
                lost,
                side,
                ..
            } => {
                let head = card_dma::fills();
                let from = head.saturating_sub(FILL_RING - 1).max(*seen);
                // B5's histogram is its writes'.
                let writing = matches!(side, Side::Stall { .. });
                let mut timed = 0;
                for us in (from..head).filter_map(card_dma::fill_time) {
                    timed += 1;
                    if !writing {
                        self.hist.record(us);
                    }
                }
                *lost += head.wrapping_sub(*seen) - timed;
                *seen = head;
                let due = |done: u32, every: u32| since >= (done + 1).saturating_mul(every);
                match side {
                    Side::Plain => {}
                    Side::Stall { writes, errors } => {
                        if let Some(ext) = stall
                            && due(*writes, WRITE_EVERY_MS)
                        {
                            let slot = *writes % (FILE_BLOCKS / FOUR_K.get());
                            let t0 = DWT::cycle_count();
                            match write_4k(store, ext, slot, &self.bufs.write) {
                                Ok(()) => {
                                    let took = DWT::cycle_count().wrapping_sub(t0);
                                    self.hist.record(cycles_us(self.cpu_hz, took));
                                }
                                Err(_) => *errors += 1,
                            }
                            *writes += 1;
                        }
                    }
                    Side::Ui {
                        last,
                        window,
                        passes,
                        fps_min,
                        frozen_ms,
                        saves,
                        ..
                    } => {
                        *frozen_ms = (*frozen_ms).max(now.since(*last));
                        *last = now;
                        *passes += 1;
                        if now.since(*window) >= 1_000 {
                            *fps_min = (*fps_min).min(*passes);
                            (*window, *passes) = (now, 0);
                        }
                        ask.redraw = true;
                        if due(*saves, SAVE_EVERY_MS) {
                            ask.save = true;
                            *saves += 1;
                        }
                    }
                    Side::Reads {
                        fault,
                        done,
                        read_at,
                        reads,
                        ok,
                    } => {
                        let read = match fault {
                            None if due(*done, WAKE_EVERY_MS) => {
                                *done += 1;
                                true
                            }
                            None => false,
                            Some(k) => {
                                if *done < INJECTIONS && due(*done, INJECT_EVERY_MS) {
                                    card_dma::inject(*k);
                                    *done += 1;
                                    *read_at = Some(now);
                                }
                                let late = read_at.is_some_and(|t| now.since(t) >= INJECT_READ_MS);
                                if late {
                                    *read_at = None;
                                }
                                late
                            }
                        };
                        if read {
                            *reads += 1;
                            if let (Some(v), Some(f)) = (*vol, *bed0) {
                                *ok += u32::from(ui_read(store, v, f));
                            }
                        }
                    }
                }
                since >= *ms
            }
        };
        if done {
            self.finish(stats);
        }
        ask
    }

    /// The run ended: its report kept, the streams and the chord off.
    fn finish(&mut self, stats: Option<&mut Reader<AudioStats>>) {
        let Some(run) = self.dma.run.take() else {
            return;
        };
        BENCH.disarm();
        // An injection no burst took would hit the next run's first.
        card_dma::clear_fault();
        self.chord(NoteKind::Off);
        let c = Counts::now().since(run.counts);
        let runs = self.dma.runs;
        let lines = |n, fills_lost| StreamLines {
            n_streams: n,
            report: BENCH.report(),
            fills_lost,
            runs,
        };
        let own = match run.work {
            Work::Chunk { points, .. } => {
                let fit = |pts: &[Option<(Bytes, Micros)>]| {
                    let mut got = [(Bytes::new(0), Micros::new(0)); B2_BLOCKS.len()];
                    let mut k = 0;
                    for (slot, p) in got.iter_mut().zip(pts.iter().flatten()) {
                        (*slot, k) = (*p, k + 1);
                    }
                    fit_line(&got[..k])
                };
                let (idle, loaded) = points.split_at(B2_BLOCKS.len());
                let t0 = DWT::cycle_count();
                black_box(crc16(black_box(&self.bufs.table[..Block::LEN])));
                DmaOwn::Chunk {
                    idle: fit(idle),
                    fit: fit(loaded),
                    crc16: cycles_us(self.cpu_hz, DWT::cycle_count().wrapping_sub(t0)),
                }
            }
            Work::Burst { .. } => DmaOwn::Burst,
            Work::Back { done, sums, .. } => {
                let mean = |sum: u64, n: u32| {
                    Micros::new(u32::try_from(sum / u64::from(n.max(1))).unwrap_or(u32::MAX))
                };
                DmaOwn::Back {
                    back_mean: mean(sums[0], done.min(BACK_READS)),
                    forward_mean: mean(sums[1], done.saturating_sub(BACK_READS)),
                }
            }
            Work::Streams { n, lost, side, .. } => match side {
                Side::Plain => DmaOwn::Streams(lines(n, lost)),
                Side::Stall { errors, .. } => DmaOwn::Stall {
                    streams: lines(n, lost),
                    write_busy_errors: errors,
                },
                Side::Ui {
                    fps_min,
                    frozen_ms,
                    save_ok,
                    ..
                } => DmaOwn::Ui {
                    streams: lines(n, lost),
                    // No window closed: a run stopped inside its first second.
                    ui_fps_min: if fps_min == u32::MAX { 0 } else { fps_min },
                    ui_frozen_max: Millis::new(frozen_ms),
                    save_ok,
                },
                Side::Reads { reads, ok, .. } => DmaOwn::Reads {
                    streams: lines(n, lost),
                    ui_reads: reads,
                    ui_reads_ok: ok,
                    faults: c.faults,
                },
            },
        };
        self.dma.last = Some(DmaReport {
            spread: self.hist.spread(),
            overruns: c.overruns,
            loaded_load_pct: load(stats).map_or(0, |l| l.load_pct),
            card: run.card.0,
            card_mb: run.card.1,
            aborts: c.aborts,
            stop_errors: c.stop_errors,
            card_irq_us_max: Micros::new(STATS.irq_us_max.load(Ordering::Relaxed)),
            card_irq_own_us_max: Micros::new(STATS.irq_own_us_max.load(Ordering::Relaxed)),
            card_irq_share: PerMille::of(
                c.irq_cycles,
                u64::from(now_ms().since(run.began)) * u64::from(self.cpu_hz / 1_000),
            ),
            irq: IrqCounts {
                entries: c.entries,
                reads: c.reads,
                bursts: c.bursts,
                bursts_max: STATS.bursts_max.load(Ordering::Relaxed),
            },
            own,
        });
    }
}

impl Run {
    fn pct(&self, now: Ms) -> u8 {
        let (done, of) = match &self.work {
            Work::Chunk { set, done, .. } => {
                (*set as u32 * B2_READS + done, B2_SETS as u32 * B2_READS)
            }
            Work::Burst { done } => (*done, BURSTS),
            Work::Back { done, .. } => (*done, 2 * BACK_READS),
            Work::Streams { ms, .. } => (now.since(self.began), *ms),
        };
        u8::try_from(u64::from(done) * 100 / u64::from(of.max(1))).unwrap_or(100)
    }
}

fn reads(fault: Option<Inject>) -> Side {
    Side::Reads {
        fault,
        done: 0,
        read_at: None,
        reads: 0,
        ok: 0,
    }
}

/// Bed `k` of `table`, from its source's runs and head: its name, rate
/// and run count, or `None` if it is missing, fragmented or not a `Plain`
/// source.
fn place(
    store: &mut SdStore,
    vol: VolumeId,
    table: &BedTable<'_>,
    k: usize,
    reg: &StreamRegistry,
    slot: &mut Option<BedCheck>,
) -> Option<(FileName, SourceRate, u32)> {
    let name = source_name(Stem::new(table.stem(k)?));
    let runs = Store::runs(store, vol, name).ok()?;
    let mut head = Head {
        buf: [0; HEAD_END],
        n: 0,
    };
    store.read(vol, name, &mut head).ok()?;
    let rec = head.buf.get(HEADER_LEN..HEAD_AT)?;
    let tag = u16::from_le_bytes([rec[0], rec[1]]);
    let len = usize::from(u16::from_le_bytes([rec[2], rec[3]]));
    if head.n < HEAD_END || tag != RecordTag::SourceHead.code() || len != SOURCE_HEAD_LEN {
        return None;
    }
    let sh = SourceHead::from_bytes(head.buf.get(HEAD_AT..)?)?;
    if sh.shape != Shape::Plain {
        return None;
    }
    let rate = SourceRate::new(sh.sref.rate)?;
    let file = StreamFile::from_layout(&SourceLayout::whole(sh)?, runs)?;
    let n = runs.ext.runs();
    table.place(k, file, reg, slot).then_some((name, rate, n))
}

impl ReadSink for Fill<'_> {
    fn begin(&mut self, len: u32) -> ControlFlow<()> {
        self.over = usize::try_from(len).map_or(true, |l| l > self.buf.len());
        if self.over {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    }

    fn chunk(&mut self, bytes: &[u8]) -> ControlFlow<()> {
        let end = self.n + bytes.len();
        match self.buf.get_mut(self.n..end) {
            Some(out) => {
                out.copy_from_slice(bytes);
                self.n = end;
                ControlFlow::Continue(())
            }
            None => {
                self.over = true;
                ControlFlow::Break(())
            }
        }
    }
}

impl ReadSink for Head {
    fn begin(&mut self, _: u32) -> ControlFlow<()> {
        ControlFlow::Continue(())
    }

    fn chunk(&mut self, bytes: &[u8]) -> ControlFlow<()> {
        let take = bytes.len().min(HEAD_END - self.n);
        self.buf[self.n..self.n + take].copy_from_slice(&bytes[..take]);
        self.n += take;
        if self.n == HEAD_END {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    }
}

impl ReadSink for First {
    fn begin(&mut self, _: u32) -> ControlFlow<()> {
        ControlFlow::Continue(())
    }

    fn chunk(&mut self, _: &[u8]) -> ControlFlow<()> {
        ControlFlow::Break(())
    }
}

/// B9's and B10's UI read: bed 0's first block, through the store.
fn ui_read(store: &mut SdStore, vol: VolumeId, bed0: FileName) -> bool {
    store.read(vol, bed0, &mut First).is_ok()
}

/// B5's 4 KB at `slot` of the test file, split where a run ends: through
/// the shared card's write, which asks the streams' quiet first, as the
/// UI's writes do (private #767).
fn write_4k(
    store: &mut SdStore,
    ext: &Extents,
    slot: u32,
    blocks: &[Block; WRITE_BLOCKS],
) -> Result<(), StoreError> {
    let from = FileBlock::new(slot * FOUR_K.get());
    let card = store.device();
    for (lba, n) in ext.transfers(from, FOUR_K.get(), FOUR_K) {
        let k = usize::try_from(n.get()).unwrap_or(WRITE_BLOCKS);
        let part = blocks.get(..k).ok_or(StoreError::Io)?;
        card.start_op();
        card.write(part, BlockIdx(lba.get()))
            .map_err(|e| card.classify(&e))?;
    }
    Ok(())
}
