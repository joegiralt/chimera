// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

// Card read faults: the UI pass re-inits and mounts.

/// `b` loaded streamed on Part 1 at WALK ONE.
fn streamed_rig(b: &(SourceHead, Vec<u8>)) -> Rig {
    let mut rig = Rig::new(std::slice::from_ref(b));
    rig.tape(|t| t.set_way(Way::One));
    rig.turn(1);
    rig.load();
    assert!(rig.ui.project().pool().streamed(b.0.sref));
    rig
}

/// While the card is faulted, a streamed source's band reads CARD READ
/// FAILED: a re-init that fails leaves it so, tried again a second later,
/// then every five (m4, private #761); one the bus was too busy for is tried
/// again at once; one that mounts clears it.
#[test]
fn focus_band_reads_card_read_failed() {
    let b = bed(3);
    let mut rig = streamed_rig(&b);
    let fine = rig.band();
    assert_ne!(fine, READ_FAILED);

    (rig.s.fault, rig.s.recovery) = (CardFault::Read, Err(StoreError::Io));
    rig.work();
    assert_eq!(rig.band(), READ_FAILED);
    rig.work();
    assert_eq!(rig.s.recovers, 1, "a failed re-init waits");
    assert_eq!(rig.band(), READ_FAILED);

    // A card op's mount that finds the card: re-inited at once, not
    // after the backoff, and the band clears.
    rig.s.recovery = Ok(());
    let op = rig.card.run(&mut rig.s, |_, _| Ok::<(), StoreError>(()));
    assert!(op.is_ok());
    rig.work();
    assert_eq!(rig.s.recovers, 2, "tried at once");
    assert_eq!(rig.band(), fine);

    (rig.s.fault, rig.s.recovery) = (CardFault::Read, Err(StoreError::Busy));
    rig.work();
    assert_eq!(rig.band(), READ_FAILED);
    rig.s.recovery = Ok(());
    rig.work();
    assert_eq!(rig.s.recovers, 4, "busy: tried again");
    assert_eq!(rig.s.fault, CardFault::Clear);
    assert_eq!(rig.band(), fine);
}

/// A RAM source plays through a fault: its band is its own.
#[test]
fn a_held_source_reads_through_a_fault() {
    let mut rig = Rig::new(&[choir()]);
    rig.turn(1);
    rig.load();
    let fine = rig.band();
    (rig.s.fault, rig.s.recovery) = (CardFault::Read, Err(StoreError::Io));
    rig.work();
    assert_eq!(rig.band(), fine);
}

/// The re-init mounts another card: the stream registry empties and the
/// streamed source reads SOURCE MISSING.
#[test]
fn volume_change_clears_registry() {
    let b = bed(4);
    let mut rig = streamed_rig(&b);
    let id = rig.ui.project().pool().find_source(b.0.sref).unwrap();
    assert!(rig.registry().get(id).is_some());
    rig.s.fault = CardFault::Read;
    rig.s.inner.swap(2);
    rig.work();
    assert_eq!(rig.s.fault, CardFault::Clear, "mounted");
    assert!(rig.registry().get(id).is_none(), "its row gone");
    assert_eq!(rig.band(), SOURCE_MISSING);
}

/// private #610: another card's rows are gone before the fault clears, so the
/// card IRQ's first read after it never finds one.
#[test]
fn another_cards_rows_go_before_the_fault_clears() {
    let b = bed(4);
    let mut rig = streamed_rig(&b);
    let id = rig.ui.project().pool().find_source(b.0.sref).unwrap();
    rig.s.watch = Some((rig.registry(), id));
    rig.s.fault = CardFault::Read;
    rig.s.inner.swap(2);
    rig.work();
    assert_eq!(rig.s.fault, CardFault::Clear, "mounted");
    assert_eq!(
        rig.s.live_at_clear,
        Some(false),
        "cleared with its row live"
    );
    assert_eq!(rig.band(), SOURCE_MISSING);
}

