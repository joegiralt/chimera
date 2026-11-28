// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// One run of `fault_starves_and_recovers`: a streamed note on Part 0 and
/// ALGO on Part 1; the card's next `fails` reads fail from block 100. Once
/// the card faults, a streamed note-on on Part 2, then the fault cleared
/// (the UI's re-init and mount) `CLEAR` blocks later and the note again.
struct FaultRun {
    tape: Vec<f32>,
    ram: Vec<f32>,
    fault_at: Option<usize>,
    /// Voices booked before and after the note-on under the fault.
    booked: (usize, usize),
    refused: u32,
    /// Part 2's note after the clear plays.
    again: bool,
    claims: u32,
    underruns: u32,
}

const CLEAR: usize = 100;

fn fault_run(fails: u32) -> FaultRun {
    let whole = held_plain(&sine(RATE, 300.0, FRAMES), RATE);
    let (rings, third) = rings();
    let st = Stream::new(&rings, &third, &whole, 0);
    let src = OneSource::new(&st.card.held(&[0], HF));
    let mut pl = Played::new(st, src, &[(0, one_hold()), (2, one_hold())]);
    *pl.rig.shared.parts[1].params = init_params(EngineType::Algo);
    pl.on(0, 60);
    pl.on(1, 64);
    let mut run = FaultRun {
        tape: Vec::new(),
        ram: Vec::new(),
        fault_at: None,
        booked: (0, 0),
        refused: 0,
        again: false,
        claims: 0,
        underruns: 0,
    };
    for k in 0..600 {
        if k == 100 {
            pl.st.card.fail_next(fails);
        }
        match run.fault_at.map(|f| k - f) {
            Some(20) => {
                run.booked.0 = pl.booked();
                pl.on(2, 67);
                run.booked.1 = pl.booked();
                run.refused = pl.rig.inst.allocator().refused();
            }
            Some(CLEAR) => pl.st.card.bus.set_fault(CardFault::Clear),
            Some(d) if d == CLEAR + 20 => pl.on(2, 67),
            Some(d) if d == CLEAR + 60 => {
                run.again = pl.rig.inst.streaming().map(|c| c.get()) == Some(2)
            }
            _ => {}
        }
        pl.block();
        if run.fault_at.is_none() && pl.st.card.bus.fault() == CardFault::Read {
            run.fault_at = Some(k);
        }
        run.tape.extend_from_slice(pl.rig.inst.part_bus(0));
        run.ram.extend_from_slice(pl.rig.inst.part_bus(1));
    }
    run.claims = pl.st.card.claims();
    run.underruns = pl.st.card.stats.underruns.load(Ordering::Relaxed);
    run
}

fn worst_step(x: &[f32]) -> f32 {
    x.windows(2)
        .map(|d| (d[1] - d[0]).abs())
        .fold(0.0, f32::max)
}

/// C1, I2: a read that fails twice (a retry, then the fault) drops every
/// stream out over `DROP_FADE`; a streamed note-on under the fault is
/// refused before a voice is booked; the RAM voice plays on untouched;
/// the fault cleared, the stream fades back in where tape time reached,
/// and new streamed notes play. Nothing steps more than 4× steady state.
#[test]
fn fault_starves_and_recovers() {
    let r = fault_run(2);
    let ok = fault_run(0);
    assert_eq!(ok.fault_at, None);
    let at = r.fault_at.expect("the card faulted");
    assert!(at > 100, "only after the reads failed");
    assert_eq!(r.ram, ok.ram, "the RAM voice untouched");

    let b = BLOCK_SIZE;
    let peak = |x: &[f32]| x.iter().fold(0.0f32, |m, y| m.max(y.abs()));
    let playing = peak(&r.tape[(at - 1) * b..at * b]);
    assert!(playing > 0.1, "it played");
    // The deck's gain is 0 within `DROP_FADE` and a block: what's left is
    // the voice chain's own tail, only falling.
    let by = at + 1 + DROP_FADE.get() as usize / b + 1;
    let tail: Vec<f32> = (by..at + CLEAR)
        .map(|k| peak(&r.tape[k * b..(k + 1) * b]))
        .collect();
    assert!(tail[0] < playing / 10.0, "{} at block {by}", tail[0]);
    assert!(tail.windows(2).all(|t| t[1] <= t[0]), "only falling");

    assert_eq!(r.booked.1, r.booked.0, "refused before allocation");
    assert!(r.refused > 0, "counted");
    assert!(r.again, "a streamed note plays once cleared");

    let steady = worst_step(&ok.tape[50 * b..100 * b]);
    let worst = worst_step(&r.tape[60 * b..]);
    assert!(worst <= 4.0 * steady, "step {worst} over 4 x {steady}");
    // Back where tape time reached: the run without a fault, once the
    // chain settles (`quiet_fades_and_returns`'s bound).
    let back = (at + CLEAR + 100) * b;
    let off = r.tape[back..(at + CLEAR + 150) * b]
        .iter()
        .zip(&ok.tape[back..])
        .fold(0.0f32, |m, (y, y0)| m.max((y - y0).abs()));
    assert!(off < 1e-2, "off the run without a fault by {off}");
}

