// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// The file `write_source` makes for `src`, byte for byte.
fn file_bytes(src: &(SourceHead, Vec<u8>)) -> Vec<u8> {
    let mut s = MemStore::new(9);
    let mut card = Card::new();
    let w = card
        .run(&mut s, |s, r| write_source(s, r, &src.0, &src.1))
        .unwrap();
    w.result.unwrap();
    let mut out = Vec::new();
    card.run(&mut s, |s, r| {
        struct Sink<'a>(&'a mut Vec<u8>);
        impl ReadSink for Sink<'_> {
            fn begin(&mut self, _: u32) -> ControlFlow<()> {
                ControlFlow::Continue(())
            }
            fn chunk(&mut self, b: &[u8]) -> ControlFlow<()> {
                self.0.extend_from_slice(b);
                ControlFlow::Continue(())
            }
        }
        s.read(r.volume(), source_file(src.0.sref), &mut Sink(&mut out))
    })
    .unwrap()
    .result
    .unwrap();
    out
}

#[test]
fn fits_loads_whole() {
    let (h, _) = choir();
    let mut rig = Rig::new(&[choir()]);
    let free = rig.ui.project().pool().free();
    assert_eq!(load_kind(&h, free, &rig.params()), LoadKind::Whole);
    rig.turn(1);
    rig.load();
    let pool = rig.ui.project().pool();
    assert!(pool.source_view(h.sref).is_some(), "held whole");
    assert!(!pool.streamed(h.sref));
    let id = pool.find_source(h.sref).unwrap();
    assert!(rig.registry().get(id).is_none(), "no stream row");
}

#[test]
fn too_big_play_one_streams_with_start_head() {
    let b = bed(1);
    let mut rig = Rig::new(std::slice::from_ref(&b));
    rig.tape(|t| t.set_way(Way::One));
    let heads = heads_for(b.0.sref, &rig.params()).unwrap();
    assert_eq!(heads.as_slice().len(), 1);
    let free = rig.ui.project().pool().free();
    assert_eq!(
        load_kind(&b.0, free, &rig.params()),
        LoadKind::Streamed(heads)
    );
    rig.turn(1);
    // The meter previews the heads' cost, and MIX + PLUS loads.
    let SourceState::Card { cost, free, .. } = rig.ui.source_state() else {
        panic!("{:?}", rig.ui.source_state());
    };
    assert_eq!(cost, Cost::of(16 + heads.held_len()));
    assert!(cost <= free);
    rig.load();
    assert_heads(&rig, &b, heads.as_slice());
    let pool = rig.ui.project().pool();
    let id = pool.find_source(b.0.sref).unwrap();
    let f = rig.registry().get(id).expect("its stream row");
    assert_eq!(f.file(), source_file(b.0.sref));
    assert_eq!(f.frames().get(), b.0.sref.frames);
    assert_eq!(
        rig.sound().source_ref(),
        Some(b.0.sref),
        "the Part plays it"
    );
    // Streamed, the band gives its polyphony at ROOT (private #698).
    assert_eq!(rig.band(), "BED · 24K · 7 STREAMS");
}

#[test]
fn too_big_loop_streams_with_two_heads() {
    let b = bed(2);
    let mut rig = Rig::new(std::slice::from_ref(&b));
    rig.tape(|t| {
        t.set_way(Way::Loop);
        (t.size, t.position, t.xfade) = (0.7, 0.6, 0.1);
    });
    let heads = heads_for(b.0.sref, &rig.params()).unwrap();
    rig.turn(1);
    rig.load();
    assert_heads(&rig, &b, heads.as_slice());
    let p = rig.params();
    let frames = b.0.sref.frames;
    let ws = window_start(p.start, core::num::NonZeroU32::new(frames).unwrap());
    let rate = chimera_core::stream::units::SourceRate::new(24_000).unwrap();
    let lp = Bounds::of(
        ws,
        window_end(ws, p.end, frames, rate),
        Sizing {
            size: p.size,
            place: p.position,
            xfade: p.xfade,
        },
        rate,
    );
    let lh = heads.as_slice()[1];
    assert!(
        lp.lx() > 0 && lh.first() < lp.ls() - lp.lx(),
        "the loop head begins XFADE early"
    );
}