/// private #610: NO CARD while faulted forgets no volume: the same card back
/// keeps its rows and plays on.
#[test]
fn no_card_then_the_same_card_keeps_its_rows() {
    let b = bed(5);
    let mut rig = streamed_rig(&b);
    let id = rig.ui.project().pool().find_source(b.0.sref).unwrap();
    let fine = rig.band();
    (rig.s.fault, rig.s.recovery) = (CardFault::Read, Err(StoreError::NoCard));
    rig.work();
    rig.s.recovery = Ok(());
    for _ in 0..200 {
        rig.work();
    }
    assert_eq!(rig.s.fault, CardFault::Clear, "mounted");
    assert!(rig.registry().get(id).is_some(), "its row kept");
    assert_eq!(rig.band(), fine);
}

/// private #610: a card op's mount that finds another card while the streams are
/// faulted: the streams go with the old card, and only then does the
/// fault clear.
#[test]
fn an_ops_mount_on_another_card_loses_the_streams() {
    let b = bed(4);
    let mut rig = streamed_rig(&b);
    let id = rig.ui.project().pool().find_source(b.0.sref).unwrap();
    rig.s.watch = Some((rig.registry(), id));
    (rig.s.fault, rig.s.recovery) = (CardFault::Read, Err(StoreError::Io));
    rig.work();
    rig.s.inner.swap(2);
    rig.s.recovery = Ok(());
    let op = rig.card.run(&mut rig.s, |_, _| Ok::<(), StoreError>(()));
    assert!(matches!(op.map(|o| o.event), Ok(CardEvent::Swapped { .. })));
    rig.work();
    assert_eq!(rig.s.fault, CardFault::Clear, "mounted");
    assert_eq!(
        rig.s.live_at_clear,
        Some(false),
        "cleared with its row live"
    );
    assert!(rig.registry().get(id).is_none(), "its row gone");
    assert_eq!(rig.band(), SOURCE_MISSING);
}

/// private #599: a streamed source two Parts play keeps the first Part's RAM
/// heads; touching SOURCE on the other says whose they are, in full words
/// inside the band; on the first, nothing.
#[test]
fn a_shared_stream_names_whose_heads_it_keeps() {
    use chimera_core::ui::hint;
    use chimera_core::ui::nav::Location;
    use chimera_core::ui::notes::{HEADS_HINTS, heads_of};
    use chimera_core::ui::theme;
    let b = bed(6);
    let mut rig = streamed_rig(&b);
    let p2 = PartId::ALL[1];
    rig.ui.load_for_test(chimera_core::project::PartSource {
        part: p2,
        from: chimera_core::project::PartFrom::Init(EngineType::Tape),
    });
    {
        let s = rig.ui.project_mut().edit_part(p2).sound;
        s.params.tape_mut().expect("a TAPE Sound").set_way(Way::One);
        s.source = Some(b.0.sref.into());
    }
    assert_eq!(heads_of(rig.ui.project(), P1), None, "Part 1's own");
    assert_eq!(heads_of(rig.ui.project(), p2), Some(P1));
    // SOURCE touched: its band's hint.
    let touch_source = |rig: &mut Rig, part| {
        let chain = chimera_core::ui::nav::chain_def_for(EngineType::Tape);
        for node in 0..chain.blocks.len() {
            let mut sub = 0;
            while let Some(at) = chain.page(node, sub) {
                sub += 1;
                rig.ui.go_for_test(Location::pages(part, at));
                for k in 0..6 {
                    rig.ui.focus_for_test(k);
                    if rig.ui.focus_label_for_test().as_str() == "SOURCE" {
                        return rig.ui.focus_hint_for_test();
                    }
                }
            }
        }
        panic!("no SOURCE cell");
    };
    assert_eq!(touch_source(&mut rig, p2), HEADS_HINTS[0]);
    assert_eq!(touch_source(&mut rig, P1), hint::NONE);
    for h in HEADS_HINTS {
        assert!(hint::width(h) <= theme::CONTENT_W, "{:?}", h);
    }
}

