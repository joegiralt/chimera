// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// A script's START turn under the note's head (`streamed_equals_whole`).
const WARM: usize = usize::MAX;

fn noise(frames: u32) -> Vec<f32> {
    let mut rng = XorShift(0x5EED_0019);
    (0..frames)
        .map(|_| (rng.next_u32() as f32 / u32::MAX as f32) * 1.8 - 0.9)
        .collect()
}

/// A run's script: note-on at block 0, START turned at `turn` (the heads
/// re-staged for it), the note struck again at `again`.
#[derive(Clone, Copy)]
struct Script {
    p: TapeEngineParams,
    turned: Option<f32>,
    turn: usize,
    again: usize,
    blocks: usize,
}

/// The same script on the source held whole: too big for the arena, so
/// read straight, as `play` reads a row (`start` is `note_on`, `play` is
/// `render`, on the row's view).
fn render_whole(s: &Script, note: u8, whole: &[u8]) -> Vec<f32> {
    let v = SourceView::new(whole).unwrap();
    let mut slot = MaybeUninit::uninit();
    let e = deck(&mut slot);
    let mut p = s.p;
    let mut out = Vec::new();
    let mut b = [0.0; BLOCK_SIZE];
    for k in 0..s.blocks {
        if k == s.turn
            && let Some(st) = s.turned
        {
            p.start = st;
        }
        if k == 0 || k == s.again {
            e.note_on(note, &p, &v, SR);
        }
        e.render(&mut b, &p, &v, SR);
        out.extend_from_slice(&b);
    }
    out
}

/// The streamed render, its underruns, cold starts and faults, and the
/// reads the card took the block after the START turn.
fn render_streamed(s: &Script, note: u8, whole: &[u8]) -> (Vec<f32>, [u32; 4]) {
    let (rings, third) = rings();
    let mut st = Stream::new(&rings, &third, whole, 0);
    let row = |p: &TapeEngineParams| st.card.held(&heads_at(p, FRAMES, note), HF);
    let mut srcs = [OneSource::new(&row(&s.p)), OneSource::new(&row(&s.p))];
    if let Some(t) = s.turned {
        srcs[1] = OneSource::new(&row(&TapeEngineParams { start: t, ..s.p }));
    }
    let mut slot = MaybeUninit::uninit();
    let e = deck(&mut slot);
    let mut p = s.p;
    let mut out = Vec::new();
    let mut b = [0.0; BLOCK_SIZE];
    let mut row = 0;
    let mut turned = [0; 2];
    for k in 0..s.blocks {
        if k == s.turn
            && let Some(t) = s.turned
        {
            p.start = t;
            row = 1;
        }
        st.serve();
        if k == s.turn || k == s.turn + 1 {
            turned[k - s.turn] = st.card.claims();
        }
        let src = &mut srcs[row];
        st.with(V, |port| {
            if k == 0 || k == s.again {
                e.start(note, &p, &src.view(), SR, Some(port));
            }
            e.play(&mut b, &p, &src.view(), SR, Some(port));
        });
        out.extend_from_slice(&b);
        st.now += 1;
    }
    let n = |f: fn(&chimera_core::stream::stats::StreamStats) -> &core::sync::atomic::AtomicU32| {
        st.stat(|s| f(s).load(Ordering::Relaxed))
    };
    (
        out,
        [
            n(|s| &s.underruns),
            n(|s| &s.cold),
            n(|s| &s.unplanned),
            turned[1] - turned[0],
        ],
    )
}

