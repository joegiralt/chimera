// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn cc_moves_cutoff() {
    let mut b = Bench::algo();
    b.map(P1, 74, CUTOFF);
    let stamp = b.ui.project().part(P1).sound.stamp();
    assert_ne!(b.stored(P1, CUTOFF), spec(CUTOFF).min);
    b.pass(&[(74, 0)]);
    b.passes(12);
    assert_eq!(b.stored(P1, CUTOFF), spec(CUTOFF).min);
    let p = b.ui.project();
    assert_ne!(p.part(P1).sound.stamp(), stamp, "the Sound was written");
    assert_eq!(sound_status(p.part(P1), p.pool()), SoundStatus::Edited);
}

/// CC 1 is INIT's wheel through a route (private #876), not a map entry: moving
/// it writes nothing and leaves the Part as it was.
#[test]
fn cc1_leaves_init_unedited() {
    let mut b = Bench::new(Sound::init(EngineType::Algo));
    let p = b.ui.project();
    let (stamp, status) = (p.part(P1).sound.stamp(), sound_status(p.part(P1), p.pool()));
    b.pass(&[(1, 127)]);
    b.passes(12);
    let p = b.ui.project();
    assert_eq!(p.part(P1).sound.stamp(), stamp, "the Sound was not written");
    assert_eq!(sound_status(p.part(P1), p.pool()), status);
}

/// A factory Sound whose LFO 1 moves something keeps CC 1 → LFO 1 DEPTH
/// (ADR 0250): the wheel closes and opens its LFO as it was voiced.
#[test]
fn cc1_still_plays_a_factory_sounds_lfo1() {
    use chimera_core::dsp::lfo::LfoParams;
    use chimera_core::dsp::modulator::LfoSlot;
    use chimera_core::factory::{FACTORY_LEN, factory_sound};
    use chimera_core::midi_map::Input;
    let depth = ParamAddr::new(BlockRef::Lfo(LfoSlot::Lfo1), LfoParams::DEPTH);
    let cc1 = Input::cc(1).unwrap();
    let wheeled: Vec<Sound> = (0..FACTORY_LEN)
        .filter_map(factory_sound)
        .filter(|s| s.map.entries().iter().any(|b| b.input == cc1))
        .collect();
    assert!(!wheeled.is_empty());
    for s in wheeled {
        let name = s.name;
        let mut b = Bench::new(s);
        assert_eq!(b.stored(P1, depth), 1.0, "{}", name.as_str());
        b.pass(&[(1, 0)]);
        b.passes(40);
        assert_eq!(
            b.stored(P1, depth),
            0.0,
            "{}: the wheel down closes it",
            name.as_str()
        );
        b.pass(&[(1, 127)]);
        b.passes(40);
        assert_eq!(b.stored(P1, depth), 1.0, "{}: up opens it", name.as_str());
    }
}

/// Hand-speed sweeps to each end of a learned range, then rest: the
/// stored value lands on the spec's own min and max, not a hair short,
/// for a continuous target and a stepped one, full and inverted.
#[test]
fn swept_ends_reach_min_and_max() {
    for a in [WAVE1, VA_MODE] {
        for invert in [false, true] {
            let mut b = Bench::new(Sound::plain_init(EngineType::Va));
            b.map(P1, 20, a);
            if invert {
                let s = b.ui.project_mut().edit_part(P1).sound;
                let e = s.map.entries()[0];
                s.map.set(
                    0,
                    chimera_core::midi_map::Binding {
                        span: Span { min: 255, max: 0 },
                        ..e
                    },
                );
            }
            let (lo, hi) = if invert {
                (spec(a).max, spec(a).min)
            } else {
                (spec(a).min, spec(a).max)
            };
            for _ in 0..2 {
                for v in (0..=100u8).rev() {
                    b.pass(&[(20, v)]);
                    b.passes(2);
                }
                b.passes(125);
                assert_eq!(b.stored(P1, a), lo, "{a:?} CC 0, inverted {invert}");
                for v in 27..=127u8 {
                    b.pass(&[(20, v)]);
                    b.passes(2);
                }
                b.passes(125);
                assert_eq!(b.stored(P1, a), hi, "{a:?} CC 127, inverted {invert}");
            }
        }
    }
}