/// chimera#114: on the Part whose stream's heads are another's, SOURCE on
/// an unloaded card row draws that row's MIX + PLUS hint alone, never the
/// heads' hint under it: the band's hint line has one writer.
#[test]
fn a_card_row_owns_the_hint_line_over_the_heads_hint() {
    use chimera_core::ui::nav::Location;
    use chimera_core::ui::notes::heads_of;
    let streamed = bed(6);
    let small = source(9, 2_000, "SMALL");
    let mut rig = Rig::new(&[streamed.clone(), small.clone()]);
    rig.tape(|tape| tape.set_way(Way::One));
    rig.turn(1);
    while !matches!(rig.ui.source_state(), SourceState::Card { stem, .. } if stem == streamed.0.sref.stem())
    {
        rig.turn(1);
    }
    rig.load();
    assert!(rig.ui.project().pool().streamed(streamed.0.sref));
    let p2 = PartId::ALL[1];
    rig.ui.load_for_test(chimera_core::project::PartSource {
        part: p2,
        from: chimera_core::project::PartFrom::Init(EngineType::Tape),
    });
    {
        let sound = rig.ui.project_mut().edit_part(p2).sound;
        sound
            .params
            .tape_mut()
            .expect("a TAPE Sound")
            .set_way(Way::One);
        sound.source = Some(streamed.0.sref.into());
    }
    assert_eq!(heads_of(rig.ui.project(), p2), Some(P1));
    // SOURCE on `part`, turned onto SMALL's unloaded card row: the band.
    let on_small = |rig: &mut Rig, part| {
        let chain = chimera_core::ui::nav::chain_def_for(EngineType::Tape);
        let (at, cell) = (0..chain.blocks.len())
            .flat_map(|node| (0..).map_while(move |sub| chain.page(node, sub)))
            .find_map(|at| {
                rig.ui.go_for_test(Location::pages(part, at));
                (0..6)
                    .find(|&cell| {
                        rig.ui.focus_for_test(cell);
                        rig.ui.focus_label_for_test().as_str() == "SOURCE"
                    })
                    .map(|cell| (at, cell))
            })
            .expect("a SOURCE cell");
        rig.ui.go_for_test(Location::pages(part, at));
        rig.ui.focus_for_test(cell);
        let enc = chimera_hal::ALL_ENCODERS[cell];
        for _ in 0..8 {
            if matches!(rig.ui.source_state(), SourceState::Card { stem, .. } if stem == small.0.sref.stem())
            {
                break;
            }
            rig.feed(Input::turn(enc, 1));
        }
        assert!(
            matches!(rig.ui.source_state(), SourceState::Card { stem, .. } if stem == small.0.sref.stem()),
            "on SMALL's row: {:?}",
            rig.ui.source_state()
        );
        screen::render_ui(&rig.ui)
    };
    let own = on_small(&mut rig, P1);
    let shared = on_small(&mut rig, p2);
    let y = chimera_core::ui::hint::FOCUS_Y;
    for row in y - 10..=y + 2 {
        for x in 0..240 {
            assert_eq!(
                shared.at(x, row),
                own.at(x, row),
                "hint line at ({x}, {row}): only the card row's words"
            );
        }
    }
}

/// private #1083: with nothing faulted, a card op's mount that finds another card
/// stops the card IRQ at once (`Moved`), before any pass's `recover`; the
/// next one drops the old card's rows, then clears it.
#[test]
fn a_swap_with_no_fault_stops_the_card_until_its_rows_go() {
    let b = bed(4);
    let mut rig = streamed_rig(&b);
    let id = rig.ui.project().pool().find_source(b.0.sref).unwrap();
    rig.s.watch = Some((rig.registry(), id));
    assert_eq!(rig.s.fault, CardFault::Clear);
    rig.s.inner.swap(2);
    let op = rig.card.run(&mut rig.s, |_, _| Ok::<(), StoreError>(()));
    assert!(matches!(op.map(|o| o.event), Ok(CardEvent::Swapped { .. })));
    assert_eq!(rig.s.fault, CardFault::Moved, "no read before recover");
    rig.work();
    assert_eq!(rig.s.fault, CardFault::Clear);
    assert_eq!(
        rig.s.live_at_clear,
        Some(false),
        "cleared with its row live"
    );
    assert!(rig.registry().get(id).is_none());
    assert_eq!(rig.band(), SOURCE_MISSING);
}

/// C1 (private #1086's review): a mount that bypasses the UI's `Card` (the
/// console's `ls`, a sweep, the bank-2 install) finds another card: the
/// next pass follows the volume the store mounts, not the one `Card`
/// last saw, and the old card's rows go before the fault clears.
#[test]
fn a_raw_mount_on_another_card_loses_the_streams() {
    let b = bed(4);
    let mut rig = streamed_rig(&b);
    let id = rig.ui.project().pool().find_source(b.0.sref).unwrap();
    rig.s.watch = Some((rig.registry(), id));
    rig.s.inner.swap(2);
    rig.s.mount().unwrap();
    assert_eq!(rig.s.fault, CardFault::Moved);
    rig.work();
    assert_eq!(rig.s.fault, CardFault::Clear);
    assert_eq!(
        rig.s.live_at_clear,
        Some(false),
        "cleared with its row live"
    );
    assert!(rig.registry().get(id).is_none());
}

