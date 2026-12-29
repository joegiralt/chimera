// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Spec § 5: each model bills its measured worst, TAPE +10 and AGE +30
/// each when it runs (stored above 0, or routed); and the voices each is
/// admitted beside the reserve on rev V, rev Y, rev V with ORBIT playing
/// and rev V with the master tape, as tabled, with TAPE and AGE both off
/// and both at 0.5.
#[test]
fn tape_bills_each_model() {
    use chimera_core::addr::{BlockRef, ParamAddr};
    use chimera_core::dsp::tape_engine::{COST_STREAM, TapeEngineParams, streamed_cost};
    // WALK's DIRECTIONs and TRON bill what LOOP, PING-PONG, ONESHOT and
    // TRON billed.
    let (lp, ping, one) = (Way::Loop, Way::Ping, Way::One);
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
    let on = |q| ParamAddr::new(BlockRef::TapeEngine, q);
    // Model, bill, voices with TAPE and AGE off, with both.
    for (w, bill, off, both) in [
        // The unit's TAPE COLD rows, 2026-10-22 (private #771); LOOP, TRON and
        // PING-PONG at their floor, a pass every 256 samples or more:
        // shorter passes bill over it at note-on (ADR 0211,
        // tape_loop_bill_test).
        (lp, 520, LP_OFF, LP_BOTH),
        (ping, 490, PING_OFF, PING_BOTH),
        (Way::Scrub, 480, [9, 7, 9, 9], [9, 7, 8, 8]),
        (Way::Wave, 455, [10, 7, 10, 9], [9, 7, 9, 9]),
        (Way::Stretch, 540, [8, 6, 8, 8], [8, 6, 8, 8]),
        (one, 345, [12, 9, 12, 12], [11, 9, 11, 11]),
        (Way::Tron, 520, LP_OFF, LP_BOTH),
    ] {
        for reversed in [false, true] {
            let mut p = tape_sound(w.machine().model());
            p.tape_mut().expect("a TAPE Sound").set_way(w);
            if reversed {
                let settings = p.tape_mut().expect("a TAPE Sound");
                (settings.start, settings.end) = (1.0, 0.0);
            }
            // TAPE and AGE each stored 0, 0.5, and routed at 0.
            for (tape, tape_routed, t) in [(0.0, false, 0), (0.5, false, 10), (0.0, true, 10)] {
                for (age, age_routed, a) in [(0.0, false, 0), (0.5, false, 30), (0.0, true, 30)] {
                    let settings = p.tape_mut().expect("a TAPE Sound");
                    (settings.tape, settings.age) = (tape, age);
                    let mut r = Vec::new();
                    if tape_routed {
                        r.push((ModSource::Lfo1, on(TapeEngineParams::TAPE), 64));
                    }
                    if age_routed {
                        r.push((ModSource::Lfo2, on(TapeEngineParams::AGE), 64));
                    }
                    // TAPE and AGE take no route until the voice reads
                    // TAPE_ENG (`BlockRef::voice_reads`): then these run.
                    let Some(mods) = try_routes(&r) else {
                        assert!(r.iter().all(|&(_, addr, _)| !addr.modulatable()));
                        continue;
                    };
                    let why = format!(
                        "{w:?} rev {reversed} TAPE {tape}/{tape_routed} AGE {age}/{age_routed}"
                    );
                    assert_eq!(EngineSlot::cost(&p, &mods), Cost(bill + t + a), "{why}");
                }
            }
            // A streamed source (slice 1 § 5.5): only WALK streams.
            if matches!(w, Way::One | Way::Loop | Way::Tron) {
                assert_eq!(
                    streamed_cost(w),
                    Cost(bill + COST_STREAM.0),
                    "{w:?} streamed"
                );
            }
            for (stored, want, extra) in [(0.0, off, 0), (0.5, both, 40)] {
                let settings = p.tape_mut().expect("a TAPE Sound");
                (settings.tape, settings.age) = (stored, stored);
                let voice = Voice::cost(&p, &ModState::new()).0;
                assert_eq!(voice, bill + extra + 83, "{w:?} at {stored}");
                assert_eq!(at(voice), want, "{w:?} at {stored}");
            }
        }
    }
}

