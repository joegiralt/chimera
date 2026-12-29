// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// FX diet spec § Tape: on pair 1 only, after its sum. With the tape up,
/// pair 1 changes and pairs 2 and 3 stay bit-identical. Without
/// `master-tape` (ADR 0055) the tape is off the chain: every pair stays
/// bit-identical.
#[test]
fn the_tape_is_on_pair_1_only() {
    let render = |mix: f32| {
        let mut shared = AudioShared::default();
        shared.parts[0].mix.output = DacPair::P1;
        shared.parts[1].mix.output = DacPair::P2;
        (shared.fx.tape.drive, shared.fx.tape.mix) = (1.0, mix);
        let buses: [[f32; BLOCK_SIZE]; MAX_PARTS] = core::array::from_fn(|p| {
            core::array::from_fn(|i| 0.5 * ((i + 7 * p) as f32 * 0.37).sin())
        });
        let written = [true, true, false, false, false, false];
        let mut sends = [[0.0; BLOCK_SIZE]; FX_SENDS];
        let mut pans = MixState::default();
        let mut fx = Box::new(FxBus::new());
        let mut out = Box::new(DacBlocks::new());
        let mut blocks = Vec::new();
        for _ in 0..32 {
            mix_parts(
                &buses,
                &written,
                &mut sends,
                &mut pans,
                &mut fx,
                &shared,
                Tempo::DEFAULT,
                SR,
                &mut out,
            );
            blocks.push(*out.out());
        }
        blocks
    };
    let (off, on) = (render(0.0), render(1.0));
    assert!(
        off.iter()
            .zip(&on)
            .all(|(a, b)| a[1] == b[1] && a[2] == b[2])
    );
    #[cfg(feature = "master-tape")]
    assert!(off.iter().zip(&on).any(|(a, b)| a[0] != b[0]));
    #[cfg(not(feature = "master-tape"))]
    assert!(off.iter().zip(&on).all(|(a, b)| a[0] == b[0]));
}

/// FX diet spec § Master comp: one gain for every pair. A quiet Part on
/// pair 2 is ducked by a loud Part on pair 1.
#[test]
fn the_master_comp_ducks_pair_2_with_pair_1() {
    let render = |ratio: usize| {
        let mut shared = AudioShared::default();
        shared.parts[0].mix.output = DacPair::P1;
        shared.parts[1].mix.output = DacPair::P2;
        (shared.fx.comp.thresh, shared.fx.comp.ratio) =
            (0.25, chimera_core::dsp::comp::Ratio::ALL[ratio]);
        let buses: [[f32; BLOCK_SIZE]; MAX_PARTS] = core::array::from_fn(|p| match p {
            0 => [0.9; BLOCK_SIZE],
            1 => core::array::from_fn(|i| 0.01 * (i as f32 * 0.3).sin()),
            _ => [0.0; BLOCK_SIZE],
        });
        let written = [true, true, false, false, false, false];
        let mut sends = [[0.0; BLOCK_SIZE]; FX_SENDS];
        let mut pans = MixState::default();
        let mut fx = Box::new(FxBus::new());
        let mut out = Box::new(DacBlocks::new());
        let mut energy = 0.0f32;
        for b in 0..128 {
            mix_parts(
                &buses,
                &written,
                &mut sends,
                &mut pans,
                &mut fx,
                &shared,
                Tempo::DEFAULT,
                SR,
                &mut out,
            );
            if b >= 64 {
                energy += out.out()[1].iter().map(|s| s * s).sum::<f32>();
            }
        }
        (energy, fx.master_gr_db())
    };
    let ((open, _), (ducked, gr)) = (render(0), render(7));
    let db = 10.0 * (ducked / open).log10();
    assert!(db < -15.0, "{db} dB");
    assert!(gr > 15.0, "{gr}");
}

