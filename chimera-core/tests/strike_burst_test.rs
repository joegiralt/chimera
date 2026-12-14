// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! A burst of live note-ons paced over blocks (ADR 0366), through the
//! shells' order: the queues' drain, `Instrument::onset`, then the render.

#[path = "common/mod.rs"]
mod common;
use std::collections::BTreeSet;
use std::sync::atomic::Ordering;
use std::sync::{LazyLock, Mutex, MutexGuard};

use chimera_core::dsp::SendLevel;
use chimera_core::dsp::drum::types::{ChokeGroup, Kit, PadId};
use chimera_core::dsp::drum::view::{KitWriter, Struck};
use chimera_core::dsp::fx_bus::FxBus;
use chimera_core::dsp::voice::Voice;
use chimera_core::hw::{CPU_HZ_REV_V, CPU_HZ_REV_Y, MAX_VOICES, SampleBudget};
use chimera_core::instrument::{
    AudioShared, BLOCK_OVERHEAD, CHECK, DRUM_START, DacBlocks, FIRST_START, Instrument,
    LONGEST_LINE, NoteOrigin, Onsets, PLUCK_LINE, PLUCK_START, START, VA_START,
};
use chimera_core::note_queue::{
    BendEvent, ChannelMode, InEvent, NoteDrain, NoteEvent, NoteKind, NoteProducer, NoteSources,
    ProgramHold, RealTime, SourceId, SustainEvent, Turn,
};
use chimera_core::params::EngineType;
use chimera_core::part::PartMode;
use chimera_core::preset::Sound;
use chimera_core::project::PartId;
use chimera_core::scope::ScopeWriter;
use chimera_core::{MidiChannel, MidiNote, Velocity};
use common::{SR, scope_writer};

/// The unit's bursts (rev V, one INIT Part, sends 0, 2026-12-01): the keys
/// struck, the first `n` of them in one block.
const KEYS: [u8; 14] = [36, 40, 43, 48, 52, 55, 60, 64, 67, 72, 76, 79, 84, 88];
const DIN: SourceId<2> = SourceId::new(0);
const USB: SourceId<2> = SourceId::new(1);

/// Blocks a note-on waits at most (`WAIT_CAP`, ADR 0366).
const CAP: usize = match chimera_core::instrument::WAIT_CAP {
    Some(blocks) => blocks as usize,
    None => usize::MAX,
};

