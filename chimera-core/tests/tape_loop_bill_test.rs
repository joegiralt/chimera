// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! ADR 0211: LOOP, TRON and PING-PONG bill their loop by the output samples
//! a pass takes, each band at or over the unit's reading (TAPE COLD bench,
//! 2026-10-22; 2026-10-26 for 0.3, ADR 0218), and admission books it at
//! note-on and holds it.

mod common;
use common::InstRig;
use common::tape::{OneSource, held_plain, sine};

use chimera_core::dsp::tape_engine::heads::loop_extra;
use chimera_core::dsp::tape_engine::{
    COST_LOOP, COST_PING, COST_TRON, Direction, TapeMachine, TapeModel, Tron, Way,
};
use chimera_core::hw::{Cost, SampleBudget};
use chimera_core::note_queue::{NoteEvent, NoteKind};
use chimera_core::params::{EngineType, ParamSnapshot};
use chimera_core::stream::units::SourceRate;
use chimera_core::{MidiNote, Velocity};

/// The chain's 36 and TAPE's and AGE's 40 at ½, as the bench's rows ran.
const ROW: u32 = 76;

fn rate(hz: u16) -> SourceRate {
    SourceRate::new(hz).unwrap()
}

/// Each band's bill over the model's, a fade summing to 1 and an
/// equal-power one: a pass every 4, 16, 60 and 256 samples at `inc` 16.
#[test]
fn every_band_bills_its_pass_length() {
    let r = rate(24_000);
    let at = |w, spw: u32, fade| loop_extra(w, 16 * spw, fade, r, 16.0).0;
    let power = 481; // 20 ms at 24 kHz, and a frame
    for (w, tiny) in [(Way::Loop, 180), (Way::Tron, 370), (Way::Ping, 90)] {
        assert_eq!(at(w, 4, 0), tiny, "{w:?} under 16");
    }
    for (spw, sum, pow) in [
        (16, 80, 740),
        (59, 80, 740),
        (60, 20, 200),
        (255, 20, 200),
        (256, 0, 50),
        (1_023, 0, 50),
        (1_024, 0, 20),
        (4_096, 0, 10),
        (30_000, 0, 10),
    ] {
        for w in [Way::Loop, Way::Tron] {
            assert_eq!(at(w, spw, 0), sum, "{w:?} {spw} summing");
            assert_eq!(at(w, spw, power), pow, "{w:?} {spw} equal-power");
        }
        assert_eq!(at(Way::Ping, spw, 0), 0, "PING {spw}");
    }
    for w in [Way::One, Way::Scrub, Way::Wave, Way::Stretch] {
        assert_eq!(at(w, 4, power), 0, "{w:?} pays no loop");
    }
}

/// Every TAPE COLD row the 0.3 unit read is billed at or over it: the
/// readings the bands were set from (ADR 0218), summed by hand. It stays
/// beside `the_0bb80398_rows_book_over_their_readings`, which books today's
/// lower readings through admission, so a band can't drop under the
/// figure that set it without a new ADR moving these.
#[test]
fn every_band_holds_the_unit_s_reading() {
    let row = |model: Cost, w, frames, fade, hz, inc| {
        model.0 + loop_extra(w, frames, fade, rate(hz), inc).0 + ROW
    };
    for (name, billed, read) in [
        // A 64-frame source at 24 kHz, `inc` 16: a pass every 4 samples.
        (
            "LOOP 64",
            row(COST_LOOP, Way::Loop, 64, 32, 24_000, 16.0),
            776,
        ),
        (
            "REV 64",
            row(COST_LOOP, Way::Loop, 64, 32, 24_000, 16.0),
            771,
        ),
        (
            "PING 64",
            row(COST_PING, Way::Ping, 64, 0, 24_000, 16.0),
            650,
        ),
        ("TRON", row(COST_TRON, Way::Tron, 64, 32, 24_000, 16.0), 958),
        // The shortest legal loop, 256 frames at 8 kHz: every 16 samples.
        (
            "LOOP 256",
            row(COST_LOOP, Way::Loop, 256, 128, 8_000, 16.0),
            642,
        ),
        (
            "REV 256",
            row(COST_LOOP, Way::Loop, 256, 128, 8_000, 16.0),
            634,
        ),
        (
            "PING 256",
            row(COST_PING, Way::Ping, 256, 0, 8_000, 16.0),
            546,
        ),
        // SIZE 0.55 of 0.5 s at 24 kHz, XFADE ½: 999 frames, a 20.8 ms
        // equal-power fade, a pass every 62 samples (0.2's reading: 0.3's
        // bench had no source for it).
        (
            "LOOP 40",
            row(COST_LOOP, Way::Loop, 999, 499, 24_000, 16.0),
            775,
        ),
    ] {
        assert!(billed >= read, "{name}: {billed} < {read}");
    }
}

