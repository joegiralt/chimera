// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// A streamed TAPE Part 1 beside plain Part 2 notes (ADR 0341).
fn streamed_beside_plain() -> Played<'static> {
    let whole = held_plain(&sine(RATE, 300.0, FRAMES), RATE);
    let (rings, third) = rings();
    let (rings, third) = (Box::leak(rings), Box::leak(third));
    let st = Stream::new(rings, third, &whole, 0);
    let p = TapeEngineParams {
        tape: 0.0,
        ..one_hold()
    };
    let src = OneSource::new(&st.card.held(&[0], HF));
    Played::new(st, src, &[(0, p)])
}

/// ADR 0341: the stream rings are the first eight voices'. While a Part
/// plays a streamed source, plain notes take voices 8 to 11 first, so an
/// ALGO chord of eight leaves voices 4 to 7 free and the streamed note
/// steals nothing; it never takes a voice without a ring.
#[test]
fn a_streamed_note_steals_nothing_while_the_high_voices_are_free() {
    let mut pl = streamed_beside_plain();
    for n in 0..8u8 {
        pl.on(1, 40 + n);
    }
    pl.block();
    let slots = pl.rig.inst.allocator().slots();
    assert!(
        slots[STREAM_VOICES..].iter().all(|s| !s.is_free()),
        "the chord took 8 to 11 first"
    );
    pl.on(0, 60);
    pl.block();
    let v = pl.voice_of(0, 60).expect("the streamed note sounds");
    assert!(v < 8, "voice {v} has no ring");
    assert_eq!(pl.rig.inst.allocator().refused(), 0);
    let held = pl
        .rig
        .inst
        .allocator()
        .slots()
        .iter()
        .filter(|s| s.part() == Some(PartId::ALL[1]) && s.held())
        .count();
    assert_eq!(held, 8, "no chord note was stolen");
}

/// RESERVE 8 on Part 2 guards eight notes; its plain notes took 8 to 11
/// first, so the streamed Part 1 is not refused while they are free.
#[test]
fn a_reserve_beside_a_stream_does_not_refuse_it() {
    use chimera_core::voice_limit::{Asked, MaxVoices, Reserve, VoiceCount};
    let mut pl = streamed_beside_plain();
    pl.rig.shared.parts[1].mix.set_voices(Asked {
        max: MaxVoices::Auto,
        reserve: Reserve::new(VoiceCount::new(8).unwrap()),
    });
    for n in 0..8u8 {
        pl.on(1, 40 + n);
    }
    pl.block();
    pl.on(0, 60);
    pl.block();
    let v = pl.voice_of(0, 60).expect("the streamed note sounds");
    assert!(v < 8, "voice {v} has no ring");
    assert_eq!(pl.rig.inst.allocator().refused(), 0);
}

/// With no stream the plain notes take the first eight, as 0.4 did, and the
/// voices past them stay free.
#[test]
fn with_no_stream_plain_notes_take_the_first_eight() {
    let mut pl = streamed_beside_plain();
    pl.rig.shared.parts[0].source = None;
    for n in 0..8u8 {
        pl.on(1, 40 + n);
    }
    pl.block();
    let slots = pl.rig.inst.allocator().slots();
    assert!(slots[..8].iter().all(|s| !s.is_free()));
    assert!(slots[8..].iter().all(|s| s.is_free()));
}

/// private #595: a knob turn never steals a held voice. Past what the card takes,
/// the rest hold at their caps, counted.
#[test]
fn a_knob_turn_never_steals_a_held_voice() {
    let (mut pl, _) = eight_held(&[]);
    pl.rig.shared.parts[0].params.pitch.pitch = 7.0;
    for _ in 0..20 {
        pl.block();
        assert!(
            pl.billed() <= STREAM_BUDGET_BPS.get(),
            "{} over",
            pl.billed()
        );
    }
    let slots = pl.rig.inst.allocator().slots();
    assert!(
        slots[..STREAM_VOICES]
            .iter()
            .all(|s| s.held() && !s.dying()),
        "all eight held"
    );
    assert!(
        pl.rig.inst.active()[..STREAM_VOICES].iter().all(|&a| a),
        "all eight play"
    );
    assert!(pl.st.card.stats.held_at_cap.load(Ordering::Relaxed) > 0);
    let capped = (0..8).filter(|&v| {
        let (wants, cap, _) = speeds(&pl, v);
        wants > cap * 1.001
    });
    assert!(capped.count() > 0, "one at least holds at its cap");
}