/// private #183: Sympathetic tails ringing when the Part switches to String fade
/// out on their own model (exclusive-state § 3) and cost Sympathetic until
/// the fade ends, so String notes played mid-fade are admitted against
/// that, not against String's price.
#[test]
fn a_mode_switch_bills_sounding_tails_at_their_own_model() {
    use chimera_core::dsp::modal::ResonatorMode;
    let voice = |mode| {
        let mut p = ParamSnapshot::for_engine(EngineType::Modal);
        p.modal_mut().expect("a MODAL Sound").mode = mode;
        chimera_core::dsp::voice::Voice::cost(&p, &ModState::new())
    };
    let (sym, string) = (
        voice(ResonatorMode::Sympathetic),
        voice(ResonatorMode::String),
    );
    let mut shared = AudioShared::default();
    *shared.parts[0].params = ParamSnapshot::for_engine(EngineType::Modal);
    shared.parts[0]
        .params
        .modal_mut()
        .expect("a MODAL Sound")
        .mode = ResonatorMode::Sympathetic;
    let mut rig = Rig::rev_v();
    let tails = [48, 52, 55];
    for n in tails {
        rig.inst.handle(on(0, n), &shared);
    }
    rig.block(&shared);
    for n in tails {
        rig.inst.handle(off(0, n), &shared);
    }
    rig.block(&shared);
    let tail_voices: Vec<usize> = (0..MAX_VOICES)
        .filter(|&v| {
            rig.inst.allocator().slots()[v]
                .note()
                .is_some_and(|n| tails.contains(&n.get()))
        })
        .collect();
    assert_eq!(tail_voices.len(), tails.len());
    shared.parts[0]
        .params
        .modal_mut()
        .expect("a MODAL Sound")
        .mode = ResonatorMode::String;
    // The switch's first block: the tails are one block into their fade.
    rig.block(&shared);
    // Five fill the pool beside the tails: the budget alone decides.
    for n in 60..65 {
        rig.inst.handle(on(0, n), &shared);
    }
    // What the next block's voices really cost: a tail's voice, stolen or
    // not, fades out on its own model, and a note it took waits for that.
    let slots = rig.inst.allocator().slots();
    assert!(
        tail_voices.iter().all(|&v| !slots[v].is_free()),
        "the tails still fade"
    );
    let ringing = tail_voices.len();
    let strings = slots.iter().filter(|s| !s.is_free()).count() - ringing;
    let real = sym.0 * ringing as u32 + string.0 * strings as u32;
    let budget = SampleBudget::for_cpu(CPU_HZ_REV_V).as_cost().0;
    assert!(
        real + FxBus::COST.0 <= budget,
        "{ringing} SYM tails and {strings} STR notes cost {real} + FX over {budget}"
    );
}

fn loud(note: u8) -> NoteEvent {
    NoteEvent {
        kind: NoteKind::On(Velocity::new(127).unwrap()),
        ..on(0, note)
    }
}

/// A STRING Part, rendered `blocks` blocks: Part 1's bus.
fn string_blocks(rig: &mut Rig, shared: &AudioShared, blocks: usize, out: &mut Vec<f32>) {
    for _ in 0..blocks {
        rig.block(shared);
        out.extend_from_slice(rig.inst.part_bus(0));
    }
}

fn string_part() -> AudioShared {
    let mut shared = AudioShared::default();
    *shared.parts[0].params = ParamSnapshot::for_engine(EngineType::Modal);
    shared.parts[0]
        .params
        .modal_mut()
        .expect("a MODAL Sound")
        .mode = chimera_core::dsp::modal::ResonatorMode::String;
    shared
}

/// UAT (2026-09-30): three strikes of C3 on a STRING Part,
/// held or released between, ring one voice, as one guitar string
/// re-plucked; and neither a re-strike nor a steal of a loud C2 tail (by
/// a D2, as smooth a pluck) clicks.
#[test]
fn a_restrike_reuses_its_string_and_nothing_clicks() {
    let shared = string_part();
    let mut rig = Rig::full_pool();
    for held in [true, false, true] {
        rig.inst.handle(loud(48), &shared);
        rig.block(&shared);
        if !held {
            rig.inst.handle(off(0, 48), &shared);
        }
        rig.block(&shared);
    }
    assert_eq!(slots_of(&rig, 48).len(), 1, "one voice");
    assert_eq!(rig.inst.sounding(), 1);

    // A loud C2, re-struck ringing; then the pool filled and the C2's
    // tail, the oldest, stolen.
    let mut rig = Rig::full_pool();
    let mut out = Vec::new();
    rig.inst.handle(loud(36), &shared);
    string_blocks(&mut rig, &shared, 40, &mut out);
    rig.inst.handle(off(0, 36), &shared);
    string_blocks(&mut rig, &shared, 20, &mut out);
    rig.inst.handle(loud(36), &shared);
    string_blocks(&mut rig, &shared, 40, &mut out);
    rig.inst.handle(off(0, 36), &shared);
    // Part 2's ALGO INIT fills the rest, on its own bus.
    for n in 0..INIT_VOICES - 1 {
        rig.inst.handle(on(1, 60 + n), &shared);
    }
    string_blocks(&mut rig, &shared, 20, &mut out);
    assert_eq!(slots_of(&rig, 36).len(), 1);
    rig.inst.handle(loud(38), &shared);
    string_blocks(&mut rig, &shared, 20, &mut out);
    assert!(slots_of(&rig, 36).is_empty(), "the C2 stolen");
    // At the model's level, as the models' click checks are set; a block
    // before each event to 8 after.
    let g = chimera_core::dsp::modal::out_gain(chimera_core::dsp::modal::ResonatorMode::String);
    for (what, at) in [("re-strike", 60), ("steal", 120)] {
        let w: Vec<f32> = out[(at - 1) * BLOCK_SIZE..(at + 8) * BLOCK_SIZE]
            .iter()
            .map(|x| x / g)
            .collect();
        let c = common::clicks(&w);
        assert!(c.is_empty(), "{what}: {:?}", &c[..c.len().min(20)]);
    }
}