/// The slice's key test: streamed with an on-time card, WALK ONE and LOOP
/// render bit for bit as the source held whole, TAPE and AGE on, across a
/// START turn that re-stages the heads mid-note and a note struck after
/// it. LOOP's short loop sits past the ring at the window's end (its start
/// doesn't move with START); the long loop's passes read the ring and wrap
/// onto the loop-start head. Warm: START nudged while the note still plays
/// its START head, whose re-staged copy still holds it, so the cursor starts
/// again on it (the card reads the ring anew) with no cold start.
#[test]
fn streamed_equals_whole() {
    let whole = held_plain(&noise(FRAMES), RATE);
    let scripts = [
        Script {
            p: params(Direction::Forward, 0.30, 1.0),
            turned: Some(0.29),
            turn: 600,
            again: 1_200,
            blocks: 2_000,
        },
        Script {
            p: TapeEngineParams {
                size: 0.0,
                position: 1.0,
                xfade: 0.5,
                ..params(Direction::Loop, 0.30, 0.31)
            },
            turned: Some(0.29),
            turn: 600,
            again: 1_200,
            blocks: 2_000,
        },
        Script {
            p: TapeEngineParams {
                size: 0.8,
                position: 1.0,
                xfade: 0.25,
                ..params(Direction::Loop, 0.30, 0.32)
            },
            turned: None,
            turn: 0,
            again: 2_400,
            blocks: 3_200,
        },
        Script {
            p: params(Direction::Forward, 0.30, 1.0),
            turned: Some(0.3001),
            turn: WARM,
            again: 1_200,
            blocks: 1_600,
        },
        Script {
            p: TapeEngineParams {
                size: 0.0,
                position: 1.0,
                xfade: 0.5,
                ..params(Direction::Loop, 0.30, 0.31)
            },
            turned: Some(0.3001),
            turn: WARM,
            again: 1_200,
            blocks: 1_600,
        },
    ];
    for (n, s) in scripts.iter().enumerate() {
        for note in [36, 48, 60, 72, 84, 96] {
            // A warm turn comes 200 frames into the note, under its head.
            let inc = 0.5 * 2f32.powf((f32::from(note) - 60.0) / 12.0);
            let warm = (200.0 / (64.0 * inc)).ceil() as usize + 1;
            let s = &Script {
                turn: if s.turn == WARM { warm } else { s.turn },
                ..*s
            };
            let w = render_whole(s, note, &whole);
            let (st, [under, cold, faults, reread]) = render_streamed(s, note, &whole);
            if s.turn == warm {
                assert!(reread >= 3, "script {n} note {note}: no re-head ({reread})");
            }
            assert!(
                w.iter().any(|&y| y != 0.0),
                "script {n} note {note}: silent"
            );
            let first = w
                .iter()
                .zip(&st)
                .position(|(a, b)| a.to_bits() != b.to_bits());
            assert_eq!(
                first,
                None,
                "script {n} note {note}: block {:?}",
                first.map(|i| i / BLOCK_SIZE)
            );
            assert_eq!([under, cold, faults], [0, 0, 0], "script {n} note {note}");
        }
    }
}

/// One read 200 blocks late mid-note: the voice fades out before the
/// frames run out, stays silent, and fades back in at the frame tape time
/// reached, where it plays the whole render again bit for bit. Neither edge
/// steps more than 4× the steady state's largest (`click_free_test`'s
/// rule); one underrun.
#[test]
fn underrun_drops_out_cleanly() {
    let whole = held_plain(&sine(RATE, 300.0, FRAMES), RATE);
    let p = TapeEngineParams {
        tape: 0.0,
        age: 0.0,
        ..params(Direction::Forward, 0.1, 1.0)
    };
    let s = Script {
        p,
        turned: None,
        turn: 0,
        again: usize::MAX,
        blocks: 1_200,
    };
    let w = render_whole(&s, 60, &whole);

    let (rings, third) = rings();
    let mut st = Stream::new(&rings, &third, &whole, 0);
    let mut src = OneSource::new(&st.card.held(&heads_at(&p, FRAMES, 60), HF));
    let mut slot = MaybeUninit::uninit();
    let e = deck(&mut slot);
    let mut out = Vec::new();
    let mut b = [0.0; BLOCK_SIZE];
    let mut late = None;
    for k in 0..s.blocks {
        // From block 300, the next read is late; the reads after it aren't.
        if k == 300 {
            late = Some(st.card.claims());
            st.card.set_latency(200);
        }
        if late.is_some_and(|c| st.card.claims() > c) {
            st.card.set_latency(0);
            late = None;
        }
        st.serve();
        st.with(V, |port| {
            if k == 0 {
                e.start(60, &p, &src.view(), SR, Some(port));
            }
            e.play(&mut b, &p, &src.view(), SR, Some(port));
        });
        out.extend_from_slice(&b);
        st.now += 1;
    }
    assert_eq!(st.card.stats.underruns.load(Ordering::Relaxed), 1);
    let step = |x: &[f32]| {
        x.windows(2)
            .map(|d| (d[1] - d[0]).abs())
            .fold(0.0, f32::max)
    };
    let steady = step(&w[100 * BLOCK_SIZE..300 * BLOCK_SIZE]);
    let differs = |i: usize| w[i].to_bits() != out[i].to_bits();
    let gone = (0..out.len()).find(|&i| differs(i)).expect("a drop-out");
    let back = (gone..out.len()).rev().find(|&i| differs(i)).unwrap() + 1;
    assert!(back < out.len() - 100 * BLOCK_SIZE, "never came back");
    let silent = out[gone..back].iter().filter(|&&y| y == 0.0).count();
    assert!(silent > 16 * BLOCK_SIZE, "{silent} silent samples");
    let worst = step(&out[gone - 1..back + 1]);
    assert!(worst <= 4.0 * steady, "step {worst} over 4 x {steady}");
}