/// private #595: a knob turn steals what it needs from released voices only, the
/// oldest first.
#[test]
fn a_knob_turn_steals_released_voices_only() {
    let (mut pl, _) = eight_held(&[50, 51]);
    let gone = [pl.voice_of(0, 50).unwrap(), pl.voice_of(0, 51).unwrap()];
    pl.rig.shared.parts[0].params.pitch.pitch = 6.0;
    // A stolen voice's bill counts until it is freed (private #764): never over,
    // the raise waits for the fades.
    for _ in 0..20 {
        pl.block();
        assert!(
            pl.billed() <= STREAM_BUDGET_BPS.get(),
            "{} over",
            pl.billed()
        );
    }
    let slots = pl.rig.inst.allocator().slots();
    for (v, s) in slots.iter().enumerate().take(STREAM_VOICES) {
        if !gone.contains(&v) {
            assert!(s.held() && !s.dying(), "voice {v} held on");
        }
    }
    assert!(
        slots[gone[0]].is_free() || slots[gone[0]].dying(),
        "50 went first"
    );
}

/// The first note above 56 that the held notes leave no room for, but
/// that fits behind `freed`'s fade on its voice (one ring: the larger
/// bill of the two).
fn a_note_that_needs(pl: &Played<'_>, freed: u8) -> u8 {
    let p = TapeEngineParams {
        tape: 0.0,
        ..one_hold()
    };
    let bills = pl.rig.inst.stream_bills();
    let w = bills[pl.voice_of(0, freed).unwrap()].unwrap().get();
    let (used, budget) = (pl.billed(), STREAM_BUDGET_BPS.get());
    (57..110)
        .find(|&n| {
            let b = bill_of(&p, n, 0);
            used + b > budget && used - w + b.max(w) <= budget
        })
        .expect("a note one steal makes room for")
}

/// private #764: a stolen voice streams through its fade, so its bill stays until
/// it is freed, and the note it was stolen for waits behind that fade on
/// its voice (one ring, one bill), not on a free one: the card's load
/// never passes its budget, and one steal is all a note takes.
#[test]
fn a_stolen_voice_keeps_its_bill_until_freed() {
    let (mut pl, _) = held_notes(50..57, &[50]);
    let (w, free) = (
        pl.voice_of(0, 50).unwrap(),
        pl.rig
            .inst
            .allocator()
            .slots()
            .iter()
            .position(|s| s.is_free())
            .unwrap(),
    );
    let n = a_note_that_needs(&pl, 50);
    pl.on(0, n);
    assert_eq!(pl.voice_of(0, n), Some(w), "behind the stolen voice's fade");
    let slots = pl.rig.inst.allocator().slots();
    assert!(slots[free].is_free(), "the free voice stays free");
    let kept = (51..57).all(|k| pl.voice_of(0, k).is_some());
    assert!(kept, "one steal: every other note plays on");
    for _ in 0..40 {
        assert!(
            pl.billed() <= STREAM_BUDGET_BPS.get(),
            "{} over",
            pl.billed()
        );
        pl.block();
    }
    assert!(pl.rig.inst.active()[w], "the note plays once the fade ends");
}

/// private #764: a dying voice is never a steal's victim: the next note that needs
/// room takes a live released one.
#[test]
fn a_dying_voice_is_never_stolen() {
    let (mut pl, _) = held_notes(50..57, &[50, 51]);
    let (w, r) = (pl.voice_of(0, 50).unwrap(), pl.voice_of(0, 51).unwrap());
    let n = a_note_that_needs(&pl, 50);
    pl.on(0, n);
    assert_eq!(pl.voice_of(0, n), Some(w), "behind 50's fade");
    // In the same block, before the fade ends: another note that needs
    // room, which 51's voice can give.
    let m = a_note_that_needs(&pl, 51);
    pl.on(0, m);
    assert_eq!(pl.voice_of(0, m), Some(r), "behind 51's fade");
    assert_eq!(pl.voice_of(0, n), Some(w), "50's fade's note kept");
    for _ in 0..40 {
        assert!(
            pl.billed() <= STREAM_BUDGET_BPS.get(),
            "{} over",
            pl.billed()
        );
        pl.block();
    }
}

