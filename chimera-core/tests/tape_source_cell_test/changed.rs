// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The card's sources changed by the console under an open SOURCE page
//! (ADR 0406): the next card pass lists them again, unseen. SOURCE stays on
//! its row by its stem, or is back on what the Part plays.

use super::offered::{card_row, stem, wave_table};
use super::*;
use chimera_core::console::rm_source;
use chimera_core::storage::{Stem, source_changed};
use chimera_core::ui::source_cell::NOT_ON_CARD;

type File = (SourceHead, Vec<u8>);

/// Three plain files in the card's order.
fn three() -> [File; 3] {
    let mut files = [
        source(1, 6_000, "ONE"),
        source(2, 6_002, "TWO"),
        source(3, 6_004, "THREE"),
    ];
    files.sort_by_key(|file| stem(file).get());
    files
}

impl Rig {
    /// The console's `rm` of `file`, then the loop's card pass: never BUSY,
    /// so the host's next `ls` is answered.
    fn console_rm(&mut self, file: &File) {
        let mut said = String::new();
        rm_source(stem(file), &self.ui, &mut self.s.inner, &mut said).unwrap();
        assert_eq!(said, "OK\n", "deleted");
        self.changed();
    }

    /// `file` sent by the console's `put`, then the card pass.
    fn console_put(&mut self, file: &File) {
        self.card
            .run(&mut self.s.inner, |store, ready| {
                write_source(store, ready, &file.0, &file.1)
            })
            .unwrap()
            .result
            .unwrap();
        source_changed();
        self.changed();
    }

    fn changed(&mut self) {
        let was = self.ui.card_pending();
        self.work();
        assert!(was || !self.ui.card_pending(), "listed unseen");
    }

    /// Every card row SOURCE offers, from the first.
    fn offers(&mut self) -> Vec<Stem> {
        self.turn(-99);
        let mut met = Vec::new();
        loop {
            assert!(
                ![NOT_ON_CARD, READ_FAILED].contains(&self.band().as_str()),
                "a row with no file"
            );
            match card_row(self) {
                Some(row) if met.last() == Some(&row) => return met,
                Some(row) => met.push(row),
                None if !met.is_empty() => return met,
                None => {}
            }
            let was = card_row(self);
            self.turn(1);
            if card_row(self).is_none() && was.is_none() {
                return met;
            }
        }
    }
}

fn stems(files: &[&File]) -> Vec<Stem> {
    files.iter().map(|file| stem(file)).collect()
}

/// A file above the cursor, then one below: SOURCE is on the same file, its
/// words still, and MIX + PLUS loads that one.
#[test]
fn a_row_deleted_above_or_below_moves_nothing() {
    let [first, second, third] = three();
    for (gone, left) in [(&first, &third), (&third, &first)] {
        let mut rig = Rig::new(&three());
        rig.turn(2);
        assert_eq!(card_row(&rig), Some(stem(&second)));
        let band = rig.band();
        rig.console_rm(gone);
        assert_eq!((card_row(&rig), rig.band()), (Some(stem(&second)), band));
        let mut want = stems(&[&second, left]);
        want.sort_by_key(|row| row.get());
        assert_eq!(rig.offers(), want);
        let mut rig = Rig::new(&three());
        rig.turn(2);
        rig.console_rm(gone);
        rig.load();
        assert_eq!(rig.sound().source_ref(), Some(second.0.sref));
    }
}

/// The file under the cursor, first, middle and last: SOURCE is back on
/// what the Part plays, and MIX + PLUS loads no neighbour.
#[test]
fn the_row_under_the_cursor_gone_is_the_parts_own_source() {
    let arp = source(9, 6_000, "ARP");
    for at in 0..3 {
        let files = three();
        let mut rig = Rig::new(&files);
        rig.pool(&[&arp]);
        rig.turn(1);
        let own = rig.band();
        rig.turn(at as i8 + 1);
        assert_eq!(card_row(&rig), Some(stem(&files[at])));
        rig.console_rm(&files[at]);
        assert_eq!((card_row(&rig), rig.band()), (None, own), "row {at}");
        rig.load();
        assert_eq!(rig.sound().source_ref(), Some(arp.0.sref));
        assert!(
            !rig.offers().contains(&stem(&files[at])),
            "row {at} still offered"
        );
    }
}

