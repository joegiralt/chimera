// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Eight notes that fit the card's budget; a ninth that doesn't, unless a
/// voice goes. The oldest released goes (umbrella open question 2), not
/// the allocator's oldest note-on: 50 started first and let go last.
#[test]
fn ninth_stream_steals_oldest_released() {
    let whole = held_plain(&sine(RATE, 300.0, FRAMES), RATE);
    let (rings, third) = rings();
    let st = Stream::new(&rings, &third, &whole, 0);
    // TAPE runs: wow billed.
    let p = TapeEngineParams {
        tape: 0.2,
        ..one_hold()
    };
    let src = OneSource::new(&st.card.held(&[0], HF));
    let mut pl = Played::new(st, src, &[(0, p)]);
    pl.wheel_up();
    let bend = pl.rig.shared.parts[0].mix.bend;
    let notes = 50..58u8;
    let eight: u32 = notes.clone().map(|n| bill_of(&p, n, bend)).sum();
    let ninth = bill_of(&p, 63, bend);
    assert!(eight <= STREAM_BUDGET_BPS.get() && eight + ninth > STREAM_BUDGET_BPS.get());
    assert!(eight - bill_of(&p, 51, bend) + ninth <= STREAM_BUDGET_BPS.get());

    for n in notes.clone() {
        pl.on(0, n);
    }
    assert_eq!(pl.booked(), 8);
    assert_eq!(pl.billed(), eight);
    for k in 0..60 {
        match k {
            10 => pl.off(0, 51),
            40 => pl.off(0, 50),
            _ => {}
        }
        pl.block();
    }
    let (first, early) = (pl.voice_of(0, 50).unwrap(), pl.voice_of(0, 51).unwrap());
    pl.on(0, 63);
    let slots = pl.rig.inst.allocator().slots();
    assert_eq!(pl.voice_of(0, 63), Some(early), "51, let go first, goes");
    assert_eq!(slots[first].note().map(MidiNote::get), Some(50));
    assert!(!slots[first].dying());
    for _ in 0..10 {
        pl.block();
        assert!(
            pl.billed() <= STREAM_BUDGET_BPS.get(),
            "{} over",
            pl.billed()
        );
    }
    assert!(
        pl.rig.inst.active()[..STREAM_VOICES].iter().all(|&a| a),
        "eight streams play"
    );
    assert!(
        pl.rig.inst.active()[STREAM_VOICES..].iter().all(|&a| !a),
        "none past the rings'"
    );
}

/// The stolen voice, alone on its Part's bus, fades out through the
/// allocator's fade, then the note that took it plays: no step passes 4×
/// the steady state's largest (`click_free_test`'s rule).
#[test]
fn steal_fades_through_allocator() {
    let whole = held_plain(&sine(RATE, 300.0, FRAMES), RATE);
    let (rings, third) = rings();
    let st = Stream::new(&rings, &third, &whole, 0);
    let p = one_hold();
    let src = OneSource::new(&st.card.held(&[0], HF));
    let mut pl = Played::new(st, src, &[(0, p), (1, p)]);
    pl.on(1, 50);
    for n in 51..58 {
        pl.on(0, n);
    }
    let victim = pl.voice_of(1, 50).unwrap();
    let mut bus = Vec::new();
    for k in 0..100 {
        if k == 5 {
            pl.off(1, 50);
        }
        if k == 60 {
            pl.on(0, 63);
            assert_eq!(pl.voice_of(0, 63), Some(victim), "the steal takes it");
        }
        pl.block();
        bus.extend_from_slice(pl.rig.inst.part_bus(1));
    }
    let step = |x: &[f32]| {
        x.windows(2)
            .map(|d| (d[1] - d[0]).abs())
            .fold(0.0, f32::max)
    };
    let steady = step(&bus[10 * BLOCK_SIZE..60 * BLOCK_SIZE]);
    assert!(steady > 1e-3, "the victim sounds");
    let worst = step(&bus[60 * BLOCK_SIZE..]);
    assert!(worst <= 4.0 * steady, "step {worst} over 4 x {steady}");
    // Gone within the voice's fade and a block, and silent after.
    assert!(bus[64 * BLOCK_SIZE..].iter().all(|&y| y == 0.0));
    assert!(pl.rig.inst.active()[victim], "63 plays on it");
}

