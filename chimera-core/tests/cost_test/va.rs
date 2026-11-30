// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

fn va_sound(mode: chimera_core::dsp::va::VaMode) -> ParamSnapshot {
    let mut p = ParamSnapshot::for_engine(EngineType::Va);
    p.va.mode = mode;
    p
}

/// Spec § Budget: each MODE bills its worst voice as the 0.3 unit reads it
/// (ADR 0218; ADR 0165's counts before), and the voices each is admitted beside
/// the reserve on the four rooms (rev V, rev Y, rev V with ORBIT, rev V
/// with the master tape), INIT's 2040 REV2 (+15) and the chain and routing
/// (83) on top. ADR 0040's done-when is six on each: met on rev V and
/// beside ORBIT. The rooms are at 80 % less a Part's first voice (ADR
/// 0343); MIX from the 0.4 unit's VA OFF row, FM from its top voice. ADR 0118: WAVE's reach and
/// SYNC's master held under 7 kHz, points 11 and 12; the sub at the shaped
/// edge, point 13.
#[test]
fn va_bills_each_mode() {
    use chimera_core::dsp::va::VaMode::{
        Am, Bits, Fm, LoopFm, Max, Mix, Phase, Ring, SoftSync, Sync, Xor,
    };
    let rooms = {
        let v = SampleBudget::for_cpu(CPU_HZ_REV_V).as_cost().0;
        let y = SampleBudget::for_cpu(CPU_HZ_REV_Y).as_cost().0;
        [
            v - reserved(),
            y - reserved(),
            v - reserved() - orbit_cost(),
            v - reserved_tape(),
        ]
    };
    assert_eq!(rooms, [5_582, 4_248, 5_411, 5_343]);
    let at = |voice: u32| rooms.map(|r| (r / voice).min(MAX_VOICES as u32));
    for (mode, bill, voices) in [
        (Mix, 510, [8, 6, 8, 7]),
        (Sync, 550, [7, 5, 7, 7]),
        (Ring, 540, [7, 6, 7, 7]),
        (Xor, 550, [7, 5, 7, 7]),
        (Bits, 540, [7, 6, 7, 7]),
        // FM under WAVE2's saw (INIT's), its turns billed (ADR 0357).
        (Fm, 660, [6, 5, 6, 6]),
        // AM with its product corrected (private #660, ADR 0321).
        (Am, 630, [7, 5, 6, 6]),
        (Max, 550, [7, 5, 7, 7]),
        // The unit reads LOOPFM 712 a voice against 584 (2026-10-22).
        (LoopFm, 480, [8, 6, 8, 8]),
        (SoftSync, 610, [7, 5, 7, 6]),
        (Phase, 590, [7, 5, 7, 7]),
    ] {
        let p = va_sound(mode);
        assert_eq!(
            EngineSlot::cost(&p, &ModState::new()),
            Cost(bill),
            "{mode:?}"
        );
        let voice = Voice::cost(&p, &ModState::new()).0;
        assert_eq!(voice, bill + 83 + 78, "{mode:?}");
        assert_eq!(at(voice), voices, "{mode:?}");
    }
}

/// FM's turns bill only under a stepped OSC 2 (ADR 0357): WAVE2 past the
/// triangle, or a route on it; a sine or a triangle bills FM as before.
#[test]
fn fm_bills_its_turns_under_a_stepped_modulator() {
    use chimera_core::addr::{BlockRef, ParamAddr};
    use chimera_core::dsp::va::{VaMode, VaParams};
    let mut params = va_sound(VaMode::Fm);
    let wave2 = ParamAddr::new(BlockRef::Va, VaParams::WAVE2);
    let routed = routes(&[(ModSource::Lfo1, wave2, 64)]);
    for (wave, bill) in [(0.0, 590), (1.0 / 3.0, 590), (0.34, 660), (1.0, 660)] {
        params.va.wave[1] = wave;
        assert_eq!(
            EngineSlot::cost(&params, &ModState::new()),
            Cost(bill),
            "{wave}"
        );
        // a route on WAVE2 bills its own 80 too
        assert_eq!(EngineSlot::cost(&params, &routed), Cost(660 + 80), "{wave}");
    }
}