/// SOURCE on a card row too big for the arena, then the Part turned to a
/// way that needs it whole: refused with the Part's reason, nothing
/// published.
fn refused(f: impl FnOnce(&mut TapeEngineParams), words: &str) {
    let b = bed(3);
    let mut rig = Rig::new(std::slice::from_ref(&b));
    rig.tape(|t| t.set_way(Way::One));
    rig.turn(1);
    rig.tape(f);
    let pool = rig.ui.project().pool();
    let (free, count) = (pool.free(), pool.source_count());
    rig.load();
    assert_eq!(rig.band(), words);
    let pool = rig.ui.project().pool();
    assert_eq!((pool.free(), pool.source_count()), (free, count), "{words}");
    assert_eq!(
        pool.find_source(b.0.sref),
        None,
        "{words}: nothing published"
    );
}

#[test]
fn too_big_ping_refused() {
    refused(|t| t.set_way(Way::Ping), PING_NEEDS_RAM);
}

#[test]
fn too_big_scrub_refused() {
    refused(|t| t.machine = TapeMachine::Scrub, "SCRUB NEEDS RAM");
}

#[test]
fn fragmented_refused() {
    let b = bed(4);
    let mut rig = Rig::new(std::slice::from_ref(&b));
    rig.tape(|t| t.set_way(Way::One));
    rig.turn(1);
    rig.s.fragmented = true;
    let free = rig.ui.project().pool().free();
    rig.load();
    assert_eq!(rig.band(), FRAGMENTED);
    assert_eq!(rig.ui.project().pool().free(), free, "the gap as it was");
    assert_eq!(rig.ui.project().pool().find_source(b.0.sref), None);
    assert!(
        SourceId::ALL
            .iter()
            .all(|&s| rig.registry().get(s).is_none())
    );
}

/// Review Focus 3: eight streams fill the registry; the ninth refuses
/// with STREAMS FULL and publishes nothing, and the eight play on.
#[test]
fn ninth_streamed_source_refuses() {
    let beds: Vec<_> = (10..19).map(bed).collect();
    let mut rig = Rig::new(&beds);
    rig.tape(|t| t.set_way(Way::One));
    let mut streamed = Vec::new();
    for _ in 0..9 {
        rig.turn(100);
        let SourceState::Card { stem, .. } = rig.ui.source_state() else {
            panic!("{:?}", rig.ui.source_state());
        };
        rig.load();
        streamed.push(stem);
    }
    let pool = rig.ui.project().pool();
    let held: Vec<_> = beds.iter().filter(|b| pool.streamed(b.0.sref)).collect();
    assert_eq!(held.len(), 8);
    let ninth = beds
        .iter()
        .find(|b| b.0.sref.stem() == streamed[8])
        .unwrap();
    assert_eq!(pool.find_source(ninth.0.sref), None, "the ninth: nothing");
    assert_eq!(rig.band(), STREAMS_FULL);
}