/// private #764: a note that one steal can't make room for is refused, and nothing
/// is stolen for it: a second victim's bill would stay until its fade
/// ended, so it frees nothing in time.
#[test]
fn a_note_one_steal_cant_fit_is_refused_and_steals_nothing() {
    let (mut pl, _) = held_notes(50..57, &[50, 51]);
    let p = TapeEngineParams {
        tape: 0.0,
        ..one_hold()
    };
    let bills = pl.rig.inst.stream_bills();
    let of = |n: u8| bills[pl.voice_of(0, n).unwrap()].unwrap().get();
    let (used, budget) = (pl.billed(), STREAM_BUDGET_BPS.get());
    let big = of(50).max(of(51));
    let n = (57..127)
        .find(|&n| {
            let b = bill_of(&p, n, 0);
            used - big + b > budget && used - of(50) - of(51) + b <= budget
        })
        .expect("a note two steals would fit");
    let refused = pl.rig.inst.allocator().refused();
    pl.on(0, n);
    assert_eq!(pl.voice_of(0, n), None, "refused");
    assert_eq!(pl.rig.inst.allocator().refused(), refused + 1);
    let slots = pl.rig.inst.allocator().slots();
    assert!(slots.iter().all(|s| !s.dying()), "nothing stolen");
}

/// private #705's path, scripted (private #764): two Parts' six-note chords at a 32nd
/// apart over a card they fill, each chord stealing what the last let go.
/// Every steal's fade keeps its bill, so the card's load never passes its
/// budget in any block.
#[test]
fn hammered_chords_never_pass_the_budget() {
    let whole = held_plain(&sine(RATE, 300.0, FRAMES), RATE);
    let (rings, third) = rings();
    let st = Stream::new(&rings, &third, &whole, 0);
    let p = TapeEngineParams {
        tape: 0.2,
        ..one_hold()
    };
    let src = OneSource::new(&st.card.held(&[0], HF));
    let mut pl = Played::new(st, src, &[(0, p), (1, p)]);
    // A 32nd at 140 BPM: 54 ms, about 40 blocks.
    let chord = |k: usize| -> Vec<u8> {
        let root = 52 + (k * 5 % 12) as u8;
        (0..6).map(|i| root + 2 * i).collect()
    };
    let mut held: [Vec<u8>; 2] = [Vec::new(), Vec::new()];
    let mut most = 0;
    for k in 0..24 {
        let part = k % 2;
        for n in held[part].drain(..) {
            pl.off(part, n);
        }
        for n in chord(k) {
            pl.on(part, n);
        }
        held[part] = chord(k);
        for _ in 0..40 {
            assert!(
                pl.billed() <= STREAM_BUDGET_BPS.get(),
                "chord {k}: {} over",
                pl.billed()
            );
            most = most.max(pl.billed());
            pl.block();
        }
    }
    assert!(
        most * 10 > STREAM_BUDGET_BPS.get() * 9,
        "the chords fill the card: {most}"
    );
}

/// The first note above `from` whose bill `ok` takes, on `p` (no bend).
fn first_note(from: u8, p: &TapeEngineParams, ok: impl Fn(u32) -> bool) -> u8 {
    (from..120)
        .find(|&n| ok(bill_of(p, n, 0)))
        .expect("a note the card's arithmetic allows")
}

