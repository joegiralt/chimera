// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! DRUM pads struck in one block across several Parts, each Part on its
//! own channel (the 2026-12-08 unit session's bursts, rev V): the onset
//! model's pacing against the unit-fitted bills and start terms. Fitted
//! on the shipping bus: the master tape's leaves less room.
#![cfg(not(feature = "master-tape"))]

#[path = "common/mod.rs"]
mod common;
use std::sync::atomic::Ordering;
use std::sync::{LazyLock, Mutex, MutexGuard};

use chimera_core::dsp::SendLevel;
use chimera_core::dsp::drum::types::{HitVariety, Kit, KitVariety, PadId, PadMachine, Variety};
use chimera_core::dsp::drum::view::{KIT_VIEW, KitWriter, Struck};
use chimera_core::dsp::fx_bus::FxBus;
use chimera_core::hw::{CPU_HZ_REV_V, CPU_HZ_REV_Y, SampleBudget};
use chimera_core::instrument::{
    AudioShared, BLOCK_OVERHEAD, CHECK, DRUM_START, DacBlocks, FIRST_START, Instrument, NoteOrigin,
    Onsets, PAD_READ, START, VA_START, VARIED_START, drum_start,
};
use chimera_core::note_queue::{
    InEvent, NoteDrain, NoteEvent, NoteKind, NoteProducer, NoteSources, ProgramHold, SourceId, Turn,
};
use chimera_core::orbit::ring::Harmony;
use chimera_core::orbit::runner::OrbitRunner;
use chimera_core::params::EngineType;
use chimera_core::preset::Sound;
use chimera_core::project::PartId;
use chimera_core::scope::ScopeWriter;
use chimera_core::{MidiChannel, MidiNote, Velocity};
use chimera_midi::value::U7;
use chimera_theory::{Chord, Key, PitchClass, Quality, Scale};
use common::{SR, scope_writer};

const USB: SourceId<2> = SourceId::new(1);

/// The kit writer is the process's: one rig publishes at a time.
fn kit_writer() -> MutexGuard<'static, KitWriter> {
    static WRITER: LazyLock<Mutex<KitWriter>> =
        LazyLock::new(|| Mutex::new(KitWriter::take().expect("the kit writer, once")));
    WRITER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// What a Part plays in a case: a kit, or a synth Sound for a chord.
#[derive(Clone, Copy, Debug)]
enum Plays {
    /// The TONE kit (`Kit::tone`, INIT's before ADR 0387): the costly
    /// machines.
    Tone,
    /// The TONE kit, every pad's VARIETY 127 at KIT 200 %.
    Varied,
    /// The TONE kit, pad 12 NONE.
    Holed,
    Nimble,
    Algo,
}

/// Six Parts, Part n on channel n − 1, the first `plays.len()` playing.
struct Rig {
    inst: Box<Instrument>,
    fx: Box<FxBus>,
    dac: Box<DacBlocks>,
    scope: ScopeWriter,
    shared: AudioShared,
    notes: NoteDrain<'static, 2>,
    port: NoteProducer<'static>,
    hz: u32,
    took: Vec<NoteEvent>,
    /// Hits this block dropped past the cap (ADR 0383).
    dropped: usize,
    /// Note-ons this block left waiting.
    later: usize,
    /// Every note-on started since the last strike, in the drain's order.
    played: Vec<NoteEvent>,
    hold: &'static ProgramHold,
    onsets: Onsets,
    /// ORBIT plays: its reserve is booked.
    orbit: bool,
    _writer: MutexGuard<'static, KitWriter>,
}

fn channel(number: u8) -> MidiChannel {
    MidiChannel::new(number).unwrap()
}

fn on(part: u8, key: u8) -> InEvent {
    InEvent::Note(NoteEvent {
        channel: channel(part),
        note: MidiNote::new(key).unwrap(),
        kind: NoteKind::On(Velocity::new(127).unwrap()),
    })
}