#[test]
fn the_cards_last_source_gone_leaves_no_card_row() {
    let only = choir();
    let mut rig = Rig::new(std::slice::from_ref(&only));
    rig.turn(1);
    assert_eq!(card_row(&rig), Some(stem(&only)));
    rig.console_rm(&only);
    assert_eq!((card_row(&rig), rig.band().as_str()), (None, "NONE"));
    rig.turn(1);
    assert_eq!((card_row(&rig), rig.band().as_str()), (None, "NONE"));
}

/// A `put` with the page open: the new file is offered, and SOURCE is on
/// the row it was.
#[test]
fn a_source_put_is_offered_at_once() {
    let [first, second, third] = three();
    let mut rig = Rig::new(&[first.clone(), third.clone()]);
    rig.turn(2);
    assert_eq!(card_row(&rig), Some(stem(&third)));
    rig.console_put(&second);
    assert_eq!(card_row(&rig), Some(stem(&third)));
    assert_eq!(rig.offers(), stems(&[&first, &second, &third]));
}

/// `rm` while a turn reads its way over files that can't play, any of them
/// deleted at any step: it goes on to the table, or the file it was reading
/// is gone and SOURCE is back on the Part's. Never a word about the file,
/// and the next turn reaches the table.
#[test]
fn a_turn_still_reading_goes_on_over_the_new_list() {
    let table = wave_table(40, "SAW");
    let mut files: Vec<File> = (1..=40)
        .map(|seed| source(seed, 6_000, "PLAIN"))
        .filter(|file| stem(file).get() > stem(&table).get())
        .take(4)
        .collect();
    files.push(table.clone());
    for gone in &files[..4] {
        for passes in 1..=4 {
            let mut rig = Rig::new(&files);
            rig.tape(|tape| tape.machine = TapeMachine::Wave);
            feed(&mut rig.ui, Input::turn(EncoderId::A, -1));
            for _ in 0..passes {
                rig.work();
            }
            assert!(rig.ui.card_pending(), "still reading");
            rig.console_rm(gone);
            while rig.ui.card_pending() {
                rig.work();
            }
            let row = card_row(&rig);
            assert!(row.is_none_or(|row| row == stem(&table)), "on a plain file");
            assert!(row.is_some() || rig.band() == "NONE", "{}", rig.band());
            rig.turn(-1);
            assert_eq!(card_row(&rig), Some(stem(&table)), "{}", rig.band());
        }
    }
}

/// The card won't list: no retry each pass, no words; the next turn lists.
#[test]
fn a_failed_list_waits_for_the_next_turn() {
    let files = three();
    let mut rig = Rig::new(&files);
    rig.turn(2);
    let band = rig.band();
    let mut said = String::new();
    rm_source(stem(&files[0]), &rig.ui, &mut rig.s.inner, &mut said).unwrap();
    rig.s.fail_list = true;
    rig.work();
    rig.work();
    assert_eq!(rig.s.lists_failed, 1);
    assert_eq!((rig.band(), rig.ui.card_pending()), (band, false));
    rig.s.fail_list = false;
    assert_eq!(rig.offers(), stems(&[&files[1], &files[2]]));
}

/// Only the console's changes cost a read: an idle page lists once.
#[test]
fn an_unchanged_card_is_not_listed_again() {
    let mut rig = Rig::new(&three());
    rig.turn(1);
    rig.s.fail_list = true;
    for _ in 0..5 {
        rig.frame();
    }
    assert_eq!(rig.s.lists_failed, 0);
}