/// I1 (private #1086's review): a MONO retrigger that needs room never lands on
/// another Part's fade: its old note would hold on, two voices on a MONO
/// Part. Refused; the Part keeps its one voice.
#[test]
fn a_mono_retrigger_never_doubles_onto_a_fade() {
    use chimera_core::part::PartMode;
    let whole = held_plain(&sine(RATE, 300.0, FRAMES), RATE);
    let (rings, third) = rings();
    let st = Stream::new(&rings, &third, &whole, 0);
    let p = TapeEngineParams {
        tape: 0.0,
        ..one_hold()
    };
    let src = OneSource::new(&st.card.held(&[0], HF));
    let mut pl = Played::new(st, src, &[(0, p), (1, p)]);
    pl.rig.shared.parts[0].mix.set_mode(PartMode::Mono);
    for n in 50..56 {
        pl.on(1, n);
    }
    pl.on(0, 48);
    for _ in 0..4 {
        pl.block();
    }
    let d = pl.voice_of(1, 50).unwrap();
    pl.rig.inst.steal_for_test(d);
    let mono = pl.voice_of(0, 48).unwrap();
    let bills = pl.rig.inst.stream_bills();
    let (bd, bm) = (bills[d].unwrap().get(), bills[mono].unwrap().get());
    let (used, budget) = (pl.billed(), STREAM_BUDGET_BPS.get());
    // Not on its own ring; but behind the fade it would fit.
    let n = first_note(49, &p, |b| {
        used - bm + b.max(bm) > budget && used - bd + b.max(bd) <= budget
    });
    pl.on(0, n);
    let slots = pl.rig.inst.allocator().slots();
    let part0 = slots
        .iter()
        .filter(|s| s.part() == Some(PartId::ALL[0]) && !s.is_free() && !s.dying())
        .count();
    assert_eq!(part0, 1, "one voice on the MONO Part");
    assert_ne!(pl.voice_of(0, n), Some(d), "never on Part 2's fade");
}

/// I1 (private #1086's review): a Part at its cap (ADR 0281) never takes another
/// Part's fade for a note: that would be a voice over its cap.
#[test]
fn a_capped_part_never_takes_another_parts_fade() {
    use chimera_core::voice_limit::{Asked, MaxVoices, VoiceCap};
    let whole = held_plain(&sine(RATE, 300.0, FRAMES), RATE);
    let (rings, third) = rings();
    let st = Stream::new(&rings, &third, &whole, 0);
    let p = TapeEngineParams {
        tape: 0.0,
        ..one_hold()
    };
    let src = OneSource::new(&st.card.held(&[0], HF));
    let mut pl = Played::new(st, src, &[(0, p), (1, p)]);
    pl.rig.shared.parts[0].mix.set_voices(Asked {
        max: MaxVoices::Cap(VoiceCap::new(1).unwrap()),
        reserve: chimera_core::voice_limit::Reserve::NONE,
    });
    for n in 50..56 {
        pl.on(1, n);
    }
    pl.on(0, 48);
    for _ in 0..4 {
        pl.block();
    }
    let d = pl.voice_of(1, 50).unwrap();
    pl.rig.inst.steal_for_test(d);
    let own = pl.voice_of(0, 48).unwrap();
    let bills = pl.rig.inst.stream_bills();
    let (bd, bo) = (bills[d].unwrap().get(), bills[own].unwrap().get());
    let (used, budget) = (pl.billed(), STREAM_BUDGET_BPS.get());
    let n = first_note(49, &p, |b| {
        used + b > budget && used - bd + b.max(bd) <= budget && used - bo + b.max(bo) > budget
    });
    pl.on(0, n);
    assert_ne!(pl.voice_of(0, n), Some(d), "never on Part 2's fade");
    let part0 = pl
        .rig
        .inst
        .allocator()
        .slots()
        .iter()
        .filter(|s| s.part() == Some(PartId::ALL[0]) && !s.is_free() && !s.dying())
        .count();
    assert!(part0 <= 1, "{part0} voices on a Part capped at 1");
}

