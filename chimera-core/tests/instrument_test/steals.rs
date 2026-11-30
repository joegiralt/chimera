// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Review Focus: switching a held chord that fills the pool to a costlier
/// Sound must not push it over the CPU budget; the voices over budget are
/// cut, and as many as the Modal default's cost allows keep sounding.
#[test]
fn sound_change_mid_chord_stays_in_budget() {
    use chimera_core::dsp::voice::Voice;
    use chimera_core::params::{EngineType, ParamSnapshot};
    let budget = SampleBudget::for_cpu(CPU_HZ_REV_V);
    let mut rig = Rig::rev_v();
    let mut shared = AudioShared::default();
    for n in 0..MAX_VOICES as u8 {
        rig.inst.handle(on(0, 60 + n), &shared);
    }
    rig.block(&shared);
    // Beside the bus, the control reserve and the Part's fixed overhead.
    let fits = |p: &ParamSnapshot| {
        let reserved = FxBus::COST.0 + chimera_core::budget::CONTROL_RESERVE.0;
        let room = budget.as_cost().0 - reserved - chimera_core::budget::PART_FIRST.0;
        (room / Voice::cost(p, &ModState::new()).0).min(MAX_VOICES as u32) as usize
    };
    let held = fits(&shared.parts[0].params);
    assert_eq!(
        rig.inst
            .allocator()
            .slots()
            .iter()
            .filter(|s| !s.is_free())
            .count(),
        held
    );
    *shared.parts[0].params = ParamSnapshot::for_engine(EngineType::Modal);
    rig.block(&shared);
    let a = rig.inst.allocator();
    assert!(a.sounding_cost() + FxBus::COST <= budget.as_cost());
    let modal = Voice::cost(
        &ParamSnapshot::for_engine(EngineType::Modal),
        &shared.parts[0].mod_state,
    );
    let expected = ((budget.as_cost().0 - FxBus::COST.0 - chimera_core::budget::PART_FIRST.0)
        / modal.0)
        .min(held as u32);
    let busy: Vec<_> = a.slots().iter().filter(|s| !s.is_free()).collect();
    assert_eq!(busy.len(), expected as usize);
    // Each a MODAL voice; the Part's knobs are its terms (ADR 0112, 0343).
    assert!(busy.iter().all(|s| s.cost() == modal));
}

/// ADR 0040, 0049: eight held INIT notes all sound at rev V's budget, with
/// or without the master tape (ADR 0055; seven at the 70 % share, before
/// ADR 0124); twelve are held and the budget, not the pool of twelve (ADR
/// 0341), keeps eight sounding.
#[test]
fn eight_init_voices_fit_rev_v() {
    let mut rig = Rig::rev_v();
    let shared = AudioShared::default();
    for n in 0..MAX_VOICES as u8 {
        rig.inst.handle(on(0, 60 + n), &shared);
    }
    for _ in 0..4 {
        rig.block(&shared);
    }
    let a = rig.inst.allocator();
    // Seven beside the master tape's bus (ADR 0343).
    let fit = if cfg!(feature = "master-tape") {
        7
    } else {
        INIT_VOICES
    };
    assert_eq!(
        a.slots().iter().filter(|s| !s.is_free()).count(),
        fit as usize
    );
    let budget = SampleBudget::for_cpu(CPU_HZ_REV_V).as_cost();
    assert!(
        a.sounding_cost() + FxBus::COST <= budget,
        "{:?}",
        a.sounding_cost()
    );
}

/// Blocks after a lone note-off (note 60, default Sound) until the voice's
/// engine goes quiet and the allocator frees it.
fn blocks_until_free() -> usize {
    let mut rig = Rig::new();
    let shared = AudioShared::default();
    rig.inst.handle(on(0, 60), &shared);
    for _ in 0..20 {
        rig.block(&shared);
    }
    rig.inst.handle(off(0, 60), &shared);
    let mut blocks = 0;
    while !rig.inst.allocator().slots()[0].is_free() {
        rig.block(&shared);
        blocks += 1;
        assert!(blocks < 2_000, "voice never freed");
    }
    blocks
}

