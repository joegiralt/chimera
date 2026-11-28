// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn card_fails_as_one_err_line() {
    let mut u = Fake::new();
    u.card = Some(CardAnswer::Cleaned(Err(CardFail::Store(
        chimera_hal::store::StoreError::Timeout,
    ))));
    assert_eq!(ask(&mut u, "card clean\n"), "ERR card: CARD TIMEOUT\n");
    u.card = Some(CardAnswer::Cleaned(Ok(())));
    assert_eq!(ask(&mut u, "card clean\n"), "OK\n");
}

#[test]
fn a_card_stopped_short_keeps_what_came_before() {
    let mut u = Fake::new();
    let mut s = full();
    (s.random, s.interleaved, s.rounds, s.load) = (None, None, None, None);
    u.card = Some(CardAnswer::Measured(s, Some(CardFail::Timeout)));
    let got = ask(&mut u, "card seed=7\n");
    assert!(
        got.starts_with("seed 7\ncard_type SDHC\ncard_mb 15931\nfree_mb 15000\nfile_kb 8388\n"),
        "{got}"
    );
    assert!(got.contains("seq_16k_kb_s 1440\n"), "{got}");
    assert!(!got.contains("rand_") && !got.contains("streams"), "{got}");
    assert!(got.ends_with("overruns 0\nERR card: timeout\n"), "{got}");
    u.card = Some(CardAnswer::Measured(
        CardSpeed::default(),
        Some(CardFail::NoAudio),
    ));
    assert_eq!(
        ask(&mut u, "card\n"),
        "seed 0\noverruns 0\nERR card: audio is not running\n"
    );
}

#[test]
fn card_is_key_value_lines_then_ok() {
    let mut u = Fake::new();
    u.card = Some(CardAnswer::Measured(full(), None));
    let got = ask(&mut u, "card\n");
    assert!(
        got.starts_with("seed 7\n") && got.ends_with("streams 455\nOK\n"),
        "{got}"
    );
    assert!(
        got.lines().all(|l| l == "OK" || l.split(' ').count() == 2),
        "{got}"
    );
}
