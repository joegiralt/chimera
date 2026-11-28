// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Real-time MIDI and the MIDI clock (Task 12, spec § 6.1–6.3): the parser,
//! the queue's order, and the runner following a leading clock, through the
//! QA rig's `Engine::block` order (the drain inside the load gate).

#[path = "../common/mod.rs"]
mod common;

use chimera_core::instrument::NoteOrigin;
use chimera_core::midi_in::{CtrlEvent, DinPipe, Sinks};
use chimera_core::note_queue::{ChannelMode, ChannelModeEvent};
use chimera_core::note_queue::{InEvent, NoteEvent, NoteKind, NoteSources, RealTime, SourceId};
use chimera_core::orbit::clock::{
    ClockSource, MAX_BPM_EXT, Phase, Position, SyncMode, step_at, step_start,
};
use chimera_core::orbit::engine::{EVENTS_PER_RING, OrbitKind};
use chimera_core::orbit::euclid::{Fill, Steps};
use chimera_core::orbit::ring::{Octave, Ring};
use chimera_core::orbit::rng::Pct;
use chimera_core::orbit::scene::Scene;
use chimera_core::orbit::{RINGS, RingIdx};
use chimera_core::{MidiChannel, MidiNote, Velocity};
use chimera_hal::BLOCK_SIZE;
use common::SR;
use common::orbit::OrbitRig;

mod daw;
mod fallback;
mod live;
mod lock;
mod parser;
mod transport;

const B: u64 = BLOCK_SIZE as u64;
/// 500 ms of silence, in samples.
const SILENT: u64 = SR as u64 / 2;
const BAR: u64 = 1 << 32;

fn fill(n: u8) -> Fill {
    Fill::new(Steps::new(n).unwrap(), n, 0).unwrap()
}

/// NEW with ring `i` playing every one of `steps[i]` steps, gate `gate` %,
/// at an internal `bpm`; ORBIT not started.
fn rig(steps: [u8; RINGS], gate: u8, bpm: u16) -> OrbitRig {
    let mut r = OrbitRig::new();
    let song = r.song();
    *song.live_mut_for_test() = Scene::neutral();
    song.bpm = chimera_core::orbit::clock::Bpm::new(bpm).unwrap();
    for (i, &n) in steps.iter().enumerate() {
        let s = &mut song.live_mut_for_test().rings[i];
        s.ring = Ring::new(fill(n), Octave::new(4).unwrap());
        s.ring.gate = Pct::clamped(gate);
    }
    r
}

/// The step of an `n`-step ring that starts in `[from, to)`: the first at or
/// after `from`.
fn step_in(from: Position, n: u8) -> (u32, u8) {
    let st = Steps::new(n).unwrap();
    let k = step_at(from.phase, st);
    let k = k + (step_start(k, st) < from.phase) as u8;
    if k == n {
        (from.bar + 1, 0)
    } else {
        (from.bar, k)
    }
}

fn units(p: Position) -> u64 {
    ((p.bar as u64) << 32) + p.phase.get() as u64
}

/// Where the `n`-th Clock after Start falls: `(n − 1)/96` of a bar.
fn tick_pos(n: u64) -> u64 {
    ((n - 1) * BAR).div_ceil(96)
}

/// One block, delivering first every tick of `src` due by its start.
struct Ticks {
    at: Vec<u64>,
    next: usize,
}

impl Ticks {
    fn new(at: Vec<u64>) -> Ticks {
        Ticks { at, next: 0 }
    }

    /// Queues the ticks due by the next block's start: block resolution, as
    /// a shell drains them.
    fn feed(&mut self, r: &mut OrbitRig, src: usize) -> usize {
        let n = self.due(r.blocks() as u64 * B);
        for _ in 0..n {
            r.rt(src, RealTime::Clock);
        }
        n
    }

