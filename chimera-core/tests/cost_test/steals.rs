// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// What the voices render now, each at the Sound it plays (a stolen
/// voice's fade at the Sound it fades), the FX bus beside them: what the
/// allocator's bill must cover.
fn rendered(inst: &chimera_core::instrument::Instrument, shared: &AudioShared) -> u32 {
    let parts = inst.sounding_parts();
    let active = inst.active();
    (0..MAX_VOICES)
        .filter(|&v| active[v])
        .map(|v| {
            let p = &shared.parts[parts[v].map_or(0, |p| p.index())];
            Voice::cost(&p.params, &p.mod_state).0
        })
        .sum::<u32>()
        + FxBus::COST.0
}

/// ADR 0091: a voice taken for another Part's note fades out on its own
/// Sound for `Voice::FADE` before the note starts, so its slot is billed
/// at the costlier of the two until then. A16 ∪ A17 keys fill the budget;
/// a TX note (704) takes a key's voice, still 909 while it fades. Billed at
/// 704, the 205 "freed" would let a Modal note (487) in beside the fade,
/// over the budget; billed at 909, it takes a key too, and waits.
#[test]
fn a_stolen_voice_is_billed_until_its_fade_ends() {
    // Rev V's room and the entering Parts' overhead: the fade's bill tested.
    let room = SampleBudget::for_cpu(CPU_HZ_REV_V).as_cost().0 + 2 * PART_REST.0;
    let hz = u64::from(room) * 4_800_000 / u64::from(chimera_core::hw::AUDIO_BUDGET_PERCENT);
    let mut r = common::InstRig::with_budget(SampleBudget::for_cpu(hz as u32));
    let budget = room;
    *r.shared.parts[5].params = a16_a17_sound();
    *r.shared.parts[0].params = chimera_core::factory::factory_sound(0).unwrap().params;
    *r.shared.parts[1].params = ParamSnapshot::for_engine(EngineType::Modal);
    // Beside the master tape's bus, ADR 0110's 6 a voice leaves room for five.
    for k in 0..if TAPE { 5 } else { 6 } {
        r.note_on(5, 36 + 12 * k);
    }
    r.render(1);
    r.note_on(0, 60);
    r.note_on(1, 64);
    let mut most = 0;
    for _ in 0..8 {
        let before = rendered(&r.inst, &r.shared);
        r.render(1);
        most = most.max(before).max(rendered(&r.inst, &r.shared));
    }
    assert!(most <= budget, "{most} rendered of {budget}");
    let sounding = r.inst.sounding_parts();
    let active = r.inst.active();
    for p in [0u8, 1] {
        assert!(
            (0..MAX_VOICES)
                .any(|v| active[v] && sounding[v].map(|q| q.index()) == Some(usize::from(p))),
            "Part {} sounds",
            p + 1
        );
    }
}

/// The STRESS scene (the bench's): NEW's Sounds on Parts 1–5, A16 ∪ A17
/// on Part 6, its six keys down a block after ORBIT starts (or, with
/// `keys_first`, before), ORBIT playing NEW's groove. Every block, the
/// most voices sounding and the most the voices and bus rendered; and
/// whether every block from ORBIT's start held all six keys, none stolen
/// or shed.
fn stress(keys_first: bool, blocks: usize) -> (usize, u32, bool) {
    use chimera_core::factory::factory_sound;
    use chimera_core::orbit::runner::OrbitRunner;
    use chimera_core::part::PartParams;
    use chimera_core::project::{NEW_PARTS, Project};
    let (project, _) = Project::boxed();
    let mut r = common::InstRig::with_budget(SampleBudget::for_cpu(CPU_HZ_REV_V));
    *r.shared = AudioShared::from_performance(project.perf());
    for (i, part) in r.shared.parts.iter_mut().enumerate() {
        part.mix = PartParams::for_part(i);
        let s = NEW_PARTS.get(i).and_then(|s| factory_sound(s.index()));
        let s = s.unwrap_or_else(|| chimera_core::preset::Sound::init(EngineType::Algo));
        (*part.params, *part.mod_state) = (s.params, s.mod_state);
    }
    *r.shared.parts[5].params = a16_a17_sound();
    let ch = r.shared.parts[5].mix.channel.get();
    let keys = |r: &mut common::InstRig| {
        for k in 0..6 {
            r.note_on(ch, 36 + 12 * k);
        }
    };
    if keys_first {
        keys(&mut r);
    }
    r.shared
        .orbit
        .push(chimera_core::orbit::channel::Cmd::TogglePlay);
    let sr = core::num::NonZeroU32::new(common::SR).unwrap();
    let mut runner = Box::new(OrbitRunner::new(sr));
    let (mut voices, mut most, mut kept) = (0, 0, true);
    for b in 0..blocks {
        if b == 1 && !keys_first {
            keys(&mut r);
        }
        runner.block(&mut r.inst, &r.shared);
        let before = rendered(&r.inst, &r.shared);
        r.render(1);
        voices = voices.max(r.inst.sounding());
        most = most.max(before).max(rendered(&r.inst, &r.shared));
        let a = r.inst.allocator();
        let origins = r.inst.origins();
        let held = (0..MAX_VOICES)
            .filter(|&v| {
                let s = a.slots()[v];
                s.part() == Some(PartId::ALL[5])
                    && s.held()
                    && !s.dying()
                    && origins[v] == NoteOrigin::Live
            })
            .count();
        kept &= held == 6;
    }
    (voices, most, kept)
}

/// The bench's STRESS run: 10 s, past NEW's four bars.
const STRESS_BLOCKS: usize = 7_500;

/// ADR 0091: in the STRESS scene with the keys down a block after ORBIT
/// starts, what the voices and bus render leaves room for ORBIT's own
/// block and a burst in every block. Keys down before it keep sounding,
/// all six, past that (its reserve refuses, it never steals them or sheds),
/// within the budget.
#[test]
fn orbit_and_a_burst_fit_beside_what_renders() {
    whole_bills();
    use chimera_core::instrument::Instrument;
    use chimera_core::orbit::runner::OrbitRunner;
    let budget = SampleBudget::for_cpu(CPU_HZ_REV_V).as_cost().0;
    for keys_first in [true, false] {
        let (voices, most, kept) = stress(keys_first, STRESS_BLOCKS);
        // Six down first (none stolen or shed once ORBIT starts); five a
        // block after: ORBIT's reserve refuses a sixth at 1,047 (ADR 0343).
        assert_eq!(
            voices,
            if keys_first && !TAPE { 6 } else { 5 },
            "{keys_first}"
        );
        assert!(kept || !(keys_first && !TAPE), "a key stolen or shed");
        let room = match keys_first {
            true => 0,
            false => Instrument::BURST.0 + OrbitRunner::COST.0,
        };
        assert!(
            most + room <= budget,
            "keys first {keys_first}: {most} + {room} of {budget}, {voices} voices"
        );
    }
}

/// ADR 0091: the Parts are costed once a block. A burst of note-ons, here
/// all refused (no budget), costs them once between them and the render;
/// the next block costs them again.
#[test]
fn a_refused_note_on_does_not_recost() {
    let mut r = common::InstRig::with_budget(SampleBudget::for_cpu(0));
    r.render(1);
    let before = r.inst.costings();
    for n in 60..65 {
        r.note_on(0, n);
    }
    r.render(1);
    assert_eq!(r.inst.allocator().refused(), 5);
    assert_eq!(r.inst.costings(), before + 1, "once for the block");
    r.render(1);
    assert_eq!(r.inst.costings(), before + 2, "and once the next");
}
