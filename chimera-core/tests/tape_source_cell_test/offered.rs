// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! SOURCE offers only what the Part's machine can play (private #1082, ADR
//! 0350).

use super::*;
use chimera_core::dsp::tape_engine::wave::frame_len;

/// A wave table of 8 frames.
fn wave_table(seed: u8, name: &str) -> (SourceHead, Vec<u8>) {
    let (mut head, data) = source(seed, 8 * frame_len(512), name);
    (head.shape, head.count) = (Shape::Transwave, 8);
    head.sref.crc = source_crc(WholeShape::Transwave, 8, &data);
    (head, data)
}

fn stem(src: &(SourceHead, Vec<u8>)) -> chimera_core::storage::Stem {
    src.0.sref.stem()
}

/// SOURCE's card row, by its stem.
fn card_row(rig: &Rig) -> Option<chimera_core::storage::Stem> {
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
    for _ in 0..4 {
        rig.turn(1);
        assert!(
            [Some(table), None].contains(&card_row(&rig)),
            "{}",
            rig.band()
        );
    }
    // Every head is cached by now: straight onto it.
    rig.turn(-1);
    rig.turn(-1);
    assert!([Some(table), None].contains(&card_row(&rig)));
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