/// Eight notes in one block at TRON's speed (×1.214: +3 st and 33 cents of
/// wow), the card at M1's worst (6.66 ms a read, 5 blocks) behind one read
/// in flight: 100 ms heads hold, 60 ms heads starve. Placed as a load
/// places them (`stage::heads_for`: just past a chunk's start, private #583), they
/// hold at every START, the worst included: there a 100 ms head cut at its
/// length ends 2 frames short of a chunk, and starves.
#[test]
fn chord_burst_holds() {
    let whole = held_plain(&noise(FRAMES), RATE);
    let underruns = |at: u32, held: &dyn Fn(&TestCard<'_>, &TapeEngineParams) -> Vec<u8>| {
        let (rings, third) = rings();
        let mut st = Stream::new(&rings, &third, &whole, 5);
        let p = TapeEngineParams {
            tape: 0.0,
            age: 0.0,
            ..params(Direction::Forward, at as f32 / FRAMES as f32, 1.0)
        };
        let mut src = OneSource::new(&held(&st.card, &p));
        let mut slots: Vec<MaybeUninit<TapeEngine>> =
            (0..8).map(|_| MaybeUninit::uninit()).collect();
        let mut decks: Vec<&mut TapeEngine> = slots.iter_mut().map(deck).collect();
        let mut b = [0.0; BLOCK_SIZE];
        for k in 0..600 {
            // The read in flight holds the card for the burst's first 5.
            if k >= 5 {
                st.serve();
            }
            for (v, e) in StreamVoice::ALL.into_iter().zip(decks.iter_mut()) {
                st.with(v, |port| {
                    if k == 0 {
                        e.set_pitch(333.0);
                        e.start(60, &p, &src.view(), SR, Some(port));
                    }
                    e.play(&mut b, &p, &src.view(), SR, Some(port));
                });
                assert!(k > 0 || e.is_active());
            }
            st.now += 1;
        }
        st.card.stats.underruns.load(Ordering::Relaxed)
    };
    let cut = |head: u32| {
        move |c: &TestCard<'_>, p: &TapeEngineParams| c.held(&[window_start(p.start, FILE)], head)
    };
    let loaded = |c: &TestCard<'_>, p: &TapeEngineParams| {
        let r = SourceRef {
            crc: 0,
            frames: FRAMES,
            rate: RATE,
        };
        c.held_heads(heads_for(r, p).unwrap().as_slice())
    };
    let hf = head_frames(HZ);
    // Cut at its length, a head ending just past a chunk's start holds.
    let kind = 2_690 - hf + 4;
    assert_eq!(underruns(kind, &cut(hf)), 0);
    assert!(underruns(kind, &cut(hf * 6 / 10)) > 0);
    // The worst: cut at its length, it ends 2 frames short of chunk 2.
    let cf = CHUNK_FRAMES.get();
    let worst = 2 * cf - 2 - hf + 1;
    assert!(underruns(worst, &cut(hf)) > 0, "a cut head starves there");
    for at in [worst, worst + 2, kind, 3 * cf + 1_000, 1] {
        assert_eq!(underruns(at, &loaded), 0, "START at {at}");
    }
}