/// `PROGRAM_PENDING` and `PROGRAM_IN` are the process's: one rig at a time.
static ONE: Mutex<()> = Mutex::new(());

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
    /// The drain the shells run (`drain_held`), with its own hold.
    hold: &'static ProgramHold,
    onsets: Onsets,
    _one: MutexGuard<'static, ()>,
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
        let one = ONE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        chimera_core::midi_in::PROGRAM_PENDING.store(0, Ordering::Relaxed);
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
            hold: Box::leak(Box::new(ProgramHold::new())),
            onsets: Onsets::default(),
            _one: one,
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
        let before = self.booked();
        let (inst, shared, took) = (&mut *self.inst, &self.shared, &mut self.took);
        let onsets = &mut self.onsets;
        onsets.next_block();
        let paced = self.drain == Drain::Paced;
        self.notes.drain_held(self.hold, |_, ev| {
            let turn = if paced {
                inst.onset(onsets, ev, shared)
            } else {
                Turn::Now
            };
            if turn != Turn::Now {
                return turn;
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
        let cost = self.model(before);
        self.inst
            .render(&mut self.fx, &mut self.dac, &self.shared, &mut self.scope);
        cost
    }

    /// What is booked and reserved, as `onset_in` reads it.
    fn booked(&self) -> u32 {
        self.inst.allocator().sounding_cost().0
            + self.inst.bus_cost().0
            + chimera_core::budget::CONTROL_RESERVE.0
            + self.inst.part_terms_now().0
    }

    /// The block as the unit reads it: what is booked, the reserve and the
    /// block's floor, and the starts by `onsets.rs`'s own terms (fitted to
    /// the 2026-12-01 bursts, rev V, `the_model_reads_the_units_bursts`).
    /// The FX bus is at rest; the Parts on channel 0 hear the notes.
    fn model(&self, before: u32) -> f32 {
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
        let pitch = f64::from(self.shared.parts[0].params.pitch.semitones());
        let each = |key: u8| {
            0.0 + match engine {
                EngineType::Va => VA_START,
                EngineType::Modal => {
                    let semis = f64::from(key) + pitch - 69.0;
                    let line = 48_000.0 / (440.0 * 2f64.powf(semis / 12.0));
                    PLUCK_START + PLUCK_LINE * line.min(LONGEST_LINE)
                }
                EngineType::Drum => f64::from(DRUM_START.0),
                EngineType::Algo | EngineType::Tape => START,
            }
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
        // A block of DRUM hits alone reads no first start (ADR 0383).
        if !starts.is_empty() && engine != EngineType::Drum {
            cost += FIRST_START.0 as f32;
        }
        // The check's own, on a paced drain.
        if self.drain == Drain::Paced {
            cost += (CHECK * starts.len() as f64) as f32;
        }
        cost += (starts.iter().map(|&n| each(n)).sum::<f64>() as f32) * parts(0);
        // What the bills have come down since the starts were fitted,
        // booked with each bill that fits, as `onset_in` books it.
        let part = &self.shared.parts[0];
        let bill = Voice::cost(&part.params, &part.mod_state).0 * parts(0) as u32;
        let budget = self.inst.allocator().budget().as_cost().0;
        let mut booked = before;
        let slack = Voice::start_slack(&part.params, &part.mod_state).0;
        for _ in &starts {
            if booked + bill > budget {
                continue;
            }
            booked += bill;
            cost += slack as f32 * parts(0);
        }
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
/// key in one block. Only the bursts whose every key 0.4.1's bills took:
/// ALGO's and VA's of ten keys and more were read with eight voices
/// started, and ADR 0404 and 0405 start more.
// Fitted on the shipping bus: the master tape's leaves less room.
#[cfg(not(feature = "master-tape"))]
#[test]
fn the_model_reads_the_units_bursts() {
    use EngineType::{Algo, Modal, Va};
    for (engine, keys, unit) in [
        (Algo, 4, 55.0),
        (Algo, 8, 93.0),
        (Modal, 4, 59.0),
        (Modal, 8, 91.0),
        (Modal, 10, 108.0),
        (Modal, 12, 122.0),
        (Modal, 14, 124.0),
        (Va, 4, 49.0),
        (Va, 8, 82.0),
    ] {
        let reads = burst(engine, CPU_HZ_REV_V, Drain::Whole, keys)[0].0;
        assert!(
            reads > unit - 3.5 && reads < unit + 6.0,
            "{engine:?} {keys}: {reads:.1} for {unit}"
        );
    }
}

/// No burst takes a block past the load net's 95 % before the cap, on
/// either chip, from silence or over a full pool ringing; on rev V none
/// from silence does in the cap's block either. Whole, they overrun.
// Fitted on the shipping bus: the master tape's leaves less room.
#[cfg(not(feature = "master-tape"))]
#[test]
fn no_burst_reaches_the_load_net() {
    let mut whole: f32 = 0.0;
    for engine in [EngineType::Algo, EngineType::Modal, EngineType::Va] {
        for hz in [CPU_HZ_REV_V, CPU_HZ_REV_Y] {
            for keys in 1..=KEYS.len() {
                let run = burst(engine, hz, Drain::Paced, keys);
                // The block `WAIT_CAP` releases may pass the net on rev Y,
                // as below: with the voices ADR 0404 admits, ALGO's
                // fourteen keys from silence read 97 % in it.
                let paced = if hz == CPU_HZ_REV_V {
                    &run[..]
                } else {
                    &run[..CAP.min(run.len())]
                };
                assert!(worst(paced) < 95.0, "{engine:?} {hz} {keys}: {run:?}");
                whole = whole.max(worst(&burst(engine, hz, Drain::Whole, keys)));
            }
            // Again and again over what rings, unreleased: steals.
            let mut rig = Rig::new(engine, hz, Drain::Paced);
            for _ in 0..6 {
                rig.send(KEYS.iter().map(|&k| on(0, k)));
                let run = rig.run(16);
                // The block `WAIT_CAP` releases may pass the net: the
                // owner's trade for the wait (ADR 0366).
                let before = &run[..CAP.min(run.len())];
                assert!(worst(before) < 95.0, "{engine:?} {hz} steals: {run:?}");
                assert_eq!(run.iter().map(|r| r.1).sum::<usize>(), KEYS.len());
            }
        }
    }
    assert!(whole > 120.0, "whole, a burst overruns: {whole}");
}

/// A burst that fits starts whole, as 0.4.1 starts it: on rev V, every
/// burst whose block models under ADR 0366's 91 % (23 of the 42: up to 7
/// ALGO or MODAL keys, 9 VA).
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
    assert!(whole >= 23, "{whole}");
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
            // Rev V's ALGO starts ten voices and the last keys steal: the
            // cap's block.
            let limit = if hz == CPU_HZ_REV_V { CAP } else { 5 };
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
    // The block `WAIT_CAP` lets go may pass the net (ADR 0366).
    assert!(worst(&run[..CAP.min(run.len())]) < 95.0, "{run:?}");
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
    // A block ran before these: the cap lets go one sooner.
    assert!(worst(&run[..(CAP - 1).min(run.len())]) < 95.0, "{run:?}");
}

/// A note no Part hears costs nothing and waits for nothing.
#[test]
fn unheard_notes_never_wait() {
    let mut rig = Rig::new(EngineType::Modal, CPU_HZ_REV_V, Drain::Paced);
    rig.send(KEYS.iter().map(|&k| on(15, k)));
    rig.block();
    assert_eq!(rig.ons(), KEYS.len());
}

/// The kit writer is the process's: one DRUM rig publishes at a time.
fn kit_writer() -> MutexGuard<'static, KitWriter> {
    static WRITER: LazyLock<Mutex<KitWriter>> =
        LazyLock::new(|| Mutex::new(KitWriter::take().expect("the kit writer, once")));
    WRITER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The kits a DRUM burst strikes.
#[derive(Clone, Copy, Debug)]
enum BurstKit {
    /// The TONE kit (`Kit::tone`, INIT's before ADR 0387), the costly
    /// machines: 8 voice groups, A to D choking 4 of the 12 pads (ADR 0280).
    Tone,
    /// INIT's on the NIMBLE line (ADR 0387): 8 voice groups, A to C.
    #[cfg_attr(
        feature = "master-tape",
        expect(dead_code, reason = "only the tests fitted on the shipping bus use it")
    )]
    Init,
    /// The TONE kit, no pad choked: 12 groups.
    #[cfg_attr(
        feature = "master-tape",
        expect(dead_code, reason = "only the tests fitted on the shipping bus use it")
    )]
    NoChokes,
}