    /// Takes the ticks due by sample `t`: how many.
    fn due(&mut self, t: u64) -> usize {
        let from = self.next;
        while self.next < self.at.len() && self.at[self.next] <= t {
            self.next += 1;
        }
        self.next - from
    }

    fn sent(&self) -> u64 {
        self.next as u64
    }

    fn done(&self) -> bool {
        self.next == self.at.len()
    }
}

/// 24-PPQN ticks from `start`, `bpm(i)` setting the i-th interval.
fn ticks(start: u64, count: usize, bpm: impl Fn(usize) -> f64) -> Vec<f64> {
    let mut t = start as f64;
    let mut v = Vec::with_capacity(count);
    for i in 0..count {
        v.push(t);
        t += SR as f64 * 60.0 / (24.0 * bpm(i));
    }
    v
}

/// What fired: `(ring, bar, step, block)` per On.
type Fired = Vec<(usize, u32, u8, usize)>;

/// One block on the rig, its Ons as steps of `steps`, after checking the
/// block's events: at most `EVENTS_PER_RING` per ring, offs first.
fn step(r: &mut OrbitRig, steps: [u8; RINGS], fired: &mut Fired) {
    let from = r.view().pos;
    let b = r.blocks();
    r.block();
    let sent = r.sent.clone();
    let first_on = sent.iter().position(|e| e.kind != OrbitKind::Off);
    assert!(
        first_on.is_none_or(|i| sent[i..].iter().all(|e| e.kind != OrbitKind::Off)),
        "block {b}: offs precede ons: {sent:?}"
    );
    for ring in RingIdx::ALL {
        let mine: Vec<_> = sent.iter().filter(|e| e.ring == ring).collect();
        assert!(
            mine.len() <= EVENTS_PER_RING,
            "block {b}: ring {ring:?} sent {mine:?}"
        );
        let i = ring.get() as usize;
        if mine.iter().any(|e| e.kind != OrbitKind::Off) {
            let (bar, k) = step_in(from, steps[i]);
            fired.push((i, bar, k, b));
        }
    }
}

/// Every ring's steps fired once each, in order from (0, 0); returns how
/// many each fired.
fn each_once(fired: &Fired, steps: [u8; RINGS]) -> [usize; RINGS] {
    core::array::from_fn(|i| {
        let mine: Vec<(u32, u8)> = fired
            .iter()
            .filter(|f| f.0 == i)
            .map(|f| (f.1, f.2))
            .collect();
        for (j, &(bar, k)) in mine.iter().enumerate() {
            let n = steps[i] as usize;
            let want = ((j / n) as u32, (j % n) as u8);
            assert_eq!((bar, k), want, "ring {} ({n} steps): the {j}th On", i + 1);
        }
        mine.len()
    })
}

/// Ticks at 120 BPM from Start for `bars`; returns the last tick's block.
fn play_ticks(r: &mut OrbitRig, steps: [u8; RINGS], bars: u64, fired: &mut Fired) -> u64 {
    r.rt(0, RealTime::Start);
    r.block();
    let start = r.blocks() as u64 * B + 20;
    let at: Vec<u64> = ticks(start, (bars * 96) as usize, |_| 120.0)
        .iter()
        .map(|&t| t as u64)
        .collect();
    let last = *at.last().unwrap();
    let mut feed = Ticks::new(at);
    while !feed.done() {
        feed.feed(r, 0);
        step(r, steps, fired);
    }
    // The block the last tick was drained in.
    last.div_ceil(B) * B
}

fn ons(r: &OrbitRig) -> usize {
    r.sent.iter().filter(|e| e.kind != OrbitKind::Off).count()
}

/// 120 BPM ticks from the next block, for `n` ticks.
fn clock_from(r: &OrbitRig, n: usize, bpm: f64) -> Ticks {
    let start = r.blocks() as u64 * B + 20;
    Ticks::new(ticks(start, n, |_| bpm).iter().map(|&t| t as u64).collect())
}
