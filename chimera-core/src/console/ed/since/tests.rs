// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::clients::{Asker, Client};
use super::*;
#[cfg(feature = "orbit")]
use crate::dsp::rev::sync::FoldState;

/// An answer past the bound is one `ERR` line, nothing kept: the next
/// ask of the same number is still answered whole.
#[test]
fn too_large_is_a_refusal_and_keeps_nothing() {
    let ui = UiState::new();
    let mut s = EdSince::new();
    let mut r = [const { Refusals::new() }; CLIENTS];
    let mut out = alloc_free::Buf::new();
    s.answer_within(None, &ui, &mut r, &mut out, 100).unwrap();
    assert_eq!(out.as_str(), "ERR ed since too large\n");
    assert_eq!(
        s.clients.as_ref().unwrap().asking(Gen::new(1)),
        (Client::First, Asker::New)
    );
    assert!(s.part.seen.is_none());
    let mut out = alloc_free::Buf::new();
    s.answer_within(None, &ui, &mut r, &mut out, ANSWER_BYTES_MAX)
        .unwrap();
    assert!(
        out.as_str().starts_with("\npart 1 ALGO\n"),
        "{}",
        out.as_str()
    );
    assert!(out.as_str().ends_with("OK 1\n"));
}

/// With its clients made, as an answer makes them.
fn made() -> EdSince {
    let mut since = EdSince::new();
    since.clients = Some(Clients::new());
    since
}

/// What one answer's passes read, at the clock `clock` (injected: no
/// test moves the meter's global word, private #1053's flake class).
fn reading<'a>(
    ui: &'a UiState,
    own: &'a CellOwn,
    refused: &'a Refusals,
    clock: ClockSeen,
) -> Reading<'a> {
    Reading {
        ui,
        own,
        refused,
        clock,
        who: Client::First,
    }
}

/// One answer reads the delay's fold once: MIXER's commit writes what
/// its measure counted, and the note's text is at that fold, not the
/// meter's (private #1059).
/// SYNC's: without ORBIT there is none (private #367).
#[cfg(feature = "orbit")]
#[test]
fn the_answers_fold_is_the_one_its_passes_and_texts_read() {
    let ui = UiState::new();
    let mut s = EdSince::new();
    ask(&mut s, &ui, None, ANSWER_BYTES_MAX);
    let (own, refused) = (ui.cell_own(), Refusals::new());
    let was = s.mixer.clock.unwrap();
    // A fold the last answer didn't read: the delay's block again.
    let mut clock = was;
    clock.delay = FoldState(was.delay.0 ^ 1);
    let at = reading(&ui, &own, &refused, clock);
    let mut measured = ByteCount(0);
    s.section(Section::Mixer, false, at, Pass::Measure, &mut measured)
        .unwrap();
    let mut written = alloc_free::Buf::new();
    s.section(Section::Mixer, false, at, Pass::Commit, &mut written)
        .unwrap();
    assert_eq!(written.as_str().len(), measured.0);
    let note = written
        .as_str()
        .lines()
        .find(|l| l.starts_with("val DELAY.NOTE "))
        .expect("the delay's block again");
    use crate::block::Block as _;
    let mut want = crate::ui::fmt::FmtBuf::new();
    let v = ui
        .project()
        .perf()
        .fx
        .delay
        .get(crate::dsp::delay::DelayParams::NOTE);
    crate::ui::delay_sync::note_text_at(&mut want, v, clock.delay);
    let text = note.strip_suffix('"').unwrap();
    let head = text.strip_suffix(want.as_str()).expect(note);
    assert!(head.ends_with(" \""), "{note}");
}

/// The answer's lines and its `OK` word.
fn ask(s: &mut EdSince, ui: &UiState, held: Option<Gen>, max: usize) -> alloc_free::Buf {
    let mut out = alloc_free::Buf::new();
    s.answer_within(
        held,
        ui,
        &mut [const { Refusals::new() }; CLIENTS],
        &mut out,
        max,
    )
    .unwrap();
    out
}

fn last_line(b: &alloc_free::Buf) -> &str {
    b.as_str().trim_end().rsplit('\n').next().unwrap()
}

