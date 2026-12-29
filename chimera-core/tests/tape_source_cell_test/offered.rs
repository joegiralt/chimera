// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! SOURCE offers only what the Part's machine can play (private #1082, ADR
//! 0350).

use super::*;
use chimera_core::dsp::tape_engine::wave::frame_len;

/// A source file: its head and its samples.
type File = (SourceHead, Vec<u8>);

/// A wave table of 8 frames.
pub(super) fn wave_table(seed: u8, name: &str) -> (SourceHead, Vec<u8>) {
    let (mut head, data) = source(seed, 8 * frame_len(512), name);
    (head.shape, head.count) = (Shape::Transwave, 8);
    head.sref.crc = source_crc(WholeShape::Transwave, 8, &data);
    (head, data)
}

pub(super) fn stem(src: &(SourceHead, Vec<u8>)) -> chimera_core::storage::Stem {
    src.0.sref.stem()
}

/// `count` plain files whose stems are in `stems`: the card lists by stem,
/// so they lie there among the rest.
fn plain(count: usize, stems: impl Fn(u32) -> bool) -> Vec<(SourceHead, Vec<u8>)> {
    let files: Vec<_> = [6_000, 6_002, 6_004, 6_006]
        .into_iter()
        .flat_map(|frames| (0..=u8::MAX).map(move |seed| source(seed, frames, "PLAIN")))
        .filter(|src| stems(stem(src).get()))
        .take(count)
        .collect();
    assert_eq!(files.len(), count, "enough seeds");
    files
}

/// SOURCE's card row, by its stem.
pub(super) fn card_row(rig: &Rig) -> Option<chimera_core::storage::Stem> {
    if let SourceState::Card { stem, .. } = rig.ui.source_state() {
        Some(stem)
    } else {
        None
    }
}

#[test]
fn wave_turns_through_the_pools_wave_tables_alone() {
    let (plain, table) = (source(1, 6_000, "ARP"), wave_table(2, "SAW"));
    let mut rig = Rig::new(&[]);
    rig.pool(&[&plain, &table]);
    rig.tape(|t| t.machine = TapeMachine::Wave);
    rig.turn(1);
    assert_eq!(rig.sound().source_ref(), Some(table.0.sref));
    rig.turn(-1);
    assert_eq!(
        rig.sound().source_ref(),
        Some(table.0.sref),
        "ARP is not offered"
    );
    rig.tape(|t| t.set_way(Way::One));
    rig.turn(-1);
    assert_eq!(
        rig.sound().source_ref(),
        Some(plain.0.sref),
        "WALK plays any"
    );
}

/// On the card, a file's shape is read when SOURCE comes onto it: one that
/// can't play is passed over, both ways, and with nothing past it SOURCE
/// keeps what the Part plays.
#[test]
fn wave_passes_over_the_cards_plain_files() {
    let files = [
        source(1, 6_000, "A"),
        source(2, 6_000, "B"),
        wave_table(3, "SAW"),
        source(4, 6_000, "C"),
    ];
    let table = stem(&files[2]);
    let mut rig = Rig::new(&files);
    rig.tape(|t| t.machine = TapeMachine::Wave);
    for delta in [1, 1, 1, 1, -1, -1, -1] {
        rig.turn(delta);
        assert_eq!(card_row(&rig), Some(table), "{delta}: {}", rig.band());
    }
    let mut rig = Rig::new(&files[2..3]);
    rig.tape(|t| t.machine = TapeMachine::Wave);
    rig.turn(1);
    assert_eq!(card_row(&rig), Some(table), "the one it can play");
    let mut rig = Rig::new(&files[..2]);
    rig.tape(|t| t.machine = TapeMachine::Wave);
    rig.turn(1);
    assert_eq!((card_row(&rig), rig.band().as_str()), (None, "NONE"));
    rig.tape(|t| t.set_way(Way::One));
    rig.turn(1);
    assert!(card_row(&rig).is_some(), "WALK is offered them");
}

/// SOURCE on `files`' wave table from each end of the card.
#[test]
fn wave_reaches_its_table_past_plain_files() {
    let files: Vec<_> = (1..=20)
        .map(|seed| source(seed, 6_000, "PLAIN"))
        .chain([wave_table(40, "SAW")])
        .collect();
    let table = stem(&files[20]);
    let mut rig = Rig::new(&files);
    rig.tape(|t| t.machine = TapeMachine::Wave);
    rig.turn(1);
    assert_eq!(card_row(&rig), Some(table), "more files than heads kept");
}