/// Controller item (a): a voice is freed only when the note it plays *now*
/// goes quiet — never on a report about the note it played before. Voice 0
/// takes a new note around the block where its old tail ends (stolen while
/// still releasing, or taken right as it is freed). The new note is a Modal
/// pluck on part 2, which rings out for many blocks even when released at
/// once: so it must survive being held for 20 blocks, and also being
/// released before it has rendered a single block (`held == 0`) — the case
/// where a stale "old note went quiet" report would free it unheard.
#[test]
fn stealing_a_releasing_voice_does_not_free_the_new_note() {
    let n = blocks_until_free();
    assert!(n > 2);
    let mut shared = AudioShared::default();
    *shared.parts[1].params = ParamSnapshot::for_engine(EngineType::Modal);
    // Every effect billed throughout (ADR 0361): the budget stays full.
    shared.parts[5].params.out.sends = [SendLevel::FULL; 3];
    for (after_off, held) in [n - 2, n - 1, n, n + 1]
        .into_iter()
        .flat_map(|a| [(a, 0), (a, 20)])
    {
        let mut rig = Rig::full_pool();
        for k in 0..INIT_VOICES {
            rig.inst.handle(on(0, 60 + k), &shared); // the budget full, voice 0 oldest
        }
        for _ in 0..20 {
            rig.block(&shared);
        }
        rig.inst.handle(off(0, 60), &shared);
        for _ in 0..after_off {
            rig.block(&shared);
        }
        rig.inst.handle(on(1, 72), &shared); // voice 0: stolen, or free again
        let s = rig.inst.allocator().slots()[0];
        assert_eq!(
            (s.part(), s.note(), s.held()),
            (Some(PartId::ALL[1]), MidiNote::new(72), true),
            "{after_off}: voice 0 took it"
        );
        for b in 0..held {
            rig.block(&shared);
            assert!(
                rig.inst.allocator().slots()[0].held(),
                "{after_off}: new note freed at block {b}"
            );
        }
        rig.inst.handle(off(1, 72), &shared);
        let mut blocks = 0;
        while !rig.inst.allocator().slots()[0].is_free() {
            rig.block(&shared);
            blocks += 1;
            assert!(blocks < 20_000, "voice never freed");
        }
        assert!(
            blocks > 50,
            "{after_off}/{held}: new note freed after {blocks} blocks, before it rang out"
        );
    }
}

/// Controller item (a), Mono: a Mono part retriggers its own releasing
/// voice around the block where the old tail ends — here with a Modal pluck,
/// which rings out even when released at once. The new note is not freed
/// early, whether held for 20 blocks or released before it rendered.
#[test]
fn retriggering_a_releasing_mono_voice_does_not_free_the_new_note() {
    let n = blocks_until_free();
    let mut init = AudioShared::default();
    init.parts[0].mix.set_mode(PartMode::Mono);
    let mut modal = init.clone();
    *modal.parts[0].params = ParamSnapshot::for_engine(EngineType::Modal);
    for (after_off, held) in [n - 2, n - 1, n, n + 1]
        .into_iter()
        .flat_map(|a| [(a, 0), (a, 20)])
    {
        let mut rig = Rig::new();
        rig.inst.handle(on(0, 60), &init);
        for _ in 0..20 {
            rig.block(&init);
        }
        rig.inst.handle(off(0, 60), &init);
        for _ in 0..after_off {
            rig.block(&init);
        }
        rig.inst.handle(on(0, 62), &modal);
        for b in 0..held {
            rig.block(&modal);
            let s = rig
                .inst
                .allocator()
                .slots()
                .iter()
                .find(|s| !s.is_free())
                .copied();
            let s = s.unwrap_or_else(|| panic!("{after_off}: new note freed at block {b}"));
            assert_eq!((s.note(), s.held()), (MidiNote::new(62), true));
        }
        rig.inst.handle(off(0, 62), &modal);
        let mut blocks = 0;
        while rig.inst.allocator().slots().iter().any(|s| !s.is_free()) {
            rig.block(&modal);
            blocks += 1;
            assert!(blocks < 20_000, "voice never freed");
        }
        assert!(
            blocks > 50,
            "{after_off}/{held}: new note freed after {blocks} blocks, before it rang out"
        );
    }
}

