// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! `ed since` with two console clients at once (ADR 0354): each is answered
//! what changed since its own last answer, and what each then holds is what
//! a whole answer says.
mod common;
mod screen;
use std::collections::BTreeMap;

use common::console_fake::{Fake, ask};

use chimera_core::console::EdState;

/// What a client holds: each line by what it names, under its section's
/// header.
#[derive(Default)]
struct Client {
    number: u32,
    held: BTreeMap<String, (String, String)>,
}

const HEADERS: [&str; 6] = ["part", "routes", "map", "mixer", "orbit", "settings"];

/// A line's name: the words before what it says.
fn name(line: &str) -> Option<String> {
    let words: Vec<&str> = line.split(' ').collect();
    let take = match words[0] {
        "val" | "panel" | "route" | "row" | "slot" | "chord" | "pool" | "sound" | "engine" => 2,
        "step" => 3,
        "song" | "scale" | "project" | "learn" | "source" | "projects" => 1,
        _ => return None,
    };
    Some(words[..take].join(" "))
}

impl Client {
    /// The answer to this client's `ed since`, kept.
    fn ask(&mut self, fake: &mut Fake) -> String {
        chimera_core::bank2::DOOR_CELL.open_host_if_linked();
        let got = ask(fake, &format!("ed since {}\n", self.number));
        let mut section = String::new();
        for line in got.lines() {
            let word = line.split(' ').next().unwrap();
            if HEADERS.contains(&word) {
                section = word.to_string();
                self.held.retain(|_, (at, _)| *at != section);
                continue;
            }
            if let Some(number) = line.strip_prefix("OK ") {
                self.number = number.split(' ').next().unwrap().parse().unwrap();
            } else if let Some(cell) = line.strip_prefix("unroute ") {
                self.held.remove(&format!("route {cell}"));
            } else if let Some(name) = name(line) {
                let at = match self.held.get(&name) {
                    Some((at, _)) => at.clone(),
                    None => section.clone(),
                };
                self.held.insert(name, (at, line.to_string()));
            }
        }
        assert!(got.lines().last().unwrap().starts_with("OK "), "{got}");
        got
    }

    /// Asked until nothing is owed.
    fn catch_up(&mut self, fake: &mut Fake) -> String {
        let mut all = String::new();
        loop {
            let got = self.ask(fake);
            all.push_str(&got);
            if !got.trim_end().ends_with("more") {
                return all;
            }
        }
    }

    /// All but the project's and Sounds' marks, which an answer may hash up
    /// to eight answers late (`MARKS_EVERY`).
    fn lines(&self) -> BTreeMap<&str, &str> {
        self.held
            .iter()
            .filter(|(name, _)| *name != "project" && !name.starts_with("sound "))
            .map(|(name, (_, line))| (name.as_str(), line.as_str()))
            .collect()
    }
}

/// What a client that has just asked for everything would hold.
fn whole(fake: &mut Fake) -> Client {
    let kept = fake.ed.replace(EdState::new());
    let mut fresh = Client::default();
    fresh.catch_up(fake);
    fake.ed = kept;
    fresh
}

fn pass(fake: &mut Fake) {
    chimera_core::bank2::DOOR_CELL.open_host_if_linked();
    let queue = fake.ed.as_mut().unwrap();
    chimera_core::bank2::ed_apply(queue, &mut fake.ui);
}

fn did(fake: &mut Fake, command: &str) {
    let got = ask(fake, &format!("{command}\n"));
    assert!(got.starts_with("OK"), "{command}: {got}");
    for _ in 0..30 {
        pass(fake);
    }
}

/// ALGO routed to its first `count` registry destinations: the seventeenth
/// finds the registry full.
fn fill_matrix(fake: &mut Fake, count: usize) {
    let mut dests = Vec::new();
    for page in 0..chimera_core::console::ed_pages(chimera_engine::params::EngineType::Algo) {
        for line in ask(fake, &format!("ed describe ALGO {page}\n")).lines() {
            let fixed = ["FILTER.CUTOFF", "FILTER.RESO", "OUT.VCA", "VOICEFX.P1"];
            if let Some(rest) = line.strip_prefix("param ")
                && (line.ends_with(" d") || line.ends_with(" md"))
            {
                let dest = rest.split(' ').next().unwrap().to_string();
                if !fixed.contains(&dest.as_str()) && !dests.contains(&dest) {
                    dests.push(dest);
                }
            }
        }
    }
    for dest in &dests[..count] {
        did(fake, &format!("ed route ENV1:{dest} 5"));
    }
}

/// A second client's first answer is whole; the editor's next is a diff.
#[test]
fn a_second_client_costs_the_editor_no_whole_answer() {
    let mut fake = Fake::new();
    let (mut editor, mut other) = (Client::default(), Client::default());
    editor.catch_up(&mut fake);
    let first = other.catch_up(&mut fake);
    assert!(first.contains("\npart 1 "), "{first}");
    for _ in 0..3 {
        let quiet = editor.ask(&mut fake);
        assert!(quiet.starts_with("OK "), "{quiet}");
        let quiet = other.ask(&mut fake);
        assert!(quiet.starts_with("OK "), "{quiet}");
    }
    // A value the editor hears first, the other after: one line each.
    did(&mut fake, "ed set FILTER.CUTOFF 0.25");
    for client in [&mut editor, &mut other] {
        let got = client.ask(&mut fake);
        let lines: Vec<&str> = got.lines().collect();
        assert!(lines[0].starts_with("val FILTER.CUTOFF "), "{got}");
        // The project's and the Sound's marks beside it, and the number.
        assert!(lines.len() <= 4, "{got}");
    }
}