impl BurstKit {
    fn kit(self) -> Kit {
        let mut kit = match self {
            BurstKit::Init => Kit::init(),
            BurstKit::Tone | BurstKit::NoChokes => Kit::tone(),
        };
        if let BurstKit::NoChokes = self {
            for pad in PadId::ALL {
                kit.pad_mut(pad).set_choke(ChokeGroup::Off);
            }
        }
        kit
    }
}

/// A DRUM rig on every Part with `kit` published, its writer held.
fn drum_rig(hz: u32, kit: BurstKit) -> (Rig, MutexGuard<'static, KitWriter>) {
    let mut writer = kit_writer();
    writer.reset();
    for part in PartId::ALL {
        writer.publish(part, &kit.kit());
        let _: Option<Struck> = writer.take_hit(part);
    }
    (Rig::new(EngineType::Drum, hz, Drain::Paced), writer)
}

/// The pads sounding on `rig`'s voices.
#[cfg_attr(
    feature = "master-tape",
    expect(dead_code, reason = "only the tests fitted on the shipping bus use it")
)]
fn pads_sounding(rig: &Rig) -> Vec<PadId> {
    (0..MAX_VOICES)
        .filter_map(|voice_index| {
            let voice = rig.inst.voice(voice_index);
            voice
                .drum_hit()
                .filter(|_| voice.is_active())
                .map(|hit| hit.pad())
        })
        .collect()
}