/// C1 (private #1086's review): a card pulled mid-read faults `Read`; a raw mount
/// of another card since doesn't turn it into `Moved`: the re-init still
/// runs, and the rows still go.
#[test]
fn a_read_fault_survives_a_raw_mount() {
    let b = bed(5);
    let mut rig = streamed_rig(&b);
    let id = rig.ui.project().pool().find_source(b.0.sref).unwrap();
    rig.s.fault = CardFault::Read;
    rig.s.inner.swap(2);
    rig.s.mount().unwrap();
    assert_eq!(rig.s.fault, CardFault::Read, "still owed its re-init");
    let n = rig.s.recovers;
    rig.work();
    assert_eq!(rig.s.recovers, n + 1, "re-inited");
    assert_eq!(rig.s.fault, CardFault::Clear);
    assert!(rig.registry().get(id).is_none());
}

/// private #1083: the stream rows follow their own card: the same volume again
/// keeps them; another loses them, once.
#[test]
fn stream_rows_follow_their_card() {
    let b = bed(5);
    let mut rig = streamed_rig(&b);
    let id = rig.ui.project().pool().find_source(b.0.sref).unwrap();
    let vol = rig.s.inner.mount().unwrap();
    assert!(!rig.ui.project_mut().follow_card(vol), "its own card");
    assert!(rig.registry().get(id).is_some());
    let other = VolumeId {
        serial: vol.serial ^ 1,
        ..vol
    };
    assert!(rig.ui.project_mut().follow_card(other), "another card");
    assert!(rig.registry().get(id).is_none());
    assert!(
        !rig.ui.project_mut().follow_card(vol),
        "nothing left to lose"
    );
}

/// M5 (private #1087's review): the library's stream hand-off never replaces a
/// SOURCE job already queued: SOURCE's own listing still runs and lands
/// its Part on the card row.
#[test]
fn a_library_hand_off_keeps_a_queued_source_job() {
    use chimera_core::project::Project;
    use chimera_core::ui::source_cell::SourceCell;
    let b = bed(7);
    let mut rig = Rig::new(std::slice::from_ref(&b));
    let (mut p, _) = Project::boxed();
    let p2 = PartId::ALL[1];
    let mut cell = SourceCell::NEW;
    cell.turn(&mut p, p2, 1);
    assert!(cell.busy(), "SOURCE's listing queued");
    cell.stream_from_card(P1, b.0.sref.stem(), 1);
    cell.work(&mut rig.card, &mut rig.s, &mut p);
    let st = cell.state(p2, SourceState::None, &p);
    assert!(
        matches!(st, SourceState::Card { .. }),
        "the listing ran: {st:?}"
    );
}

/// The same card mounts again: its rows stay.
#[test]
fn same_card_keeps_its_rows() {
    let b = bed(5);
    let mut rig = streamed_rig(&b);
    let id = rig.ui.project().pool().find_source(b.0.sref).unwrap();
    let fine = rig.band();
    rig.s.fault = CardFault::Read;
    rig.work();
    assert!(rig.registry().get(id).is_some());
    assert_eq!(rig.band(), fine);
}

/// private #609: a file the card condemned whole reads `BAD FILE · DROPS OUT` on
/// the focus band and `BAD FILE` in its cell, each inside its width.
#[test]
fn a_condemned_file_says_so() {
    use chimera_core::ui::draw::text_width;
    use chimera_core::ui::source_cell::FILE_DAMAGED;
    use chimera_core::ui::theme::{CELL_COL_W, CONTENT_W, FONT_VALUE, LABEL_TRACKING};
    let b = bed(30);
    let rig = streamed_rig(&b);
    let id = rig.ui.project().pool().find_source(b.0.sref).unwrap();
    assert_ne!(rig.band(), FILE_DAMAGED);
    rig.registry().hold(id).unwrap().mark_damaged();
    assert_eq!(rig.band(), FILE_DAMAGED);
    let mut cell = chimera_core::ui::fmt::FmtBuf::new();
    rig.ui.source_state().cell(&mut cell);
    assert_eq!(cell.as_str(), "BAD FILE");
    let band = text_width(&FONT_VALUE, FILE_DAMAGED, LABEL_TRACKING);
    assert!(band <= CONTENT_W, "band {band}px over {CONTENT_W}");
    let w = text_width(&FONT_VALUE, cell.as_str(), 0);
    assert!(w <= CELL_COL_W, "cell {w}px over {CELL_COL_W}");
}

