// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

// ---------------------------------------------------------------------------
// Through the instrument
// ---------------------------------------------------------------------------

fn writer() -> MutexGuard<'static, KitWriter> {
    static W: OnceLock<Mutex<KitWriter>> = OnceLock::new();
    let mut w = W
        .get_or_init(|| Mutex::new(KitWriter::take().expect("the kit writer, once")))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    // The process's one view, as at boot for each test (private #1138).
    w.reset();
    w
}

/// A pad on INIT DRUM: its key.
fn key(p: u8) -> u8 {
    PadId::new(p - 1).unwrap().index() as u8
}

/// The dspmax case (chimera-releases#5) on a kit: DRUM Part 1 on RESERVE 3
/// rings three pads, each pad's note-off sent at once; Part 2 then plays
/// eight notes. A hit counts toward its reserve until its voice finishes
/// (ADR 0281, 2026-11-18): the kit's three voices are never
/// taken.
#[test]
fn a_reserved_drum_part_keeps_its_hits_through_a_busy_part() {
    let mut w = writer();
    let k = Kit::DEFAULT;
    let mut r = drum_rig(&mut w, PLAY_BUDGET, &k, &k);
    r.shared.parts[0].mix.set_voices(reserved(0, 3).1);
    r.shared.parts[1].mix.channel = chimera_core::MidiChannel::new(1).unwrap();
    for p in [1, 2, 5] {
        r.note_on_vel(0, key(p), 127);
        r.note_off(0, key(p));
        r.render(1);
    }
    let kit: Vec<usize> = drum_hits(&r.inst).map(|(v, _)| v).collect();
    assert_eq!(kit.len(), 3);
    let slots = r.inst.allocator().slots();
    assert!(kit.iter().all(|&v| !slots[v].held()), "every pad's key up");
    for i in 0..8 {
        r.note_on_vel(1, 60 + i, 100);
        r.render(1);
    }
    let slots = r.inst.allocator().slots();
    for v in kit {
        assert_eq!(slots[v].part(), Some(part(0)), "voice {v} kept");
        assert!(!slots[v].dying());
    }
}

/// R1, "until its voice finishes": a hit whose voice has ended frees its
/// slot and its guard though its pad's key is still down (a source with
/// no note-off). The kit's three hits, keys never let go, end; another
/// Part's eight notes then get all eight voices, and the late note-offs
/// change nothing.
#[test]
fn a_finished_hit_frees_its_slot_with_its_key_down() {
    let mut w = writer();
    let k = Kit::DEFAULT;
    let mut r = drum_rig(&mut w, PLAY_BUDGET, &k, &k);
    r.shared.parts[0].mix.set_voices(reserved(0, 3).1);
    r.shared.parts[1].mix.channel = chimera_core::MidiChannel::new(1).unwrap();
    for p in [1, 2, 5] {
        r.note_on_vel(0, key(p), 127);
        r.render(1);
    }
    r.render(20_000);
    assert_eq!(drum_hits(&r.inst).count(), 0, "every hit has ended");
    for i in 0..8 {
        r.note_on_vel(1, 60 + i, 100);
        r.render(1);
    }
    let part1 = |r: &common::InstRig| {
        r.inst
            .allocator()
            .slots()
            .iter()
            .filter(|s| s.part() == Some(part(1)) && !s.dying())
            .count()
    };
    assert_eq!(part1(&r), 8, "the kit's ended hits hold nothing");
    for p in [1, 2, 5] {
        r.note_off(0, key(p));
    }
    r.render(1);
    assert_eq!(part1(&r), 8, "a late note-off is a no-op");
}

/// A project load mid-note (ADR 0046): the held voices fade, and the
/// loaded project's limits (AUTO here, the old Part capped at 1) rule the
/// next notes: three keys take three voices.
#[test]
fn a_project_load_mid_note_plays_by_the_loaded_limits() {
    let mut r = common::InstRig::with_budget(PLAY_BUDGET);
    r.shared.parts[0].mix.set_voices(capped(0, 1).1);
    for k in [60, 64, 67] {
        r.note_on(0, k);
        r.render(1);
    }
    let live = |r: &common::InstRig| {
        r.inst
            .allocator()
            .slots()
            .iter()
            .filter(|s| s.part() == Some(part(0)) && !s.dying())
            .count()
    };
    assert_eq!(live(&r), 1, "capped at 1");
    r.inst.kill_all();
    r.shared.parts[0].mix.set_voices(Asked::AUTO);
    r.render(4);
    for k in [48, 52, 55] {
        r.note_on(0, k);
        r.render(1);
    }
    assert_eq!(live(&r), 3, "the loaded project's AUTO");
}

/// DRUM Part 1 capped at 2, STACK on pad 1: three hits keep two voices.
#[test]
fn a_capped_drum_part_sounds_at_most_its_cap() {
    let mut w = writer();
    let mut k = Kit::DEFAULT;
    k.pad_mut(PadId::new(0).unwrap()).set_retrig(Retrig::Stack);
    let mut r = drum_rig(&mut w, PLAY_BUDGET, &k, &k);
    r.shared.parts[0].mix.set_voices(capped(0, 2).1);
    for p in [1, 1, 2, 5] {
        r.note_on_vel(0, key(p), 127);
        r.render(1);
    }
    let live = r
        .inst
        .allocator()
        .slots()
        .iter()
        .filter(|s| s.part() == Some(part(0)) && !s.dying())
        .count();
    assert_eq!(live, 2);
    assert_eq!(r.inst.allocator().refused(), 0);
}
