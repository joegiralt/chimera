// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// The voice's ring slots once it plays no stream.
fn ring_empty(pl: &mut Played<'_>, v: usize) -> bool {
    use chimera_core::stream::slot::SlotState;
    use chimera_core::stream::units::SlotIdx;
    let turn = pl.st.audio.turn();
    SlotIdx::ALL
        .iter()
        .all(|&s| turn.seen(StreamVoice::ALL[v], s) == SlotState::Empty)
}

/// private #586: a killed voice (a project load's fade) drops its ring's slots
/// once its fade ends.
#[test]
fn a_killed_voice_drops_its_slots() {
    let whole = held_plain(&sine(RATE, 300.0, FRAMES), RATE);
    let (rings, third) = rings();
    let st = Stream::new(&rings, &third, &whole, 0);
    let src = OneSource::new(&st.card.held(&[0], HF));
    let mut pl = Played::new(st, src, &[(0, one_hold())]);
    pl.on(0, 60);
    let v = pl.voice_of(0, 60).unwrap();
    for _ in 0..20 {
        pl.block();
    }
    assert!(!ring_empty(&mut pl, v), "it streams");
    pl.rig.inst.kill_all();
    for _ in 0..6 {
        pl.block();
    }
    assert!(!pl.rig.inst.active()[v]);
    assert!(ring_empty(&mut pl, v), "every slot dropped");
}

/// private #586: a voice whose next note plays another engine drops its slots
/// once the old note's fade ends.
#[test]
fn an_engine_change_drops_the_slots() {
    let whole = held_plain(&sine(RATE, 300.0, FRAMES), RATE);
    let (rings, third) = rings();
    let st = Stream::new(&rings, &third, &whole, 0);
    let src = OneSource::new(&st.card.held(&[0], HF));
    let mut pl = Played::new(st, src, &[(0, one_hold())]);
    pl.on(0, 60);
    let v = pl.voice_of(0, 60).unwrap();
    for _ in 0..20 {
        pl.block();
    }
    assert!(!ring_empty(&mut pl, v), "it streams");
    *pl.rig.shared.parts[0].params = init_params(EngineType::Algo);
    pl.on(0, 60);
    assert_eq!(pl.voice_of(0, 60), Some(v), "the re-strike takes it");
    for _ in 0..6 {
        pl.block();
    }
    assert!(pl.rig.inst.active()[v], "ALGO plays on it");
    assert!(ring_empty(&mut pl, v), "every slot dropped");
}

/// A block with no port ends a streamed note there and its stream with it
/// (private #697 H1): `streams` reads false, so the instrument drops the voice's
/// ring (`run_block`'s rule after each voice), with no cursor left to stop.
#[test]
fn a_portless_block_ends_the_stream() {
    use chimera_core::stream::slot::SlotState;
    use chimera_core::stream::units::SlotIdx;
    let whole = held_plain(&sine(RATE, 300.0, FRAMES), RATE);
    let (rings, third) = rings();
    let mut st = Stream::new(&rings, &third, &whole, 0);
    let mut src = OneSource::new(&st.card.held(&[0], HF));
    let p = one_hold();
    let mut slot = MaybeUninit::uninit();
    let e = deck(&mut slot);
    let mut b = [0.0; BLOCK_SIZE];
    for k in 0..20 {
        st.serve();
        st.with(V, |port| {
            if k == 0 {
                e.start(60, &p, &src.view(), SR, Some(port));
            }
            e.play(&mut b, &p, &src.view(), SR, Some(port));
        });
        st.now += 1;
    }
    let empty = |st: &mut Stream<'_>| {
        let turn = st.audio.turn();
        SlotIdx::ALL
            .iter()
            .all(|&s| turn.seen(V, s) == SlotState::Empty)
    };
    assert!(e.streams() && e.is_active(), "it streams");
    assert!(!empty(&mut st), "its ring holds slots");
    e.play(&mut b, &p, &src.view(), SR, None);
    assert!(b.iter().all(|&y| y == 0.0), "nothing plays");
    assert!(
        !e.is_active() && !e.streams(),
        "the note and its stream end"
    );
    if !e.streams() {
        let mut turn = st.audio.turn();
        for s in SlotIdx::ALL {
            turn.cancel(V, s);
        }
    }
    assert!(empty(&mut st), "the ring dropped");
}