/// private #643: a fragmented file's words fit the band and its cell, and promise
/// no copy: `put` won't replace a sealed file (ADR 0106).
#[test]
fn fragmented_words_fit_and_promise_no_copy() {
    use chimera_core::ui::draw::text_width;
    use chimera_core::ui::theme::{CELL_COL_W, CONTENT_W, FONT_VALUE, LABEL_TRACKING};
    let band = text_width(&FONT_VALUE, FRAGMENTED, LABEL_TRACKING);
    assert!(band <= CONTENT_W, "band {band}px over {CONTENT_W}");
    assert!(!FRAGMENTED.contains("COPY"), "{FRAGMENTED}");
    let mut cell = chimera_core::ui::fmt::FmtBuf::new();
    chimera_core::ui::view::SourceState::Absent(chimera_core::project::Absence::Fragmented)
        .cell(&mut cell);
    assert_eq!(cell.as_str(), "FRAG");
    let w = text_width(&FONT_VALUE, cell.as_str(), 0);
    assert!(w <= CELL_COL_W, "cell {w}px over {CELL_COL_W}");
}

/// private #598: with every stream row taken, a held source's heads can't go in
/// beside it, so the re-stage waits (no card reads meanwhile); a row
/// freed, they go in beside it.
#[test]
fn reheading_waits_when_nothing_is_free_beside() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, OnceLock};
    use std::time::{Duration, Instant};
    fn now_ms() -> u32 {
        static T0: OnceLock<Instant> = OnceLock::new();
        T0.get_or_init(Instant::now).elapsed().as_millis() as u32
    }
    let b = bed(31);
    let mut rig = Rig::new(std::slice::from_ref(&b));
    rig.tape(|t| t.set_way(Way::One));
    rig.turn(1);
    rig.load();
    let before = heads_for(b.0.sref, &rig.params()).unwrap();
    let id = rig.ui.project().pool().find_source(b.0.sref).unwrap();
    // The other seven rows taken.
    let reg = rig.registry();
    let f = *reg.get(id).unwrap();
    for n in 24..31 {
        reg.insert(SourceId::new(n).unwrap(), f).unwrap();
    }
    rig.ui.project_mut().set_gate_clock(now_ms);
    let mut tok = rig.ui.project().pool().table().reader().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let audio = std::thread::spawn({
        let stop = stop.clone();
        move || {
            while !stop.load(Ordering::Relaxed) {
                let _ = tok.begin_block();
                tok.store_sounding(id.bit());
                std::thread::sleep(Duration::from_micros(500));
            }
        }
    });
    let table = rig.ui.project().pool().table();
    while table.sounding() != id.bit() {
        std::thread::yield_now();
    }
    rig.tape(|t| t.start = 0.5);
    let reads = rig.s.reads.len();
    for _ in 0..40 {
        rig.frame();
    }
    assert_heads(&rig, &b, before.as_slice());
    assert_eq!(rig.s.reads.len(), reads, "no card reads while it waits");
    // SAFETY: no voice or card read has these test rows.
    assert!(unsafe { reg.clear(SourceId::new(30).unwrap()) });
    let after = heads_for(b.0.sref, &rig.params()).unwrap();
    for _ in 0..200 {
        let t = head_table(rig.ui.project().pool().held(b.0.sref).unwrap()).unwrap();
        if t.iter().eq(after.as_slice().iter().copied()) {
            break;
        }
        rig.frame();
    }
    stop.store(true, Ordering::Relaxed);
    audio.join().unwrap();
    assert_heads(&rig, &b, after.as_slice());
    assert_ne!(rig.ui.project().pool().find_source(b.0.sref), Some(id));
}