/// Review Focus 2, ruled: a streamed load reads the file's head and its
/// heads, never the rest, and checks only their framing. Framing broken in
/// a head fails it, publishing nothing; a sample out of the heads it never
/// reads.
#[test]
fn streamed_load_trusts_the_seal() {
    let b = bed(5);
    let mut rig = Rig::new(std::slice::from_ref(&b));
    rig.tape(|t| t.set_way(Way::One));
    let heads = heads_for(b.0.sref, &rig.params()).unwrap();
    let size = file_len(&b.0);
    rig.turn(1);
    rig.s.reads.clear();
    rig.load();
    assert_heads(&rig, &b, heads.as_slice());
    let read: u32 = rig.s.reads.iter().map(|r| r.1).sum();
    let want = heads.as_slice()[0].bytes().get();
    assert!(read <= 4_096 + want + 2 * 508, "read {read} of {size}");
    // A sample past the heads, damaged: never read, so it loads.
    let mut file = file_bytes(&b);
    let n = file.len();
    file[n - 100] ^= 0xFF;
    let mut rig = Rig::new(std::slice::from_ref(&b));
    rig.s.inner.plant(source_file(b.0.sref), &file);
    rig.tape(|t| t.set_way(Way::One));
    rig.turn(1);
    rig.load();
    assert!(
        rig.ui.project().pool().streamed(b.0.sref),
        "the seal is trusted"
    );
    // A record's tag inside the head: framing, so the load fails.
    let mut file = file_bytes(&b);
    let first = 28 + 4 + 34;
    file[first + 508] ^= 0xFF;
    let mut rig = Rig::new(std::slice::from_ref(&b));
    rig.s.inner.plant(source_file(b.0.sref), &file);
    rig.tape(|t| t.set_way(Way::One));
    rig.turn(1);
    rig.load();
    assert_eq!(rig.band(), READ_FAILED);
    assert_eq!(rig.ui.project().pool().find_source(b.0.sref), None);
    assert!(
        SourceId::ALL
            .iter()
            .all(|&s| rig.registry().get(s).is_none())
    );
}

/// The registry row goes in before the pool row is published: a full
/// registry refuses the load with nothing published; a row free, the load
/// publishes with its row there.
#[test]
fn registry_row_before_pool_row() {
    let b = bed(6);
    let mut rig = Rig::new(std::slice::from_ref(&b));
    rig.tape(|t| t.set_way(Way::One));
    let reg = rig.registry();
    let other = bed(7).0;
    let l = SourceLayout::whole(other).unwrap();
    let len = source_file_min_len(other.sref).unwrap();
    let runs = synthetic_runs(source_file(other.sref), Bytes::new(len), Seal::Sealed).unwrap();
    let f = StreamFile::from_layout(&l, runs).unwrap();
    for n in 24..32 {
        reg.insert(SourceId::new(n).unwrap(), f).unwrap();
    }
    rig.turn(1);
    rig.load();
    assert_eq!(rig.band(), STREAMS_FULL);
    let pool = rig.ui.project().pool();
    assert_eq!(pool.find_source(b.0.sref), None);
    assert_eq!(pool.source_count(), 0, "no pool row");
    // SAFETY: no voice or card read has these test rows.
    assert!(unsafe { reg.clear(SourceId::new(31).unwrap()) });
    rig.turn(1);
    rig.load();
    let pool = rig.ui.project().pool();
    let id = pool.find_source(b.0.sref).expect("published");
    assert_eq!(
        reg.get(id).map(StreamFile::file),
        Some(source_file(b.0.sref))
    );
}

/// START turned on a streamed source: its heads move 200 ms after the
/// last turn, while no note holds it; a turn before then waits again.
#[test]
fn reheading_after_start_turn() {
    let b = bed(8);
    let mut rig = Rig::new(std::slice::from_ref(&b));
    rig.tape(|t| t.set_way(Way::One));
    rig.turn(1);
    rig.load();
    let before = heads_for(b.0.sref, &rig.params()).unwrap();
    assert_heads(&rig, &b, before.as_slice());
    let frames_200ms = (200 / FRAME_MS) as usize;
    rig.tape(|t| t.start = 0.3);
    for _ in 0..frames_200ms - 1 {
        rig.frame();
    }
    // A turn before the 200 ms: the wait starts again.
    rig.tape(|t| t.start = 0.5);
    for _ in 0..frames_200ms - 1 {
        rig.frame();
    }
    assert_heads(&rig, &b, before.as_slice());
    let after = heads_for(b.0.sref, &rig.params()).unwrap();
    assert_ne!(after, before);
    for _ in 0..20 {
        rig.frame();
    }
    assert_heads(&rig, &b, after.as_slice());
    let id = rig.ui.project().pool().find_source(b.0.sref).unwrap();
    assert!(rig.registry().get(id).is_some(), "its stream row stays");
    // The old heads are a pending hole, closed by the next pass.
    for _ in 0..4 {
        rig.frame();
    }
    let (_, _, pending) = rig.ui.project().pool().split();
    assert_eq!(pending, Cost::default(), "the old heads' hole closed");
}