/// Review Focus 5: a loop of about 1,000 frames inside the loop-start head
/// plays 10 s and never asks the card after the note-on's reads.
#[test]
fn short_loop_on_streamed_source_stays_in_ram() {
    let whole = held_plain(&noise(FRAMES), RATE);
    let p = TapeEngineParams {
        size: 0.3403,
        position: 0.0,
        xfade: 0.1,
        ..params(Direction::Loop, 0.5, 1.0)
    };
    let (rings, third) = rings();
    let mut st = Stream::new(&rings, &third, &whole, 0);
    let ws = window_start(p.start, FILE);
    let b = Bounds::of(ws, FRAMES, sizing(&p), HZ);
    assert!((990..=1_010).contains(&b.frames()), "{b:?}");
    let mut src = OneSource::new(&st.card.held(&[ws, ws], HF));
    let mut slot = MaybeUninit::uninit();
    let e = deck(&mut slot);
    let mut out = [0.0; BLOCK_SIZE];
    let mut after_on = 0;
    for k in 0..7_500 {
        st.serve();
        if k == 1 {
            after_on = st.card.claims();
        }
        st.with(V, |port| {
            if k == 0 {
                e.start(60, &p, &src.view(), SR, Some(port));
            }
            e.play(&mut out, &p, &src.view(), SR, Some(port));
        });
        st.now += 1;
    }
    assert!(e.is_active());
    assert!(e.events() > 200, "{} events", e.events());
    assert_eq!(st.card.claims(), after_on);
    assert_eq!(st.card.stats.underruns.load(Ordering::Relaxed), 0);
}

/// `tape_bounds_test`'s `reads_stay_in_row`, through spans: whatever WALK
/// ONE or forward LOOP's params, every tap lands inside the span it reads
/// (strict views panic on one outside).
#[test]
fn span_reads_stay_in_bounds() {
    let mut rng = XorShift(0x5BA2_0019);
    let unit = |rng: &mut XorShift| rng.next_u32() as f32 / u32::MAX as f32;
    for run in 0..300 {
        let frames = 2 * (6_000 + rng.below(100_000) as u32);
        let s: Vec<f32> = (0..frames).map(|_| unit(&mut rng) * 1.8 - 0.9).collect();
        let whole = held_plain(&s, RATE);
        let (a, z) = (unit(&mut rng), unit(&mut rng));
        let p = TapeEngineParams {
            direction: [Direction::Forward, Direction::Loop][rng.below(2)],
            start: a.min(z),
            end: a.max(z),
            position: unit(&mut rng),
            size: unit(&mut rng),
            xfade: 0.5 * unit(&mut rng),
            slice: SliceCode::new(rng.below(18) as u8),
            root: 12_700.0 * unit(&mut rng),
            ..TapeEngineParams::default()
        };
        let (rings, third) = rings();
        let mut st = Stream::new(&rings, &third, &whole, 0);
        let note = rng.below(128) as u8;
        let mut src = OneSource::new(&st.card.held(&heads_at(&p, frames, note), HF));
        let mut slot = MaybeUninit::uninit();
        let e = deck(&mut slot);
        e.strict_spans();
        let mut b = [0.0; BLOCK_SIZE];
        for k in 0..60 {
            st.serve();
            st.with(V, |port| {
                if k == 0 {
                    e.start(note, &p, &src.view(), SR, Some(port));
                }
                e.play(&mut b, &p, &src.view(), SR, Some(port));
            });
            assert!(b.iter().all(|y| y.is_finite()), "run {run}: {p:?}");
            st.now += 1;
        }
        assert_eq!(
            st.card.stats.unplanned.load(Ordering::Relaxed),
            0,
            "run {run}"
        );
        assert_eq!(
            st.card.stats.cold_loud.load(Ordering::Relaxed),
            0,
            "run {run}"
        );
    }
}

