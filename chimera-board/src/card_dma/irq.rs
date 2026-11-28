// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use core::mem::replace;
use core::sync::atomic::Ordering;

use chimera_core::stream::layout::deframe;
use chimera_core::stream::serve::{
    Attempt, Blame, ErrorStep, ReadError, ServeStep, Strikes, serve_step,
};
use chimera_core::stream::units::AudioBlocks;
use chimera_fat::h7_spi::{DmaEvent, Gate, gate};
use chimera_fat::sd_proto::{CMD18, ProtoError, Reading, SCAN_BYTES, Walk};
use chimera_hal::units::{BlockCount, Lba};

#[cfg(feature = "fault-inject")]
use super::FAIL;
#[cfg(feature = "bench")]
use super::bench;
use super::held::give;
use super::{
    Abort, Dest, Done, Fill, Flying, Held, IrqState, Job, Kind, Owed, PARKED, Phase, READY_BYTES,
    STATS, Then, Transfer, Why, Work, failed, filling, pend, serving, set_fault, settle, wanted,
};
#[cfg(feature = "bench")]
use super::{MAIL, ReadFail};
use crate::controls::now_ms;
use crate::sd::{BUS, CARD_ADDR};
use crate::shared::{BLOCKS, Cycles, STREAM_STATS, dwt, registry};

impl IrqState {
    pub(super) fn step(&mut self, ev: DmaEvent, asked: Abort) {
        let in_flight = matches!(self.job, Job::Read(_));
        let g = gate(in_flight, ev);
        if g == Gate::Ignore && asked == Abort::Unasked {
            return;
        }
        // Not in flight, a TE or an ask has nothing to stop: look instead.
        let Job::Read(Transfer { bus, phase }) = replace(&mut self.job, Job::Idle) else {
            return self.look();
        };
        let fail = if asked == Abort::Asked {
            Some(Why::Asked)
        } else if g == Gate::Advance {
            None
        } else {
            Some(Why::Dma)
        };
        match (phase, fail) {
            (Phase::Read { kind, .. }, Some(why)) => {
                let h = bus.ground(&self.line);
                self.abort(h, kind, why);
            }
            // The card was already being stopped: no second CMD12.
            (Phase::Drain { then, .. }, Some(_)) => {
                let h = bus.ground(&self.line);
                self.fault(h, then);
            }
            (
                Phase::Read {
                    walk,
                    t0,
                    kind,
                    end,
                    upto,
                },
                None,
            ) => self.advance(bus, walk, t0, kind, end, upto),
            (Phase::Drain { left, then }, None) => self.drained(bus, left, then),
        }
    }

    /// Nothing in flight (I6): with a want or the bench's read waiting,
    /// the bus taken and the work chosen under it.
    fn look(&mut self) {
        if !serving() {
            // A retry the fault or the unmount overtook: its claim back.
            if let Some(f) = self.retry.take() {
                self.side.requeue(f.claim);
            }
            #[cfg(feature = "bench")]
            if MAIL.claim().is_some() {
                MAIL.answer(Err(if CARD_ADDR.get().is_none() {
                    ReadFail::Unmounted
                } else {
                    ReadFail::Fault
                }));
            }
            return;
        }
        #[cfg(feature = "bench")]
        let waits = self.retry.is_some() || wanted() || MAIL.queued();
        #[cfg(not(feature = "bench"))]
        let waits = self.retry.is_some() || wanted();
        if !waits {
            return;
        }
        if let Some(h) = Held::take(&self.line) {
            match self.work() {
                Work::Nothing => give(h, &self.line),
                work => self.start(h, work),
            }
        } else if let Some(f) = self.retry.take() {
            // Requeued, `watch` wakes it; held, its row would stay held.
            self.side.requeue(f.claim);
        }
    }

    /// With the bus held: a retry first, then the earliest want it can
    /// read (`serve_step`), claimed; else the bench's read. Bank 2's by its
    /// own section: no outlined helper of its may land in bank 1 (private #884).
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2.text.card_work"))]
    fn work(&mut self) -> Work {
        match self.retry.take() {
            Some(f) if serving() && filling() => return Work::Fill(f),
            // A fault since, or a write's quiet: its claim back.
            Some(f) => self.side.requeue(f.claim),
            None => {}
        }
        if !serving() {
            return Work::Nothing;
        }
        if let Some(reg) = registry().filter(|_| filling()) {
            let now = AudioBlocks::new(BLOCKS.load(Ordering::Relaxed));
            if let ServeStep::Read { claimed, row } = serve_step(
                &mut self.side,
                reg,
                now,
                &mut self.rot,
                &PARKED,
                &STREAM_STATS,
            ) {
                match row.read().first() {
                    Some(piece) => {
                        return Work::Fill(Fill {
                            claim: claimed,
                            row,
                            piece,
                            attempt: Attempt::First,
                        });
                    }
                    // `serve_step` read it: never.
                    None => self.side.requeue(claimed),
                }
            }
        }
        #[cfg(feature = "bench")]
        if let Some((lba, n)) = MAIL.claim() {
            return Work::Bench(lba, n);
        }
        Work::Nothing
    }