/// The voice budget reserves the set reverb TYPE's cost over QUAD's (which
/// `FxBus::COST` holds): a pool (with the Part's knobs) that just fits under QUAD sheds a voice
/// when the TYPE becomes ROOM, and keeps all of them if it stays QUAD.
#[test]
fn the_voice_budget_reserves_the_reverb_types_cost() {
    use chimera_core::dsp::reverb::ReverbType;
    let init = AudioShared::default();
    let p = &init.parts[0];
    let voice = chimera_core::dsp::voice::Voice::cost(&p.params, &p.mod_state).0;
    let sheds = |kind: ReverbType| {
        let mut rig = Rig::with_budget(budget_for(6 * voice + Knobs::COST.0 + 10));
        for n in 0..6 {
            rig.note_on(0, 48 + n);
        }
        rig.render(2);
        assert_eq!(rig.inst.sounding(), 6, "six fit under QUAD");
        rig.shared.fx.reverb.kind = kind;
        rig.render(60);
        6 - rig.inst.sounding()
    };
    assert_eq!(sheds(ReverbType::Quad), 0);
    assert!(
        sheds(ReverbType::Room) >= 1,
        "ROOM's 168 a sample sheds one"
    );
}

/// A Sound load moves its sends through the mixer's ease: the send bus
/// glides to the new amount, never snapping (ADR 0123).
#[test]
fn a_sound_load_eases_its_sends() {
    use chimera_core::dsp::knobs::KnobPublisher;
    use chimera_core::project::Loads;
    use chimera_core::tracked::Tracked;
    let mut shared = AudioShared::default();
    let mut knobs = Box::new(KnobPublisher::new());
    let buses = [[1.0f32; BLOCK_SIZE]; MAX_PARTS];
    let mut written = [false; MAX_PARTS];
    written[0] = true;
    let (mut fx, mut mix) = (Box::new(FxBus::new()), MixState::default());
    let mut out = Box::new(DacBlocks::new());
    let mut block = |shared: &AudioShared| {
        let mut sends = [[0.0; BLOCK_SIZE]; FX_SENDS];
        mix_parts(
            &buses,
            &written,
            &mut sends,
            &mut mix,
            &mut fx,
            shared,
            Tempo::DEFAULT,
            SR,
            &mut out,
        );
        sends[2][BLOCK_SIZE - 1]
    };
    for _ in 0..4 {
        assert_eq!(block(&shared), 0.0);
    }
    let mut s = Tracked::fresh(Sound::init(EngineType::Algo));
    s.params.out.sends = [SendLevel::FULL; FX_SENDS];
    shared.publish_sound(0, &s, Loads::NONE.next(), &mut knobs);
    let first = block(&shared);
    assert!(first > 0.0 && first < 0.5, "eases in, not a snap: {first}");
    // The mixer's ease is a 20 ms one-pole (EASE_S): 99 % takes 5 time constants.
    let blocks_in_100_ms = SR as usize / 10 / BLOCK_SIZE;
    let last = (0..blocks_in_100_ms)
        .map(|_| block(&shared))
        .last()
        .unwrap();
    assert!(last >= 0.99, "reached within 100 ms: {last}");
}