#[test]
fn a_machine_in_ram_is_not_offered_what_no_arena_holds() {
    let files = [bed(3), source(5, 6_000, "ARP")];
    let (big, small) = (stem(&files[0]), stem(&files[1]));
    for needs in [
        (|t: &mut TapeEngineParams| t.machine = TapeMachine::Scrub) as fn(&mut TapeEngineParams),
        |t| t.machine = TapeMachine::Stretch,
        |t| t.set_way(Way::Ping),
    ] {
        let mut rig = Rig::new(&files);
        rig.tape(needs);
        for delta in [1, 1, -1, 1, 1] {
            rig.turn(delta);
            assert_ne!(card_row(&rig), Some(big));
        }
        assert_eq!(card_row(&rig), Some(small));
        rig.tape(|t| t.set_way(Way::One));
        let mut seen = Vec::new();
        for delta in [-1, -1, 1, 1] {
            rig.turn(delta);
            seen.push(card_row(&rig));
        }
        assert!(seen.contains(&Some(big)), "WALK forward streams it");
    }
}

/// A streamed source is left out of SOURCE on a machine that needs it in
/// RAM, unless the Part is on it.
#[test]
fn a_streamed_source_is_not_offered_to_a_machine_in_ram() {
    let (big, small) = (bed(3), source(5, 6_000, "ARP"));
    let mut rig = Rig::new(std::slice::from_ref(&big));
    rig.tape(|t| t.set_way(Way::One));
    rig.turn(1);
    rig.load();
    assert!(rig.ui.project().pool().streamed(big.0.sref));
    rig.pool(&[&small]);
    rig.tape(|t| t.machine = TapeMachine::Scrub);
    assert_eq!(rig.band(), "SCRUB NEEDS RAM", "on it, it still says why");
    rig.turn(1);
    assert_eq!(rig.sound().source_ref(), Some(small.0.sref));
    rig.turn(-1);
    assert_eq!(rig.sound().source_ref(), Some(small.0.sref));
}

/// Past the last table the machine can play, whichever way, SOURCE stays
/// on it, however many plain files lie past (more than the heads kept, so
/// each is read again), and its name is there when it is back.
#[test]
fn the_last_playable_row_holds_both_ways() {
    let table = wave_table(40, "SAW");
    let at = stem(&table).get();
    for (plains, way) in [
        (plain(20, |stem| stem > at), 1),
        (plain(20, |stem| stem < at), -1),
    ] {
        let files: Vec<_> = plains.into_iter().chain([table.clone()]).collect();
        let mut rig = Rig::new(&files);
        rig.tape(|t| t.machine = TapeMachine::Wave);
        rig.turn(1);
        assert_eq!(card_row(&rig), Some(stem(&table)));
        let named = rig.band();
        assert!(named.starts_with("SAW"), "{named}");
        for delta in [way, way, 3 * way, way] {
            rig.turn(delta);
            assert_eq!(
                card_row(&rig),
                Some(stem(&table)),
                "{delta}: {}",
                rig.band()
            );
            assert_eq!(rig.band(), named);
        }
    }
}

/// With a source in the pool that plays, left of the card's only table is
/// that source, read past the plain files.
#[test]
fn back_past_plain_files_is_the_pool() {
    let held = wave_table(41, "POOL");
    let files = [
        source(1, 6_000, "A"),
        source(2, 6_000, "B"),
        wave_table(3, "SAW"),
    ];
    let table = stem(&files[2]);
    let mut rig = Rig::new(&files);
    rig.pool(&[&held]);
    rig.tape(|t| t.machine = TapeMachine::Wave);
    rig.turn(1);
    assert_eq!(rig.sound().source_ref(), Some(held.0.sref));
    rig.turn(1);
    assert_eq!(card_row(&rig), Some(table));
    rig.turn(-1);
    assert_eq!(card_row(&rig), None);
    assert_eq!(rig.sound().source_ref(), Some(held.0.sref));
}