/// One CRC error is read again at once: no fault, no drop-out, the same
/// output bit for bit, one claim more.
#[test]
fn one_crc_error_retries_silently() {
    let r = fault_run(1);
    let ok = fault_run(0);
    assert_eq!(r.fault_at, None, "no fault");
    assert_eq!(r.underruns, 0);
    assert_eq!(r.claims, ok.claims + 1, "read again");
    assert_eq!(r.tape, ok.tape);
}

/// A chunk that won't de-frame is counted and faults the card, unretried.
#[test]
fn frame_error_counts() {
    let whole = held_plain(&sine(RATE, 300.0, FRAMES), RATE);
    let (rings, third) = rings();
    let st = Stream::new(&rings, &third, &whole, 0);
    let src = OneSource::new(&st.card.held(&[0], HF));
    let mut pl = Played::new(st, src, &[(0, one_hold())]);
    pl.on(0, 60);
    for k in 0..300 {
        if k == 100 {
            pl.st.card.garble_next();
        }
        pl.block();
    }
    let s = &pl.st.card.stats;
    assert_eq!(s.frame_errors.load(Ordering::Relaxed), 1);
    assert_eq!(pl.st.card.bus.fault(), CardFault::Read);
}

/// private #609 (I1): a LOOP bed over a cluster of 9 rotted chunks, for several
/// laps. The card is blamed for the first two failures (each a fault and a
/// re-init); their second failures condemn the file, and from then on no
/// lap faults or reads a bad chunk again: the voice drops out over them
/// and comes back each lap.
#[test]
fn a_rotted_cluster_in_a_loop_faults_twice_then_never() {
    let whole = held_plain(&sine(RATE, 300.0, FRAMES), RATE);
    let p = TapeEngineParams {
        size: 1.0,
        position: 0.0,
        xfade: 0.0,
        drag: FADE_HOLD,
        tape: 0.0,
        age: 0.0,
        ..params(Direction::Loop, 0.0, 0.05)
    };
    let ws = window_start(p.start, FILE);
    let we = window_end(ws, p.end, FRAMES, HZ);
    let b = Bounds::of(ws, we, sizing(&p), HZ);
    let lap = (b.frames() / 32) as usize;
    let (rings, third) = rings();
    let mut st = Stream::new(&rings, &third, &whole, 0);
    st.card.rot_chunks(2..11);
    let src = OneSource::new(&st.card.held(&heads_at(&p, FRAMES, 60), HF));
    let mut pl = Played::new(st, src, &[(0, p)]);
    pl.on(0, 60);
    let mut faults = Vec::new();
    let mut cleared_at = None;
    let mut level = Vec::new();
    for k in 0..5 * lap {
        let was = pl.st.card.bus.fault();
        pl.block();
        if was == CardFault::Clear && pl.st.card.bus.fault() == CardFault::Read {
            faults.push(k);
            cleared_at = Some(k + 10);
        }
        // The UI's re-init and mount, a few blocks on.
        if cleared_at == Some(k) {
            pl.st.card.bus.set_fault(CardFault::Clear);
        }
        let x = pl.rig.inst.part_bus(0);
        level.push(x.iter().fold(0.0f32, |m, y| m.max(y.abs())));
    }
    let stats = &pl.st.card.stats;
    eprintln!(
        "DBG lap {lap} faults {faults:?} fe {} un {}",
        stats.frame_errors.load(Ordering::Relaxed),
        stats.unreadable.load(Ordering::Relaxed)
    );
    assert_eq!(
        faults.len(),
        2,
        "two suspects, then the verdict: {faults:?}"
    );
    assert!(faults[1] < lap, "both in the first lap");
    assert_eq!(
        stats.frame_errors.load(Ordering::Relaxed),
        4,
        "each read twice"
    );
    assert_eq!(pl.st.card.bus.fault(), CardFault::Clear);
    // Every later lap still plays (its good chunks and heads) and drops out.
    for l in 2..5 {
        let w = &level[l * lap..(l + 1) * lap];
        assert!(w.iter().any(|&x| x > 0.1), "lap {l} plays");
        assert!(w.iter().any(|&x| x < 0.05), "lap {l} drops out");
    }
}