/// Review Focus (stuck notes): one Part holds the same key from two
/// channels — C4 from channel 1, then the Part moves to channel 4 and C4
/// comes again. The second re-strikes the key's voice (ADR 0062), which
/// channel 4's note-off releases, in either order; channel 1's releases
/// nothing, and the voice rings out and is freed.
#[test]
fn same_note_from_two_channels_releases_both_voices() {
    for ch4_first in [true, false] {
        let mut rig = Rig::new();
        let mut shared = AudioShared::default();
        rig.inst.handle(on(0, 60), &shared); // voice 0
        rig.block(&shared);
        shared.parts[0].mix.channel = MidiChannel::new(3).unwrap();
        rig.inst.handle(on(3, 60), &shared); // voice 0, re-struck
        rig.block(&shared);
        let part0 = rig
            .inst
            .allocator()
            .slots()
            .iter()
            .filter(|s| s.part() == Some(PartId::ALL[0]));
        assert_eq!(part0.count(), 1, "one voice");
        let (first, second) = if ch4_first { (3, 0) } else { (0, 3) };
        rig.inst.handle(off(first, 60), &shared);
        let held = rig.inst.allocator().slots()[0].held();
        assert_eq!(held, !ch4_first, "channel {first}'s note-off");
        rig.inst.handle(off(second, 60), &shared);
        assert!(!rig.inst.allocator().slots()[0].held());
        let mut blocks = 0;
        while rig.inst.allocator().slots().iter().any(|s| !s.is_free()) {
            rig.block(&shared);
            blocks += 1;
            assert!(
                blocks < 3_000,
                "stuck: {:?}",
                rig.inst.allocator().slots().map(|s| (s.part(), s.held()))
            );
        }
    }
}

/// Six SAW LEAD notes, then the chord's Sound becomes TX EPIANO, which fits
/// five (ADR 0026): one voice is shed. `release` notes are let go first.
fn shed_one(release: &[u8]) -> (Rig, AudioShared) {
    let light = AudioShared::from_performance(&factory(4));
    let heavy = AudioShared::from_performance(&factory(1));
    let mut rig = Rig::new();
    for n in CHORD6 {
        rig.inst.handle(on(0, n), &light);
    }
    for _ in 0..20 {
        rig.block(&light);
    }
    for &n in release {
        rig.inst.handle(off(0, n), &light);
    }
    rig.block(&light);
    assert_eq!(
        rig.inst
            .allocator()
            .slots()
            .iter()
            .filter(|s| !s.is_free())
            .count(),
        6
    );
    rig.block(&heavy);
    (rig, heavy)
}

fn dying(rig: &Rig) -> Vec<(usize, u8)> {
    let slots = rig.inst.allocator().slots();
    (0..slots.len())
        .filter(|&v| slots[v].dying())
        .map(|v| (v, slots[v].note().unwrap().get()))
        .collect()
}

/// ADR 0027: a recost over budget takes a released tail, the oldest, before
/// any held note; the dying voice is not reallocated, and frees when the
/// fade ends, back within budget.
#[test]
fn a_patch_edit_over_budget_fades_a_tail_first() {
    let (mut rig, heavy) = shed_one(&[64, 55]);
    let d = dying(&rig);
    assert_eq!(
        d.iter().map(|x| x.1).collect::<Vec<_>>(),
        [55],
        "the oldest tail"
    );
    let v = d[0].0;
    rig.inst.handle(on(0, 90), &heavy);
    let s = rig.inst.allocator().slots()[v];
    assert!(
        s.dying() && s.note() == MidiNote::new(55),
        "reallocated mid-fade"
    );
    rig.block(&heavy); // the fade's second block
    let a = rig.inst.allocator();
    assert!(a.slots()[v].is_free());
    assert!(a.sounding_cost() + FxBus::COST <= BUDGET.as_cost());
}