/// The machines that seek, and PING, refuse a streamed source before the
/// allocator is asked; ONE, LOOP and TRON forward play it (private #698).
#[test]
fn ping_on_streamed_source_refused_before_allocation() {
    let whole = held_plain(&sine(RATE, 300.0, FRAMES), RATE);
    for (way, plays) in [
        (Way::One, true),
        (Way::Loop, true),
        (Way::Ping, false),
        (Way::Scrub, false),
        (Way::Stretch, false),
        (Way::Wave, false),
        (Way::Tron, true),
    ] {
        let (rings, third) = rings();
        let st = Stream::new(&rings, &third, &whole, 0);
        let p = params(Direction::Loop, 0.0, 1.0).with_way(way);
        let src = OneSource::new(&st.card.held(&heads_at(&p, FRAMES, 60), HF));
        let mut pl = Played::new(st, src, &[(0, p)]);
        pl.on(0, 60);
        assert_eq!(pl.booked(), usize::from(plays), "{way:?}");
        assert_eq!(pl.rig.inst.allocator().refused(), 0, "never asked");
        pl.block();
        assert_eq!(pl.rig.inst.active()[0], plays, "{way:?}");
    }
}

/// END before START reverses ONE and LOOP: a stream can't read back yet.
#[test]
fn reverse_on_streamed_refused() {
    let whole = held_plain(&sine(RATE, 300.0, FRAMES), RATE);
    for (mode, (start, end)) in [
        (Direction::Forward, (0.9, 0.1)),
        (Direction::Loop, (0.9, 0.1)),
        (Direction::Reverse, (0.1, 0.9)),
    ] {
        let (rings, third) = rings();
        let st = Stream::new(&rings, &third, &whole, 0);
        let p = params(mode, start, end);
        let src = OneSource::new(&st.card.held(&[0, 0], HF));
        let mut pl = Played::new(st, src, &[(0, p)]);
        pl.on(0, 60);
        assert_eq!(pl.booked(), 0, "{mode:?}");
    }
}

/// MODE turned to PING under a sounding LOOP: that note plays on, the
/// next refuses.
#[test]
fn mode_changed_to_ping_refuses_later_notes() {
    let whole = held_plain(&sine(RATE, 300.0, FRAMES), RATE);
    let (rings, third) = rings();
    let st = Stream::new(&rings, &third, &whole, 0);
    let p = params(Direction::Loop, 0.0, 1.0);
    let src = OneSource::new(&st.card.held(&heads_at(&p, FRAMES, 60), HF));
    let mut pl = Played::new(st, src, &[(0, p)]);
    pl.on(0, 60);
    for _ in 0..10 {
        pl.block();
    }
    pl.rig.shared.parts[0]
        .params
        .tape_mut()
        .expect("a TAPE Sound")
        .set_way(Way::Ping);
    pl.on(0, 64);
    assert_eq!(pl.booked(), 1);
    assert_eq!(pl.voice_of(0, 64), None);
    for _ in 0..10 {
        pl.block();
    }
    assert!(
        pl.rig.inst.active()[pl.voice_of(0, 60).unwrap()],
        "60 plays on"
    );
}