/// Pads 1 to 12 struck one by one in a block, from silence: each block's
/// model and note-ons, and the pads sounding at the end.
#[cfg_attr(
    feature = "master-tape",
    expect(dead_code, reason = "only the tests fitted on the shipping bus use it")
)]
fn drum_burst(hz: u32, kit: BurstKit) -> (Vec<(f32, usize)>, Vec<PadId>) {
    let (mut rig, _writer) = drum_rig(hz, kit);
    rig.send((36..48).map(|key| on(0, key)));
    let run = rig.run(12);
    (run, pads_sounding(&rig))
}

/// A full kit struck at once (ADR 0379): each hit booked at its own pad's
/// machine, and a block's first hit waiting while its kit's choke, CUT or
/// steal fades. Its peak, and no block past the net, the cap's included
/// (ADR 0383); on rev V, every choke group's last pad struck sounds at
/// the end. Before ADR 0379, booked at the kit's costliest, TONE
/// peaked at 105.4 % and 140.1 %, no chokes at 100.8 % and 110.9 %; ADR
/// 0379's at its unfitted start, 99.5 %, 113.4 %, 90.0 % and 91.5 %. At
/// ADR 0383's unit-fitted bills and start, every block is under the net;
/// on rev Y the no-chokes kit's last hit finds no room past the cap and
/// is dropped (92.7 % before the drop). INIT's on the NIMBLE line (ADR
/// 0387) starts all 12 in two blocks on rev V, three on rev Y.
// Fitted on the shipping bus: the master tape's leaves less room.
#[cfg(not(feature = "master-tape"))]
#[test]
fn a_drum_burst_is_paced_by_its_hits() {
    for (kit, hz, peak, hits) in [
        (BurstKit::Tone, CPU_HZ_REV_V, 83.2, 12),
        (BurstKit::Tone, CPU_HZ_REV_Y, 87.7, 12),
        (BurstKit::Init, CPU_HZ_REV_V, 88.6, 12),
        (BurstKit::Init, CPU_HZ_REV_Y, 83.0, 12),
        (BurstKit::NoChokes, CPU_HZ_REV_V, 87.2, 12),
        (BurstKit::NoChokes, CPU_HZ_REV_Y, 87.7, 11),
    ] {
        let (run, pads) = drum_burst(hz, kit);
        println!("{kit:?} {hz}: {:.1} % {run:?} {pads:?}", worst(&run));
        let most = worst(&run);
        assert!(
            (most - peak).abs() < 0.5,
            "{kit:?} {hz}: {most:.1} for {peak}: {run:?}"
        );
        assert!(most < 95.0, "{kit:?} {hz}: {run:?}");
        assert_eq!(
            run.iter().map(|block| block.1).sum::<usize>(),
            hits,
            "{kit:?} {hz}"
        );
        if let (BurstKit::Tone | BurstKit::Init, CPU_HZ_REV_V) = (kit, hz) {
            let struck = kit.kit();
            // The groups the kit uses: TONE's A to D, NIMBLE INIT's A to C.
            for group in ChokeGroup::ALL.into_iter().filter(|&choke| {
                choke != ChokeGroup::Off
                    && PadId::ALL
                        .into_iter()
                        .any(|each| struck.pad(each).choke() == choke)
            }) {
                let last = PadId::ALL
                    .into_iter()
                    .rfind(|&each| struck.pad(each).choke() == group)
                    .expect("the kit chokes every group it uses");
                assert!(pads.contains(&last), "{group:?}: {pads:?}");
            }
        }
    }
}

