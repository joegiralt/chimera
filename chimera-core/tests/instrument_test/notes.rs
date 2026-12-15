// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Part routing by channel at dequeue; parts sharing a channel layer.
#[test]
fn notes_route_by_channel() {
    let mut rig = Rig::new();
    let mut shared = AudioShared::default();
    rig.inst.handle(on(2, 60), &shared);
    rig.block(&shared);
    for p in 0..6 {
        assert_eq!(peak(rig.inst.part_bus(p)) > 0.0, p == 2, "part {p}");
    }
    shared.parts[4].mix.channel = MidiChannel::new(2).unwrap();
    rig.inst.handle(on(2, 64), &shared);
    rig.block(&shared);
    assert!(
        peak(rig.inst.part_bus(4)) > 0.0,
        "part 5 layered on channel 3"
    );
}

/// Rule 5: after note-off the voice keeps rendering its tail and is freed
/// only when its engine goes quiet.
#[test]
fn tails_ring_out_then_free_the_voice() {
    let mut rig = Rig::new();
    let shared = AudioShared::default(); // Algo init, RR 8
    rig.inst.handle(on(0, 60), &shared);
    for _ in 0..20 {
        rig.block(&shared);
    }
    rig.inst.handle(off(0, 60), &shared);
    rig.block(&shared);
    assert!(peak(rig.inst.part_bus(0)) > 0.0, "tail");
    assert_eq!(rig.inst.allocator().slots()[0].part(), Some(PartId::ALL[0]));
    let mut blocks = 0;
    while !rig.inst.allocator().slots()[0].is_free() {
        rig.block(&shared);
        blocks += 1;
        assert!(blocks < 2_000, "voice never freed");
    }
    assert!(
        blocks > 50,
        "freed after {blocks} blocks: before the 0.3 s release ended"
    );
}

/// The load net (ADR 0273): a block past the threshold sheds one voice
/// before the next, the released tail first, then the newest held note,
/// until every voice fades; under it nothing is shed.
#[test]
fn each_overloaded_block_sheds_one_voice_until_none_is_left() {
    let mut rig = Rig::rev_v();
    let shared = AudioShared::default();
    for n in 60..64 {
        rig.inst.handle(on(0, n), &shared);
    }
    for _ in 0..20 {
        rig.block(&shared);
    }
    rig.inst.handle(off(0, 62), &shared);
    rig.block(&shared);
    let live = |r: &Rig| {
        let s = r.inst.allocator().slots();
        s.iter().filter(|s| !s.is_free() && !s.dying()).count()
    };
    assert_eq!(live(&rig), 4);
    // The firmware's glue: `LoadNet::after`, as the audio interrupt calls it.
    let block = BlockBudget::for_cpu(CPU_HZ_REV_V);
    let sheds = Cell::new(0);
    let load = LoadNet::new(CycleCounter::new(true).expect("a counting DWT"), block);
    let (at, over) = (block.shed_at(), Cycles::new(block.block_cycles()));
    let net = |rig: &mut Rig, took: Cycles| {
        let shed = load.after(took, &mut rig.inst);
        sheds.set(sheds.get() + u32::from(shed));
        shed
    };
    for _ in 0..8 {
        assert!(!net(&mut rig, at));
        rig.block(&shared);
    }
    assert_eq!(sheds.get(), 0);
    assert_eq!(live(&rig), 4);
    let shed_note = |r: &Rig| {
        let s = r.inst.allocator().slots();
        let v = s.iter().filter(|s| s.dying()).count();
        (
            v,
            s.iter()
                .find(|s| s.dying())
                .and_then(|s| s.note())
                .map(MidiNote::get),
        )
    };
    assert!(net(&mut rig, Cycles::new(at.get() + 1)));
    assert_eq!(shed_note(&rig), (1, Some(62)), "the tail goes first");
    assert_eq!(live(&rig), 3);
    rig.block(&shared);
    for left in (0..3).rev() {
        assert!(net(&mut rig, over));
        assert_eq!(live(&rig), left);
        rig.block(&shared);
    }
    assert!(!net(&mut rig, over), "nothing left to shed");
    assert_eq!(sheds.get(), 4, "each shed counted once");
    rig.block(&shared);
    rig.block(&shared);
    assert!(rig.inst.allocator().slots().iter().all(|s| s.is_free()));
    assert_eq!(rig.inst.sounding(), 0);
}

/// Six Mono Parts of the costliest factory Sound, MORPH KEYS, spend a
/// budget of exactly six of them (rev V's 75 % admits seven) with two voices
/// still free: a Poly note on top would go over it, and every sounding
/// voice is mono, so nothing can be stolen.
#[test]
fn refused_notes_are_counted_and_silent() {
    // Six Parts: five more Parts' fixed overhead beside `budget_for`'s one.
    super::whole_bills();
    let mut rig = Rig::with_budget(budget_for(
        6 * factory_voice_cost(7)
            + factory_voice_cost(7) / 2
            + 5 * chimera_core::budget::PART_REST.0,
    ));
    let mut perf = Performance::new();
    for p in PartId::ALL {
        **perf.edit(p).sound = chimera_core::factory::factory_sound(7).unwrap();
    }
    let mut shared = AudioShared::from_performance(&perf);
    for p in 0..MAX_PARTS {
        shared.parts[p].mix.set_mode(PartMode::Mono);
        rig.inst.handle(on(p as u8, 60), &shared);
    }
    assert_eq!(rig.inst.allocator().refused(), 0);
    assert!(rig.inst.allocator().slots().iter().any(|s| s.is_free()));
    shared.parts[0].mix.set_mode(PartMode::Poly);
    shared.parts[0].mix.channel = MidiChannel::new(9).unwrap();
    rig.inst.handle(on(9, 72), &shared);
    assert_eq!(rig.inst.allocator().refused(), 1);
}