/// M1 (private #761): a LOOP bed over a bad sector, whose every read answers an
/// error token, for several laps. The card faults once for it (the token
/// read again, then the fault and the UI's re-init and mount); its next
/// failure, after the re-init, is the chunk's: passed over, so no later
/// lap faults or remounts again, and the voice drops out over it and
/// comes back each lap.
#[test]
fn a_bad_sector_in_a_loop_faults_once_then_never() {
    let whole = held_plain(&sine(RATE, 300.0, FRAMES), RATE);
    let p = TapeEngineParams {
        size: 1.0,
        position: 0.0,
        xfade: 0.0,
        drag: FADE_HOLD,
        tape: 0.0,
        age: 0.0,
        ..params(Direction::Loop, 0.0, 0.05)
    };
    let ws = window_start(p.start, FILE);
    let we = window_end(ws, p.end, FRAMES, HZ);
    let b = Bounds::of(ws, we, sizing(&p), HZ);
    let lap = (b.frames() / 32) as usize;
    let (rings, third) = rings();
    let mut st = Stream::new(&rings, &third, &whole, 0);
    st.card.bad_sectors(4..5);
    let src = OneSource::new(&st.card.held(&heads_at(&p, FRAMES, 60), HF));
    let mut pl = Played::new(st, src, &[(0, p)]);
    pl.on(0, 60);
    let (mut remounts, mut cleared_at) = (Vec::new(), None);
    let mut level = Vec::new();
    for k in 0..5 * lap {
        let was = pl.st.card.bus.fault();
        pl.block();
        if was == CardFault::Clear && pl.st.card.bus.fault() == CardFault::Read {
            cleared_at = Some(k + 10);
        }
        // The UI's re-init and mount, a few blocks on.
        if cleared_at == Some(k) {
            pl.st.card.bus.set_fault(CardFault::Clear);
            remounts.push(k);
        }
        let x = pl.rig.inst.part_bus(0);
        level.push(x.iter().fold(0.0f32, |m, y| m.max(y.abs())));
    }
    let stats = &pl.st.card.stats;
    assert_eq!(remounts.len(), 1, "one fault and remount: {remounts:?}");
    assert!(remounts[0] < lap, "in the first lap");
    assert_eq!(stats.frame_errors.load(Ordering::Relaxed), 0);
    assert!(stats.unreadable.load(Ordering::Relaxed) > 0, "passed over");
    assert_eq!(pl.st.card.bus.fault(), CardFault::Clear);
    for l in 2..5 {
        let w = &level[l * lap..(l + 1) * lap];
        assert!(w.iter().any(|&x| x > 0.1), "lap {l} plays");
        assert!(w.iter().any(|&x| x < 0.05), "lap {l} drops out");
    }
}

/// private #609: a rotted record faults the card the first time it fails to
/// de-frame (the card may have sent the wrong blocks); once the re-init
/// clears that, the same chunk failing again is the file's: no second
/// fault, counted, passed over. Only the voice reading it drops out over
/// the bad chunk and comes back past it; another stream plays on.
#[test]
fn a_rotted_chunk_drops_out_its_voice_not_the_card() {
    let whole = held_plain(&sine(RATE, 300.0, FRAMES), RATE);
    let (rings, third) = rings();
    let mut st = Stream::new(&rings, &third, &whole, 0);
    st.card.rot_chunks(4..5);
    let src = OneSource::new(&st.card.held(&[0], HF));
    let far = TapeEngineParams {
        start: 0.5,
        ..one_hold()
    };
    let mut pl = Played::new(st, src, &[(0, one_hold()), (2, far)]);
    pl.on(0, 60);
    pl.on(2, 60);
    let (mut faults, mut fault_at, mut cleared) = (0, None, None);
    let peak = |x: &[f32]| x.iter().fold(0.0f32, |m, y| m.max(y.abs()));
    let (mut near, mut far_out) = (Vec::new(), Vec::new());
    for k in 0..900 {
        let was = pl.st.card.bus.fault();
        pl.block();
        if was == CardFault::Clear && pl.st.card.bus.fault() == CardFault::Read {
            faults += 1;
            fault_at.get_or_insert(k);
        }
        // The UI's re-init and mount, a few blocks on.
        if fault_at.is_some_and(|f| k == f + 10) {
            pl.st.card.bus.set_fault(CardFault::Clear);
            cleared = Some(k);
        }
        near.push(peak(pl.rig.inst.part_bus(0)));
        far_out.push(peak(pl.rig.inst.part_bus(2)));
    }
    let stats = &pl.st.card.stats;
    assert_eq!(faults, 1, "the card faults once, for the first failure");
    assert_eq!(stats.frame_errors.load(Ordering::Relaxed), 2);
    assert!(stats.unreadable.load(Ordering::Relaxed) > 0, "passed over");
    assert_eq!(pl.st.card.bus.fault(), CardFault::Clear);
    // After the clear both play; then the near voice drops out over the
    // rotted chunk (to the voice chain's falling tail) while the far one
    // plays on, and the near one returns.
    let back = cleared.unwrap() + 30;
    let gap: Vec<usize> = (back..near.len()).filter(|&k| near[k] < 0.05).collect();
    assert!(
        gap.len() > 50,
        "dropped out over the chunk: {} blocks",
        gap.len()
    );
    let (&g0, &g1) = (gap.first().expect("a drop-out"), gap.last().unwrap());
    assert!(near[back] > 0.1, "playing again after the clear");
    // A few blocks of fade in, then playing to the end.
    assert!(
        near[g1 + 5..].iter().all(|&p| p > 0.1),
        "back past the chunk"
    );
    assert!(g1 + 5 < near.len() - 50, "back well before the end");
    assert!(
        far_out[g0..=g1].iter().all(|&p| p > 0.1),
        "the other stream plays through"
    );
}