/// A turn while SOURCE passes over files keeps the row it left, and MIX +
/// PLUS there loads nothing: the file under it isn't known to play.
#[test]
fn passing_over_files_takes_turns_and_loads_nothing() {
    let files: Vec<_> = [wave_table(40, "SAW")]
        .into_iter()
        .chain((1..=6).map(|seed| source(seed, 6_000, "PLAIN")))
        .collect();
    let table = stem(&files[0]);
    let mut rig = Rig::new(&files);
    rig.tape(|t| t.machine = TapeMachine::Wave);
    rig.turn(1);
    assert_eq!(card_row(&rig), Some(table));
    let sources = rig.ui.project().pool().source_count();
    feed(&mut rig.ui, Input::turn(EncoderId::A, 1));
    rig.work();
    assert!(rig.ui.card_pending(), "BUSY over the next file");
    rig.mix_plus();
    assert_eq!(rig.toast().as_deref(), Some("CARD BUSY"));
    feed(&mut rig.ui, Input::turn(EncoderId::A, 1));
    while rig.ui.card_pending() {
        rig.work();
    }
    assert_eq!(card_row(&rig), Some(table));
    assert_eq!(rig.ui.project().pool().source_count(), sources);
}

/// Why a key on the Part is silent, as its toast says it (private #1078):
/// what SOURCE says, and that MIX + PLUS loads only where it would.
#[test]
fn a_refused_key_says_what_is_true() {
    use chimera_core::ui::notes::silent::{LOAD, PICK, why};
    let said = |rig: &Rig| why(&rig.ui).map(|why| why.words().as_str().to_string());
    let mut rig = Rig::new(&[choir()]);
    assert_eq!(said(&rig).as_deref(), Some(PICK));
    rig.turn(1);
    assert_eq!(said(&rig).as_deref(), Some(LOAD), "a card row that fits");
    rig.tape(|t| t.set_way(Way::Ping));
    let mut seed = 20;
    while rig.ui.project().pool().free() >= card_cost(file_len(&choir().0)).unwrap() {
        let filler = source(seed, 20_000, "FILL");
        rig.pool(&[&filler]);
        seed += 1;
    }
    assert_eq!(
        said(&rig).as_deref(),
        Some(PING_NEEDS_RAM),
        "MIX + PLUS refuses it"
    );
    // A wave table too big for the room left: never streamed.
    let table = wave_table(3, "SAW");
    let mut rig = Rig::new(std::slice::from_ref(&table));
    rig.tape(|t| t.machine = TapeMachine::Wave);
    rig.turn(1);
    let mut seed = 20;
    while rig.ui.project().pool().free() >= card_cost(file_len(&table.0)).unwrap() {
        let filler = source(seed, 20_000, "FILL");
        rig.pool(&[&filler]);
        seed += 1;
    }
    let said_first = said(&rig);
    rig.mix_plus();
    assert_eq!(
        said_first.as_deref(),
        Some(rig.band().as_str()),
        "as MIX + PLUS says"
    );

    // Its head unread (a read failed, then any key), and no room for it.
    let mut rig = Rig::new(&[choir()]);
    let mut seed = 20;
    while rig.ui.project().pool().free() >= card_cost(file_len(&choir().0)).unwrap() {
        let filler = source(seed, 20_000, "FILL");
        rig.pool(&[&filler]);
        seed += 1;
    }
    rig.s.fail_reads = true;
    rig.turn(100);
    assert_eq!(said(&rig).as_deref(), Some(READ_FAILED));
    rig.feed(Input::turn(EncoderId::B, 1));
    let SourceState::Card { cost, free, .. } = rig.ui.source_state() else {
        panic!("{:?}", rig.ui.source_state());
    };
    let words = wont_fit_words(cost, free);
    assert_eq!(said(&rig).as_deref(), Some(words.as_str()));

    // A zone set on TRON, as its Part was saved.
    let zones = SourceZones::new(&[Zone {
        start: 0,
        frames: 6_000,
        key: 60,
        root: 6_000,
        period_q16: 100 << 16,
    }])
    .unwrap();
    let (mut head, data) = source(6, 6_000, "ZONES");
    (head.shape, head.sref.crc) = (Shape::ZoneSet, zone_set_crc(&zones, &data));
    let layout = SourceLayout::zoned(head, zones).unwrap();
    let mut bytes = vec![0; layout.held_len()];
    let samples = write_descriptor(&layout, &mut bytes);
    bytes[samples..].copy_from_slice(&data);
    let mut rig = Rig::new(&[]);
    rig.ui
        .project_mut()
        .source_store(head.sref, &bytes)
        .unwrap();
    rig.turn(1);
    assert_eq!(rig.sound().source_ref(), Some(head.sref), "WALK plays it");
    rig.tape(|t| t.set_way(Way::Tron));
    assert_eq!(said(&rig).as_deref(), Some("ZONES: NOT TRON"));

    // A streamed source: played, damaged, then on a machine in RAM.
    let big = bed(3);
    let mut rig = Rig::new(std::slice::from_ref(&big));
    rig.tape(|t| t.set_way(Way::One));
    rig.turn(1);
    rig.load();
    assert_eq!(said(&rig), None, "it plays");
    let id = rig.ui.project().pool().find_source(big.0.sref).unwrap();
    rig.registry().hold(id).unwrap().mark_damaged();
    assert_eq!(said(&rig), None, "it plays, dropping out");
    rig.tape(|t| t.machine = TapeMachine::Scrub);
    assert_eq!(said(&rig).as_deref(), Some("SCRUB NEEDS RAM"));
    let small = source(5, 6_000, "ARP");
    rig.pool(&[&small]);
    rig.turn(1);
    rig.turn(-1);
    assert_eq!(
        rig.sound().source_ref(),
        Some(small.0.sref),
        "never offered"
    );
    assert_eq!(said(&rig), None);
    rig.tape(|t| t.machine = TapeMachine::Wave);
    assert_eq!(said(&rig).as_deref(), Some("NEEDS A WAVE TABLE"));
    rig.ui.project_mut().edit_part(P1).sound.source = Some(TapeSource::from(choir().0.sref));
    assert_eq!(said(&rig).as_deref(), Some(SOURCE_MISSING));
    let mut rig = Rig::new(&[choir()]);
    rig.turn(1);
    rig.s.fail_reads = true;
    rig.load();
    assert_eq!(said(&rig).as_deref(), Some(READ_FAILED));
}