impl Rig {
    fn new(hz: u32, plays: &[Plays]) -> Self {
        let mut writer = kit_writer();
        writer.reset();
        let mut shared = AudioShared::default();
        for (index, (part, id)) in shared.parts.iter_mut().zip(PartId::ALL).enumerate() {
            let what = plays.get(index).copied().unwrap_or(Plays::Tone);
            let sound = Sound::init(match what {
                Plays::Tone | Plays::Varied | Plays::Holed | Plays::Nimble => EngineType::Drum,
                Plays::Algo => EngineType::Algo,
            });
            *part.params = sound.params.clone();
            *part.mod_state = sound.mod_state.clone();
            part.params.out.sends = [SendLevel::OFF; 3];
            part.mix.channel = channel(index as u8);
            let kit = match what {
                Plays::Nimble => Kit::nimble(),
                Plays::Tone | Plays::Algo => Kit::tone(),
                Plays::Varied => varied(),
                Plays::Holed => holed(),
            };
            writer.publish(id, &kit);
            let _: Option<Struck> = writer.take_hit(id);
        }
        chimera_core::midi_in::PROGRAM_PENDING.store(0, Ordering::Relaxed);
        let sources: &'static NoteSources<2> = Box::leak(Box::new(NoteSources::new()));
        let (mut producers, notes) = sources.split().unwrap();
        let port = producers.take(USB).unwrap();
        let mut rig = Self {
            inst: Box::new(Instrument::new(SR, SampleBudget::for_cpu(hz))),
            fx: Box::new(FxBus::new()),
            dac: Box::new(DacBlocks::new()),
            scope: scope_writer(),
            shared,
            notes,
            port,
            hz,
            took: Vec::new(),
            dropped: 0,
            later: 0,
            played: Vec::new(),
            hold: Box::leak(Box::new(ProgramHold::new())),
            onsets: Onsets::default(),
            orbit: true,
            _writer: writer,
        };
        // ORBIT plays, as through the unit's bursts: its reserve is booked.
        rig.inst.set_harmony(Some(Harmony {
            key: Key::new(PitchClass::A, Scale::MINOR),
            chord: Chord::new(PitchClass::A, Quality::Min),
        }));
        for _ in 0..3_000 {
            rig.block();
        }
        rig
    }

    /// One block through the shells' paced drain; its model in percent
    /// of the deadline.
    fn block(&mut self) -> f32 {
        self.took.clear();
        self.dropped = 0;
        self.later = 0;
        let (inst, shared, took) = (&mut *self.inst, &self.shared, &mut self.took);
        let (onsets, dropped, later) = (&mut self.onsets, &mut self.dropped, &mut self.later);
        onsets.next_block();
        self.notes.drain_held(self.hold, |_, ev| {
            let turn = inst.onset(onsets, ev, shared);
            *dropped += usize::from(turn == Turn::Dropped);
            *later += usize::from(turn == Turn::Later);
            if turn != Turn::Now {
                return turn;
            }
            if let InEvent::Note(played) = ev {
                took.push(played);
                inst.handle_from(played, shared, NoteOrigin::Live);
            }
            Turn::Now
        });
        let cost = self.model();
        self.inst
            .render(&mut self.fx, &mut self.dac, &self.shared, &mut self.scope);
        cost
    }