/// private #585: a streamed note's cap covers every speed it can reach mid-note, a
/// PITCH route at full swing, the wheel at the bend's range, STEAL GLIDE up
/// an octave and back, MOTION walking the loop and the wow, so the deck
/// never caps its pitch: the speed it wants never passes `Plan::inc_max`.
#[test]
fn streamed_speed_stays_under_its_cap() {
    let whole = held_plain(&sine(RATE, 300.0, FRAMES), RATE);
    for wow in [Wow::Capstan, Wow::Warble] {
        let (rings, third) = rings();
        let st = Stream::new(&rings, &third, &whole, 0);
        let p = TapeEngineParams {
            motion: 1.0,
            tape: 1.0,
            wow,
            ..params(Direction::Loop, 0.0, 1.0)
        };
        let src = OneSource::new(&st.card.held(&heads_at(&p, FRAMES, 48), HF));
        let mut pl = Played::new(st, src, &[(0, p)]);
        {
            let part = &mut pl.rig.shared.parts[0];
            part.mix.set_mode(PartMode::Mono);
            part.params.pitch.steal = Steal::Glide;
            let mut ms = (*part.mod_state).clone();
            let pitch = ParamAddr::new(BlockRef::Pitch, PitchParams::PITCH);
            let d = ms.find(pitch).or_else(|| ms.push(pitch)).unwrap();
            ms.set_route(ModSource::Lfo1.index(), d, 127);
            *part.mod_state = ms;
        }
        for k in 0..400 {
            match k {
                0 => pl.on(0, 48),
                100 => pl.on(0, 60),
                150 => pl.rig.inst.bend(BendEvent {
                    channel: pl.rig.shared.parts[0].mix.channel,
                    value: 8191,
                }),
                250 => pl.on(0, 50),
                _ => {}
            }
            pl.block();
            let v = pl
                .rig
                .inst
                .allocator()
                .slots()
                .iter()
                .position(|s| !s.is_free());
            let EngineSlot::Tape(t) = pl.rig.inst.voice(v.unwrap()).slot() else {
                panic!("a TAPE voice");
            };
            let (wants, cap) = t.speed().expect("a deck");
            assert!(
                wants <= cap * 1.000_01,
                "{wow:?} block {k}: {wants} over {cap}"
            );
            // The retrigger's glide is admitted mid-note: the cap is paid for.
            let (_, cap, paid) = speeds(&pl, v.unwrap());
            assert!(
                (cap - paid).abs() <= paid * 1e-4,
                "{wow:?} block {k}: {cap} {paid}"
            );
        }
    }
}

/// A streamed note books WALK's bill and the stream's term, and keeps it
/// once the voices are re-costed each block.
#[test]
fn streamed_note_bills_its_stream_term() {
    let whole = held_plain(&sine(RATE, 300.0, FRAMES), RATE);
    let p = one_hold();
    let cost = |streamed: bool| {
        let (rings, third) = rings();
        let st = Stream::new(&rings, &third, &whole, 0);
        let row = if streamed {
            st.card.held(&[0], HF)
        } else {
            held_plain(&sine(RATE, 300.0, 24_000), RATE)
        };
        let src = OneSource::new(&row);
        let mut pl = Played::new(st, src, &[(0, p)]);
        pl.on(0, 60);
        let on = pl.rig.inst.allocator().slots()[0].cost();
        pl.block();
        (on, pl.rig.inst.allocator().slots()[0].cost())
    };
    let ((ram_on, ram), (on, played)) = (cost(false), cost(true));
    assert_eq!(on.0, ram_on.0 + COST_STREAM.0);
    assert_eq!(played.0, ram.0 + COST_STREAM.0);
}