/// A fast turn counts the rows that play: over unread files it stops on
/// the one that many on, or on the last, both ways.
#[test]
fn a_fast_turn_reaches_the_last_playable_row() {
    let mut tables = [wave_table(40, "SAW"), wave_table(41, "SQUARE")];
    tables.sort_by_key(|table| stem(table).get());
    let [first, second] = tables;
    let (low, high) = (stem(&first).get(), stem(&second).get());
    // As listed: plain, first, plain, second, plain.
    let files: Vec<_> = plain(1, |stem| stem < low)
        .into_iter()
        .chain([first.clone()])
        .chain(plain(1, |stem| low < stem && stem < high))
        .chain([second.clone()])
        .chain(plain(1, |stem| stem > high))
        .collect();
    let at = |files: &[(SourceHead, Vec<u8>)], turns: &[i8]| {
        let mut rig = Rig::new(files);
        rig.tape(|t| t.machine = TapeMachine::Wave);
        for &delta in turns {
            rig.turn(delta);
        }
        card_row(&rig)
    };
    assert_eq!(at(&files, &[1, 3]), Some(stem(&second)), "its unread end");
    assert_eq!(at(&files, &[4]), Some(stem(&second)), "from the pool");
    assert_eq!(at(&files, &[2]), Some(stem(&second)), "two that play");
    assert_eq!(at(&files, &[-1]), Some(stem(&second)), "from the end");
    assert_eq!(at(&files, &[-1, -4]), Some(stem(&first)), "back: the first");
    assert_eq!(at(&files, &[-1, -1, 2, -2]), Some(stem(&first)));
    // Pool rows passed over are stops too: the last of them is where a
    // turn with nothing on the card to play ends.
    let mut rig = Rig::new(&[source(1, 6_000, "A"), source(2, 6_000, "B")]);
    rig.pool(&[&first, &second]);
    rig.tape(|t| t.machine = TapeMachine::Wave);
    rig.turn(1);
    rig.turn(3);
    assert_eq!(card_row(&rig), None);
    let last = rig.sound().source_ref();
    rig.turn(1);
    assert_eq!(rig.sound().source_ref(), last, "already the last");
    rig.turn(-1);
    assert_ne!(rig.sound().source_ref(), last);
    // WALK plays any file: a fast turn over them reads the one it lands on.
    let many: Vec<_> = (1..=10).map(|seed| source(seed, 6_000, "P")).collect();
    let mut rig = Rig::new(&many);
    rig.s.reads.clear();
    rig.turn(8);
    assert_eq!(rig.s.reads.len(), 1, "{:?}", rig.s.reads);
}