/// With only held notes, the newest is shed. It keeps its slot, not
/// reallocated, through the two-block fade (the block it was shed in and
/// the next), then frees.
#[test]
fn a_patch_edit_over_budget_fades_the_newest_held_note() {
    let (mut rig, heavy) = shed_one(&[]);
    let d = dying(&rig);
    assert_eq!(d.iter().map(|x| x.1).collect::<Vec<_>>(), [72]);
    rig.inst.handle(off(0, 48), &heavy); // a tail to steal
    rig.inst.handle(on(0, 90), &heavy);
    assert_eq!(dying(&rig), d, "reallocated mid-fade");
    rig.block(&heavy);
    assert!(dying(&rig).is_empty());
    let a = rig.inst.allocator();
    assert_eq!(a.slots().iter().filter(|s| !s.is_free()).count(), 5);
    assert!(a.sounding_cost() + FxBus::COST <= BUDGET.as_cost());
}

/// private #33 M1: a note-on in the same block as a patch edit is judged against
/// the new patch's costs, so it is not admitted and then shed at once. The
/// edit sheds the newest held note, 67, as `render` would; the note-on then
/// steals the oldest held note, 48 (voice_alloc rule 4), as it would a
/// block later.
#[test]
fn a_note_on_with_a_patch_edit_is_judged_at_the_new_cost() {
    let light = AudioShared::from_performance(&factory(4)); // SAW LEAD: 6
    let heavy = AudioShared::from_performance(&factory(6)); // MORPH PAD: 4
    let mut rig = Rig::new();
    for n in &CHORD6[..5] {
        rig.inst.handle(on(0, *n), &light);
    }
    for _ in 0..4 {
        rig.block(&light);
    }
    rig.inst.handle(on(0, 90), &heavy);
    for _ in 0..4 {
        rig.block(&heavy);
    }
    let a = rig.inst.allocator();
    assert!(a.sounding_cost() + FxBus::COST <= BUDGET.as_cost());
    assert_eq!(slots_of(&rig, 90).len(), 1, "the new note plays");
    let (v, dying) = slots_of(&rig, 90)[0];
    assert!(!dying && rig.inst.allocator().slots()[v].held());
    assert!(peak(rig.inst.part_bus(0)) > 0.0);
    assert_eq!(rig.inst.allocator().refused(), 0);
    assert!(slots_of(&rig, 48).is_empty() && slots_of(&rig, 67).is_empty());
    for n in [55, 60, 64] {
        assert_eq!(slots_of(&rig, n).len(), 1, "{n} still held");
    }
}

/// private #33 M7: with the pool full only because voices are fading out, a note
/// that fits the budget takes a dying slot and plays once the fade ends; no
/// held note is stolen and none is refused.
#[test]
fn a_note_on_waits_out_a_fade_before_stealing_a_held_note() {
    let perf = |lead: usize| {
        let mut p = factory(lead);
        **p.edit(PartId::ALL[1]).sound = chimera_core::factory::factory_sound(5).unwrap(); // SQR BASS
        AudioShared::from_performance(&p)
    };
    let (light, heavy) = (perf(4), perf(6)); // SAW LEAD fills the pool, MORPH PAD two short
    let mut rig = Rig::new();
    *rig.inst = Instrument::new(SR, morph_pad_plus_sqr_bass_budget());
    for n in CHORD_FULL {
        rig.inst.handle(on(0, n), &light);
    }
    for _ in 0..4 {
        rig.block(&light);
    }
    rig.block(&heavy); // two are shed
    let dying: Vec<usize> = (0..MAX_VOICES)
        .filter(|&v| rig.inst.allocator().slots()[v].dying())
        .collect();
    assert_eq!(dying.len(), 2);
    rig.inst.handle(on(1, 40), &heavy);
    let a = rig.inst.allocator();
    assert_eq!(a.refused(), 0);
    let held: Vec<_> = a
        .slots()
        .iter()
        .filter(|s| s.part() == Some(PartId::ALL[0]) && s.held() && !s.dying())
        .collect();
    assert_eq!(held.len(), MAX_VOICES - 2, "no held note stolen");
    let (v, d) = slots_of(&rig, 40)[0];
    assert!(dying.contains(&v) && !d);
    rig.block(&heavy); // the fade's second block: bass still silent
    assert_eq!(peak(rig.inst.part_bus(1)), 0.0);
    rig.block(&heavy);
    assert!(
        peak(rig.inst.part_bus(1)) > 0.0,
        "the bass plays after the fade"
    );
    assert!(rig.inst.allocator().slots()[v].held());
}

