// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// The spec's example block for `cmd`: the lines between its heading's
/// fences.
fn spec_block(cmd: &str) -> Vec<&'static str> {
    const SPEC: &str =
        include_str!("../../../docs/superpowers/specs/2026-10-02-usb-console-design.md");
    let head = format!("**`{cmd}`**\n\n```\n");
    let at = SPEC.find(&head).unwrap_or_else(|| panic!("no {cmd} block")) + head.len();
    let end = at + SPEC[at..].find("```").unwrap();
    SPEC[at..end].lines().collect()
}

#[test]
fn the_specs_stats_has_every_line_stats_writes() {
    let mut u = Fake::new();
    u.stats = Some(Stats {
        audio: audio(),
        loop_avg_us: 0,
        loop_peak_us: 0,
        streams: None,
        usb: None,
        panel: None,
    });
    let key = |l: &str| l.split(' ').next().unwrap().to_owned();
    let got: Vec<_> = ask(&mut u, "stats\n").lines().map(key).collect();
    let spec: Vec<_> = spec_block("stats").into_iter().map(key).collect();
    assert_eq!(got, spec);
    let voices = spec_block("stats")
        .into_iter()
        .find(|l| l.starts_with("voices "));
    let words: Vec<_> = voices.unwrap().split(' ').collect();
    assert_eq!(words[3..], ["of", "8"], "voices <now> <peak> of MAX_VOICES");
}

#[cfg(all(feature = "card-put", not(feature = "fault-inject")))]
#[test]
fn the_specs_help_is_what_help_writes() {
    let mut u = Fake::new();
    let spec = spec_block("help").join("\n") + "\n";
    assert_eq!(ask(&mut u, "help\n"), spec);
}

#[test]
fn the_specs_card_has_every_line_card_writes() {
    let mut u = Fake::new();
    u.card = Some(CardAnswer::Measured(full(), None));
    let key = |l: &str| l.split(' ').next().unwrap().to_owned();
    let got: Vec<_> = ask(&mut u, "card\n").lines().map(key).collect();
    let spec: Vec<_> = spec_block("card").into_iter().map(key).collect();
    assert_eq!(got, spec);
}