/// The NIMBLE kit (ADR 0381) struck whole beside a held VA triad: every
/// hit taken, every group's last pad and the chord sounding, rev V and Y.
/// At ADR 0383's starts every block stays under the net. With the triad
/// at ADR 0404's and 0405's bills rev Y has room for every hit too (two
/// found none past the cap and were dropped at 0.4.1's bills). Its 8 groups and a triad leave a voice
/// for the chokes' fades; a 4-note chord fills the pool, and rev Y's paced
/// hits then steal a chord voice.
// Fitted on the shipping bus: the master tape's leaves less room.
#[cfg(not(feature = "master-tape"))]
#[test]
fn a_nimble_kit_strikes_whole_beside_a_held_chord() {
    for (hz, (peak, hits)) in [CPU_HZ_REV_V, CPU_HZ_REV_Y].into_iter().zip(NIMBLE_PEAKS) {
        let mut writer = kit_writer();
        writer.reset();
        let kit = Kit::nimble();
        for part in PartId::ALL {
            writer.publish(part, &kit);
            let _: Option<Struck> = writer.take_hit(part);
        }
        let mut rig = Rig::new(EngineType::Drum, hz, Drain::Paced);
        let va = Sound::init(EngineType::Va);
        for (index, part) in rig.shared.parts.iter_mut().enumerate() {
            part.mix.channel = channel(match index {
                0 => 0,
                1 => 1,
                _ => 15,
            });
            if index == 1 {
                *part.params = va.params.clone();
                *part.mod_state = va.mod_state.clone();
                part.params.out.sends = [SendLevel::OFF; 3];
            }
        }
        rig.send(CHORD.map(|key| on(1, key)));
        let chord = rig.run(8);
        assert_eq!(
            chord.iter().map(|b| b.1).sum::<usize>(),
            CHORD.len(),
            "the chord"
        );
        rig.send((36..48).map(|key| on(0, key)));
        let run = rig.run(12);
        let most = worst(&run);
        println!("NIMBLE {hz}: {most:.1} % {run:?} {:?}", pads_sounding(&rig));
        assert!(most < 95.0, "{hz}: {run:?}");
        assert!((most - peak).abs() < 0.5, "{hz}: {most:.1} for {peak}");
        assert_eq!(run.iter().map(|block| block.1).sum::<usize>(), hits, "{hz}");
        if hits < 12 {
            continue;
        }
        let pads = pads_sounding(&rig);
        for group in ChokeGroup::ALL {
            let in_group: Vec<PadId> = PadId::ALL
                .into_iter()
                .filter(|&p| kit.pad(p).choke() == group)
                .collect();
            // OFF's pads all sound; a choke group's last struck.
            let want = match group {
                ChokeGroup::Off => in_group,
                ChokeGroup::A | ChokeGroup::B | ChokeGroup::C | ChokeGroup::D => {
                    in_group.last().copied().into_iter().collect()
                }
            };
            for pad in want {
                assert!(
                    pads.contains(&pad),
                    "{hz}: pad {} silent: {pads:?}",
                    pad.number()
                );
            }
        }
        let chord_voices = (0..MAX_VOICES)
            .filter(|&index| {
                let voice = rig.inst.voice(index);
                voice.is_active() && voice.drum_hit().is_none()
            })
            .count();
        assert_eq!(chord_voices, CHORD.len(), "{hz}: the chord lost a voice");
    }
}

/// The held chord, C major on Part 2, and the burst's peaks and hits
/// started, rev V and Y.
#[cfg(not(feature = "master-tape"))]
const CHORD: [u8; 3] = [60, 64, 67];
#[cfg(not(feature = "master-tape"))]
const NIMBLE_PEAKS: [(f32, usize); 2] = [(82.1, 12), (90.0, 12)];

/// A block's first hit waits only on its own kit's fade (ADR 0379): Part
/// 2's kit chokes one of its pads, and while it fades Part 1's first hit
/// of the next block plays, past the onset limit though it is.
#[test]
fn a_fade_in_another_part_never_holds_a_hit() {
    let (mut rig, _writer) = drum_rig(CPU_HZ_REV_V, BurstKit::Tone);
    for (index, part) in rig.shared.parts.iter_mut().enumerate() {
        part.mix.channel = channel(match index {
            0 => 0,
            1 => 1,
            _ => 15,
        });
    }
    // KICK, SNARE, TOM 5 and pads 8 and 9 on Part 2: pad 9 chokes pad 8.
    rig.send([36, 37, 40, 43, 44].map(|key| on(1, key)));
    rig.block();
    let slots = rig.inst.allocator().slots();
    let fading = slots.iter().filter(|slot| slot.dying());
    assert_eq!(fading.count(), 1, "Part 2's choke fades");
    // Part 1's pad 9, the block's first note-on, takes it past 91 %.
    rig.send([on(0, 44)]);
    rig.block();
    assert_eq!(rig.ons(), 1, "Part 2's fade held Part 1's hit");
}