/// Input in the loop the `rm` was answered in, before the card pass: a turn
/// onto the deleted row doesn't stay there, one past it keeps its row, and
/// MIX + PLUS on it loads nothing.
#[test]
fn input_before_the_list_is_read_again_loads_no_neighbour() {
    let [first, second, third] = three();
    let arp = source(9, 6_000, "ARP");
    let rm_then = |gone: &File, input: Input| {
        let mut rig = Rig::new(&three());
        rig.pool(&[&arp]);
        rig.turn(1);
        rig.turn(2);
        assert_eq!(card_row(&rig), Some(stem(&second)));
        rm_source(stem(gone), &rig.ui, &mut rig.s.inner, &mut String::new()).unwrap();
        rig.feed(input);
        rig.work();
        while rig.ui.card_pending() {
            rig.work();
        }
        rig
    };
    let onto = rm_then(&third, Input::turn(EncoderId::A, 1));
    assert_eq!(card_row(&onto), None, "{}", onto.band());
    let off = rm_then(&second, Input::turn(EncoderId::A, 1));
    assert_eq!(card_row(&off), Some(stem(&third)));
    let back = rm_then(&second, Input::turn(EncoderId::A, -1));
    assert_eq!(card_row(&back), Some(stem(&first)));
    let load = rm_then(&second, Input::chord(ButtonId::Mix, ButtonId::Plus));
    assert_eq!(card_row(&load), None);
    for rig in [onto, off, back, load] {
        assert_eq!(rig.sound().source_ref(), Some(arp.0.sref));
        let pool = rig.ui.project().pool();
        for file in [&first, &second, &third] {
            assert!(pool.find_source(file.0.sref).is_none(), "nothing loaded");
        }
    }
}

/// `rm` refused (the pool holds it): no list, no move.
#[test]
fn a_refused_rm_moves_nothing() {
    let files = three();
    let arp = source(9, 6_000, "ARP");
    let mut rig = Rig::new(&files);
    rig.pool(&[&arp]);
    rig.turn(3);
    let was = (card_row(&rig), rig.band());
    let mut said = String::new();
    for gone in [&arp, &source(10, 6_000, "GONE")] {
        rm_source(stem(gone), &rig.ui, &mut rig.s.inner, &mut said).unwrap();
    }
    assert_eq!(
        said,
        "ERR rm: the open project uses it\nERR rm: not found\n"
    );
    rig.s.fail_list = true;
    rig.work();
    assert_eq!(rig.s.lists_failed, 0, "not listed");
    assert_eq!((card_row(&rig), rig.band()), was);
}

/// START, END, PITCH and FINE on the Part's own source and on the others
/// it played outlive the list read again.
#[test]
fn the_per_source_memory_stays() {
    let files = three();
    let (arp, bass) = (source(9, 6_000, "ARP"), source(10, 6_000, "BASS"));
    let mut rig = Rig::new(&files);
    rig.pool(&[&arp, &bass]);
    rig.turn(1);
    let played = rig.sound().source_ref();
    rig.tape(|tape| (tape.start, tape.end) = (0.25, 0.5));
    rig.turn(1);
    let own = rig.sound().source_ref();
    assert_ne!(own, played);
    rig.tape(|tape| tape.start = 0.125);
    rig.turn(1);
    let under = files.iter().find(|file| card_row(&rig) == Some(stem(file)));
    rig.console_rm(under.unwrap());
    assert_eq!(rig.sound().source_ref(), own);
    assert_eq!(rig.params().start, 0.125);
    rig.turn(-1);
    assert_eq!(rig.sound().source_ref(), played);
    assert_eq!((rig.params().start, rig.params().end), (0.25, 0.5));
}

/// A list that fails on a turn says so, and the next turn tries again: the
/// card never reads as an empty one.
#[test]
fn a_turn_after_a_failed_list_tries_again() {
    let files = three();
    let mut rig = Rig::new(&files);
    rig.s.fail_list = true;
    for tries in 1..=2 {
        rig.turn(1);
        assert_eq!(
            (rig.s.lists_failed, rig.band().as_str()),
            (tries, READ_FAILED)
        );
    }
    rig.s.fail_list = false;
    rig.turn(1);
    assert_eq!(card_row(&rig), Some(stem(&files[0])));
}