    /// The block as the unit reads it: the bookings, the reserve, the
    /// block's floor and each heard start by `onsets.rs`'s terms.
    fn model(&self) -> f32 {
        let (mut starts, mut notes) = (0.0, false);
        for played in &self.took {
            for (part, id) in self.shared.parts.iter().zip(PartId::ALL) {
                if part.mix.channel != played.channel {
                    continue;
                }
                starts += match part.params.engine() {
                    EngineType::Drum => match KIT_VIEW.hit(id, played.note) {
                        Some(hit) => f64::from(drum_start(hit.variety()).0),
                        // A NONE pad's note: its read is `unstarted_reads`'.
                        None => 0.0,
                    },
                    EngineType::Va => {
                        notes = true;
                        VA_START
                    }
                    EngineType::Algo | EngineType::Modal | EngineType::Tape | EngineType::Prism => {
                        notes = true;
                        START
                    }
                };
            }
        }
        let mut cost = f64::from(
            (BLOCK_OVERHEAD
                + self.inst.allocator().sounding_cost()
                + self.inst.bus_cost()
                + chimera_core::budget::CONTROL_RESERVE
                + self.inst.part_terms_now())
            .0,
        );
        if self.orbit {
            cost += f64::from((OrbitRunner::COST + Instrument::BURST).0);
        }
        // A block of DRUM hits alone reads no first start (ADR 0383).
        if notes {
            cost += f64::from(FIRST_START.0);
        }
        // Each pad a check read for a hit that did not start (ADR 0385).
        cost += f64::from(PAD_READ.0) * f64::from(self.onsets.unstarted_reads());
        cost += CHECK * (self.took.len() + self.dropped + self.later) as f64 + starts;
        (cost * 100.0 * 48_000.0 / f64::from(self.hz)) as f32
    }

    /// ORBIT stopped: its reserve no longer booked.
    fn orbit_stopped(mut self) -> Self {
        self.inst.set_harmony(None);
        self.orbit = false;
        self
    }

    /// `burst` sent in one write, then `blocks` blocks: each block's model,
    /// note-ons started and hits dropped.
    fn strike(&mut self, burst: &[InEvent], blocks: usize) -> Vec<Block> {
        self.played.clear();
        let full = burst.iter().filter(|&&ev| !self.port.push(ev)).count();
        assert_eq!(full, 0, "the queue holds the burst");
        (0..blocks)
            .map(|_| {
                let load = self.block();
                self.played.extend_from_slice(&self.took);
                Block {
                    load,
                    took: self.took.len(),
                    dropped: self.dropped,
                    reads: self.onsets.unstarted_reads(),
                }
            })
            .collect()
    }
}

/// One block of a burst: its model in percent of the deadline, the
/// note-ons it started, the hits it dropped and the pads it read for
/// hits that did not start.
#[derive(Debug)]
struct Block {
    load: f32,
    took: usize,
    dropped: usize,
    reads: u32,
}

/// The TONE kit, its pad 12 NONE (key 47).
fn holed() -> Kit {
    let mut kit = Kit::tone();
    kit.pad_mut(PadId::ALL[11]).set_machine(PadMachine::None);
    kit
}

/// The TONE kit at its most varied: every pad's VARIETY 127, KIT 200 %.
fn varied() -> Kit {
    let mut kit = Kit::tone();
    for pad in PadId::ALL {
        kit.pad_mut(pad).set_variety(Variety::new(U7::MAX));
    }
    kit.set_variety(KitVariety::new(200).expect("KIT 200 %"));
    kit
}

/// Pads 1 to `pads` of each of `parts` kits, Part by Part, as the unit's
/// burst script sends them.
fn pads(parts: u8, pads: u8) -> Vec<InEvent> {
    (0..parts)
        .flat_map(|part| (36..36 + pads).map(move |key| on(part, key)))
        .collect()
}

fn worst(run: &[Block]) -> f32 {
    run.iter().map(|block| block.load).fold(0.0, f32::max)
}

/// The block each note-on started in, in the order sent.
fn started(run: &[Block]) -> Vec<usize> {
    run.iter()
        .enumerate()
        .flat_map(|(at, block)| std::iter::repeat_n(at, block.took))
        .collect()
}

/// Blocks a note-on waits at most (`WAIT_CAP`, ADR 0366).
const CAP: usize = match chimera_core::instrument::WAIT_CAP {
    Some(blocks) => blocks as usize,
    None => usize::MAX,
};

/// A burst and the block its last note-on started in, on main and with
/// ADR 0383.
struct Musical {
    name: &'static str,
    kits: Vec<Plays>,
    burst: Vec<InEvent>,
    before: usize,
    now: usize,
}