/// Card files as listed: `plain, first, plain, second, plain` around two
/// wave tables.
fn mixed() -> (Vec<File>, [File; 2]) {
    let mut tables = [wave_table(40, "SAW"), wave_table(41, "SQUARE")];
    tables.sort_by_key(|table| stem(table).get());
    let (low, high) = (stem(&tables[0]).get(), stem(&tables[1]).get());
    let files = plain(1, |stem| stem < low)
        .into_iter()
        .chain([tables[0].clone()])
        .chain(plain(1, |stem| low < stem && stem < high))
        .chain([tables[1].clone()])
        .chain(plain(1, |stem| stem > high))
        .collect();
    (files, tables)
}

/// A detent before every pass of the chase: no file is stepped over
/// unread, and the detents add up.
#[test]
fn a_spinning_knob_steps_over_no_unread_file() {
    let spin = |turns: &[i8]| {
        let (files, _) = mixed();
        let mut rig = Rig::new(&files);
        rig.tape(|t| t.machine = TapeMachine::Wave);
        for &delta in turns {
            feed(&mut rig.ui, Input::turn(EncoderId::A, delta));
            rig.work();
        }
        while rig.ui.card_pending() {
            rig.work();
        }
        card_row(&rig)
    };
    let (_, [first, second]) = mixed();
    assert_eq!(spin(&[1]), Some(stem(&first)), "one");
    assert_eq!(spin(&[1, 1]), Some(stem(&second)), "two, one a pass");
    assert_eq!(spin(&[1; 8]), Some(stem(&second)), "to the end");
    assert_eq!(spin(&[1, 1, -1]), Some(stem(&first)), "two on, one back");
    assert_eq!(spin(&[1, -1]), None, "on and back: where it was");
    assert_eq!(spin(&[-1; 5]), Some(stem(&first)), "from the end");
    assert_eq!(spin(&[2, -1, -1, 1]), Some(stem(&first)));
}

/// Files read and found unplayable aren't read again, more of them than
/// heads kept, until the card is listed again; another machine plays them.
#[test]
fn an_unplayable_file_is_read_once() {
    let table = wave_table(40, "SAW");
    let at = stem(&table).get();
    let files: Vec<_> = plain(20, |stem| stem > at)
        .into_iter()
        .chain([table.clone()])
        .collect();
    let mut rig = Rig::new(&files);
    rig.tape(|t| t.machine = TapeMachine::Wave);
    rig.turn(1);
    rig.turn(1);
    assert_eq!(card_row(&rig), Some(stem(&table)));
    rig.s.reads.clear();
    for _ in 0..3 {
        rig.turn(1);
        assert_eq!(card_row(&rig), Some(stem(&table)));
    }
    assert_eq!(rig.s.reads, [], "nothing past it plays: known");
    // Another machine plays them.
    rig.tape(|t| t.set_way(Way::One));
    rig.turn(1);
    assert!(
        card_row(&rig).is_some_and(|row| row != stem(&table)),
        "WALK"
    );
    rig.tape(|t| t.machine = TapeMachine::Wave);
    // Listed again, they are read again.
    feed(&mut rig.ui, Input::press(ButtonId::Plus));
    feed(&mut rig.ui, Input::press(ButtonId::Minus));
    rig.turn(1);
    rig.s.reads.clear();
    rig.turn(1);
    assert!(!rig.s.reads.is_empty(), "listed again");
}

/// A file whose head won't read is never the row SOURCE comes back to, and
/// the rows past it are still reached.
#[test]
fn an_unreadable_file_is_no_row_to_come_back_to() {
    let table = wave_table(40, "SAW");
    let at = stem(&table).get();
    let bad = plain(1, |stem| stem > at);
    let files = [table.clone(), bad[0].clone()];
    let mut rig = Rig::new(&files);
    rig.tape(|t| t.machine = TapeMachine::Wave);
    rig.turn(1);
    assert_eq!(card_row(&rig), Some(stem(&table)));
    for _ in 0..3 {
        rig.s.fail_reads = true;
        rig.turn(1);
        assert_eq!(rig.band(), READ_FAILED);
        rig.s.fail_reads = false;
        rig.turn(1);
        assert_eq!(card_row(&rig), Some(stem(&table)), "back on what plays");
    }
    // A table past it.
    let (files, [first, second]) = mixed();
    let mut rig = Rig::new(&files);
    rig.tape(|t| t.machine = TapeMachine::Wave);
    rig.turn(1);
    assert_eq!(card_row(&rig), Some(stem(&first)));
    rig.s.fail_reads = true;
    rig.turn(1);
    rig.s.fail_reads = false;
    rig.turn(1);
    assert_eq!(card_row(&rig), Some(stem(&second)), "past it");
}