/// DRUM pads struck together: in order, every hit taken; on the master
/// tape's bus, which leaves less room, the last two find none past the cap
/// and are dropped (ADR 0383).
#[test]
fn a_drum_burst_keeps_its_order() {
    let (mut rig, _writer) = drum_rig(CPU_HZ_REV_V, BurstKit::Tone);
    let sent: Vec<InEvent> = (36..52).map(|k| on(0, k)).collect();
    rig.send(sent.clone());
    let mut took = Vec::new();
    for _ in 0..8 {
        rig.block();
        took.extend(rig.took.iter().copied());
    }
    let dropped = if cfg!(feature = "master-tape") { 2 } else { 0 };
    assert_eq!(took, sent[..sent.len() - dropped]);
}

/// Bytes into a source's queue through the DIN parser, as a cable brings
/// them: what the pipe refuses or owes is its own.
fn feed(port: &mut NoteProducer<'static>, bytes: &[u8]) {
    let ring: chimera_core::midi_in::CtrlRing = chimera_core::midi_in::CtrlRing::new();
    let mut pipe = chimera_core::midi_in::DinPipe::new();
    pipe.feed(
        bytes,
        &mut chimera_core::midi_in::DinSinks {
            notes: port,
            ctrl: &ring,
            sysex: None,
        },
    );
}

/// A note-off behind a stream of pressure is never refused (the review of
/// chimera#56): a queue the pacing holds past half full owes pressure,
/// and the note-off it carries must not wait on that debt.
#[test]
fn a_note_off_behind_owed_pressure_is_queued() {
    let sources: &'static NoteSources<1> = Box::leak(Box::new(NoteSources::new()));
    let (mut producers, mut drain) = sources.split().unwrap();
    let mut port = producers.take(SourceId::new(0)).unwrap();
    let mut bytes = vec![0x90, 60, 100];
    for value in 0..40 {
        bytes.extend([0xD0, value]);
    }
    bytes.extend([0x80, 60, 0]);
    feed(&mut port, &bytes);
    let mut offs = 0;
    drain.drain(|_, ev| {
        offs += usize::from(matches!(
            ev,
            InEvent::Note(NoteEvent {
                kind: NoteKind::Off,
                ..
            })
        ));
        Turn::Now
    });
    assert_eq!(offs, 1, "the note-off is queued");
}

/// A Reset All Controllers past owed pressure has the last word (the
/// re-review of chimera#56): no owed value lands after it.
#[test]
fn a_reset_drops_the_pressure_it_owed() {
    let sources: &'static NoteSources<1> = Box::leak(Box::new(NoteSources::new()));
    let (mut producers, mut drain) = sources.split().unwrap();
    let mut port = producers.take(SourceId::new(0)).unwrap();
    let mut bytes = vec![0x90, 60, 100];
    for value in 0..40 {
        bytes.extend([0xD0, value]);
    }
    bytes.extend([0xB0, 121, 0]);
    // One pipe: what it owes carries from one feed to the next.
    let ring: chimera_core::midi_in::CtrlRing = chimera_core::midi_in::CtrlRing::new();
    let mut pipe = chimera_core::midi_in::DinPipe::new();
    let mut feed_one = |port: &mut NoteProducer<'static>, bytes: &[u8]| {
        pipe.feed(
            bytes,
            &mut chimera_core::midi_in::DinSinks {
                notes: port,
                ctrl: &ring,
                sysex: None,
            },
        );
    };
    feed_one(&mut port, &bytes);
    let mut got = Vec::new();
    drain.drain(|_, ev| {
        got.push(ev);
        Turn::Now
    });
    // A later feed settles what the pipe owes.
    feed_one(&mut port, &[0x90, 61, 100]);
    drain.drain(|_, ev| {
        got.push(ev);
        Turn::Now
    });
    let reset = got
        .iter()
        .position(
            |ev| matches!(ev, InEvent::Mode(mode) if mode.mode == ChannelMode::ResetControllers),
        )
        .expect("the reset is queued");
    let after = &got[reset..];
    assert!(
        !after.iter().any(|ev| matches!(ev, InEvent::Expr(_))),
        "pressure after the reset: {after:?}"
    );
}