    /// The bus held: the chosen work's CMD18.
    fn start(&mut self, h: Held, work: Work) {
        let (kind, lba, blocks) = match work {
            Work::Fill(f) => {
                let (lba, blocks) = (f.piece.lba, f.piece.blocks);
                (Kind::Fill(f), lba, blocks)
            }
            #[cfg(feature = "bench")]
            Work::Bench(lba, n) => (Kind::Bench, lba, n),
            Work::Nothing => return give(h, &self.line),
        };
        self.bursts = 0;
        self.begin(h, kind, lba, blocks);
    }

    /// CS low, CMD18 and its R1, then the first token scan. A card still
    /// busy is left for a later pick.
    fn begin(&mut self, mut h: Held, kind: Kind, lba: Lba, blocks: BlockCount) {
        let Some(mode) = CARD_ADDR.get() else {
            return self.drop_job(h, kind, Why::Unmounted);
        };
        let Some(arg) = mode.arg(lba) else {
            return self.drop_job(h, kind, Why::Range);
        };
        if let Err(why) = h.polled(&self.line) {
            return self.drop_job(h, kind, why);
        }
        h.select();
        if let Err(why) = h.ready(&self.line) {
            return self.drop_job(h, kind, why);
        }
        let t0 = dwt();
        match h.command(CMD18, arg, &self.line) {
            Ok(()) => {
                let end = kind.start();
                self.fly(h, Walk::new(blocks), t0, kind, end)
            }
            Err(why) => self.abort(h, kind, why),
        }
    }

    /// The next burst of `walk`, or its stop.
    fn fly(&mut self, h: Held, walk: Walk, t0: Cycles, kind: Kind, end: usize) {
        let walk = match walk {
            Walk::Read(r) => r,
            Walk::Stop => return self.finish(h, t0, kind),
        };
        let Some(dest) = Dest::of(&walk, &kind, end) else {
            return self.abort(h, kind, Why::Bound);
        };
        let upto = kind.landing(end) + dest.n.get();
        BUS.renew(now_ms());
        #[cfg(feature = "bench")]
        let (dest, fault) = bench::aim(dest);
        match h.fly(dest, &self.line) {
            Ok(bus) => {
                self.bursts += 1;
                #[cfg(feature = "bench")]
                bench::strike(fault, &bus.0);
                self.job = Job::Read(Transfer {
                    bus,
                    phase: Phase::Read {
                        walk,
                        t0,
                        kind,
                        end,
                        upto,
                    },
                })
            }
            Err((f, why)) => {
                let h = f.ground(&self.line);
                self.abort(h, kind, why);
            }
        }
    }