/// A shell's whole block through the voices' ports (`run_block_ported`):
/// a note the drain hands it starts streamed on its port, and the render
/// reads on through it.
#[test]
fn a_ported_block_starts_and_plays_a_streamed_note() {
    let whole = held_plain(&sine(RATE, 300.0, FRAMES), RATE);
    let (rings, third) = rings();
    let st = Stream::new(&rings, &third, &whole, 0);
    let src = OneSource::new(&st.card.held(&[0], HF));
    let mut pl = Played::new(st, src, &[(0, one_hold())]);
    let mut heard = 0.0f32;
    for k in 0..20 {
        pl.st.serve();
        let frames = pl.st.card.frames();
        let lookup = move |_: SourceId| Some(frames);
        let mut s = Streams {
            audio: &mut pl.st.audio,
            card: StreamCard {
                frames: &lookup,
                now: AudioBlocks::new(pl.st.now),
                bus: &pl.st.card.bus,
                stats: &pl.st.card.stats,
                pend: || {},
                loud: Default::default(),
            },
        };
        let rig = &mut pl.rig;
        let channel = rig.shared.parts[0].mix.channel;
        rig.inst.run_block_ported(
            pl.src.token(),
            (&mut rig.fx, &mut rig.dac, &mut rig.scope),
            &rig.shared,
            &mut s,
            |inst, reads, ports| {
                if k == 0 {
                    let ev = NoteEvent {
                        channel,
                        note: MidiNote::new(60).unwrap(),
                        kind: NoteKind::On(Velocity::DEFAULT),
                    };
                    inst.handle_streamed(ev, &rig.shared, NoteOrigin::Live, reads, ports);
                }
            },
        );
        pl.st.now += 1;
        heard = heard.max(rig.inst.part_bus(0).iter().fold(0.0, |m, y| m.max(y.abs())));
    }
    assert_eq!(pl.rig.inst.streaming().map(|c| c.get()), Some(1));
    assert!(heard > 0.1, "it plays: {heard}");
    assert!(pl.st.card.claims() > 0, "read through its ring");
}

/// One run of `quiet_fades_and_returns`: a streamed note on Part 0, ALGO
/// on Part 1; with `quiet`, a write's quiet asked at block `ASK` and
/// settled at `OFF`. Each block's Part 0 and Part 1 buses, and the block
/// the quiet was held.
fn quiet_run(quiet: bool) -> (Vec<f32>, Vec<f32>, Option<u32>) {
    const ASK: u32 = 100;
    const OFF: u32 = 200;
    let whole = held_plain(&sine(RATE, 300.0, FRAMES), RATE);
    let (rings, third) = rings();
    let st = Stream::new(&rings, &third, &whole, 0);
    let src = OneSource::new(&st.card.held(&[0], HF));
    let mut pl = Played::new(st, src, &[(0, one_hold())]);
    *pl.rig.shared.parts[1].params = init_params(EngineType::Algo);
    pl.on(0, 60);
    pl.on(1, 64);
    let (mut tape, mut ram, mut held) = (Vec::new(), Vec::new(), None);
    for k in 0..400 {
        let bus = &pl.st.card.bus;
        if quiet && k == ASK {
            bus.ask_quiet(Ms(k));
        }
        if quiet && k == OFF {
            assert!(bus.settle(Ms(k)).is_some(), "settles");
        }
        pl.block();
        if held.is_none() && pl.st.card.bus.quiet() == Quiet::Held {
            held = Some(k);
        }
        tape.extend_from_slice(pl.rig.inst.part_bus(0));
        ram.extend_from_slice(pl.rig.inst.part_bus(1));
    }
    (tape, ram, held)
}

/// Decision 8: a write's quiet fades the streamed voice to 0 within
/// `QUIET_FADE` and two blocks, and the audio holds it; the RAM voice is
/// bit-identical to a run without quiet; on release the stream re-asks
/// from where tape time reached and fades back in, click-free, onto the
/// run without quiet.
#[test]
fn quiet_fades_and_returns() {
    let (tape, ram, held) = quiet_run(true);
    let (tape0, ram0, _) = quiet_run(false);
    assert!(ram0.iter().any(|&y| y != 0.0), "ALGO plays");
    assert_eq!(ram, ram0, "the RAM voice untouched");

    let b = BLOCK_SIZE;
    let by = 100 + QUIET_FADE.get() as usize / b + 2;
    let held = held.expect("held") as usize;
    let faded = 100 + QUIET_FADE.get() as usize / b;
    assert!(
        (faded..by).contains(&held),
        "held at block {held}, not once faded"
    );
    let peak = |x: &[f32]| x.iter().fold(0.0f32, |m, y| m.max(y.abs()));
    // The deck's gain is 0 by `by`: what's left is the voice chain's own
    // tail, 40 dB down and only falling.
    let playing = peak(&tape[99 * b..100 * b]);
    assert!(playing > 0.1, "it played");
    let tail: Vec<f32> = (by..200).map(|k| peak(&tape[k * b..(k + 1) * b])).collect();
    assert!(tail[0] < playing / 100.0, "{} at block {by}", tail[0]);
    assert!(
        tail.windows(2).all(|t| t[1] <= t[0]),
        "only falling: {tail:?}"
    );

    let step = |x: &[f32]| {
        x.windows(2)
            .map(|d| (d[1] - d[0]).abs())
            .fold(0.0, f32::max)
    };
    let steady = step(&tape0[50 * b..100 * b]);
    let worst = step(&tape[60 * b..]);
    assert!(worst <= 4.0 * steady, "step {worst} over 4 x {steady}");
    // Back where tape time reached: the run without quiet, once faded in.
    // A frame off would differ by ~0.1 (300 Hz at 24 kHz); the chain's
    // settling leaves ~1e-3.
    let off = tape[300 * b..]
        .iter()
        .zip(&tape0[300 * b..])
        .fold(0.0f32, |m, (y, y0)| m.max((y - y0).abs()));
    assert!(off < 1e-2, "off the unquieted run by {off}");
}