/// MPE over USB on MODAL: fourteen fingers on their member channels,
/// pressure and timbre streaming while the chord waits for room, then
/// released: every note lets go.
#[test]
fn an_mpe_burst_lets_every_note_go() {
    let mut rig = Rig::new(EngineType::Modal, CPU_HZ_REV_V, Drain::Paced);
    rig.shared.mpe = chimera_core::mpe::Zones::OFF.with_lower(15);
    let fingers: Vec<(u8, u8)> = (1..15_u8).zip(KEYS).collect();
    let mut bytes = Vec::new();
    for &(member, key) in &fingers {
        bytes.extend([0x90 | member, key, 100]);
    }
    for round in 0..3_u8 {
        for &(member, _) in &fingers {
            bytes.extend([0xD0 | member, 40 + round, 0xB0 | member, 74, 60 + round]);
        }
    }
    feed(&mut rig.ports[1], &bytes);
    let started = rig.run(1)[0].1;
    assert!(started < fingers.len(), "the chord waits: {started}");
    let mut release = Vec::new();
    for &(member, key) in &fingers {
        release.extend([0xD0 | member, 90, 0x80 | member, key, 0]);
    }
    feed(&mut rig.ports[1], &release);
    rig.run(40);
    let slots = rig.inst.allocator().slots();
    assert!(slots.iter().all(|slot| !slot.held()), "a note stuck");
}

/// Clock and transport behind a waiting note-on of their own source play
/// in their block, once each: MIDI lets real-time sit anywhere.
#[test]
fn a_clock_behind_a_waiting_chord_plays_on_time() {
    let mut rig = Rig::new(EngineType::Modal, CPU_HZ_REV_V, Drain::Paced);
    rig.send(KEYS.iter().map(|&key| on(0, key)));
    rig.send([InEvent::Rt(RealTime::Clock), InEvent::Rt(RealTime::Start)]);
    rig.send([on(0, 90)]);
    rig.block();
    assert!(rig.ons() < KEYS.len(), "the chord waits");
    let clocks = |rig: &Rig| {
        let real_time = |ev: &&InEvent| matches!(ev, InEvent::Rt(_));
        rig.took.iter().filter(real_time).count()
    };
    assert_eq!(clocks(&rig), 2, "the clock and Start went ahead");
    let mut ons = rig.ons();
    for _ in 0..8 {
        rig.block();
        assert_eq!(clocks(&rig), 0, "each played once");
        ons += rig.ons();
    }
    assert_eq!(
        ons,
        KEYS.len() + 1,
        "every note-on, the one after the clock too"
    );
}