    /// A burst landed: its blocks' data packed and CRC-checked.
    fn advance(
        &mut self,
        bus: Flying,
        walk: Reading,
        t0: Cycles,
        kind: Kind,
        end: usize,
        upto: usize,
    ) {
        let mut h = match bus.land(&self.line) {
            Ok(h) => h,
            Err((f, why)) => {
                let h = f.ground(&self.line);
                return self.abort(h, kind, why);
            }
        };
        let from = kind.landing(end);
        let next = match h.staging().landed(upto) {
            Some(buf) => walk.landed(buf, from).map_err(Why::Proto),
            None => Err(Why::Bound),
        };
        #[cfg(feature = "fault-inject")]
        let next = match next {
            Ok(_)
                if matches!(kind, Kind::Fill(_))
                    && FAIL
                        .try_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_sub(1))
                        .is_ok() =>
            {
                Err(Why::Proto(ProtoError::Crc))
            }
            n => n,
        };
        match next {
            Ok((Walk::Read(r), _)) if r.timed_out(self.line.clock) => {
                self.abort(h, kind, Why::Proto(ProtoError::Timeout))
            }
            Ok((walk, end)) => self.fly(h, walk, t0, kind, end),
            Err(why) => self.abort(h, kind, why),
        }
    }

    /// Every block of the read landed and CRC-good. A piece with more
    /// after it: CMD12, the drain, then the next piece. The last: the
    /// chunk goes to its slot (a stop error after keeps it, I8), then
    /// CMD12 and the drain.
    fn finish(&mut self, mut h: Held, t0: Cycles, kind: Kind) {
        let done = match kind {
            Kind::Fill(f) => match f.row.read().after(&f.piece) {
                Some(piece) => {
                    let f = Fill {
                        piece,
                        attempt: Attempt::First,
                        ..f
                    };
                    return self.stop(h, Then::More(f));
                }
                None => {
                    // The row's hold drops after the chunk is in its slot.
                    let filled = self.deliver(&mut h, f);
                    #[cfg(feature = "bench")]
                    if filled {
                        bench::filled(self.line.us(dwt().since(t0)));
                    }
                    #[cfg(not(feature = "bench"))]
                    let _ = filled;
                    Done::Filled
                }
            },
            #[cfg(feature = "bench")]
            Kind::Bench => Done::Bench,
        };
        self.stop(h, Then::Next { done, t0 });
    }

    /// The chunk de-framed into its slot (bench builds check it against
    /// its bed's table, and publish it either way), the guard, then Ready:
    /// true if it went Ready.
    fn deliver(&mut self, h: &mut Held, f: Fill) -> bool {
        let Fill { claim, row, .. } = f;
        let at = row.read();
        let Some(out) = self.side.fill_buf(&claim) else {
            // Stale: the audio cancelled it, and the fill lands nowhere.
            let _ = self.side.fill_done(claim);
            return false;
        };
        let len = usize::try_from(at.packed().get()).unwrap_or(usize::MAX);
        let framed = h
            .staging()
            .chunk(at.blocks())
            .zip(out.get_mut(..len))
            .map(|(raw, out)| {
                let n = deframe(raw, at.skip(), out);
                #[cfg(feature = "bench")]
                if n.is_ok() {
                    bench::check(claim.voice(), claim.chunk(), out);
                }
                n
            });
        let err = match framed {
            Some(Ok(_)) => {
                self.rot.cleared(row.key());
                self.strikes = Strikes::new();
                self.side.write_guard(&claim);
                return self.side.fill_done(claim);
            }
            // A record's tag or length is wrong: the same bytes would come
            // back, so unretried; the card's fault the first time, the
            // file's after (private #609).
            Some(Err(_)) => row.frame_error(&mut self.rot),
            // The staging or the slot too short: ours, not the file's, so
            // the fault, never a verdict on the chunk.
            None => ReadError::Frame(Blame::Card),
        };
        failed(err);
        self.side.requeue(claim);
        false
    }

    /// CMD12 and its answer, then the busy drained. A stop that can't be
    /// sent faults the card: no second CMD12.
    fn stop(&mut self, mut h: Held, then: Then) {
        match h.stop(&self.line) {
            Ok(answer) => {
                // After CRC-good data: the blocks stand (I8).
                if answer.is_err() && matches!(then, Then::Next { .. } | Then::More(_)) {
                    STATS.stop_errors.fetch_add(1, Ordering::Relaxed);
                }
                self.drain(h, self.line.drain_bytes.get(), then);
            }
            Err(_) => self.fault(h, then),
        }
    }

    /// The busy, polled for `READY_BYTES` (after a read it is mostly gone
    /// by then), else one 0xFF burst into `scan`, `left` bytes of drain
    /// still allowed.
    /// The bus is polled (`stop` and `drained` leave it so); the poll's
    /// bytes count against `left`.
    fn drain(&mut self, h: Held, left: u32, then: Then) {
        match h.ready(&self.line) {
            Ok(()) => return self.stopped(h, then),
            Err(Why::Busy) if left > READY_BYTES => {}
            Err(_) => return self.fault(h, then),
        }
        let left = left - READY_BYTES;
        BUS.renew(now_ms());
        match h.fly(Dest::scan(), &self.line) {
            Ok(bus) => {
                self.bursts += 1;
                self.job = Job::Read(Transfer {
                    bus,
                    phase: Phase::Drain { left, then },
                })
            }
            Err((f, _)) => {
                let h = f.ground(&self.line);
                self.fault(h, then);
            }
        }
    }

    /// A drain burst landed: the busy polled again.
    fn drained(&mut self, bus: Flying, left: u32, then: Then) {
        let mut h = match bus.land(&self.line) {
            Ok(h) => h,
            Err((f, _)) => {
                let h = f.ground(&self.line);
                return self.fault(h, then);
            }
        };
        if h.polled(&self.line).is_err() {
            return self.fault(h, then);
        }
        let burst = u32::try_from(SCAN_BYTES).unwrap_or(u32::MAX);
        self.drain(h, left.saturating_sub(burst), then);
    }

    /// The card out of busy: CS high, then the read's end.
    fn stopped(&mut self, mut h: Held, then: Then) {
        h.end(&self.line);
        match then {
            Then::Next { done, t0 } => {
                STATS.reads.fetch_add(1, Ordering::Relaxed);
                STATS.bursts.fetch_add(self.bursts, Ordering::Relaxed);
                STATS.bursts_max.fetch_max(self.bursts, Ordering::Relaxed);
                let took = self.line.us(dwt().since(t0));
                match done {
                    Done::Filled => {}
                    #[cfg(feature = "bench")]
                    Done::Bench => MAIL.answer(Ok(took)),
                }
                #[cfg(not(feature = "bench"))]
                let _ = took;
                self.next(h);
            }
            Then::Give(owed) => {
                give(h, &self.line);
                settle(owed);
            }
            Then::More(f) => {
                let (lba, blocks) = (f.piece.lba, f.piece.blocks);
                self.begin(h, Kind::Fill(f), lba, blocks);
            }
            // Never `begin` from here: the retry's CMD18 runs on a fresh
            // entry, so no entry laps the cycle twice (the stack's bound).
            Then::Retry(f) => {
                self.retry = Some(f);
                give(h, &self.line);
                pend();
            }
        }
    }

    /// The card never left busy, or couldn't be stopped: CS high, the
    /// fault set, the bus given. Nothing starts until a mount clears it.
    fn fault(&mut self, mut h: Held, then: Then) {
        h.end(&self.line);
        set_fault();
        give(h, &self.line);
        match then {
            Then::Next { done, .. } => match done {
                Done::Filled => {}
                #[cfg(feature = "bench")]
                Done::Bench => MAIL.answer(Err(ReadFail::Fault)),
            },
            Then::Give(owed) => settle(owed),
            // The whole chunk requeued, once: its one claim moves here.
            Then::More(f) | Then::Retry(f) => self.side.requeue(f.claim),
        }
    }

    /// The bus kept for the next read while any stream wants a fill it
    /// can read (a waiting UI gets it only then: `serve_step`).
    fn next(&mut self, h: Held) {
        // The UI waited `UI_TURN_MS`: the bus is its now. The pended entry
        // finds the turn and stores its want, so the UI's give wakes the
        // wants again (private #569).
        if BUS.turn_asked() {
            give(h, &self.line);
            pend();
            return;
        }
        match self.work() {
            Work::Nothing => give(h, &self.line),
            work => match h.keep() {
                Some(h) => self.start(h, work),
                None => self.unwork(work),
            },
        }
    }

    /// Work claimed that won't start: its claim back, the bench answered.
    fn unwork(&mut self, work: Work) {
        match work {
            Work::Fill(f) => self.side.requeue(f.claim),
            #[cfg(feature = "bench")]
            Work::Bench(..) => MAIL.answer(Err(ReadFail::Fault)),
            Work::Nothing => {}
        }
    }

    /// No command sent: CS high, the bus back, then the job.
    fn drop_job(&mut self, h: Held, kind: Kind, why: Why) {
        h.deselect();
        give(h, &self.line);
        settle(self.fail_job(kind, why));
    }

    /// The abort (I2): the job's claim requeued, then the card stopped
    /// (CMD12, its answer, the busy drained) and the bus given back. A
    /// requeued want waits for the next wake (a new want, or `watch`), so
    /// a card that keeps failing can't hold this handler in a loop. A
    /// fill's protocol error (C1: CMD18's R1, a token, a CRC16, a token
    /// timeout) is read again once, or blamed (`on_error`): the card
    /// faults for a chunk's first, its chunk is passed over after.
    fn abort(&mut self, h: Held, kind: Kind, why: Why) {
        STATS.aborts.fetch_add(1, Ordering::Relaxed);
        let then = match (kind, why) {
            (Kind::Fill(f), Why::Proto(e)) => {
                match failed(f.row.proto_error(e, f.attempt, &mut self.rot)) {
                    ErrorStep::Retry => Then::Retry(Fill {
                        attempt: Attempt::Retry,
                        ..f
                    }),
                    ErrorStep::Fault | ErrorStep::FrameError | ErrorStep::Rotted => {
                        Then::Give(self.fail_job(Kind::Fill(f), why))
                    }
                }
            }
            (kind, why) => Then::Give(self.fail_job(kind, why)),
        };
        self.stop(h, then);
    }

    /// A fill's claim requeued, the card faulted at its `Strikes`; a
    /// bench read's answer, owed.
    fn fail_job(&mut self, kind: Kind, why: Why) -> Owed {
        match kind {
            Kind::Fill(f) => {
                self.side.requeue(f.claim);
                if why.strikes() && self.strikes.strike() {
                    set_fault();
                }
                Owed::default()
            }
            #[cfg(feature = "bench")]
            Kind::Bench => Owed(Some(match why {
                Why::Proto(e) => ReadFail::Proto(e),
                Why::Unmounted => ReadFail::Unmounted,
                Why::Range => ReadFail::Range,
                _ => ReadFail::Aborted,
            })),
        }
    }
}