/// private #595 (b): a note started while its source moves is admitted once it
/// reads, and plays from where tape time has reached, as the same note
/// started on time does.
#[test]
fn a_note_on_a_moving_source_plays_once_it_reads() {
    let whole = held_plain(&sine(RATE, 300.0, FRAMES), RATE);
    let p = TapeEngineParams {
        tape: 0.0,
        age: 0.0,
        ..one_hold()
    };
    let run = |wait: usize| {
        let (rings, third) = rings();
        let st = Stream::new(&rings, &third, &whole, 0);
        let src = OneSource::new(&st.card.held(&[0], HF));
        let mut pl = Played::new(st, src, &[(0, p)]);
        if wait > 0 {
            pl.src.close();
        }
        pl.on(0, 60);
        let mut bus = Vec::new();
        for k in 0..80 {
            if k == wait && wait > 0 {
                assert_eq!(pl.billed(), 0, "unbilled while it moves");
                pl.src.open();
            }
            pl.block();
            bus.extend_from_slice(pl.rig.inst.part_bus(0));
        }
        assert!(pl.billed() > 0, "admitted once it reads");
        bus
    };
    let (on_time, late) = (run(0), run(10));
    assert!(late[..10 * BLOCK_SIZE].iter().all(|&y| y == 0.0));
    let worst = (20 * BLOCK_SIZE..late.len())
        .map(|i| (late[i] - on_time[i]).abs())
        .fold(0.0, f32::max);
    assert!(worst < 0.02, "{worst} off tape time");
}

/// A streamed note that waits on its moving source past its own end is
/// over when the gate opens (`catch_up`): no cursor starts on it, so the
/// ring never names its stream nor is asked for a slot.
#[test]
fn a_note_that_waited_past_its_end_starts_no_stream() {
    const SHORT: u32 = 48_000;
    let whole = held_plain(&sine(RATE, 300.0, SHORT), RATE);
    let (rings, third) = rings();
    let mut st = Stream::new(&rings, &third, &whole, 0);
    let mut src = OneSource::new(&st.card.held(&[0], HF));
    let p = TapeEngineParams {
        tape: 0.0,
        age: 0.0,
        ..one_hold()
    };
    let mut slot = MaybeUninit::uninit();
    let e = deck(&mut slot);
    let mut b = [0.0; BLOCK_SIZE];
    src.close();
    // At ROOT a 24 kHz source plays half a frame a sample: past its end
    // well inside this many blocks.
    let wait = 2 * SHORT as usize / BLOCK_SIZE + 20;
    for k in 0..wait {
        st.with(V, |port| {
            if k == 0 {
                e.start(60, &p, &src.view(), SR, Some(port));
            }
            e.play(&mut b, &p, &src.view(), SR, Some(port));
        });
        st.now += 1;
    }
    assert!(e.is_active() && !e.streams(), "gated");
    src.open();
    st.with(V, |port| e.play(&mut b, &p, &src.view(), SR, Some(port)));
    assert!(!e.is_active() && !e.streams(), "over on its first block");
    assert!(b.iter().all(|&y| y == 0.0));
    assert_eq!(rings.source(V), None, "no stream named on the ring");
    assert_eq!(rings.wants().count(), 0, "no slot asked");
}

/// WALK FORWARD with TRON on at LENGTH 0: 0.25 s of tape.
fn tron_short() -> TapeEngineParams {
    TapeEngineParams {
        tron: chimera_core::dsp::tape_engine::Tron::On,
        size: 0.0,
        ..one_hold()
    }
}

/// private #760: a streamed TRON note that waited on its moving source plays
/// only what is left of its tape: it runs out when the same note started on
/// time does.
#[test]
fn a_tron_note_that_waited_runs_out_on_time() {
    let whole = held_plain(&sine(RATE, 300.0, FRAMES), RATE);
    let params = tron_short();
    let run = |wait: usize| {
        let (rings, third) = rings();
        let st = Stream::new(&rings, &third, &whole, 0);
        let src = OneSource::new(&st.card.held(&[0], HF));
        let mut pl = Played::new(st, src, &[(0, params)]);
        if wait > 0 {
            pl.src.close();
        }
        pl.on(0, 60);
        let mut bus = Vec::new();
        for block in 0..400 {
            if block == wait && wait > 0 {
                pl.src.open();
            }
            pl.block();
            bus.extend_from_slice(pl.rig.inst.part_bus(0));
        }
        bus.iter()
            .rposition(|sample| sample.abs() > 1e-3)
            .unwrap_or(0)
    };
    let (on_time, late) = (run(0), run(40));
    assert!(on_time > 0, "the note plays");
    assert!(
        late.abs_diff(on_time) <= BLOCK_SIZE,
        "late note ends at {late}, on time at {on_time}"
    );
}

