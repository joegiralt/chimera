// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::classics;
use super::patch::{Phrase, play};
use super::sounds::{bell_pad, phrases};

fn energy(signal: &[f32]) -> f32 {
    signal.iter().map(|sample| sample * sample).sum()
}

#[test]
fn bell_hands_back_its_strike() {
    let phrase = Phrase {
        name: "one",
        notes: vec![(0.0, 60, 0.8, 2.0)],
        len_s: 2.0,
    };
    let take = play(&bell_pad(), &phrase);
    assert_eq!(take.tones_at(0.01), 4);
    assert_eq!(take.tones_at(0.2), 3);
}

#[test]
fn same_key_twice_keeps_both() {
    let mut patch = bell_pad();
    patch.tones.truncate(1); // the strike alone
    patch.chorus = 0.0;
    patch.reverb = 0.0;
    let once = play(
        &patch,
        &Phrase {
            name: "once",
            notes: vec![(0.0, 60, 0.8, 0.2)],
            len_s: 0.2,
        },
    );
    let twice = play(
        &patch,
        &Phrase {
            name: "twice",
            notes: vec![(0.0, 60, 0.8, 0.2), (0.05, 60, 0.8, 0.2)],
            len_s: 0.2,
        },
    );
    let first_50ms = energy(&once.left[..2_400]);
    let second_50ms = energy(&twice.left[2_400..4_800]);
    assert!(second_50ms > first_50ms, "{second_50ms} vs {first_50ms}");
}

#[test]
fn takes_stay_under_full_scale() {
    for (patch, phrase) in phrases().into_iter().chain(classics::phrases()) {
        let take = play(&patch, &phrase);
        let peak = take
            .left
            .iter()
            .chain(&take.right)
            .fold(0.0f32, |most, sample| most.max(sample.abs()));
        assert!(peak < 1.0, "{} peaks at {peak}", patch.name);
    }
}
