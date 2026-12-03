// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! A burst of live note-ons paced over blocks (ADR 0366), through the
//! shells' order: the queues' drain, `Instrument::onset`, then the render.

#[path = "common/mod.rs"]
mod common;
use std::collections::BTreeSet;

use chimera_core::dsp::SendLevel;
use chimera_core::dsp::fx_bus::FxBus;
use chimera_core::hw::{CPU_HZ_REV_V, CPU_HZ_REV_Y, MAX_VOICES, SampleBudget};
use chimera_core::instrument::{
    AudioShared, BLOCK_OVERHEAD, DacBlocks, Instrument, NoteOrigin, Onsets,
};
use chimera_core::note_queue::{
    BendEvent, InEvent, NoteDrain, NoteEvent, NoteKind, NoteProducer, NoteSources, RealTime,
    SourceId, SustainEvent, Turn,
};
use chimera_core::params::EngineType;
use chimera_core::part::PartMode;
use chimera_core::preset::Sound;
use chimera_core::scope::ScopeWriter;
use chimera_core::{MidiChannel, MidiNote, Velocity};
use common::{SR, scope_writer};

/// The unit's bursts (rev V, one INIT Part, sends 0, 2026-12-01): the keys
/// struck, the first `n` of them in one block.
const KEYS: [u8; 14] = [36, 40, 43, 48, 52, 55, 60, 64, 67, 72, 76, 79, 84, 88];
const DIN: SourceId<2> = SourceId::new(0);
const USB: SourceId<2> = SourceId::new(1);

/// How a rig's drain takes its notes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Drain {
    Paced,
    /// Every event in its block: 0.4.1 before ADR 0366.
    #[cfg_attr(
        feature = "master-tape",
        expect(dead_code, reason = "only the tests fitted on the shipping bus use it")
    )]
    Whole,
}

struct Rig {
    inst: Box<Instrument>,
    fx: Box<FxBus>,
    dac: Box<DacBlocks>,
    scope: ScopeWriter,
    shared: AudioShared,
    notes: NoteDrain<'static, 2>,
    ports: [NoteProducer<'static>; 2],
    hz: u32,
    drain: Drain,
    /// The last block's events, as its drain took them.
    took: Vec<InEvent>,
}

fn channel(number: u8) -> MidiChannel {
    MidiChannel::new(number).unwrap()
}

fn note(on_channel: u8, key: u8, kind: NoteKind) -> InEvent {
    InEvent::Note(NoteEvent {
        channel: channel(on_channel),
        note: MidiNote::new(key).unwrap(),
        kind,
    })
}

fn on(on_channel: u8, key: u8) -> InEvent {
    note(on_channel, key, NoteKind::On(Velocity::new(100).unwrap()))
}

fn off(on_channel: u8, key: u8) -> InEvent {
    note(on_channel, key, NoteKind::Off)
}

fn is_on(ev: &InEvent) -> bool {
    matches!(
        ev,
        InEvent::Note(NoteEvent {
            kind: NoteKind::On(_),
            ..
        })
    )
}

impl Rig {
    fn new(engine: EngineType, hz: u32, drain: Drain) -> Self {
        let mut shared = AudioShared::default();
        let sound = Sound::init(engine);
        for part in &mut shared.parts {
            *part.params = sound.params.clone();
            *part.mod_state = sound.mod_state.clone();
            part.params.out.sends = [SendLevel::OFF; 3];
        }
        let sources: &'static NoteSources<2> = Box::leak(Box::new(NoteSources::new()));
        let (mut producers, notes) = sources.split().unwrap();
        let ports = [DIN, USB].map(|id| producers.take(id).unwrap());
        let mut rig = Self {
            inst: Box::new(Instrument::new(SR, SampleBudget::for_cpu(hz))),
            fx: Box::new(FxBus::new()),
            dac: Box::new(DacBlocks::new()),
            scope: scope_writer(),
            shared,
            notes,
            ports,
            hz,
            drain,
            took: Vec::new(),
        };
        // The effects go to rest.
        for _ in 0..3_000 {
            rig.block();
        }
        rig
    }

    fn send(&mut self, evs: impl IntoIterator<Item = InEvent>) {
        for ev in evs {
            assert!(self.ports[1].push(ev), "the queue holds the burst");
        }
    }

    /// One block; its cost in percent of the deadline by `model`.
    fn block(&mut self) -> f32 {
        self.took.clear();
        let (inst, shared, took) = (&mut *self.inst, &self.shared, &mut self.took);
        let mut onsets = Onsets::default();
        let paced = self.drain == Drain::Paced;
        self.notes.drain(|_, ev| {
            if paced && inst.onset(&mut onsets, ev, shared) == Turn::Later {
                return Turn::Later;
            }
            took.push(ev);
            match ev {
                InEvent::Note(played) => inst.handle_from(played, shared, NoteOrigin::Live),
                InEvent::Bend(bend) => inst.bend(bend),
                InEvent::Sustain(pedal) => inst.sustain(pedal),
                InEvent::Mode(mode) => inst.channel_mode(mode),
                InEvent::Expr(expr) => inst.expr(expr),
                InEvent::Rt(_) => {}
            }
            Turn::Now
        });
        let cost = self.model();
        self.inst
            .render(&mut self.fx, &mut self.dac, &self.shared, &mut self.scope);
        cost
    }