/// The header's Part dots: a Part is in the sounding set from its note-on
/// until its voice ends after the note-off, and only its own.
#[test]
fn the_sounding_set_follows_note_on_and_off() {
    use chimera_core::project::{PartId, PartSet};
    let mut rig = Rig::new();
    let shared = AudioShared::default();
    assert_eq!(rig.inst.sounding_set(), PartSet::EMPTY);
    rig.inst.handle(on(0, 60), &shared);
    rig.block(&shared);
    let live = rig.inst.sounding_set();
    assert_eq!(live.len(), 1);
    assert_eq!(live.iter().next(), Some(PartId::ALL[0]));
    rig.inst.handle(off(0, 60), &shared);
    for _ in 0..40_000 {
        rig.block(&shared);
        if rig.inst.sounding_set().is_empty() {
            return;
        }
    }
    panic!("the Part still sounds long after its note-off");
}

/// A sounding Part's OUT moved from pair 2 to pair 3 crossfades over
/// `GATE_BLOCKS` (20 ms), as the stage gates do, never a cut that clicks
/// (private #250): a few blocks in, both pairs carry it; after, pair 3 alone, at
/// the level it had on pair 2.
#[test]
fn an_out_change_crossfades_between_pairs() {
    use chimera_core::dsp::ease::GATE_BLOCKS;
    let mut rig = Rig::new();
    let mut shared = AudioShared::default();
    shared.parts[0].mix.output = DacPair::P2;
    shared.parts[0].params.out.sends = [SendLevel::OFF; FX_SENDS];
    rig.inst.handle(on(0, 60), &shared);
    for _ in 0..200 {
        rig.block(&shared);
    }
    let steady = peak(&rig.out()[1]);
    assert!(steady > 0.01, "the Part sounds on pair 2: {steady}");
    shared.parts[0].mix.output = DacPair::P3;
    let mut peaks = vec![];
    for _ in 0..usize::from(GATE_BLOCKS) + 8 {
        rig.block(&shared);
        peaks.push((peak(&rig.out()[1]) / steady, peak(&rig.out()[2]) / steady));
    }
    let mid = usize::from(GATE_BLOCKS) / 2;
    let (was, now) = peaks[mid];
    assert!(
        (0.2..0.8).contains(&was) && (0.2..0.8).contains(&now),
        "halfway, both pairs: {peaks:?}"
    );
    let (was, now) = *peaks.last().unwrap();
    assert_eq!(was, 0.0, "{peaks:?}");
    assert!((now - 1.0).abs() < 0.05, "{peaks:?}");
}

/// An encoder spin moves OUT twice inside one fade, pair 1 to 2 to 3: no
/// pair's share ever jumps, the one it is leaving fades out first, and it
/// lands on pair 3 alone.
#[test]
fn an_out_spin_never_cuts_a_pair() {
    use chimera_core::dsp::ease::GATE_BLOCKS;
    let mut rig = Rig::new();
    let mut shared = AudioShared::default();
    shared.parts[0].mix.output = DacPair::P2;
    shared.parts[0].params.out.sends = [SendLevel::OFF; FX_SENDS];
    rig.inst.handle(on(0, 60), &shared);
    for _ in 0..200 {
        rig.block(&shared);
    }
    let steady = peak(&rig.out()[1]);
    let mut last = [0.0, 1.0, 0.0];
    let mut worst = 0.0f32;
    for b in 0..usize::from(GATE_BLOCKS) * 3 + 8 {
        match b {
            0 => shared.parts[0].mix.output = DacPair::P3,
            3 => shared.parts[0].mix.output = DacPair::P1,
            _ => {}
        }
        rig.block(&shared);
        let now: [f32; 3] = core::array::from_fn(|k| peak(&rig.out()[k]) / steady);
        for k in 0..3 {
            worst = worst.max((now[k] - last[k]).abs());
        }
        last = now;
    }
    // A share's step a block is 1/15 of the Part; the sine's peak wobbles
    // a little on top. The sends are off: pair 1 carries no return.
    assert!(worst <= 1.5 / f32::from(GATE_BLOCKS), "a jump of {worst}");
    assert!(
        (last[0] - 1.0).abs() < 0.05 && last[1] == 0.0 && last[2] == 0.0,
        "{last:?}"
    );
}
