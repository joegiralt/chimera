// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// MIX at its lowest notes: its top voice's 510 less the 75 it climbs
/// (ADR 0405).
const MIX_LOW: Cost = Cost(510 - 75);

fn va_sound(mode: chimera_core::dsp::va::VaMode) -> ParamSnapshot {
    let mut p = ParamSnapshot::for_engine(EngineType::Va);
    p.va_mut().expect("a VA Sound").mode = mode;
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
    whole_bills();
    use chimera_core::dsp::va::VaEngine;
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
        (Fm, 590, [7, 5, 7, 7]),
        // AM with its product corrected (private #660, ADR 0321).
        (Am, 630, [7, 5, 6, 6]),
        (Max, 550, [7, 5, 7, 7]),
        // The unit reads LOOPFM 712 a voice against 584 (2026-10-22).
        (LoopFm, 480, [8, 6, 8, 8]),
        (SoftSync, 610, [7, 5, 7, 6]),
        (Phase, 590, [7, 5, 7, 7]),
    ] {
        let sound = va_sound(mode);
        // The top voice's: the lowest notes' bill and the whole climb (ADR
        // 0405, `a_va_voice_is_billed_by_its_note`).
        let top = chimera_core::MidiNote::new(127).unwrap();
        let climb = Voice::high_note_extra(&sound, &ModState::new(), 0, 0, top, 1.0);
        assert_eq!(
            EngineSlot::cost(&sound, &ModState::new()) + climb,
            Cost(bill),
            "{mode:?}"
        );
        assert_eq!(VaEngine::top_cost(mode), Cost(bill), "{mode:?}");
        let voice = (Voice::cost(&sound, &ModState::new()) + climb).0;
        assert_eq!(voice, bill + 83 + 78, "{mode:?}");
        assert_eq!(at(voice), voices, "{mode:?}");
    }
}

