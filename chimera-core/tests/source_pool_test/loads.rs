// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// `n`'s file on both sides of the card.
fn put_project(s: &mut MemStore, n: u32, bytes: &[u8]) {
    let v = s.mount().unwrap();
    s.make_dir(v, Dir::Chimera).unwrap();
    s.make_dir(v, Dir::Projects).unwrap();
    let id = ProjectId::new(n).unwrap();
    for side in [Side::A, Side::B] {
        s.write(v, project_file(id).side(side), &mut |w| w.put(bytes))
            .unwrap();
    }
}

/// Pass 1 counts a file against the whole arena (ADR 0087): the sources
/// in RAM retire at the load, so a project only the whole arena holds
/// loads whole beside them. A source still sounding is drained first: the
/// load's epoch fades its voice, and pass 2 waits for it to let go. A
/// voice that never does refuses the load before pass 2, with nothing
/// dropped and nothing touched.
#[test]
fn pass_one_counts_the_whole_arena() {
    let (src, _) = full_dense_slots(48);
    let slots = src.pool().used();
    let file = encode_project(&src);
    let room = ARENA_BYTES - slots.bytes() as usize;
    for case in ["quiet", "fades", "stuck"] {
        let mut s = MemStore::new(1);
        put_project(&mut s, 1, &file);
        let (mut q, t) = Project::boxed();
        // Its cost, room + 16, leaves the slots 16 B short beside it.
        let old = q.source_store(sref(99, 0), &vec![7; room]).unwrap();
        let before = q.pool().used();
        let link: &'static LoadLink = Box::leak(Box::new(LoadLink::new()));
        let audio = (case != "quiet").then(|| {
            let mut tok = q.pool().table().reader().expect("one reader");
            let _ = tok.begin_block();
            tok.store_sounding(old.bit());
            tok
        });
        // The audio: the voice holds the source until the load's epoch
        // kills it, a block each read of the UI's clock, so the load's
        // waits never race a thread (private #1118).
        if let ("fades", Some(tok)) = (case, audio) {
            *FADES.lock().unwrap() = Some(SlowAudio {
                tok,
                link,
                old,
                at: link.epoch(),
                ms: 0,
                period: 1,
            });
            q.set_gate_clock(fades_ms);
        }
        let vol = s.mount().unwrap();
        let id = ProjectId::new(1).unwrap();
        let go = ReplaceGuard::check(&q, t, ProjectSource::File { id, vol })
            .unwrap_or_else(|n| n.into_pending().anyway(&q));
        let out = load_project(&mut Card::new(), &mut s, &mut q, go, link);
        assert!(out.swap.is_some(), "{case}: always published");
        if case == "stuck" {
            assert_eq!(out.note, Some(ProjectNote::Busy(Subject::File(id))));
            assert_eq!(q.pool().find_source(sref(99, 0)), Some(old), "untouched");
            assert_eq!(q.pool().used(), before, "no Sound dropped, none stored");
            assert_ne!(q.meta().name(), src.meta().name());
            continue;
        }
        assert_eq!(out.note, None, "{case}: loaded whole, no note");
        assert_eq!(q.pool().find_source(sref(99, 0)), None, "retired");
        assert_eq!(q.meta().name(), src.meta().name());
        assert_eq!(q.pool().sound_count(), src.pool().sound_count(), "{case}");
        assert_eq!(q.pool().used(), slots);
        assert_eq!(q.pool().source_used(), Cost::default());
        assert!(q.meta().saved_crc().is_some());
    }
}

/// The audio of `a_late_holder_fails_the_load`: run a block each time the
/// UI reads its clock, so the test is one thread and deterministic.
struct LateAudio {
    tok: AudioToken,
    link: &'static LoadLink,
    old: SourceId,
    /// The voice took the source once the drain's gate moved it.
    late: bool,
    ms: u32,
}

static LATE: std::sync::Mutex<Option<LateAudio>> = std::sync::Mutex::new(None);

/// The UI's clock: each read is a block of the late holder's audio and a
/// millisecond.
fn late_ms() -> u32 {
    let mut g = LATE.lock().unwrap();
    let a = g.as_mut().expect("the late audio");
    let moving = a.tok.begin_block().moving(a.old);
    a.late |= moving;
    a.tok.store_sounding(if a.late { a.old.bit() } else { 0 });
    a.link.ack(a.link.epoch());
    a.ms += 1;
    a.ms
}