/// A held key on a HELD RE-SNAP Part glides to the next chord's tone when
/// ORBIT's chord changes: its bill covers that reach from the note-on, the
/// cap is what it pays for, and the pitch follows the chord, never capped.
#[test]
fn resnapped_note_bill_covers_its_cap() {
    let whole = held_plain(&sine(RATE, 300.0, FRAMES), RATE);
    let (rings, third) = rings();
    let st = Stream::new(&rings, &third, &whole, 0);
    let p = params(Direction::Loop, 0.0, 1.0);
    let src = OneSource::new(&st.card.held(&heads_at(&p, FRAMES, 64), HF));
    let mut pl = Played::new(st, src, &[(0, p)]);
    pl.rig.shared.parts[0].mix.snap = LiveSnap::Chord;
    pl.rig.shared.parts[0].mix.held = Held::Resnap;
    pl.rig
        .inst
        .set_harmony(Some(chord(PitchClass::A, Quality::Min)));
    pl.on(0, 66);
    let v = pl.voice_of(0, 64).expect("66 snaps to E4");
    let mut before = 0.0;
    for k in 0..80 {
        if k == 20 {
            pl.rig
                .inst
                .set_harmony(Some(chord(PitchClass::G, Quality::Maj)));
            pl.rig.inst.resnap(&pl.rig.shared);
            assert_eq!(pl.voice_of(0, 67), Some(v), "it re-snaps to G4");
        }
        pl.block();
        let (wants, cap, paid) = speeds(&pl, v);
        assert!(
            (cap - paid).abs() <= paid * 1e-4,
            "block {k}: cap {cap}, paid {paid}"
        );
        assert!(wants <= cap * 1.000_01, "block {k}: {wants} over {cap}");
        if k == 19 {
            before = wants;
        }
    }
    let (wants, ..) = speeds(&pl, v);
    let st = (wants / before).log2() * 12.0;
    assert!((st - 3.0).abs() < 0.2, "E4 to G4: {st} st");
}

/// The voice booked for `note` on Part `part`, and its deck's speeds.
fn sounding(pl: &Played<'_>, note: u8) -> usize {
    pl.voice_of(0, note).expect("booked")
}

/// private #595 (a): a held streamed note's reach rises mid-note, PITCH, TUNING,
/// the bend's range, a route's depth or SNAP turned on: its bill is run
/// again and admitted, its cap is what it pays, and the pitch follows the
/// knob, never capped.
#[test]
fn raised_reach_is_readmitted_and_followed() {
    let whole = held_plain(&sine(RATE, 300.0, FRAMES), RATE);
    type Turn = fn(&mut chimera_core::instrument::AudioShared);
    // The pitch it then moves by, where the knob moves it.
    let turns: [(&str, Turn, Option<f32>); 5] = [
        ("pitch", |s| s.parts[0].params.pitch.pitch = 7.0, Some(7.0)),
        ("tuning", |s| s.tune = 50, Some(0.5)),
        (
            "bend range, the wheel up",
            |s| s.parts[0].mix.bend = 12,
            None,
        ),
        (
            "route",
            |s| {
                let mut ms = (*s.parts[0].mod_state).clone();
                let pitch = ParamAddr::new(BlockRef::Pitch, PitchParams::PITCH);
                let d = ms.find(pitch).or_else(|| ms.push(pitch)).unwrap();
                ms.set_route(ModSource::Lfo1.index(), d, 64);
                *s.parts[0].mod_state = ms;
            },
            None,
        ),
        ("snap", |s| s.parts[0].mix.snap = LiveSnap::Chord, None),
    ];
    for (what, turn, st_up) in turns {
        let (rings, third) = rings();
        let st = Stream::new(&rings, &third, &whole, 0);
        let p = TapeEngineParams {
            tape: 0.0,
            ..params(Direction::Loop, 0.0, 1.0)
        };
        let src = OneSource::new(&st.card.held(&heads_at(&p, FRAMES, 60), HF));
        let mut pl = Played::new(st, src, &[(0, p)]);
        pl.wheel_up();
        pl.on(0, 60);
        let v = sounding(&pl, 60);
        // The wheel's glide lands first.
        for _ in 0..200 {
            pl.block();
        }
        let (was, _, paid) = speeds(&pl, v);
        turn(&mut pl.rig.shared);
        for k in 0..60 {
            pl.block();
            let (wants, cap, now) = speeds(&pl, v);
            assert!(
                (cap - now).abs() <= now * 1e-4,
                "{what} {k}: cap {cap}, paid {now}"
            );
            assert!(wants <= cap * 1.000_01, "{what} {k}: {wants} over {cap}");
        }
        let (wants, _, now) = speeds(&pl, v);
        assert!(now > paid * 1.01, "{what}: paid {paid} then {now}");
        if let Some(up) = st_up {
            let st = (wants / was).log2() * 12.0;
            assert!((st - up).abs() < 0.05, "{what}: {st} st, not {up}");
        }
    }
}