/// VA NOISE (ADR 0197) bills its KIND's pass only while it can play:
/// LEVEL above 0, or a route of nonzero amount on LEVEL. At LEVEL 0 the
/// MODE's bill is untouched, so every existing Sound keeps its voices.
#[test]
fn va_noise_bills_only_when_it_plays() {
    use chimera_core::addr::{BlockRef, ParamAddr};
    use chimera_core::dsp::va::{NoiseKind, VaEngine, VaMode, VaParams};
    let none = ModState::new();
    for kind in NoiseKind::ALL {
        let mut p = va_sound(VaMode::Mix);
        p.va.noise_kind = kind;
        assert_eq!(EngineSlot::cost(&p, &none), Cost(510), "{kind:?} at 0");
        let mut ms = chimera_core::preset::Sound::plain_init(EngineType::Va).mod_state;
        let lvl = ms
            .push(ParamAddr::new(BlockRef::Va, VaParams::NOISE))
            .unwrap();
        ms.set_route(ModSource::Lfo1.index(), lvl, 0);
        assert_eq!(EngineSlot::cost(&p, &ms), Cost(510), "{kind:?} amount 0");
        let with = Cost(510 + VaEngine::noise_cost(kind).0);
        ms.set_route(ModSource::Lfo1.index(), lvl, 64);
        assert_eq!(EngineSlot::cost(&p, &ms), with, "{kind:?} routed");
        p.va.noise = 0.01;
        assert_eq!(EngineSlot::cost(&p, &none), with, "{kind:?} up");
    }
    let bills = NoiseKind::ALL.map(|k| VaEngine::noise_cost(k).0);
    assert_eq!(bills, [20, 40, 35, 35]);
}

/// A VA note holds its playing MODE's bill until the duck swaps the MODE:
/// held in SYNC with MIX stored, it bills SYNC's extra over MIX for the
/// duck's first block, then none.
#[test]
fn a_held_va_note_bills_its_playing_mode() {
    use chimera_core::dsp::va::{COST_MIX, COST_SYNC, VaMode};
    use chimera_core::{MidiNote, Velocity};
    let (sync, mix) = (va_sound(VaMode::Sync), va_sound(VaMode::Mix));
    let mods = ModState::new();
    let mut rig = common::Rig::new(common::SR);
    rig.note_on(
        MidiNote::new(60).unwrap(),
        Velocity::new(100).unwrap(),
        &sync,
    );
    let mut block = [0.0; chimera_hal::BLOCK_SIZE];
    rig.render(&mut block, &sync, &mods);
    assert_eq!(rig.held_model_extra(&mix), Cost(COST_SYNC.0 - COST_MIX.0));
    // MIX stored: block 0 ducks down, block 1 ducks down and swaps.
    rig.render(&mut block, &mix, &mods);
    assert_eq!(rig.held_model_extra(&mix), Cost(COST_SYNC.0 - COST_MIX.0));
    rig.render(&mut block, &mix, &mods);
    assert_eq!(rig.held_model_extra(&mix), Cost::ZERO);
}

