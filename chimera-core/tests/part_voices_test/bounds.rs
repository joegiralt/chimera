// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

// ---------------------------------------------------------------------------
// The types
// ---------------------------------------------------------------------------

#[test]
fn counts_and_caps_are_bounded() {
    assert_eq!(VoiceCount::new(MAX_VOICES as u8), Some(VoiceCount::POOL));
    assert_eq!(VoiceCount::new(MAX_VOICES as u8 + 1), None);
    assert_eq!(VoiceCap::new(0), None, "a Part always gets a voice");
    assert!(VoiceCap::new(1).is_some() && VoiceCap::new(MAX_VOICES as u8 + 1).is_none());
    for c in 0..=VoiceCount::POOL.get() {
        assert_eq!(MaxVoices::from_code(c).unwrap().code(), c);
        assert_eq!(Reserve::from_code(c).unwrap().code(), c);
    }
    assert_eq!(MaxVoices::from_code(0), Some(MaxVoices::Auto));
    assert_eq!(MaxVoices::from_code(MAX_VOICES as u8 + 1), None);
    assert_eq!(Reserve::from_code(MAX_VOICES as u8 + 1), None);
    assert_eq!(VoiceLimit::default(), VoiceLimit::AUTO);
    assert_eq!(PartParams::for_part(3).voices(), Asked::AUTO);
}

#[test]
fn a_cap_is_reached_at_its_count_and_a_reserve_guards_up_to_it() {
    let c = |n| VoiceCount::new(n).unwrap();
    assert!(!MaxVoices::Auto.reached(VoiceCount::POOL));
    assert!(!cap(2).reached(c(1)) && cap(2).reached(c(2)));
    assert!(reserve(2).guards(c(2)) && !reserve(2).guards(c(3)));
    assert!(!Reserve::NONE.guards(c(1)), "0 guards no sounding Part");
}

#[test]
fn reserves_are_booked_within_the_pool() {
    let mut l = Limits::AUTO;
    assert_eq!(l.booked().count(), VoiceCount::ZERO);
    let three = VoiceLimit::new(MaxVoices::Auto, reserve(3)).unwrap();
    for p in PartId::ALL.into_iter().take(4) {
        assert_eq!(l.try_set(p, three), Ok(()));
    }
    assert_eq!(l.booked().count(), VoiceCount::POOL);
    let refused = l.try_set(part(4), three).unwrap_err();
    assert!(matches!(refused, Refusal::Overbooked(b) if b.sum().get() == 15));
    assert_eq!(l.booked().count(), VoiceCount::POOL, "nothing written");
    assert_eq!(Booked::new(MAX_VOICES as u8 + 1), None);
    assert_eq!(
        Booked::sum(&[
            reserve(7),
            reserve(6),
            Reserve::NONE,
            Reserve::NONE,
            Reserve::NONE,
            Reserve::NONE
        ])
        .map_err(|o| o.sum().get()),
        Err(13)
    );
}

#[test]
fn a_reserve_over_its_cap_is_unlawful() {
    let o = VoiceLimit::new(cap(2), reserve(3)).unwrap_err();
    assert_eq!((o.reserve(), o.cap().count().get()), (reserve(3), 2));
    assert!(VoiceLimit::new(cap(2), reserve(2)).is_ok());
    assert!(VoiceLimit::new(MaxVoices::Auto, reserve(MAX_VOICES as u8)).is_ok());
    let a = Asked {
        max: cap(1),
        reserve: reserve(4),
    };
    assert_eq!(a.over_cap(), VoiceCount::new(3).unwrap());
    assert!(a.lawful().is_err());
}

#[test]
fn shares_are_lawful_or_over() {
    assert!(matches!(
        Shares::from_parts(&asks(&[reserved(0, MAX_VOICES as u8)])),
        Shares::Lawful(_)
    ));
    assert!(matches!(
        Shares::from_parts(&asks(&[reserved(0, 7), reserved(1, 6)])),
        Shares::Over(_)
    ));
    let over_cap = Asked {
        max: cap(1),
        reserve: reserve(2),
    };
    let s = Shares::from_parts(&asks(&[(3, over_cap)]));
    assert!(matches!(s, Shares::Over(_)));
    assert_eq!(s.ask(part(3)), over_cap, "loaded as saved");
}