/// START turned while a note plays (private #588): the heads stay until no note
/// holds the source (`Pool::source_rehead`), so the note plays on as held
/// whole, never cut. A note at the new START before the re-stage starts
/// cold, reading nothing stale (strict views), and fades in to the whole
/// render; once re-staged, a note there starts warm.
#[test]
fn a_start_turn_never_cuts_a_note() {
    let whole = held_plain(&sine(RATE, 300.0, FRAMES), RATE);
    let p = TapeEngineParams {
        tape: 0.0,
        age: 0.0,
        ..params(Direction::Forward, 0.3, 1.0)
    };
    let moved = TapeEngineParams { start: 0.2, ..p };
    let script = |p, turned| Script {
        p,
        turned,
        turn: 10,
        again: usize::MAX,
        blocks: 400,
    };
    let wa = render_whole(&script(p, Some(moved.start)), 60, &whole);
    let wb = render_whole(&script(moved, None), 60, &whole);
    let r = SourceRef {
        crc: 0,
        frames: FRAMES,
        rate: RATE,
    };
    let (rings, third) = rings();
    let mut st = Stream::new(&rings, &third, &whole, 0);
    let row =
        |c: &TestCard<'_>, q: &TapeEngineParams| c.held_heads(heads_for(r, q).unwrap().as_slice());
    let mut stale = OneSource::new(&row(&st.card, &p));
    let mut slots: Vec<MaybeUninit<TapeEngine>> = (0..3).map(|_| MaybeUninit::uninit()).collect();
    let mut decks: Vec<&mut TapeEngine> = slots.iter_mut().map(deck).collect();
    decks.iter_mut().for_each(|e| e.strict_spans());
    let (mut oa, mut ob) = (Vec::new(), Vec::new());
    let mut b = [0.0; BLOCK_SIZE];
    for k in 0..420 {
        st.serve();
        let q = if k < 10 { p } else { moved };
        let (va, vb) = (StreamVoice::ALL[0], StreamVoice::ALL[1]);
        st.with(va, |port| {
            if k == 0 {
                decks[0].start(60, &q, &stale.view(), SR, Some(port));
            }
            decks[0].play(&mut b, &q, &stale.view(), SR, Some(port));
        });
        oa.extend_from_slice(&b);
        if k >= 20 {
            st.with(vb, |port| {
                if k == 20 {
                    decks[1].start(60, &moved, &stale.view(), SR, Some(port));
                }
                decks[1].play(&mut b, &moved, &stale.view(), SR, Some(port));
            });
            ob.extend_from_slice(&b);
        }
        st.now += 1;
    }
    assert_eq!(&oa[..400 * BLOCK_SIZE], &wa[..], "never cut");
    assert_eq!(
        st.card.stats.cold.load(Ordering::Relaxed),
        1,
        "the new START, cold"
    );
    assert!(
        ob[..BLOCK_SIZE].iter().all(|&y| y == 0.0),
        "silent until it lands"
    );
    let tail = 100 * BLOCK_SIZE;
    assert_eq!(&ob[tail..380 * BLOCK_SIZE], &wb[tail..380 * BLOCK_SIZE]);
    // Re-staged once no note holds it: a note at the new START, warm.
    let mut fresh = OneSource::new(&row(&st.card, &moved));
    let mut out = Vec::new();
    for k in 0..100 {
        st.serve();
        st.with(StreamVoice::ALL[2], |port| {
            if k == 0 {
                decks[2].start(60, &moved, &fresh.view(), SR, Some(port));
            }
            decks[2].play(&mut b, &moved, &fresh.view(), SR, Some(port));
        });
        out.extend_from_slice(&b);
        st.now += 1;
    }
    assert_eq!(st.card.stats.cold.load(Ordering::Relaxed), 1, "warm");
    assert_eq!(&out[..], &wb[..100 * BLOCK_SIZE]);
}

/// DRIFT moves every pass off the heads: each wrap still lands warm, a
/// pass ahead's prefetch following the walk (private #698), and no step passes 4×
/// the steady state's.
#[test]
fn walking_loop_lands_warm() {
    let whole = held_plain(&sine(RATE, 300.0, FRAMES), RATE);
    let p = TapeEngineParams {
        size: 0.6,
        motion: 0.5,
        xfade: 0.2,
        tape: 0.0,
        age: 0.0,
        ..params(Direction::Loop, 0.30, 0.40)
    };
    let (rings, third) = rings();
    let mut st = Stream::new(&rings, &third, &whole, 0);
    let mut src = OneSource::new(&st.card.held(&heads_at(&p, FRAMES, 60), HF));
    let mut slot = MaybeUninit::uninit();
    let e = deck(&mut slot);
    e.strict_spans();
    let mut out = Vec::new();
    let mut b = [0.0; BLOCK_SIZE];
    for k in 0..3_000 {
        st.serve();
        st.with(V, |port| {
            if k == 0 {
                e.start(60, &p, &src.view(), SR, Some(port));
            }
            e.play(&mut b, &p, &src.view(), SR, Some(port));
        });
        out.extend_from_slice(&b);
        st.now += 1;
    }
    let step = |x: &[f32]| {
        x.windows(2)
            .map(|d| (d[1] - d[0]).abs())
            .fold(0.0, f32::max)
    };
    assert!(e.events() >= 8, "{} events", e.events());
    assert_eq!(st.card.stats.cold.load(Ordering::Relaxed), 0, "cold wraps");
    let steady = step(&out[10 * BLOCK_SIZE..100 * BLOCK_SIZE]);
    let worst = step(&out[100 * BLOCK_SIZE..]);
    assert!(worst <= 4.0 * steady, "step {worst} over 4 x {steady}");
}