/// private #598: a note holding a streamed source reads its old heads every block,
/// never cut, while the turn's new heads go in beside them under a free
/// id on the same stream file, so a note struck now finds them at once
/// rather than waiting for the held note to end. Once it lets go, the old
/// heads drain: their pool slot, stream row and hole all freed. The audio
/// runs on its own thread, answering the gate as the chip's does.
#[test]
fn reheading_goes_beside_a_held_note() {
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};
    use std::time::{Duration, Instant};
    fn now_ms() -> u32 {
        static T0: OnceLock<Instant> = OnceLock::new();
        T0.get_or_init(Instant::now).elapsed().as_millis() as u32
    }
    let b = bed(9);
    let mut rig = Rig::new(std::slice::from_ref(&b));
    rig.tape(|t| t.set_way(Way::One));
    rig.turn(1);
    rig.load();
    let before = heads_for(b.0.sref, &rig.params()).unwrap();
    let id = rig.ui.project().pool().find_source(b.0.sref).unwrap();
    rig.ui.project_mut().set_gate_clock(now_ms);
    let mut tok = rig.ui.project().pool().table().reader().unwrap();
    let (held, stop) = (
        Arc::new(AtomicU32::new(id.bit())),
        Arc::new(AtomicBool::new(false)),
    );
    // The head table the held note reads, each block it holds `id`.
    let reads = Arc::new(Mutex::new(Vec::<Vec<HeadSpec>>::new()));
    let audio = std::thread::spawn({
        let (held, stop, reads) = (held.clone(), stop.clone(), reads.clone());
        move || {
            while !stop.load(Ordering::Relaxed) {
                let h = held.load(Ordering::Relaxed);
                {
                    let v = tok.begin_block();
                    if h != 0 {
                        let t = v.bytes(id).and_then(head_table);
                        let t = t.map(|t| t.iter().collect()).unwrap_or_default();
                        reads.lock().unwrap().push(t);
                    }
                }
                tok.store_sounding(h);
                std::thread::sleep(Duration::from_micros(500));
            }
        }
    });
    let table = rig.ui.project().pool().table();
    while table.sounding() != id.bit() {
        std::thread::yield_now();
    }
    rig.tape(|t| t.start = 0.5);
    let after = heads_for(b.0.sref, &rig.params()).unwrap();
    let staged = |rig: &Rig| {
        head_table(rig.ui.project().pool().held(b.0.sref).unwrap())
            .unwrap()
            .iter()
            .collect::<Vec<_>>()
    };
    for _ in 0..200 {
        if staged(&rig) == after.as_slice() {
            break;
        }
        rig.frame();
    }
    assert_heads(&rig, &b, after.as_slice());
    let pool = rig.ui.project().pool();
    let new = pool.find_source(b.0.sref).unwrap();
    assert_ne!(new, id, "beside it, under a free id");
    assert_eq!(pool.source(id), None, "the old id retired");
    let reg = rig.registry();
    assert_eq!(
        reg.get(new).map(StreamFile::file),
        Some(source_file(b.0.sref))
    );
    assert!(reg.get(id).is_some(), "the held note's stream row stays");
    // Held on a while: still the old heads, and their row stays.
    while reads.lock().unwrap().len() < 100 {
        rig.frame();
        std::thread::sleep(Duration::from_micros(200));
    }
    assert!(reg.get(id).is_some());
    held.store(0, Ordering::Relaxed);
    while table.sounding() != 0 {
        std::thread::yield_now();
    }
    for _ in 0..200 {
        if reg.get(id).is_none() && rig.ui.project().pool().split().2 == Cost::default() {
            break;
        }
        rig.frame();
        // The drain waits two audio blocks with the id let go.
        std::thread::sleep(Duration::from_micros(500));
    }
    stop.store(true, Ordering::Relaxed);
    audio.join().unwrap();
    let reads = reads.lock().unwrap();
    assert!(reads.len() >= 100, "{} blocks held", reads.len());
    assert!(
        reads.iter().all(|t| t.as_slice() == before.as_slice()),
        "the held note read its old heads every block"
    );
    assert!(reg.get(id).is_none(), "the old stream row freed");
    let (_, _, pending) = rig.ui.project().pool().split();
    assert_eq!(pending, Cost::default(), "the old heads' hole closed");
    assert_heads(&rig, &b, after.as_slice());
}