/// m3 (private #761): a re-init that mounts another card while a streamed load
/// reads its heads takes the registry's rows with it; the load, which
/// found its file's blocks on the old card, publishes nothing.
#[test]
fn a_card_change_mid_load_publishes_nothing() {
    let b = bed(5);
    let mut rig = Rig::new(std::slice::from_ref(&b));
    rig.tape(|t| t.set_way(Way::One));
    rig.turn(1);
    rig.mix_plus();
    rig.work();
    assert!(rig.loading(), "the heads still to read");
    // Another card, holding the same file, re-inited under a read fault.
    rig.s.inner.swap(2);
    let mut card = Card::new();
    card.run(&mut rig.s.inner, |s, r| write_source(s, r, &b.0, &b.1))
        .unwrap()
        .result
        .unwrap();
    rig.s.fault = CardFault::Read;
    while rig.ui.card_pending() {
        rig.work();
    }
    let pool = rig.ui.project().pool();
    assert_eq!(pool.find_source(b.0.sref), None, "nothing published");
    assert!(
        SourceId::ALL
            .iter()
            .all(|&s| rig.registry().get(s).is_none())
    );
}

/// m4 (private #761): a re-init that fails is tried again on its own, a second
/// later, then every five seconds, and the one that mounts clears the
/// fault: the streams come back with no card op from the user.
#[test]
fn a_failed_re_init_is_tried_again_on_a_backoff() {
    let b = bed(3);
    let mut rig = streamed_rig(&b);
    let fine = rig.band();
    (rig.s.fault, rig.s.recovery) = (CardFault::Read, Err(StoreError::Io));
    rig.work();
    assert_eq!(rig.s.recovers, 1);
    // 50 ms passes: a second is 20 of them.
    for _ in 0..19 {
        rig.work();
    }
    assert_eq!(rig.s.recovers, 1, "waiting its second");
    rig.work();
    assert_eq!(rig.s.recovers, 2, "tried again after a second");
    for _ in 0..99 {
        rig.work();
    }
    assert_eq!(rig.s.recovers, 2, "then five seconds");
    rig.s.recovery = Ok(());
    rig.work();
    assert_eq!(rig.s.recovers, 3);
    assert_eq!(rig.s.fault, CardFault::Clear);
    assert_eq!(rig.band(), fine);
}

/// m8 (private #761): a note that starts while a re-stage reads its heads, with
/// every stream row taken, leaves the heads where they were for now, not
/// stuck for good: a row freed, they go in beside it with no turn.
#[test]
fn a_rehead_that_meets_a_new_note_tries_again() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, OnceLock};
    use std::time::{Duration, Instant};
    fn now_ms() -> u32 {
        static T0: OnceLock<Instant> = OnceLock::new();
        T0.get_or_init(Instant::now).elapsed().as_millis() as u32
    }
    let b = bed(32);
    let mut rig = Rig::new(std::slice::from_ref(&b));
    rig.tape(|t| t.set_way(Way::One));
    rig.turn(1);
    rig.load();
    let before = heads_for(b.0.sref, &rig.params()).unwrap();
    let id = rig.ui.project().pool().find_source(b.0.sref).unwrap();
    let reg = rig.registry();
    let f = *reg.get(id).unwrap();
    for n in 24..31 {
        reg.insert(SourceId::new(n).unwrap(), f).unwrap();
    }
    rig.ui.project_mut().set_gate_clock(now_ms);
    rig.tape(|t| t.start = 0.5);
    // No note yet: the re-stage starts and reads its heads' first share.
    let reads = rig.s.reads.len();
    while rig.s.reads.len() == reads {
        rig.frame();
    }
    let mut tok = rig.ui.project().pool().table().reader().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let audio = std::thread::spawn({
        let stop = stop.clone();
        move || {
            while !stop.load(Ordering::Relaxed) {
                let _ = tok.begin_block();
                tok.store_sounding(id.bit());
                std::thread::sleep(Duration::from_micros(500));
            }
        }
    });
    let table = rig.ui.project().pool().table();
    while table.sounding() != id.bit() {
        std::thread::yield_now();
    }
    for _ in 0..20 {
        rig.frame();
    }
    assert_heads(&rig, &b, before.as_slice());
    // SAFETY: no voice or card read has these test rows.
    assert!(unsafe { reg.clear(SourceId::new(30).unwrap()) });
    let after = heads_for(b.0.sref, &rig.params()).unwrap();
    for _ in 0..200 {
        let t = head_table(rig.ui.project().pool().held(b.0.sref).unwrap()).unwrap();
        if t.iter().eq(after.as_slice().iter().copied()) {
            break;
        }
        rig.frame();
    }
    stop.store(true, Ordering::Relaxed);
    audio.join().unwrap();
    assert_heads(&rig, &b, after.as_slice());
}