/// POSITION moves the loop off its staged head mid-note: each wrap's
/// reads are prefetched a pass ahead into the slots its pass's end frees
/// (private #698), so every wrap lands warm. At XFADE 0.25 no step passes 4× the
/// steady state's largest (`click_free_test`'s rule); at XFADE 0 (a hard
/// splice) it plays what the whole row plays, sample for sample. It used
/// to drop out at every wrap.
#[test]
fn moved_loop_lands_warm_at_the_wrap() {
    let whole = held_plain(&sine(RATE, 300.0, FRAMES), RATE);
    let row = SourceView::new(&whole).unwrap();
    for xfade in [0.0, 0.25] {
        let p = TapeEngineParams {
            size: 0.8,
            position: 1.0,
            xfade,
            tape: 0.0,
            age: 0.0,
            ..params(Direction::Loop, 0.30, 0.32)
        };
        let (rings, third) = rings();
        let mut st = Stream::new(&rings, &third, &whole, 0);
        let mut src = OneSource::new(&st.card.held(&heads_at(&p, FRAMES, 60), HF));
        let mut slot = MaybeUninit::uninit();
        let e = deck(&mut slot);
        // No read, the fade's second head's either, leaves its span.
        e.strict_spans();
        let mut ram_slot = MaybeUninit::uninit();
        let ram = deck(&mut ram_slot);
        let moved = TapeEngineParams { position: 0.5, ..p };
        let (mut out, mut want) = (Vec::new(), Vec::new());
        let mut b = [0.0; BLOCK_SIZE];
        for k in 0..1_500 {
            let q = if k < 50 { &p } else { &moved };
            st.serve();
            st.with(V, |port| {
                if k == 0 {
                    e.start(60, q, &src.view(), SR, Some(port));
                }
                e.play(&mut b, q, &src.view(), SR, Some(port));
            });
            out.extend_from_slice(&b);
            if k == 0 {
                ram.note_on(60, q, &row, SR);
            }
            ram.render(&mut b, q, &row, SR);
            want.extend_from_slice(&b);
            st.now += 1;
        }
        let step = |x: &[f32]| {
            x.windows(2)
                .map(|d| (d[1] - d[0]).abs())
                .fold(0.0, f32::max)
        };
        let cold = st.card.stats.cold.load(Ordering::Relaxed);
        assert_eq!(cold, 0, "xfade {xfade}: cold wraps");
        if xfade > 0.0 {
            // The first wrap comes near block 296.
            let steady = step(&out[60 * BLOCK_SIZE..250 * BLOCK_SIZE]);
            let worst = step(&out[250 * BLOCK_SIZE..]);
            assert!(worst <= 4.0 * steady, "step {worst} over 4 x {steady}");
        } else {
            let off = out
                .iter()
                .zip(&want)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f32::max);
            assert!(off < 1e-5, "{off} off the whole row's");
        }
        let tail = &out[1_000 * BLOCK_SIZE..];
        assert!(tail.iter().any(|&y| y.abs() > 0.5), "xfade {xfade}: silent");
    }
}