    /// The block as the unit reads it: what is booked, the reserve and the
    /// block's floor, and the starts (fitted to the 2026-12-01 bursts, rev
    /// V, `the_model_reads_the_units_bursts`): 5.5 % a block with one, then
    /// ALGO 1.75 %, VA 0.7 % and STRING 1.65 % and 0.76 cycles a sample of
    /// its line each. The FX bus is at rest, one Part sounds a note.
    fn model(&self) -> f32 {
        let starts: Vec<u8> = self
            .took
            .iter()
            .filter_map(|ev| match ev {
                InEvent::Note(played) if is_on(ev) => Some(played.note.get()),
                InEvent::Note(_)
                | InEvent::Bend(_)
                | InEvent::Sustain(_)
                | InEvent::Mode(_)
                | InEvent::Rt(_)
                | InEvent::Expr(_) => None,
            })
            .collect();
        let engine = self.shared.parts[0].params.engine();
        let each = |key: u8| match engine {
            EngineType::Va => 70.0,
            EngineType::Modal => {
                let period = 48_000.0 / (440.0 * 2f32.powf((f32::from(key) - 69.0) / 12.0));
                165.0 + 0.76 * period
            }
            EngineType::Algo | EngineType::Tape | EngineType::Drum => 175.0,
        };
        let parts = |number: u8| {
            let heard = |p: &&_| part_channel(p) == number;
            self.shared.parts.iter().filter(heard).count() as f32
        };
        let mut cost = BLOCK_OVERHEAD.0 as f32
            + self.inst.allocator().sounding_cost().0 as f32
            + self.inst.bus_cost().0 as f32
            + chimera_core::budget::CONTROL_RESERVE.0 as f32
            + self.inst.part_terms_now().0 as f32;
        if !starts.is_empty() {
            cost += 550.0;
        }
        // The check's own, on a paced drain.
        if self.drain == Drain::Paced {
            cost += 5.0 * starts.len() as f32;
        }
        cost += starts.iter().map(|&n| each(n)).sum::<f32>() * parts(0);
        cost * 100.0 * 48_000.0 / self.hz as f32
    }

    fn ons(&self) -> usize {
        self.took.iter().filter(|ev| is_on(ev)).count()
    }

    /// Blocks until the queues are empty, each block's model and note-ons.
    fn run(&mut self, blocks: usize) -> Vec<(f32, usize)> {
        (0..blocks)
            .map(|_| {
                let cost = self.block();
                (cost, self.ons())
            })
            .collect()
    }
}

fn part_channel(part: &chimera_core::instrument::PartAudio) -> u8 {
    part.mix.channel.get()
}

#[cfg_attr(
    feature = "master-tape",
    expect(dead_code, reason = "only the tests fitted on the shipping bus use it")
)]
fn burst(engine: EngineType, hz: u32, drain: Drain, keys: usize) -> Vec<(f32, usize)> {
    let mut rig = Rig::new(engine, hz, drain);
    rig.send(KEYS[..keys].iter().map(|&k| on(0, k)));
    rig.run(10)
}

fn worst(run: &[(f32, usize)]) -> f32 {
    run.iter().map(|r| r.0).fold(0.0, f32::max)
}

/// The model against the unit: ADR 0366's bursts as 0.4.1 took them, every
/// key in one block (one ALGO voice shed past ten).
// Fitted on the shipping bus: the master tape's leaves less room.
#[cfg(not(feature = "master-tape"))]
#[test]
fn the_model_reads_the_units_bursts() {
    use EngineType::{Algo, Modal, Va};
    for (engine, keys, unit) in [
        (Algo, 4, 55.0),
        (Algo, 8, 93.0),
        (Algo, 10, 97.0),
        (Algo, 12, 101.0),
        (Algo, 14, 104.0),
        (Modal, 4, 59.0),
        (Modal, 8, 91.0),
        (Modal, 10, 108.0),
        (Modal, 12, 122.0),
        (Modal, 14, 124.0),
        (Va, 4, 49.0),
        (Va, 8, 82.0),
        (Va, 10, 85.0),
        (Va, 12, 87.0),
        (Va, 14, 90.0),
    ] {
        let reads = burst(engine, CPU_HZ_REV_V, Drain::Whole, keys)[0].0;
        assert!(
            reads > unit - 3.5 && reads < unit + 6.0,
            "{engine:?} {keys}: {reads:.1} for {unit}"
        );
    }
}