/// A LOOP note on a 64-frame source at the top of the keyboard books its
/// tiny band at note-on and holds it every block; one played at its root
/// on a long source books the longest band's (its fade 20 ms or more,
/// equal-power).
#[test]
fn admission_books_the_loop_and_holds_it() {
    let tiny = held_plain(&sine(24_000, 16.0, 64), 24_000);
    let long = held_plain(&sine(24_000, 100.0, 24_000), 24_000);
    for (held, note, extra) in [(&tiny, 120, 180), (&long, 60, 10)] {
        let mut src = OneSource::new(held);
        let mut rig = InstRig::with_budget(SampleBudget::for_cpu(u32::MAX));
        let mut p: ParamSnapshot = common::init_params(EngineType::Tape);
        p.tape_mut().expect("a TAPE Sound").machine = TapeMachine::Walk;
        p.tape_mut().expect("a TAPE Sound").set_way(Way::Loop);
        let settings = p.tape_mut().expect("a TAPE Sound");
        (settings.size, settings.xfade) = (0.5, 0.5);
        *rig.shared.parts[0].params = p.clone();
        rig.shared.parts[0].source = Some(src.id);
        let ch = rig.shared.parts[0].mix.channel;
        let ev = NoteEvent {
            channel: ch,
            note: MidiNote::new(note).unwrap(),
            kind: NoteKind::On(Velocity::DEFAULT),
        };
        rig.inst.handle_with(ev, &rig.shared, &src.view());
        let one = rig.inst.allocator().sounding_cost();
        let model = chimera_core::dsp::voice::Voice::cost(&p, &rig.shared.parts[0].mod_state);
        assert!(
            one.0 >= model.0 + extra,
            "note {note}: booked {one:?}, model {model:?} + {extra}"
        );
        for _ in 0..8 {
            let view = src.view();
            rig.inst.render_with(
                &mut rig.fx,
                &mut rig.dac,
                &rig.shared,
                &mut rig.scope,
                &view,
            );
        }
        let held_on = rig.inst.allocator().sounding_cost();
        assert!(
            held_on.0 >= model.0 + extra,
            "note {note}: held {held_on:?}"
        );
    }
}

/// The unit's TAPE COLD rows on main 0bb80398 (rev V, 2026-12-09): each
/// loop row, set up as bench-tape sets it on its source, books at note-on
/// at or over what it read a voice. The bench used to print the model's
/// floor beside these (596 for LOOP 64), not the band booked over it.
#[test]
fn the_0bb80398_rows_book_over_their_readings() {
    // bench-tape's `tiny`: SIZE 0, XFADE ½, ROOT 0, `inc` at the clamp.
    fn tiny(sound: &mut ParamSnapshot, way: Direction) {
        let tape = sound.tape_mut().expect("a TAPE Sound");
        (tape.machine, tape.direction) = (TapeMachine::of(TapeModel::Walk), way);
        (tape.size, tape.xfade, tape.root) = (0.0, 0.5, 0.0);
    }
    fn reverse(sound: &mut ParamSnapshot) {
        let settings = sound.tape_mut().expect("a TAPE Sound");
        (settings.start, settings.end) = (1.0, 0.0);
    }
    let least = held_plain(&sine(24_000, 16.0, 64), 24_000);
    let short = held_plain(&sine(8_000, 16.0, 1_024), 8_000);
    let long = held_plain(&sine(24_000, 100.0, 12_000), 24_000);
    type Setup = fn(&mut ParamSnapshot);
    let rows: [(&str, &[u8], Setup, u32); 8] = [
        ("LOOP 64", &least, |sound| tiny(sound, Direction::Loop), 636),
        (
            "REV 64",
            &least,
            |sound| {
                tiny(sound, Direction::Loop);
                reverse(sound);
            },
            623,
        ),
        ("PING 64", &least, |sound| tiny(sound, Direction::Ping), 505),
        (
            "LOOP 256",
            &short,
            |sound| tiny(sound, Direction::Loop),
            507,
        ),
        (
            "REV 256",
            &short,
            |sound| {
                tiny(sound, Direction::Loop);
                reverse(sound);
            },
            491,
        ),
        (
            "PING 256",
            &short,
            |sound| tiny(sound, Direction::Ping),
            407,
        ),
        (
            "TRON",
            &least,
            |sound| {
                tiny(sound, Direction::Forward);
                sound.tape_mut().expect("a TAPE Sound").tron = Tron::On;
            },
            779,
        ),
        (
            "LOOP 40",
            &long,
            |sound| {
                let settings = sound.tape_mut().expect("a TAPE Sound");
                (settings.size, settings.xfade) = (0.55, 0.5);
            },
            621,
        ),
    ];
    for (name, held, setup, read) in rows {
        let mut src = OneSource::new(held);
        let mut rig = InstRig::with_budget(SampleBudget::for_cpu(u32::MAX));
        let mut sound = ParamSnapshot::for_engine(EngineType::Tape);
        let settings = sound.tape_mut().expect("a TAPE Sound");
        (settings.tape, settings.age) = (0.5, 0.5);
        setup(&mut sound);
        *rig.shared.parts[0].params = sound;
        rig.shared.parts[0].source = Some(src.id);
        let ev = NoteEvent {
            channel: rig.shared.parts[0].mix.channel,
            note: MidiNote::new(120).unwrap(),
            kind: NoteKind::On(Velocity::DEFAULT),
        };
        rig.inst.handle_with(ev, &rig.shared, &src.view());
        let booked = rig.inst.allocator().sounding_cost().0;
        assert!(booked >= read, "{name}: booked {booked} < read {read}");
    }
}