/// Past the bound, sections page: PART first, ROUTES and MIXER owed,
/// then those whole with PART's (empty) diff. Nothing is lost.
#[test]
fn a_whole_answer_past_the_bound_pages() {
    let ui = UiState::new();
    let mut s = EdSince::new();
    let mut whole = ByteCount(0);
    let mut all = EdSince::new();
    all.answer_within(
        None,
        &ui,
        &mut [const { Refusals::new() }; CLIENTS],
        &mut whole,
        ANSWER_BYTES_MAX,
    )
    .unwrap();
    let mut part = ByteCount(0);
    made()
        .section(
            Section::Part,
            true,
            reading(
                &ui,
                &ui.cell_own(),
                &Refusals::new(),
                ClockSeen::now(&ui, &ui.cell_own()),
            ),
            Pass::Measure,
            &mut part,
        )
        .unwrap();
    // Room for PART, not for both.
    let max = part.0 + 64;
    assert!(whole.0 > max);
    let a = ask(&mut s, &ui, None, max);
    assert!(a.as_str().starts_with("\npart 1 ALGO\n"), "{}", a.as_str());
    assert!(!a.as_str().contains("\nmixer\n"));
    assert_eq!(last_line(&a), "OK 1 more");
    let b = ask(&mut s, &ui, Gen::new(1), max);
    assert!(b.as_str().starts_with("\nroutes 1\n"), "{}", b.as_str());
    assert!(b.as_str().contains("\nmixer\n"), "{}", b.as_str());
    assert!(!b.as_str().contains("part 1"));
    // ORBIT doesn't fit beside them: a third page, with its code.
    let mut n = 2;
    if cfg!(feature = "orbit") {
        assert_eq!(last_line(&b), "OK 2 more");
        let c = ask(&mut s, &ui, Gen::new(2), max);
        assert!(c.as_str().starts_with("\norbit\n"), "{}", c.as_str());
        assert!(!c.as_str().contains("\nmixer\n"));
        assert_eq!(last_line(&c), "OK 3");
        n = 3;
    } else {
        assert_eq!(last_line(&b), "OK 2");
    }
    // Now all diff: nothing.
    let d = ask(&mut s, &ui, Gen::new(n), max);
    assert_eq!(last_line(&d), if n == 3 { "OK 4" } else { "OK 3" });
    assert!(d.as_str().starts_with("OK "));
}

/// A stale number mid-paging starts over: every section owed.
#[test]
fn a_stale_number_mid_paging_starts_over() {
    let ui = UiState::new();
    let mut s = EdSince::new();
    let mut part = ByteCount(0);
    made()
        .section(
            Section::Part,
            true,
            reading(
                &ui,
                &ui.cell_own(),
                &Refusals::new(),
                ClockSeen::now(&ui, &ui.cell_own()),
            ),
            Pass::Measure,
            &mut part,
        )
        .unwrap();
    let max = part.0 + 64;
    let a = ask(&mut s, &ui, None, max);
    assert_eq!(last_line(&a), "OK 1 more");
    // The page with MIXER never arrived: the editor asks with 1 again,
    // after a newer answer it never saw.
    let _lost = ask(&mut s, &ui, Gen::new(1), max);
    let again = ask(&mut s, &ui, Gen::new(1), max);
    assert!(
        again.as_str().starts_with("\npart 1 ALGO\n"),
        "{}",
        again.as_str()
    );
    assert_eq!(last_line(&again), "OK 3 more");
    let rest = ask(&mut s, &ui, Gen::new(3), max);
    assert!(rest.as_str().starts_with("\nroutes 1\n"));
    assert!(rest.as_str().contains("\nmixer\n"));
    if cfg!(feature = "orbit") {
        assert_eq!(last_line(&rest), "OK 4 more");
        let orbit = ask(&mut s, &ui, Gen::new(4), max);
        assert!(orbit.as_str().starts_with("\norbit\n"));
        assert_eq!(last_line(&orbit), "OK 5");
    } else {
        assert_eq!(last_line(&rest), "OK 4");
    }
}

mod alloc_free {
    /// A big fixed buffer: the lib's tests have no `String` here.
    pub struct Buf {
        b: [u8; 32768],
        n: usize,
    }

    impl Buf {
        pub fn new() -> Buf {
            Buf {
                b: [0; 32768],
                n: 0,
            }
        }

        pub fn as_str(&self) -> &str {
            core::str::from_utf8(&self.b[..self.n]).unwrap_or("")
        }
    }

    impl core::fmt::Write for Buf {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            let end = self.n + s.len();
            self.b
                .get_mut(self.n..end)
                .ok_or(core::fmt::Error)?
                .copy_from_slice(s.as_bytes());
            self.n = end;
            Ok(())
        }
    }
}