/// The unit's musical bursts (2026-12-08, all under 92 % with no overrun),
/// with the block their last note-on started in on rev V by the model of
/// main ea6460f6 (`DRUM_START` 175, ADR 0274's machine bills) and by
/// ADR 0383's: one kit's twelve pads, three pads of four kits, six of two,
/// NIMBLE's twelve with an ALGO chord.
fn musical() -> [Musical; 8] {
    use Plays::{Algo, Nimble, Tone};
    let mut chord = pads(1, 12);
    chord.extend([60, 64, 67, 71].map(|key| on(1, key)));
    [
        Musical {
            name: "TONE 12",
            kits: vec![Tone],
            burst: pads(1, 12),
            before: 4,
            now: 3,
        },
        Musical {
            name: "NIMBLE 12",
            kits: vec![Nimble],
            burst: pads(1, 12),
            before: 1,
            now: 2,
        },
        Musical {
            name: "NIMBLE 3x4",
            kits: vec![Nimble; 4],
            burst: pads(4, 3),
            before: 1,
            now: 3,
        },
        Musical {
            name: "NIMBLE 6x2",
            kits: vec![Nimble; 2],
            burst: pads(2, 6),
            before: 1,
            now: 2,
        },
        Musical {
            name: "TONE 3x4",
            kits: vec![Tone; 4],
            burst: pads(4, 3),
            before: 4,
            now: 4,
        },
        Musical {
            name: "TONE 4x2",
            kits: vec![Tone; 2],
            burst: pads(2, 4),
            before: 2,
            now: 1,
        },
        Musical {
            name: "TONE 6x2",
            kits: vec![Tone; 2],
            burst: pads(2, 6),
            before: 4,
            now: 2,
        },
        Musical {
            name: "NIMBLE 12 + ALGO 4",
            kits: vec![Nimble, Algo],
            burst: chord,
            before: 2,
            // The chord's fourth note fits at ADR 0404's bill, where it
            // stole at 0.4.1's: a voice more to start, a block later.
            now: 4,
        },
    ]
}