/// ADR 0027: a patch edit that sheds a note still waiting out a fade drops
/// it unheard, and counts it as refused.
#[test]
fn a_shed_waiting_note_counts_as_refused() {
    let perf = |lead: usize, other: usize| {
        let mut p = factory(lead);
        **p.edit(PartId::ALL[1]).sound = chimera_core::factory::factory_sound(other).unwrap();
        AudioShared::from_performance(&p)
    };
    let mut rig = Rig::new();
    *rig.inst = Instrument::new(SR, morph_pad_plus_sqr_bass_budget());
    let light = perf(4, 5);
    for n in CHORD_FULL {
        rig.inst.handle(on(0, n), &light);
    }
    for _ in 0..4 {
        rig.block(&light);
    }
    let heavy = perf(6, 5);
    rig.block(&heavy); // two shed
    rig.inst.handle(on(1, 40), &heavy); // waits on a dying slot
    assert_eq!(slots_of(&rig, 40).len(), 1);
    rig.block(&perf(6, 7)); // part 2 now MORPH KEYS: the waiting note goes
    assert_eq!(rig.inst.allocator().refused(), 1);
    for _ in 0..4 {
        rig.block(&perf(6, 7));
    }
    assert!(slots_of(&rig, 40).is_empty());
    assert_eq!(peak(rig.inst.part_bus(1)), 0.0);
}

/// private #33: a steal from another Part on the same engine fades the old sound
/// out on its own Part's bus, then starts the new note clean.
#[test]
fn a_steal_from_another_part_fades_on_the_old_bus() {
    let mut p = factory(4); // SAW LEAD on both Parts
    **p.edit(PartId::ALL[1]).sound = chimera_core::factory::factory_sound(4).unwrap();
    let shared = AudioShared::from_performance(&p);
    let mut rig = Rig::new();
    for n in CHORD6 {
        rig.inst.handle(on(0, n), &shared);
    }
    for _ in 0..4 {
        rig.block(&shared);
    }
    rig.inst.handle(off(0, 48), &shared);
    rig.block(&shared);
    rig.inst.handle(on(1, 40), &shared); // steals the tail of 48
    let (v, _) = slots_of(&rig, 40)[0];
    for _ in 0..2 {
        rig.block(&shared);
        assert_eq!(peak(rig.inst.part_bus(1)), 0.0, "fading on part 1's bus");
    }
    rig.block(&shared);
    assert!(peak(rig.inst.part_bus(1)) > 0.0, "then the new note plays");
    assert!(rig.inst.allocator().slots()[v].held());
}

/// A Mono Part that retriggers its own note still waiting out another
/// Part's fade replaces it unheard: counted as refused.
#[test]
fn a_mono_retrigger_of_a_waiting_note_counts_it_as_refused() {
    let (mut rig, shared) = full_pool(PartMode::Mono);
    rig.inst.handle(on(1, 40), &shared); // steals 48, waits
    let (v, _) = slots_of(&rig, 40)[0];
    rig.inst.handle(on(1, 41), &shared); // same voice, before 40 sounds
    assert_eq!(slots_of(&rig, 41), [(v, false)]);
    assert_eq!(rig.inst.allocator().refused(), 1);
    for _ in 0..3 {
        rig.block(&shared);
    }
    assert!(peak(rig.inst.part_bus(1)) > 0.0, "41 plays");
}

/// A second Part that steals a slot whose note is still waiting (released
/// before it sounded) drops that note: counted as refused.
#[test]
fn a_steal_of_a_waiting_note_counts_it_as_refused() {
    let (mut rig, shared) = full_pool(PartMode::Poly);
    rig.inst.handle(on(1, 90), &shared); // steals 48, waits
    let (v, _) = slots_of(&rig, 90)[0];
    rig.inst.handle(off(1, 90), &shared); // a short note, still unheard
    rig.inst.handle(on(2, 70), &shared); // takes the released slot
    assert_eq!(slots_of(&rig, 70), [(v, false)]);
    assert_eq!(rig.inst.allocator().refused(), 1);
    for _ in 0..3 {
        rig.block(&shared);
    }
    assert_eq!(peak(rig.inst.part_bus(1)), 0.0, "90 never sounds");
    assert!(peak(rig.inst.part_bus(2)) > 0.0, "70 plays");
}