/// LOOP's and TRON's voices at their floor, TAPE and AGE off and both at
/// ½; PING-PONG's.
const LP_OFF: [u32; 4] = [9, 7, 8, 8];
const LP_BOTH: [u32; 4] = [8, 6, 8, 8];
const PING_OFF: [u32; 4] = [9, 7, 9, 9];
const PING_BOTH: [u32; 4] = [9, 6, 8, 8];

/// STRETCH bills by TYPE (ADR 0204): CLASSIC 540, GRAIN 945 (the unit's
/// TAPE COLD rows, 2026-10-22, private #771), and the
/// voices GRAIN is admitted beside the reserve on rev V, rev Y, rev V with
/// ORBIT and with the master tape, TAPE and AGE off and both at 0.5.
#[test]
fn stretch_bills_by_type() {
    use chimera_core::dsp::tape_engine::{StretchType, TapeModel};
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
    let at = |voice: u32| rooms.map(|r| (r / voice).min(MAX_VOICES as u32));
    for (kind, bill, off, both) in [
        (StretchType::Mono, 540, [8, 6, 8, 8], [8, 6, 8, 8]),
        (StretchType::Poly, 540, [8, 6, 8, 8], [8, 6, 8, 8]),
        (StretchType::Grain, 945, [5, 4, 5, 5], [5, 3, 5, 5]),
    ] {
        let mut p = tape_sound(TapeModel::Stretch);
        p.tape_mut().expect("a TAPE Sound").machine = TapeMachine::Stretch;
        p.tape_mut().expect("a TAPE Sound").kind = kind;
        for (stored, want, extra) in [(0.0, off, 0), (0.5, both, 40)] {
            let settings = p.tape_mut().expect("a TAPE Sound");
            (settings.tape, settings.age) = (stored, stored);
            let voice = Voice::cost(&p, &ModState::new()).0;
            assert_eq!(voice, bill + extra + 83, "{kind:?} at {stored}");
            assert_eq!(at(voice), want, "{kind:?} at {stored}");
        }
    }
}

/// `COST_STREAM` is TAPE STREAM's +101 on main 0bb80398, rounded up to 5
/// (ADR 0384), and the voices a streamed note's bill admits beside the
/// reserve on rev V, rev Y, rev V with ORBIT and with the master tape, TAPE
/// and AGE off and both at 0.5, at its loop's floor and capped at the
/// streams' eight rings. The bill is summed here as admission sums it
/// (`Voice::cost` + `COST_STREAM`, `handle.rs`), not booked through it:
/// `tape_stream_test`'s `streamed_note_bills_its_stream_term` books it.
#[test]
fn a_streamed_note_bills_its_reading() {
    use chimera_core::dsp::tape_engine::{COST_STREAM, TapeModel};
    use chimera_core::hw::STREAM_VOICES;
    assert_eq!(COST_STREAM, Cost(105));
    let rooms = {
        let rev_v = SampleBudget::for_cpu(CPU_HZ_REV_V).as_cost().0;
        let rev_y = SampleBudget::for_cpu(CPU_HZ_REV_Y).as_cost().0;
        [
            rev_v - reserved(),
            rev_y - reserved(),
            rev_v - reserved() - orbit_cost(),
            rev_v - reserved_tape(),
        ]
    };
    let at = |voice: u32| rooms.map(|room| (room / voice).min(STREAM_VOICES as u32));
    // At 90 LOOP and TRON had 8 on rev V with TAPE and AGE off, ONE 8 on
    // rev Y.
    for (way, off, both) in [
        (Way::One, [8, 7, 8, 8], [8, 7, 8, 8]),
        (Way::Loop, [7, 6, 7, 7], [7, 5, 7, 7]),
        (Way::Tron, [7, 6, 7, 7], [7, 5, 7, 7]),
    ] {
        let mut sound = tape_sound(TapeModel::Walk);
        sound.tape_mut().expect("a TAPE Sound").set_way(way);
        for (stored, want) in [(0.0, off), (0.5, both)] {
            let settings = sound.tape_mut().expect("a TAPE Sound");
            (settings.tape, settings.age) = (stored, stored);
            let voice = Voice::cost(&sound, &ModState::new()) + COST_STREAM;
            assert_eq!(at(voice.0), want, "{way:?} streamed at {stored}");
        }
    }
}