/// The bursts that overran on the unit: 24 and 48 pads across two and
/// four kits, NIMBLE's (the unit's NIMBLE and 8OH8, both on the line) and
/// the TONE kit's (INIT's on the unit then).
fn stress() -> [(&'static str, Vec<Plays>, Vec<InEvent>); 4] {
    use Plays::{Nimble, Tone};
    [
        ("NIMBLE 12x2", vec![Nimble; 2], pads(2, 12)),
        ("NIMBLE 12x4", vec![Nimble; 4], pads(4, 12)),
        ("TONE 12x2", vec![Tone; 2], pads(2, 12)),
        ("TONE 12x4", vec![Tone; 4], pads(4, 12)),
    ]
}

fn last(run: &[Block]) -> usize {
    run.iter().rposition(|block| block.took > 0).unwrap_or(0)
}

fn dropped(run: &[Block]) -> usize {
    run.iter().map(|block| block.dropped).sum()
}

/// The unit's musical bursts on rev V: every hit started, none dropped,
/// by the cap's block, no block past its deadline, and each burst's last hit
/// where the model puts it. Billed at their measured starts, NIMBLE's
/// start up to two blocks (2.7 ms) later than main's model put them
/// (accepted, the owner 2026-12-09); the TONE kit's no later.
#[test]
fn the_units_musical_bursts_stay_in_their_blocks() {
    for Musical {
        name,
        kits,
        burst,
        before,
        now,
    } in musical()
    {
        let mut rig = Rig::new(CPU_HZ_REV_V, &kits);
        let run = rig.strike(&burst, 12);
        println!("{name}: {:.1} % {:?}", worst(&run), started(&run));
        assert_eq!(started(&run).len(), burst.len(), "{name}: every hit");
        assert_eq!(dropped(&run), 0, "{name}: no hit lost");
        assert!(worst(&run) < 100.0, "{name}: {run:?}");
        assert_eq!(last(&run), now, "{name}: {run:?}");
        assert!(now <= CAP && now <= before + 2, "{name}");
    }
}

/// 24 and 48 pads struck in one block across two and four DRUM Parts, rev
/// V and Y: every block, the cap's too, stays under the load net, each
/// paced against the whole instrument. Past the cap the hits with no room
/// are dropped (ADR 0383): how many, pinned, with every other hit started
/// by the cap's block.
#[test]
fn a_multi_part_burst_holds_its_budget_through_the_cap() {
    let lost = [
        (CPU_HZ_REV_V, [5, 29, 10, 34]),
        (CPU_HZ_REV_Y, [10, 34, 14, 38]),
    ];
    for (hz, lost) in lost {
        for ((name, plays, burst), lost) in stress().into_iter().zip(lost) {
            let mut rig = Rig::new(hz, &plays);
            let run = rig.strike(&burst, 12);
            println!(
                "{hz} {name}: {:.1} % {:?} dropped {}",
                worst(&run),
                started(&run),
                dropped(&run)
            );
            assert_eq!(
                started(&run).len() + dropped(&run),
                burst.len(),
                "{name}: every hit"
            );
            assert!(last(&run) <= CAP, "{name}: {run:?}");
            assert!(worst(&run) < 95.0, "{hz} {name}: {run:?}");
            assert_eq!(dropped(&run), lost, "{hz} {name}: {run:?}");
            // One source, in order: every hit started before the cap's
            // block is older than every hit dropped, which are the newest
            // that found no room there; a newer one that fits still plays.
            let played: Vec<InEvent> = rig.played.iter().map(|&on| InEvent::Note(on)).collect();
            let mut rest = burst.iter();
            assert!(
                played.iter().all(|on| rest.any(|ev| ev == on)),
                "{hz} {name}: in order"
            );
            let before_cap: usize = run[..CAP].iter().map(|block| block.took).sum();
            let lost_at: Vec<usize> = burst
                .iter()
                .enumerate()
                .filter(|(_, ev)| !played.contains(ev))
                .map(|(at, _)| at)
                .collect();
            assert!(
                lost_at.iter().all(|&at| at >= before_cap),
                "{hz} {name}: the newest drop: {lost_at:?}"
            );
        }
    }
}

/// A varied hit's start is `VARIED_START` over a plain one's (ADR 0372,
/// 0383): 680 against 600.
#[test]
fn a_varied_hit_starts_at_its_measured_cost() {
    assert_eq!(drum_start(HitVariety::NONE), DRUM_START);
    assert_eq!(
        drum_start(HitVariety::new(127, false)),
        DRUM_START + VARIED_START
    );
    assert_eq!((DRUM_START + VARIED_START).0, 680);
}

/// The TONE kit's twelve pads at their most varied, rev V: each start billed
/// `VARIED_START` more: the same blocks, its worst 88.2 % against plain
/// TONE's 84.2 % (a waiting hit's pad read billed, ADR 0385), every block
/// under the net and none dropped.
#[test]
fn a_varied_kit_bills_its_starts() {
    let plain = Rig::new(CPU_HZ_REV_V, &[Plays::Tone]).strike(&pads(1, 12), 12);
    let run = Rig::new(CPU_HZ_REV_V, &[Plays::Varied]).strike(&pads(1, 12), 12);
    println!("varied: {:.1} % {:?}", worst(&run), started(&run));
    assert_eq!(started(&run), started(&plain), "{run:?}");
    assert_eq!(dropped(&run), 0, "{run:?}");
    assert!((worst(&plain) - 84.2).abs() < 0.1, "{plain:?}");
    assert!((worst(&run) - 88.2).abs() < 0.1, "{run:?}");
}

/// A cap test's case pinned: its clock and ORBIT, the note-ons started in
/// blocks 0 to 5, the cap's drops for 12x4 and 12x5, and the burst's
/// positions among its oldest that did not start.
struct CapPin {
    hz: u32,
    orbit: bool,
    took: [usize; 6],
    drops: [usize; 2],
    skipped: &'static [usize],
}

/// The unit's overrunning slams (rev V, main 0bb80398, 2026-12-09): four
/// and five TONE kits (INIT's then) struck at once, ORBIT playing or
/// stopped, read 101 to 113 % in the cap's block, each dropped hit's
/// check 81 cycles a sample over its `CHECK` (ADR 0385). Five kits' 60
/// note-ons leave 56 in the queue. Billed for the pads they read, the cap's block reads at most one
/// pad for a hit that does not start and every block stays under the net.
#[test]
fn the_cap_block_reads_no_pad_for_a_hit_it_drops() {
    // Note-ons started and hits dropped in blocks 0 to 5, by clock and
    // ORBIT, each the same for 12x4 and 12x5 but the cap's drops; the
    // hits started are the burst's oldest, but those `skipped` (rev Y's
    // CYMBAL, whose room the cap's COWBELL fits).
    let pin = |hz, orbit, took, drops, skipped| CapPin {
        hz,
        orbit,
        took,
        drops,
        skipped,
    };
    let pins = [
        pin(CPU_HZ_REV_V, true, [6, 3, 1, 2, 2, 0], [34, 42], &[]),
        pin(CPU_HZ_REV_V, false, [7, 3, 2, 3, 2, 0], [31, 39], &[]),
        pin(CPU_HZ_REV_Y, true, [5, 2, 1, 1, 1, 0], [38, 46], &[9]),
        pin(CPU_HZ_REV_Y, false, [6, 2, 1, 1, 2, 0], [36, 44], &[]),
    ];
    for CapPin {
        hz,
        orbit,
        took,
        drops,
        skipped,
    } in pins
    {
        {
            let cases = [
                ("TONE 12x4", pads(4, 12)),
                ("TONE 12x5", pads(5, 12)[..56].to_vec()),
            ];
            for ((name, burst), drop) in cases.into_iter().zip(drops) {
                let blocks = (took.to_vec(), vec![0, 0, 0, 0, drop, 0]);
                let rig = Rig::new(hz, &[Plays::Tone; 5]);
                let mut rig = if orbit { rig } else { rig.orbit_stopped() };
                let run = rig.strike(&burst, 12);
                let cap = &run[CAP];
                println!(
                    "{hz} {name} ORBIT {orbit}: {:.1} % cap {cap:?} started {}",
                    worst(&run),
                    started(&run).len()
                );
                let each = &run[..=CAP + 1];
                let read = (
                    each.iter().map(|block| block.took).collect::<Vec<_>>(),
                    each.iter().map(|block| block.dropped).collect::<Vec<_>>(),
                );
                assert_eq!(read, blocks, "{hz} {name} {orbit}");
                let played: Vec<usize> = rig
                    .played
                    .iter()
                    .filter_map(|&on| burst.iter().position(|&ev| ev == InEvent::Note(on)))
                    .collect();
                let oldest: Vec<usize> = (0..took.iter().sum::<usize>() + skipped.len())
                    .filter(|at| !skipped.contains(at))
                    .collect();
                assert_eq!(played, oldest, "{hz} {name} {orbit}: the hits started");
                assert!(cap.reads <= 1, "{hz} {name} {orbit}: {cap:?}");
                assert!(worst(&run) < 95.0, "{hz} {name} {orbit}: {run:?}");
            }
        }
    }
}

/// A NONE pad's note starts nothing (ADR 0385): its read billed, it leaves
/// the block's first hit its first start. Eleven pads of four TONE kits
/// ring on rev Y; then a NONE note and a CYMBAL, which has no room, in
/// one write both start in the strike's block, the CYMBAL as its first
/// hit. Billed as a start, the NONE note made the CYMBAL wait a block.
#[test]
fn a_none_note_leaves_the_first_hit_its_start() {
    let mut rig = Rig::new(CPU_HZ_REV_Y, &[Plays::Holed; 4]);
    let _: Vec<Block> = rig.strike(&pads(4, 11), CAP + 1);
    let run = rig.strike(&[on(0, 47), on(1, 45)], 4);
    println!("{run:?}");
    assert_eq!(run[0].took, 2, "{run:?}");
    assert_eq!(run[0].reads, 1, "the NONE pad's read: {run:?}");
}