/// A streamed LOOP's XFADE stops at 100 ms of source from its first pass
/// (§ 7.3 step 6), which the loop head a load places holds (private #584): every
/// wrap lands warm on it, none cold, nothing starves, every read in its
/// span.
#[test]
fn streamed_xfade_stops_at_what_the_loop_head_holds() {
    let whole = held_plain(&sine(RATE, 300.0, FRAMES), RATE);
    let p = TapeEngineParams {
        size: 0.75,
        position: 0.5,
        xfade: 0.5,
        tape: 0.0,
        age: 0.0,
        ..params(Direction::Loop, 0.30, 0.34)
    };
    let r = SourceRef {
        crc: 0,
        frames: FRAMES,
        rate: RATE,
    };
    let (rings, third) = rings();
    let mut st = Stream::new(&rings, &third, &whole, 0);
    let mut src = OneSource::new(&st.card.held_heads(heads_for(r, &p).unwrap().as_slice()));
    let mut slot = MaybeUninit::uninit();
    let e = deck(&mut slot);
    e.strict_spans();
    let (mut b, mut out) = ([0.0; BLOCK_SIZE], Vec::new());
    for k in 0..2_000 {
        st.serve();
        st.with(V, |port| {
            if k == 0 {
                e.start(60, &p, &src.view(), SR, Some(port));
            }
            e.play(&mut b, &p, &src.view(), SR, Some(port));
        });
        out.extend_from_slice(&b);
        st.now += 1;
    }
    assert!(e.events() >= 4, "{} events: it wrapped", e.events());
    let step = |x: &[f32]| {
        x.windows(2)
            .map(|d| (d[1] - d[0]).abs())
            .fold(0.0, f32::max)
    };
    let steady = step(&out[60 * BLOCK_SIZE..400 * BLOCK_SIZE]);
    let worst = step(&out[400 * BLOCK_SIZE..]);
    assert!(worst <= 4.0 * steady, "step {worst} over 4 x {steady}");
    // The fade reads RAM: the voice never ducks (a 300 Hz sine is never
    // near 0 for a drop fade's 144 samples).
    let quiet = out[60 * BLOCK_SIZE..]
        .split(|y| y.abs() > 0.05)
        .map(<[f32]>::len)
        .max();
    assert!(
        quiet < Some(100),
        "a run of {quiet:?} quiet samples: it ducked"
    );
    let stats = &st.card.stats;
    assert_eq!(stats.cold.load(Ordering::Relaxed), 0, "every wrap warm");
    assert_eq!(stats.underruns.load(Ordering::Relaxed), 0);
    assert_eq!(stats.unplanned.load(Ordering::Relaxed), 0);
    assert_eq!(stats.cold_loud.load(Ordering::Relaxed), 0);
}

/// A loop moved a little earlier, its landing still in the loop head but
/// its fade's start not: the voice ducks before the wrap and lands warm,
/// rising from where the duck left it, never stepping to full.
#[test]
fn a_warm_landing_after_a_duck_rises() {
    let whole = held_plain(&sine(RATE, 300.0, FRAMES), RATE);
    let p = TapeEngineParams {
        size: 0.75,
        position: 0.5,
        xfade: 0.3,
        tape: 0.0,
        age: 0.0,
        ..params(Direction::Loop, 0.30, 0.34)
    };
    let r = SourceRef {
        crc: 0,
        frames: FRAMES,
        rate: RATE,
    };
    let (rings, third) = rings();
    let mut st = Stream::new(&rings, &third, &whole, 0);
    let mut src = OneSource::new(&st.card.held_heads(heads_for(r, &p).unwrap().as_slice()));
    let mut slot = MaybeUninit::uninit();
    let e = deck(&mut slot);
    e.strict_spans();
    // About 1,000 frames earlier: lands in the head, the fade's start not.
    let moved = TapeEngineParams {
        position: 0.5 - 1_000.0 / 23_000.0,
        ..p
    };
    let (mut b, mut out) = ([0.0; BLOCK_SIZE], Vec::new());
    for k in 0..2_000 {
        let q = if k < 50 { &p } else { &moved };
        st.serve();
        st.with(V, |port| {
            if k == 0 {
                e.start(60, q, &src.view(), SR, Some(port));
            }
            e.play(&mut b, q, &src.view(), SR, Some(port));
        });
        out.extend_from_slice(&b);
        st.now += 1;
    }
    let step = |x: &[f32]| {
        x.windows(2)
            .map(|d| (d[1] - d[0]).abs())
            .fold(0.0, f32::max)
    };
    let steady = step(&out[60 * BLOCK_SIZE..400 * BLOCK_SIZE]);
    let worst = step(&out[400 * BLOCK_SIZE..]);
    assert!(worst <= 4.0 * steady, "step {worst} over 4 x {steady}");
    assert_eq!(st.card.stats.cold.load(Ordering::Relaxed), 0, "warm");
    assert!(e.events() >= 4, "{} events", e.events());
}