/// VA NOISE (ADR 0197) bills its KIND's pass only while it can play:
/// LEVEL above 0, or a route of nonzero amount on LEVEL. At LEVEL 0 the
/// MODE's bill is untouched, so every existing Sound keeps its voices.
#[test]
fn va_noise_bills_only_when_it_plays() {
    whole_bills();
    use chimera_core::addr::{BlockRef, ParamAddr};
    use chimera_core::dsp::va::{NoiseKind, VaEngine, VaMode, VaParams};
    let none = ModState::new();
    for kind in NoiseKind::ALL {
        let mut p = va_sound(VaMode::Mix);
        p.va_mut().expect("a VA Sound").noise_kind = kind;
        assert_eq!(EngineSlot::cost(&p, &none), MIX_LOW, "{kind:?} at 0");
        let mut ms = chimera_core::preset::Sound::plain_init(EngineType::Va).mod_state;
        let lvl = ms
            .push(ParamAddr::new(BlockRef::Va, VaParams::NOISE))
            .unwrap();
        ms.set_route(ModSource::Lfo1.index(), lvl, 0);
        assert_eq!(EngineSlot::cost(&p, &ms), MIX_LOW, "{kind:?} amount 0");
        let with = MIX_LOW + VaEngine::noise_cost(kind);
        ms.set_route(ModSource::Lfo1.index(), lvl, 64);
        assert_eq!(EngineSlot::cost(&p, &ms), with, "{kind:?} routed");
        p.va_mut().expect("a VA Sound").noise = 0.01;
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
    whole_bills();
    use chimera_core::dsp::va::{VaEngine, VaMode};
    // The playing MODE at its top voice over the stored one at its lowest
    // notes: `HighNote` bills the reach on the stored MODE (ADR 0405).
    // SYNC 550, MIX 435.
    let over = Cost(VaEngine::top_cost(VaMode::Sync).0 - VaEngine::mode_cost(VaMode::Mix).0);
    assert_eq!(over, Cost(115));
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
    assert_eq!(rig.held_model_extra(&mix), over);
    // MIX stored: block 0 ducks down, block 1 ducks down and swaps.
    rig.render(&mut block, &mix, &mods);
    assert_eq!(rig.held_model_extra(&mix), over);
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
    whole_bills();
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

/// ADR 0405: a VA voice is billed by the note its pitch can reach, in the
/// bands the unit's rows read (their tops B3, B5, B7 and B8): MIX 435 at
/// its lowest notes, then 15, 35, 55 and 75 more. The bend's range, the
/// higher oscillator's CRSE and a glide steal's start raise the reach; a
/// route into an oscillator's CRSE or FINE bills the top band. Every
/// MODE's top band is its top voice's bill.
#[test]
fn a_va_voice_is_billed_by_its_note() {
    use chimera_core::MidiNote;
    use chimera_core::addr::{BlockRef, ParamAddr};
    use chimera_core::dsp::va::{VaEngine, VaMode, VaParams};
    let none = ModState::new();
    let extra = |p: &ParamSnapshot, mods: &ModState, bend, note, slide| {
        Voice::high_note_extra(p, mods, bend, 0, MidiNote::new(note).unwrap(), slide).0
    };
    let mut mix = va_sound(VaMode::Mix);
    let bands = [(0, 0), (59, 0), (60, 15), (83, 15), (84, 35), (107, 35)];
    for (note, want) in bands
        .into_iter()
        .chain([(108, 55), (119, 55), (120, 75), (127, 75)])
    {
        assert_eq!(extra(&mix, &none, 0, note, 1.0), want, "note {note}");
    }
    assert_eq!(extra(&mix, &none, 2, 58, 1.0), 15, "the bend's range");
    assert_eq!(
        extra(&mix, &none, 0, 48, 2.0),
        15,
        "a glide from an octave up"
    );
    assert_eq!(extra(&mix, &none, 0, 48, 0.5), 0, "a glide from below");
    mix.va_mut().expect("a VA Sound").coarse = [-12, 12];
    assert_eq!(extra(&mix, &none, 0, 48, 1.0), 15, "the higher oscillator");
    mix.va_mut().expect("a VA Sound").coarse = [0, 0];
    let mut routed = chimera_core::preset::Sound::plain_init(EngineType::Va).mod_state;
    let fine = ParamAddr::new(BlockRef::Va, VaParams::FINE2);
    assert!(routed.set_route_addr(ModSource::Lfo1.index(), fine, 1));
    assert_eq!(extra(&mix, &routed, 0, 0, 1.0), 75, "a routed FINE");
    for mode in VaMode::ALL {
        let sound = va_sound(mode);
        let low = VaEngine::mode_cost(mode);
        let top = Cost(low.0 + extra(&sound, &none, 0, 127, 1.0));
        assert_eq!(top, VaEngine::top_cost(mode), "{mode:?}");
        let climbs = [0, 60, 84, 108, 120].map(|note| extra(&sound, &none, 0, note, 1.0));
        assert!(climbs.iter().all(|&climb| climb <= climbs[4]), "{mode:?}");
    }
}

/// A key its Part's tuning table plays sharp reaches as high as it
/// sounds (Scala, MTS): 7-EDO's steps are 171.4 cents, so its keys sit up
/// to 4.3 semitones over 12-TET's. A flat key reaches no higher.
#[test]
fn a_va_voice_in_a_tuning_table_is_billed_where_it_sounds() {
    use chimera_core::MidiNote;
    use chimera_core::dsp::va::VaMode;
    use chimera_core::dsp::voice::HighNote;
    let mix = va_sound(VaMode::Mix);
    let reach = HighNote::of(&mix, &ModState::new(), 0, 0).expect("VA has a reach");
    // Key `key` of 7-EDO from C4, semitones off 12-TET.
    let seven_edo = |key: u8| (f32::from(key) - 60.0) * (12.0 / 7.0 - 1.0);
    let key = MidiNote::new(59).unwrap();
    assert_eq!(reach.extra(key, 1.0), Cost(0), "B3 in 12-TET");
    let low = MidiNote::new(57).unwrap();
    assert_eq!(reach.tuned(seven_edo(57)).extra(low, 1.0), Cost(0), "flat");
    let sharp = MidiNote::new(66).unwrap();
    assert_eq!(reach.extra(sharp, 1.0), Cost(15), "F#4 in 12-TET");
    let high = MidiNote::new(80).unwrap();
    assert_eq!(reach.extra(high, 1.0), Cost(15), "G#5 in 12-TET");
    assert_eq!(
        reach.tuned(seven_edo(80)).extra(high, 1.0),
        Cost(35),
        "G#5 in 7-EDO sounds 14.3 semitones up, past B5"
    );
}