/// No burst takes a block past the load net's 95 %, on either chip, from
/// silence or over a full pool ringing. Whole, they overrun.
// Fitted on the shipping bus: the master tape's leaves less room.
#[cfg(not(feature = "master-tape"))]
#[test]
fn no_burst_reaches_the_load_net() {
    let mut whole: f32 = 0.0;
    for engine in [EngineType::Algo, EngineType::Modal, EngineType::Va] {
        for hz in [CPU_HZ_REV_V, CPU_HZ_REV_Y] {
            for keys in 1..=KEYS.len() {
                let run = burst(engine, hz, Drain::Paced, keys);
                assert!(worst(&run) < 95.0, "{engine:?} {hz} {keys}: {run:?}");
                whole = whole.max(worst(&burst(engine, hz, Drain::Whole, keys)));
            }
            // Again and again over what rings, unreleased: steals.
            let mut rig = Rig::new(engine, hz, Drain::Paced);
            for _ in 0..6 {
                rig.send(KEYS.iter().map(|&k| on(0, k)));
                let run = rig.run(16);
                assert!(worst(&run) < 95.0, "{engine:?} {hz} steals: {run:?}");
                assert_eq!(run.iter().map(|r| r.1).sum::<usize>(), KEYS.len());
            }
        }
    }
    assert!(whole > 120.0, "whole, a burst overruns: {whole}");
}

/// A burst that fits starts whole, as 0.4.1 starts it: on rev V, every
/// burst whose block models under ADR 0366's 91 % (24 of the 42: up to 7
/// ALGO or MODAL keys, 10 VA).
// Fitted on the shipping bus: the master tape's leaves less room.
#[cfg(not(feature = "master-tape"))]
#[test]
fn a_burst_that_fits_starts_in_one_block() {
    let mut whole = 0;
    for engine in [EngineType::Algo, EngineType::Modal, EngineType::Va] {
        for keys in 1..=KEYS.len() {
            if burst(engine, CPU_HZ_REV_V, Drain::Whole, keys)[0].0 + 0.07 * keys as f32 >= 91.0 {
                continue;
            }
            let run = burst(engine, CPU_HZ_REV_V, Drain::Paced, keys);
            assert_eq!(run[0].1, keys, "{engine:?} {keys}");
            whole += 1;
        }
    }
    assert!(whole >= 24, "{whole}");
}

/// How late a burst's last note starts: the bound a chord may feel.
// Fitted on the shipping bus: the master tape's leaves less room.
#[cfg(not(feature = "master-tape"))]
#[test]
fn fourteen_keys_start_within_six_blocks() {
    for engine in [EngineType::Algo, EngineType::Modal, EngineType::Va] {
        for hz in [CPU_HZ_REV_V, CPU_HZ_REV_Y] {
            let run = burst(engine, hz, Drain::Paced, KEYS.len());
            let per: Vec<usize> = run.iter().map(|r| r.1).collect();
            let last = run.iter().rposition(|r| r.1 > 0).unwrap();
            println!("{engine:?} {hz}: {:?} {:.0} %", &per[..=last], worst(&run));
            let limit = if hz == CPU_HZ_REV_V { 2 } else { 5 };
            assert!(last <= limit, "{engine:?} {hz}: {per:?}");
        }
    }
}

/// Whatever the load, a note starts every block: a full queue empties.
#[test]
fn a_full_queue_empties() {
    for engine in [EngineType::Algo, EngineType::Modal] {
        // Rev Y, its whole pool struck again and again.
        let mut rig = Rig::new(engine, CPU_HZ_REV_Y, Drain::Paced);
        rig.send((0..56).map(|k| on(0, 20 + k)));
        let mut blocks = 0;
        let mut left = 56;
        while left > 0 {
            rig.block();
            assert!(rig.ons() >= 1, "block {blocks}");
            left -= rig.ons();
            blocks += 1;
        }
        println!("{engine:?}: 56 notes in {blocks} blocks");
        assert!(blocks <= 56, "{blocks}");
    }
}

/// Every event of a source is taken in its order: an off, a bend or a
/// pedal sent after a waiting note-on waits behind it, so no key is left
/// held, and a chord released before it all started ends.
#[test]
fn an_off_never_overtakes_its_on() {
    for engine in [EngineType::Algo, EngineType::Modal, EngineType::Va] {
        let mut rig = Rig::new(engine, CPU_HZ_REV_V, Drain::Paced);
        let mut sent: Vec<InEvent> = KEYS.iter().map(|&k| on(0, k)).collect();
        sent.push(InEvent::Bend(BendEvent {
            channel: channel(0),
            value: 100,
        }));
        sent.extend(KEYS.iter().map(|&k| off(0, k)));
        rig.send(sent.clone());
        let mut took = Vec::new();
        for _ in 0..6 {
            rig.block();
            took.extend(rig.took.iter().copied());
        }
        assert_eq!(took, sent, "{engine:?}");
        let slots = rig.inst.allocator().slots();
        assert!(slots.iter().all(|s| !s.held()), "{engine:?}: a key stuck");
    }
}