/// Where a TRON note on a source whole in RAM last sounds, the source
/// moving for its first `wait` blocks.
fn tron_ram_end(wait: usize) -> usize {
    // 2 s held whole; FRAMES (30 s) gives no row here.
    let whole = held_plain(&sine(RATE, 300.0, 48_000), RATE);
    let mut src = OneSource::new(&whole);
    let params = tron_short();
    let mut slot = MaybeUninit::uninit();
    let engine = deck(&mut slot);
    let mut buf = [0.0; BLOCK_SIZE];
    if wait > 0 {
        src.close();
    }
    engine.start(60, &params, &src.view(), SR, None);
    let mut out = Vec::new();
    for block in 0..400 {
        if block == wait && wait > 0 {
            src.open();
        }
        engine.play(&mut buf, &params, &src.view(), SR, None);
        out.extend_from_slice(&buf);
    }
    out.iter()
        .rposition(|sample| sample.abs() > 1e-3)
        .unwrap_or(0)
}

/// A TRON note that waited on a moving source whole in RAM runs out on
/// time too, as a streamed one does (private #760). It starts from the
/// strip's start, not where tape time reached, so its fade crosses the
/// floor at another phase of the sine: two blocks' grace, against the 40
/// it would run over.
#[test]
fn a_tron_note_on_a_ram_source_that_waited_runs_out_on_time() {
    let (on_time, late) = (tron_ram_end(0), tron_ram_end(40));
    assert!(on_time > 0, "the note plays");
    assert!(
        late.abs_diff(on_time) <= 2 * BLOCK_SIZE,
        "late note ends at {late}, on time at {on_time}"
    );
}

/// private #760: one that waited past its whole tape is over when the gate
/// opens: no cursor starts on it.
#[test]
fn a_tron_note_that_waited_past_its_tape_starts_no_stream() {
    let whole = held_plain(&sine(RATE, 300.0, FRAMES), RATE);
    let (rings, third) = rings();
    let mut st = Stream::new(&rings, &third, &whole, 0);
    let mut src = OneSource::new(&st.card.held(&[0], HF));
    let params = tron_short();
    let mut slot = MaybeUninit::uninit();
    let engine = deck(&mut slot);
    let mut buf = [0.0; BLOCK_SIZE];
    src.close();
    // 0.25 s of tape, and a few blocks more.
    let wait = SR as usize / 4 / BLOCK_SIZE + 4;
    for block in 0..wait {
        st.with(V, |port| {
            if block == 0 {
                engine.start(60, &params, &src.view(), SR, Some(port));
            }
            engine.play(&mut buf, &params, &src.view(), SR, Some(port));
        });
        st.now += 1;
    }
    assert!(engine.is_active() && !engine.streams(), "gated");
    src.open();
    st.with(V, |port| {
        engine.play(&mut buf, &params, &src.view(), SR, Some(port))
    });
    assert!(
        !engine.is_active() && !engine.streams(),
        "over on its first block"
    );
    assert!(buf.iter().all(|&sample| sample == 0.0));
    assert_eq!(rings.source(V), None, "no stream named on the ring");
}

/// private #595 (b): one that doesn't fit when its source reads is refused, the
/// voice freed, counted; the held notes play on.
#[test]
fn a_late_note_that_doesnt_fit_is_refused() {
    let whole = held_plain(&sine(RATE, 300.0, FRAMES), RATE);
    let (rings, third) = rings();
    let st = Stream::new(&rings, &third, &whole, 0);
    let p = TapeEngineParams {
        tape: 0.0,
        ..one_hold()
    };
    let src = OneSource::new(&st.card.held(&[0], HF));
    let mut pl = Played::new(st, src, &[(0, p)]);
    pl.wheel_up();
    let bend = pl.rig.shared.parts[0].mix.bend;
    let held: u32 = (51..58).map(|n| bill_of(&p, n, bend)).sum();
    assert!(held + bill_of(&p, 72, bend) > STREAM_BUDGET_BPS.get());
    for n in 51..58 {
        pl.on(0, n);
    }
    pl.src.close();
    pl.on(0, 72);
    let late = pl.voice_of(0, 72).unwrap();
    for _ in 0..3 {
        pl.block();
    }
    pl.src.open();
    for _ in 0..10 {
        pl.block();
    }
    assert_eq!(pl.st.card.stats.late_refused.load(Ordering::Relaxed), 1);
    assert!(pl.rig.inst.allocator().slots()[late].is_free(), "freed");
    assert_eq!(pl.billed(), held);
    for n in 51..58 {
        assert!(
            pl.rig.inst.active()[pl.voice_of(0, n).unwrap()],
            "{n} plays on"
        );
    }
}