/// A program change behind a chord still waiting for room: the chord's
/// tail plays before the change takes, the notes after it only once the
/// UI applied it (ADR 0224, 0366).
#[test]
fn a_program_change_lets_the_chord_finish_first() {
    use chimera_core::midi_in::{PROGRAM_IN, PROGRAM_PENDING};
    let mut rig = Rig::new(EngineType::Algo, CPU_HZ_REV_V, Drain::Paced);
    PROGRAM_IN.store(true, Ordering::Relaxed);
    let mut chord = Vec::new();
    for key in KEYS {
        chord.extend([0x90, key, 100]);
    }
    feed(&mut rig.ports[1], &chord);
    let head = rig.run(1)[0].1;
    assert!(head < KEYS.len(), "the chord waits: {head}");
    feed(&mut rig.ports[1], &[0xC0, 5, 0x90, 30, 100, 0x90, 31, 100]);
    let keys_of = |rig: &Rig| -> Vec<u8> {
        rig.took
            .iter()
            .filter(|ev| is_on(ev))
            .filter_map(|ev| match ev {
                InEvent::Note(played) => Some(played.note.get()),
                InEvent::Bend(_)
                | InEvent::Sustain(_)
                | InEvent::Mode(_)
                | InEvent::Rt(_)
                | InEvent::Expr(_) => None,
            })
            .collect()
    };
    rig.block();
    assert_eq!(
        keys_of(&rig),
        KEYS[head..],
        "the tail, all of it, before the change"
    );
    rig.block();
    assert!(keys_of(&rig).is_empty(), "after the change, the notes wait");
    PROGRAM_PENDING.store(0, Ordering::Relaxed);
    // Paced as any burst: over the ten voices sounding, a block each.
    let mut after = Vec::new();
    for _ in 0..2 {
        rig.block();
        after.extend(keys_of(&rig));
    }
    assert_eq!(after, [30, 31], "applied, they play");
    PROGRAM_IN.store(false, Ordering::Relaxed);
}

/// A known limit (ADR 0366): one key layered on six MODAL Parts is six
/// starts in its block, which pacing can't split.
#[test]
fn a_layered_modal_key_starts_whole_past_the_net() {
    let mut rig = Rig::new(EngineType::Modal, CPU_HZ_REV_V, Drain::Paced);
    for part in &mut rig.shared.parts {
        part.mix.channel = channel(0);
    }
    rig.send([on(0, KEYS[0])]);
    let run = rig.run(1);
    assert_eq!(run[0].1, 1);
    assert!(run[0].0 > 95.0, "{run:?}");
}

/// The longest waits, capped (the owner, 2026-12-03): fourteen keys struck
/// again over a pool that rings (MODAL rings on after its note-off), and
/// fourteen keys on six layered Parts. Without `WAIT_CAP` the last key of
/// these waits up to 13 blocks; with it, never past block `CAP`. Each case's
/// blocks and the peak of the block the cap lets go, for ADR 0366's table.
// Fitted on the shipping bus: the master tape's leaves less room.
#[cfg(not(feature = "master-tape"))]
#[test]
fn the_cap_ends_every_wait_by_its_block() {
    let last = |run: &[(f32, usize)]| run.iter().rposition(|r| r.1 > 0).unwrap_or(0);
    let mut runs = Vec::new();
    for (engine, hz) in [
        (EngineType::Modal, CPU_HZ_REV_V),
        (EngineType::Modal, CPU_HZ_REV_Y),
        (EngineType::Algo, CPU_HZ_REV_V),
        (EngineType::Algo, CPU_HZ_REV_Y),
    ] {
        let mut rig = Rig::new(engine, hz, Drain::Paced);
        rig.send(KEYS.iter().map(|&key| on(0, key)));
        rig.run(20);
        rig.send(KEYS.iter().map(|&key| off(0, key)));
        rig.send(KEYS.iter().map(|&key| on(0, key)));
        runs.push((format!("re-struck {engine:?} {hz}"), rig.run(24)));
    }
    let mut rig = Rig::new(EngineType::Algo, CPU_HZ_REV_V, Drain::Paced);
    for part in &mut rig.shared.parts {
        part.mix.channel = channel(0);
    }
    rig.send(KEYS.iter().map(|&key| on(0, key)));
    runs.push(("layered ALGO".to_owned(), rig.run(24)));
    for (case, run) in &runs {
        println!(
            "{case}: last key in block {}, its block {:.0} %",
            last(run),
            run[last(run)].0
        );
        // The owner's cap, 4 blocks (about 5 ms): 11 to 13 without it.
        assert!(last(run) <= 4, "{case}: {run:?}");
        // Before the cap lets go, under the net; a layered key is its own
        // limit (`a_layered_modal_key_starts_whole_past_the_net`).
        if case.starts_with("re-struck") {
            assert!(worst(&run[..CAP.min(run.len())]) < 95.0, "{case}: {run:?}");
        }
    }
}