/// One source a note holds doesn't stop another's heads moving: both
/// re-stage, the held one beside its note (private #598).
#[test]
fn a_held_source_doesnt_stop_anothers_reheading() {
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::sync::{Arc, OnceLock};
    use std::time::{Duration, Instant};
    fn now_ms() -> u32 {
        static T0: OnceLock<Instant> = OnceLock::new();
        T0.get_or_init(Instant::now).elapsed().as_millis() as u32
    }
    let (a, b) = (bed(20), bed(21));
    let mut rig = Rig::new(&[a.clone(), b.clone()]);
    rig.tape(|t| t.set_way(Way::One));
    for _ in 0..2 {
        rig.turn(100);
        rig.load();
    }
    let pool = rig.ui.project().pool();
    assert!(pool.streamed(a.0.sref) && pool.streamed(b.0.sref));
    let ia = pool.find_source(a.0.sref).unwrap();
    // Part 1 plays A, Part 2 B.
    let p2 = PartId::ALL[1];
    let mut snd = rig.sound().clone();
    snd.source = Some(TapeSource::from(b.0.sref));
    **rig.ui.project_mut().edit_part(p2).sound = snd;
    rig.ui.project_mut().edit_part(P1).sound.source = Some(TapeSource::from(a.0.sref));
    let before = heads_for(a.0.sref, &rig.params()).unwrap();
    assert_heads(&rig, &a, before.as_slice());
    rig.ui.project_mut().set_gate_clock(now_ms);
    let mut tok = rig.ui.project().pool().table().reader().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let held = Arc::new(AtomicU32::new(ia.bit()));
    let audio = std::thread::spawn({
        let (held, stop) = (held.clone(), stop.clone());
        move || {
            while !stop.load(Ordering::Relaxed) {
                let _ = tok.begin_block();
                tok.store_sounding(held.load(Ordering::Relaxed));
                std::thread::sleep(Duration::from_micros(500));
            }
        }
    });
    let table = rig.ui.project().pool().table();
    while table.sounding() != ia.bit() {
        std::thread::yield_now();
    }
    rig.tape(|t| t.start = 0.5);
    rig.ui
        .project_mut()
        .edit_part(p2)
        .sound
        .params
        .tape_mut()
        .expect("a TAPE Sound")
        .start = 0.5;
    let after = heads_for(b.0.sref, rig.ui.project().part(p2).sound.params.tape()).unwrap();
    let after_a = heads_for(a.0.sref, &rig.params()).unwrap();
    let moved = |rig: &Rig, src: &(SourceHead, Vec<u8>), want: &[HeadSpec]| {
        let t = head_table(rig.ui.project().pool().held(src.0.sref).unwrap()).unwrap();
        t.iter().eq(want.iter().copied())
    };
    for _ in 0..200 {
        if moved(&rig, &b, after.as_slice()) && moved(&rig, &a, after_a.as_slice()) {
            break;
        }
        rig.frame();
    }
    stop.store(true, Ordering::Relaxed);
    audio.join().unwrap();
    assert_heads(&rig, &b, after.as_slice());
    // A's held note keeps its old heads; A's new ones went in beside (private #598).
    assert_ne!(after_a, before);
    assert_heads(&rig, &a, after_a.as_slice());
    assert!(rig.registry().get(ia).is_some(), "A's held row stays");
}