/// The pedal down behind a waiting chord, the chord then released: it
/// holds every note, and lets them go.
#[test]
fn the_pedal_keeps_its_place_in_the_queue() {
    let pedal = |down| {
        InEvent::Sustain(SustainEvent {
            channel: channel(0),
            down,
        })
    };
    let mut rig = Rig::new(EngineType::Modal, CPU_HZ_REV_V, Drain::Paced);
    rig.send(KEYS[..MAX_VOICES].iter().map(|&k| on(0, k)));
    rig.send([pedal(true)]);
    rig.send(KEYS[..MAX_VOICES].iter().map(|&k| off(0, k)));
    rig.run(4);
    let held = |rig: &Rig| {
        let slots = rig.inst.allocator().slots();
        slots.iter().filter(|s| s.held()).count()
    };
    assert_eq!(held(&rig), MAX_VOICES);
    rig.send([pedal(false)]);
    rig.run(1);
    assert_eq!(held(&rig), 0);
}

/// A source's waiting note holds only its own source: the other's offs,
/// controls and clock play in their block.
#[test]
fn another_sources_clock_and_offs_play_on_time() {
    let mut rig = Rig::new(EngineType::Modal, CPU_HZ_REV_V, Drain::Paced);
    assert!(rig.ports[1].push(on(0, 90)));
    rig.block();
    for &key in &KEYS {
        assert!(rig.ports[0].push(on(0, key)));
    }
    assert!(rig.ports[1].push(off(0, 90)));
    assert!(rig.ports[1].push(InEvent::Rt(RealTime::Clock)));
    rig.block();
    assert!(rig.ons() < KEYS.len(), "the chord waits");
    assert!(rig.took.contains(&off(0, 90)));
    assert!(rig.took.contains(&InEvent::Rt(RealTime::Clock)));
}

/// A MONO Part struck past the room ends on the last key, and a flood of
/// one key re-strikes is paced as any burst.
#[test]
fn a_mono_burst_ends_on_its_last_key() {
    let mut rig = Rig::new(EngineType::Algo, CPU_HZ_REV_V, Drain::Paced);
    rig.shared.parts[0].mix.set_mode(PartMode::Mono);
    rig.send((0..56).map(|k| on(0, 30 + k)));
    let run = rig.run(16);
    assert!(run[0].1 < 56, "{run:?}");
    assert!(worst(&run) < 95.0, "{run:?}");
    assert_eq!(run.iter().map(|r| r.1).sum::<usize>(), 56);
    let slots = rig.inst.allocator().slots();
    let held: Vec<u8> = slots
        .iter()
        .filter(|s| s.held())
        .filter_map(|s| s.note())
        .map(|n| n.get())
        .collect();
    assert_eq!(held, [85]);
}

/// Six Parts layered on one channel: a key is six starts, whole, and the
/// next keys wait.
#[test]
fn a_layered_key_starts_whole() {
    let mut rig = Rig::new(EngineType::Va, CPU_HZ_REV_V, Drain::Paced);
    for part in &mut rig.shared.parts {
        part.mix.channel = channel(0);
    }
    rig.send(KEYS.iter().map(|&k| on(0, k)));
    rig.block();
    let parts: BTreeSet<_> = rig
        .inst
        .sounding_parts()
        .into_iter()
        .flatten()
        .map(|p| p.index())
        .collect();
    assert_eq!(parts.len(), 6);
    assert!(rig.ons() < KEYS.len(), "{}", rig.ons());
    let run = rig.run(14);
    assert!(worst(&run) < 95.0, "{run:?}");
}

/// A note no Part hears costs nothing and waits for nothing.
#[test]
fn unheard_notes_never_wait() {
    let mut rig = Rig::new(EngineType::Modal, CPU_HZ_REV_V, Drain::Paced);
    rig.send(KEYS.iter().map(|&k| on(15, k)));
    rig.block();
    assert_eq!(rig.ons(), KEYS.len());
}

/// DRUM pads struck together: in order, every hit taken.
#[test]
fn a_drum_burst_keeps_its_order() {
    let mut rig = Rig::new(EngineType::Drum, CPU_HZ_REV_V, Drain::Paced);
    let sent: Vec<InEvent> = (36..52).map(|k| on(0, k)).collect();
    rig.send(sent.clone());
    let mut took = Vec::new();
    for _ in 0..8 {
        rig.block();
        took.extend(rig.took.iter().copied());
    }
    assert_eq!(took, sent);
}