/// `Takes::picky` is `plays` over every shape.
#[test]
fn picky_is_what_plays_refuses() {
    for way in Way::ALL {
        let (machine, direction, _) = way.parts();
        for tron in [Tron::Off, Tron::On] {
            let takes = Takes::of(machine, direction, tron);
            let refuses = (0..=u8::MAX)
                .filter_map(Shape::from_code)
                .any(|shape| !takes.plays(shape));
            assert_eq!(takes.picky(), refuses, "{takes:?}");
        }
    }
}

/// A chase past two pool tables, its card all plain: turned back while a
/// head is read, SOURCE counts from the pool row it met, which the Part
/// doesn't play yet.
#[test]
fn a_chase_turned_back_counts_from_the_pool_row_it_met() {
    let (first, second) = (wave_table(40, "SAW"), wave_table(41, "SQUARE"));
    for (back, want) in [(-2, &second), (-3, &first), (-9, &first), (-1, &second)] {
        let mut rig = Rig::new(&plain(3, |_| true));
        rig.pool(&[&first, &second]);
        rig.tape(|t| t.machine = TapeMachine::Wave);
        rig.turn(1);
        assert_eq!(rig.sound().source_ref(), Some(first.0.sref));
        // The second table, then two more: a head to read.
        feed(&mut rig.ui, Input::turn(EncoderId::A, 3));
        assert!(rig.ui.card_pending(), "reading");
        feed(&mut rig.ui, Input::turn(EncoderId::A, back));
        while rig.ui.card_pending() {
            rig.work();
        }
        assert_eq!(card_row(&rig), None, "{back}");
        assert_eq!(rig.sound().source_ref(), Some(want.0.sref), "{back}");
    }
}

/// A program change while a chase reads: the Sound it loads is never given
/// the pool source the chase met, whether the change waits for the card or
/// not.
#[cfg(feature = "midi-map")]
#[test]
fn a_program_change_mid_chase_keeps_its_sound() {
    use chimera_core::MidiChannel;
    use chimera_core::midi_in::{CtrlEvent, Port};
    use chimera_core::project::SlotId;
    use chimera_core::ui::midi_settings::MidiSettings;
    use chimera_midi::ctl::Ctl;
    use chimera_midi::value::{U7, U14};
    let (first, second) = (wave_table(40, "SAW"), wave_table(41, "SQUARE"));
    let mut rig = Rig::new(&plain(6, |_| true));
    rig.pool(&[&first, &second]);
    rig.ui.set_midi(MidiSettings::DEFAULT.with_program_in(true));
    // Slot 1: another TAPE Sound, with no source.
    let mut other = Sound::init(EngineType::Tape);
    other.name = SoundName::new("OTHER").unwrap();
    other.params.tape_mut().expect("a TAPE Sound").machine = TapeMachine::Wave;
    rig.ui
        .project_mut()
        .pool_store(SlotId::ALL[0], &other)
        .unwrap();
    rig.tape(|t| t.machine = TapeMachine::Wave);
    rig.turn(1);
    feed(&mut rig.ui, Input::turn(EncoderId::A, 4));
    rig.work();
    assert!(rig.ui.card_pending(), "reading");
    let channel: MidiChannel = rig.ui.project().part(P1).mix.channel;
    let change = CtrlEvent::Ctl(
        channel,
        Ctl::Program {
            bank: Some(U14::from_parts(U7::ZERO, U7::ZERO)),
            program: U7::ZERO,
        },
    );
    rig.ui.hear_ccs(
        [(Port::Din, change)].into_iter(),
        chimera_hal::Ms(1_000),
        true,
    );
    assert_eq!(rig.sound().name.as_str(), "OTHER", "loaded mid-chase");
    for _ in 0..40 {
        rig.work();
        rig.ui.hear_ccs(
            core::iter::empty::<(Port, CtrlEvent)>(),
            chimera_hal::Ms(2_000),
            true,
        );
    }
    assert!(!rig.ui.card_pending(), "the chase ended");
    assert_eq!(rig.sound().source_ref(), None, "its own: none");
}