/// No list of the card, TAPES unreadable or no card at all: each turn tries
/// again, the pool's sources turn as ever, and the words come where the
/// card's rows would. Never a stored source lost to the card's fault.
#[test]
fn the_pools_rows_turn_without_the_card() {
    let files = three();
    let pool = [source(9, 6_000, "ARP"), source(10, 6_000, "BASS")];
    for ejected in [false, true] {
        let mut rig = Rig::new(&files);
        rig.pool(&[&pool[0], &pool[1]]);
        match ejected {
            true => rig.s.inner.eject(),
            false => rig.s.fail_list = true,
        }
        let mut met = Vec::new();
        for turn in [1, 1, 1, 1, -1, -1] {
            rig.turn(turn);
            met.push((rig.sound().source_ref(), rig.band() == READ_FAILED));
            assert_eq!(card_row(&rig), None, "ejected: {ejected}");
        }
        let [first, second] = [met[0].0, met[1].0];
        assert_ne!(first, second, "ejected: {ejected}");
        assert!(first.is_some() && second.is_some(), "ejected: {ejected}");
        let want = [
            (first, false),
            (second, false),
            (second, true),
            (second, true),
            (first, false),
            (first, true),
        ];
        assert_eq!(met, want, "ejected: {ejected}");
        match ejected {
            true => rig.s.inner.insert(),
            false => rig.s.fail_list = false,
        }
        rig.turn(2);
        assert_eq!(card_row(&rig), Some(stem(&files[0])), "read again");
    }
}

/// On a card row with the list gone, on is nowhere and back is the pool:
/// never round to the pool's first source.
#[test]
fn off_a_card_row_without_its_list_only_back_moves() {
    let files = three();
    let pool = [source(9, 6_000, "ARP"), source(10, 6_000, "BASS")];
    let mut rig = Rig::new(&files);
    rig.pool(&[&pool[0], &pool[1]]);
    rig.turn(1);
    rig.turn(1);
    let last = rig.sound().source_ref();
    rig.turn(-1);
    let own = rig.sound().source_ref();
    assert_ne!(own, last);
    rig.turn(2);
    let row = card_row(&rig);
    assert_eq!(row, Some(stem(&files[0])));
    rm_source(
        stem(&files[2]),
        &rig.ui,
        &mut rig.s.inner,
        &mut String::new(),
    )
    .unwrap();
    rig.s.fail_list = true;
    rig.work();
    rig.turn(1);
    assert_eq!(
        (rig.sound().source_ref(), rig.band().as_str()),
        (own, READ_FAILED)
    );
    rig.turn(-1);
    assert_eq!((card_row(&rig), rig.sound().source_ref()), (None, last));
}

/// The row a turn began on deleted while it reads the next: nothing that
/// way plays, so it would come back, and the row is gone.
#[test]
fn a_turn_never_comes_back_to_a_deleted_row() {
    let table = wave_table(40, "SAW");
    let plain = (1..=40)
        .map(|seed| source(seed, 6_000, "PLAIN"))
        .find(|file| stem(file).get() > stem(&table).get())
        .unwrap();
    let mut rig = Rig::new(&[table.clone(), plain]);
    rig.tape(|tape| tape.machine = TapeMachine::Wave);
    rig.turn(1);
    assert_eq!(card_row(&rig), Some(stem(&table)));
    feed(&mut rig.ui, Input::turn(EncoderId::A, 1));
    assert!(rig.ui.card_pending(), "reading the plain file");
    rig.console_rm(&table);
    while rig.ui.card_pending() {
        rig.work();
    }
    assert_eq!((card_row(&rig), rig.band().as_str()), (None, "NONE"));
}

/// An `rm` that fails with the file's name already off the card: the row
/// goes, whatever the answer.
#[test]
fn a_delete_that_breaks_off_is_listed_again() {
    let only = choir();
    let mut rig = Rig::new(std::slice::from_ref(&only));
    rig.turn(1);
    rig.s.delete_breaks = true;
    let mut said = String::new();
    rm_source(stem(&only), &rig.ui, &mut rig.s, &mut said).unwrap();
    assert!(said.starts_with("ERR rm: "), "{said}");
    rig.work();
    assert_eq!((card_row(&rig), rig.band().as_str()), (None, "NONE"));
}