/// An answer that never arrived: its client asks with the number before,
/// in its own place, and the other is not disturbed.
#[test]
fn a_lost_answer_costs_only_its_client() {
    let mut fake = Fake::new();
    let (mut editor, mut other) = (Client::default(), Client::default());
    editor.catch_up(&mut fake);
    other.catch_up(&mut fake);
    let number = editor.number;
    editor.ask(&mut fake);
    other.ask(&mut fake);
    editor.number = number;
    let again = editor.catch_up(&mut fake);
    assert!(again.contains("part 1 "), "{again}");
    let quiet = other.ask(&mut fake);
    assert!(quiet.starts_with("OK "), "{quiet}");
}

/// A refusal is said to each client, once.
#[test]
fn each_client_hears_a_refusal() {
    let mut fake = Fake::new();
    let (mut editor, mut other) = (Client::default(), Client::default());
    editor.catch_up(&mut fake);
    other.catch_up(&mut fake);
    fill_matrix(&mut fake, 17);
    for client in [&mut editor, &mut other] {
        let got = client.catch_up(&mut fake);
        assert!(got.contains("MATRIX FULL"), "{got}");
        let got = client.catch_up(&mut fake);
        assert!(!got.contains("refused "), "{got}");
    }
}

/// A refusal waits while PART is owed whole: the other client heard the
/// panel's change first, and a whole PART says no refusal.
#[test]
fn a_refusal_outlasts_an_owed_part() {
    let mut fake = Fake::new();
    let (mut editor, mut other) = (Client::default(), Client::default());
    editor.catch_up(&mut fake);
    other.catch_up(&mut fake);
    fill_matrix(&mut fake, 17);
    did(&mut fake, "ed set FILTER.KIND #1");
    assert!(other.catch_up(&mut fake).contains("panel FILTER "));
    let owed = editor.catch_up(&mut fake);
    assert!(owed.contains("part 1 "), "PART was owed: {owed}");
    let mut heard = owed;
    for _ in 0..3 {
        heard.push_str(&editor.ask(&mut fake));
    }
    let said = heard.lines().filter(|l| l.contains("MATRIX FULL")).count();
    assert_eq!(said, 1, "{heard}");
}

/// One editor: refusals it was told are never told again to its reloaded
/// page; those it wasn't yet are, once.
#[test]
fn a_reloaded_editor_hears_no_old_refusal() {
    for told_before in [true, false] {
        let mut fake = Fake::new();
        let mut editor = Client::default();
        editor.catch_up(&mut fake);
        fill_matrix(&mut fake, 18);
        if told_before {
            let told = editor.catch_up(&mut fake);
            assert!(told.contains("MATRIX FULL"), "{told}");
        }
        let mut reloaded = Client::default();
        let mut heard = reloaded.catch_up(&mut fake);
        for _ in 0..3 {
            heard.push_str(&reloaded.ask(&mut fake));
        }
        let lines = heard.lines().filter(|l| l.starts_with("refused ")).count();
        // The one line of a full matrix, and its count.
        assert_eq!(lines, if told_before { 0 } else { 2 }, "{heard}");
    }
}

/// A page left behind lapses: its number then reads as a new client's, and
/// one that only polls slowly does not lapse.
#[test]
fn a_place_lapses_only_after_long_silence() {
    for (laps, whole_again) in [(1_000, false), (2_000, true)] {
        let mut fake = Fake::new();
        let (mut editor, mut slow) = (Client::default(), Client::default());
        slow.catch_up(&mut fake);
        editor.catch_up(&mut fake);
        for _ in 0..laps {
            editor.ask(&mut fake);
        }
        let got = slow.catch_up(&mut fake);
        assert_eq!(got.contains("part 1 "), whole_again, "{laps}: {got}");
        assert_eq!(slow.lines(), whole(&mut fake).lines());
    }
}

/// Whoever asks when, each client holds what a whole answer says.
#[test]
fn interleaved_clients_hold_the_whole_state() {
    let mut fake = Fake::new();
    let mut clients = [Client::default(), Client::default()];
    let script: &[&str] = &[
        "ed set FILTER.CUTOFF 0.25",
        "ed set FILTER.RESO 0.5",
        "ed part 2",
        "ed set FILTER.CUTOFF 0.75",
        "ed set PART1.LEVEL 0.25",
        "ed route ENV1:FILTER.CUTOFF 20",
        "ed set REVERB.SIZE 0.75",
        "ed part 1",
        "ed set FILTER.CUTOFF 0.1",
        "ed set THEME.ACCENT 2",
        "ed route ENV1:FILTER.CUTOFF 20",
        "ed set PART1.LEVEL 0.5",
        "ed route ENV1:FILTER.CUTOFF none",
        "ed set DELAY.SYNC 1",
        "ed set FILTER.CUTOFF 0.9",
    ];
    for (step, command) in script.iter().cycle().take(3 * script.len()).enumerate() {
        let got = ask(&mut fake, &format!("{command}\n"));
        for _ in 0..30 {
            pass(&mut fake);
        }
        // One, the other, both in turn, or neither: the steps pile up.
        for (index, client) in clients.iter_mut().enumerate() {
            if (step * 7 / (index + 2)) % 3 == 0 {
                client.catch_up(&mut fake);
                let want = whole(&mut fake);
                assert_eq!(client.lines(), want.lines(), "{step} {command}: {got}");
            }
        }
    }
    // Marks and all, once they have been hashed again.
    for client in &mut clients {
        for _ in 0..10 {
            client.catch_up(&mut fake);
        }
        assert_eq!(client.held, whole(&mut fake).held);
    }
}