/// SLICE NOTE plays every key at ROOT: a glide moves no pitch, held whole
/// or streamed.
#[test]
#[ignore = "SLICE is on hold (ADR 0199, tape-slice, #748): no note plays it until it returns"]
fn a_slice_note_glide_holds_pitch() {
    for streamed in [false, true] {
        let whole = held_plain(&sine(RATE, 300.0, FRAMES), RATE);
        let (rings, third) = rings();
        let st = Stream::new(&rings, &third, &whole, 0);
        let p = TapeEngineParams {
            slice: SliceCode::NOTE,
            ..one_hold()
        };
        let row = if streamed {
            st.card.held(&[0], HF)
        } else {
            held_plain(&sine(RATE, 300.0, 24_000), RATE)
        };
        let src = OneSource::new(&row);
        let mut pl = Played::new(st, src, &[(0, p)]);
        pl.rig.shared.parts[0].mix.set_mode(PartMode::Mono);
        pl.rig.shared.parts[0].params.pitch.steal = Steal::Glide;
        pl.on(0, 60);
        for _ in 0..5 {
            pl.block();
        }
        pl.on(0, 67);
        let v = pl.voice_of(0, 67).expect("the glide takes 60's voice");
        for k in 0..20 {
            pl.block();
            let EngineSlot::Tape(t) = pl.rig.inst.voice(v).slot() else {
                panic!("a TAPE voice");
            };
            assert_eq!(t.slide(), 1.0, "streamed {streamed} block {k}");
        }
    }
}

/// private #594: admission sheds a released voice for a note on its own Part,
/// whose SOURCE changed since; the note queues behind the shed's fade. The
/// fade reads its own file's length, so it fades rather than stops.
#[test]
fn a_fading_note_reads_its_own_source_length() {
    let whole = held_plain(&sine(RATE, 300.0, FRAMES), RATE);
    let (rings, third) = rings();
    let st = Stream::new(&rings, &third, &whole, 0);
    let p = TapeEngineParams {
        tape: 0.2,
        ..one_hold()
    };
    let held = st.card.held(&[0], HF);
    let (src, other) = OneSource::with(&held, &held);
    let mut pl = Played::new(st, src, &[(0, p), (1, p)]);
    pl.short = Some(other);
    pl.wheel_up();
    let bend = pl.rig.shared.parts[0].mix.bend;
    let eight: u32 = (50..58).map(|n| bill_of(&p, n, bend)).sum();
    assert!(
        eight <= STREAM_BUDGET_BPS.get() && eight + bill_of(&p, 63, bend) > STREAM_BUDGET_BPS.get()
    );
    pl.on(0, 57);
    for n in 50..57 {
        pl.on(1, n);
    }
    let victim = pl.voice_of(0, 57).unwrap();
    let mut bus = Vec::new();
    for k in 0..64 {
        match k {
            5 => pl.off(0, 57),
            60 => {
                pl.rig.shared.parts[0].source = Some(other);
                pl.on(0, 63);
                assert_eq!(pl.voice_of(0, 63), Some(victim), "the shed takes it");
            }
            _ => {}
        }
        pl.block();
        bus.extend_from_slice(pl.rig.inst.part_bus(0));
    }
    let step = |x: &[f32]| {
        x.windows(2)
            .map(|d| (d[1] - d[0]).abs())
            .fold(0.0, f32::max)
    };
    let steady = step(&bus[10 * BLOCK_SIZE..60 * BLOCK_SIZE]);
    assert!(steady > 1e-3, "the victim sounds");
    let worst = step(&bus[59 * BLOCK_SIZE..]);
    assert!(worst <= 4.0 * steady, "step {worst} over 4 x {steady}");
}