/// m10 (private #761): the SOURCE cell streams an unsealed file (copied onto the
/// card by hand) once it checks out whole, and seals it.
#[test]
fn an_unsealed_file_streams_from_the_cell_once_checked() {
    let b = bed(33);
    let mut rig = Rig::new(std::slice::from_ref(&b));
    rig.s.inner.unseal(source_file(b.0.sref));
    rig.tape(|t| t.set_way(Way::One));
    rig.turn(1);
    rig.load();
    let pool = rig.ui.project().pool();
    let id = pool.find_source(b.0.sref).expect("published");
    assert!(rig.registry().get(id).is_some(), "streamed");
    let f = source_file(b.0.sref);
    let vol = rig.s.inner.mount().unwrap();
    let seal = rig.s.inner.runs(vol, f).unwrap().seal;
    assert_eq!(seal, chimera_hal::store::Seal::Sealed);
}

/// ADR 0210: the SOURCE cell refuses an unsealed file whose samples don't
/// hash to its name, publishes nothing, and leaves it unsealed.
#[test]
fn an_unsealed_damaged_file_doesnt_stream_from_the_cell() {
    let b = bed(34);
    let mut rig = Rig::new(std::slice::from_ref(&b));
    let f = source_file(b.0.sref);
    struct Sink(Vec<u8>);
    impl chimera_hal::store::ReadSink for Sink {
        fn begin(&mut self, _: u32) -> std::ops::ControlFlow<()> {
            std::ops::ControlFlow::Continue(())
        }
        fn chunk(&mut self, b: &[u8]) -> std::ops::ControlFlow<()> {
            self.0.extend_from_slice(b);
            std::ops::ControlFlow::Continue(())
        }
    }
    let vol = rig.s.inner.mount().unwrap();
    let mut sink = Sink(Vec::new());
    rig.s.inner.read(vol, f, &mut sink).unwrap();
    let mut file = sink.0;
    let n = file.len();
    file[n - 64] ^= 0x01;
    rig.s.inner.plant(f, &file);
    rig.s.inner.unseal(f);
    rig.tape(|t| t.set_way(Way::One));
    rig.turn(1);
    rig.load();
    let pool = rig.ui.project().pool();
    assert_eq!(pool.find_source(b.0.sref), None, "nothing published");
    assert!(
        SourceId::ALL
            .iter()
            .all(|&s| rig.registry().get(s).is_none())
    );
    let vol = rig.s.inner.mount().unwrap();
    assert_eq!(
        rig.s.inner.runs(vol, f).unwrap().seal,
        chimera_hal::store::Seal::Open
    );
    assert_eq!(rig.band(), chimera_core::ui::source_cell::UNSEALED);
}

/// A Part change, by key or `ed part`, retires Part 1's READ FAILED: it is
/// never Part 2's.
#[test]
fn a_part_change_clears_the_source_note() {
    for by_key in [true, false] {
        let old = source(40, 3_000, "OLD");
        let mut rig = Rig::new(&[choir()]);
        rig.pool(&[&old]);
        rig.ui.project_mut().edit_part(P1).sound.source = Some(TapeSource::from(old.0.sref));
        rig.turn(1);
        rig.mix_plus();
        rig.s.fail_reads = true;
        rig.work();
        assert_eq!(rig.band(), READ_FAILED, "by key {by_key}");
        if by_key {
            feed(&mut rig.ui, Input::press(ButtonId::B2));
        } else {
            let mut q = chimera_core::console::EdState::new();
            q.follow(PartId::ALL[1]);
            chimera_core::bank2::DOOR_CELL.open_host_if_linked();
            chimera_core::bank2::ed_apply(&mut q, &mut rig.ui);
        }
        assert_eq!(rig.ui.active_part, PartId::ALL[1], "by key {by_key}");
        assert_ne!(rig.band(), READ_FAILED, "by key {by_key}");
    }
}