/// Spec § 5: TRANSWAVE bills a level change's 370 more only where its pitch
/// can move more than 620 cents in a note: STEAL GLIDE, or PITCH and FINE
/// routes whose `|amount| × range` sum past it. A vibrato bills none. A
/// re-snap's glide bills it beside a TRANSWAVE that isn't billed it
/// already; no other model has levels.
#[test]
fn vibrato_costs_no_level_heads() {
    use chimera_core::addr::{BlockRef, ParamAddr};
    use chimera_core::dsp::tape_engine::TapeModel;
    use chimera_core::params::{PitchParams, Steal};
    let pitch = ParamAddr::new(BlockRef::Pitch, PitchParams::PITCH);
    let fine = ParamAddr::new(BlockRef::Pitch, PitchParams::FINE);
    let wave = tape_sound(TapeModel::Transwave);
    let (l1, l2) = (ModSource::Lfo1, ModSource::Lfo2);
    // 1 st is 5.3 of 127 at PITCH's ±24 st; 620 cents is 32.8.
    for (r, bill) in [
        (vec![], 455),
        (vec![(l1, pitch, 5)], 455),
        (vec![(l1, pitch, -5)], 455),
        (vec![(l1, fine, 127)], 455),
        (vec![(l1, pitch, 32)], 455),
        (vec![(l1, pitch, 33)], 825),
        (vec![(l1, pitch, -33)], 825),
        (vec![(l1, pitch, 64)], 825),
        (vec![(l1, pitch, 17), (l2, pitch, -17)], 825),
        (vec![(l1, pitch, 30), (l2, fine, 127)], 825),
        (vec![(l1, pitch, 30), (l2, fine, 60)], 455),
    ] {
        let mods = routes(&r);
        assert_eq!(EngineSlot::cost(&wave, &mods), Cost(bill), "{r:?}");
        let glide = Voice::glide_cost(&wave, &mods);
        assert_eq!(glide, Cost(825 - bill), "a re-snap under {r:?}");
    }
    let mut glide = wave;
    glide.pitch.steal = Steal::Glide;
    assert_eq!(EngineSlot::cost(&glide, &ModState::new()), Cost(825));
    assert_eq!(Voice::glide_cost(&glide, &ModState::new()), Cost(0));
    let deep = routes(&[(l1, pitch, 64)]);
    for m in TapeModel::ALL
        .into_iter()
        .filter(|&m| m != TapeModel::Transwave)
    {
        let mut p = tape_sound(m);
        let base = EngineSlot::cost(&p, &ModState::new());
        assert_eq!(EngineSlot::cost(&p, &deep), base, "{m:?}");
        assert_eq!(Voice::glide_cost(&p, &ModState::new()), Cost(0), "{m:?}");
        p.pitch.steal = Steal::Glide;
        assert_eq!(EngineSlot::cost(&p, &ModState::new()), base, "{m:?}");
    }
}

/// Every audio path is billed at its measured cost: the reverb TYPE's extra
/// over QUAD comes off the voice budget, so the dearest TYPE admits fewer
/// voices, and a switch mid-play (both engines, the clear) sheds voices
/// rather than overrun: once the fades end, the booked cost is in budget.
#[test]
fn the_reverb_type_is_paid_for_by_admission() {
    use chimera_core::dsp::rev::{SWITCH_BILLED, extra_cost};
    use chimera_core::dsp::reverb::ReverbType as T;
    // Rev Y leaves QUAD four A16 ∪ A17 voices and 984: BLOOM's 206 fits.
    let rig = || common::InstRig::with_budget(SampleBudget::for_cpu(CPU_HZ_REV_Y));
    let held = |kind: T| {
        let mut r = rig();
        r.shared.fx.reverb.kind = kind;
        *r.shared.parts[5].params = a16_a17_sound();
        r.render(2);
        for k in 0..8 {
            r.note_on(5, 36 + 6 * k);
        }
        r.render(4);
        r.inst.sounding()
    };
    let (quad, bloom) = (held(T::Quad), held(T::Bloom));
    eprintln!("admitted on rev Y: QUAD {quad}, BLOOM {bloom}");
    assert!(extra_cost(T::Bloom) > Cost(0));
    assert_eq!(quad, 4);
    assert_eq!(bloom, 4, "BLOOM {bloom} vs QUAD {quad}");

    // QUAD → BLOOM → HALL → QUAD → ROOM mid-play: never more voices than
    // the TYPE's budget holds once the switch and its fades are over.
    let mut r = rig();
    *r.shared.parts[5].params = a16_a17_sound();
    for k in 0..8 {
        r.note_on(5, 36 + 6 * k);
    }
    for kind in [T::Quad, T::Bloom, T::Hall, T::Quad, T::Room] {
        r.shared.fx.reverb.kind = kind;
        r.render(SWITCH_BILLED as usize + 40);
        assert!(r.inst.cost_pct() <= 100, "{kind:?}: {}%", r.inst.cost_pct());
    }
}