/// A voice that takes an old source after the kill was acked, while the
/// drain moves it, and never lets go: pass 2 can't get the arena pass 1
/// planned for, so the load fails whole (NEW, LOAD FAILED), never lossy.
#[test]
fn a_late_holder_fails_the_load() {
    let (src, _) = full_dense_slots(48);
    let file = encode_project(&src);
    let room = ARENA_BYTES - src.pool().used().bytes() as usize;
    let mut s = MemStore::new(1);
    put_project(&mut s, 1, &file);
    let (mut q, t) = Project::boxed();
    let old = q.source_store(sref(99, 0), &vec![7; room]).unwrap();
    let link: &'static LoadLink = Box::leak(Box::new(LoadLink::new()));
    *LATE.lock().unwrap() = Some(LateAudio {
        tok: q.pool().table().reader().expect("one reader"),
        link,
        old,
        late: false,
        ms: 0,
    });
    q.set_gate_clock(late_ms);
    let vol = s.mount().unwrap();
    let id = ProjectId::new(1).unwrap();
    let go = ReplaceGuard::check(&q, t, ProjectSource::File { id, vol })
        .unwrap_or_else(|n| n.into_pending().anyway(&q));
    let out = load_project(&mut Card::new(), &mut s, &mut q, go, link);
    assert!(
        LATE.lock().unwrap().as_ref().unwrap().late,
        "it took it late"
    );
    assert!(out.swap.is_some());
    assert_eq!(out.note, Some(ProjectNote::LoadFailed(Subject::File(id))));
    assert_eq!(q.meta().file(), None, "NEW");
}

/// An audio that stalled before the bump: its last `sounding` is 0, but it
/// never acks the kill, so nothing says a block ran since. The load is
/// refused untouched (Busy), not run into a drain that can't finish.
#[test]
fn a_stalled_audio_refuses_untouched() {
    let (src, _) = full_dense_slots(48);
    let mut s = MemStore::new(1);
    put_project(&mut s, 1, &encode_project(&src));
    let (mut q, t) = Project::boxed();
    let old = q.source_store(sref(99, 0), &[7; 600]).unwrap();
    let mut tok = q.pool().table().reader().expect("one reader");
    let _ = tok.begin_block();
    tok.store_sounding(0);
    let vol = s.mount().unwrap();
    let id = ProjectId::new(1).unwrap();
    let go = ReplaceGuard::check(&q, t, ProjectSource::File { id, vol })
        .unwrap_or_else(|n| n.into_pending().anyway(&q));
    let out = load_project(&mut Card::new(), &mut s, &mut q, go, &LoadLink::new());
    assert!(out.swap.is_some());
    assert_eq!(out.note, Some(ProjectNote::Busy(Subject::File(id))));
    assert_eq!(q.pool().find_source(sref(99, 0)), Some(old), "untouched");
}

/// The audio of `a_long_audio_period_still_loads`: a block every 200 ms
/// of the UI's clock, as a long desktop buffer renders them; of
/// `pass_one_counts_the_whole_arena`'s `fades`, a block every read.
struct SlowAudio {
    tok: AudioToken,
    link: &'static LoadLink,
    old: SourceId,
    at: u32,
    ms: u32,
    /// UI clock ms a block.
    period: u32,
}

type AudioCell = std::sync::Mutex<Option<SlowAudio>>;

static SLOW: AudioCell = std::sync::Mutex::new(None);
static FADES: AudioCell = std::sync::Mutex::new(None);

const SLOW_PERIOD_MS: u32 = 200;

fn slow_ms() -> u32 {
    clocked(&SLOW)
}

fn fades_ms() -> u32 {
    clocked(&FADES)
}

/// The UI's clock: a millisecond a read, and a block of `cell`'s audio
/// each `period`. Its voice holds the old source until the kill.
fn clocked(cell: &AudioCell) -> u32 {
    let mut g = cell.lock().unwrap();
    let a = g.as_mut().expect("the clocked audio");
    a.ms += 1;
    if a.ms.is_multiple_of(a.period) {
        let _ = a.tok.begin_block();
        let killed = a.link.epoch() != a.at;
        a.tok.store_sounding(if killed { 0 } else { a.old.bit() });
        if killed {
            a.link.ack(a.link.epoch());
        }
    }
    a.ms
}

/// ADR 0099: the load's waits scale with the audio's period. A 200 ms
/// callback acks the kill past 50 ms; the waits allow three periods, so the
/// project loads whole instead of being refused.
#[test]
fn a_long_audio_period_still_loads() {
    let (src, _) = full_dense_slots(48);
    let mut s = MemStore::new(1);
    put_project(&mut s, 1, &encode_project(&src));
    let (mut q, t) = Project::boxed();
    let old = q.source_store(sref(99, 0), &[7; 600]).unwrap();
    let link: &'static LoadLink = Box::leak(Box::new(LoadLink::new()));
    let mut tok = q.pool().table().reader().expect("one reader");
    tok.set_period_us(SLOW_PERIOD_MS * 1_000);
    let _ = tok.begin_block();
    tok.store_sounding(old.bit());
    *SLOW.lock().unwrap() = Some(SlowAudio {
        tok,
        link,
        old,
        at: link.epoch(),
        ms: 1,
        period: SLOW_PERIOD_MS,
    });
    q.set_gate_clock(slow_ms);
    let vol = s.mount().unwrap();
    let id = ProjectId::new(1).unwrap();
    let go = ReplaceGuard::check(&q, t, ProjectSource::File { id, vol })
        .unwrap_or_else(|n| n.into_pending().anyway(&q));
    let out = load_project(&mut Card::new(), &mut s, &mut q, go, link);
    assert_eq!(out.note, None, "loaded whole");
    assert_eq!(q.meta().name(), src.meta().name());
    assert_eq!(q.pool().find_source(sref(99, 0)), None, "retired");
    assert_eq!(q.pool().sound_count(), src.pool().sound_count());
}
