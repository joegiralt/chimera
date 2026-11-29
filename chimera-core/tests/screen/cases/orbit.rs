// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

pub const CASES: &[ScreenCase] = &[
    // RING 3's RHYTHM at a third of the bar, HITS focused: 1/1, the
    // pad's one held note a bar.
    ("orbit_rhythm", |ui| {
        to_ring(ui, 3);
        feed(ui, Input::turn(EncoderId::B, -1)); // down first: 1/1 is HITS' top
        feed(ui, Input::turn(EncoderId::B, 1));
        ui.set_orbit_view(&orbit_view(0.3));
    }),
    // CHRD: segment 1 playing, a third into bar 1 of 4; segment 3 picked
    // (MIX + DEGREE).
    ("orbit_chrd", |ui| {
        to_ring(ui, 3);
        plus(ui, 1);
        feed(ui, Input::turn(EncoderId::B, 2).and_held(ButtonId::Mix));
        ui.set_orbit_view(&orbit_view(0.3));
    }),
    // CHRD with two chords played in through WALK: Bm7b5 on segment 2,
    // picked, and C on segment 4. Each a name, no numeral.
    ("orbit_chrd_played", |ui| {
        to_ring(ui, 3);
        plus(ui, 1);
        feed(ui, Input::turn(EncoderId::B, 3).and_held(ButtonId::Mix));
        played(ui, 1, &[60, 64, 67]);
        feed(ui, Input::turn(EncoderId::B, -2).and_held(ButtonId::Mix));
        played(ui, 2, &[59, 62, 65, 69]);
    }),
    // ORB on ring 3 at a third of the bar, ring 1 just fired.
    ("orbit_orb", |ui| {
        to_ring(ui, 3);
        feed(ui, Input::press(ButtonId::Minus));
        ui.set_orbit_view(&orb_view(0.3));
    }),
    // ORB under a MIDI clock at 133 BPM: the header reads the source, and
    // F, the internal BPM, is dimmed.
    ("orbit_orb_midi", |ui| {
        to_ring(ui, 3);
        feed(ui, Input::press(ButtonId::Minus));
        ui.set_orbit_view(&midi_view(0.3));
    }),
    // ORB › CUSTOM from MINOR, the tritone set under the cursor.
    ("orbit_custom", |ui| {
        to_ring(ui, 3);
        feed(ui, Input::press(ButtonId::Minus));
        feed(ui, Input::turn(EncoderId::C, 9));
        feed(ui, Input::turn(EncoderId::A, 6));
        feed(ui, Input::turn(EncoderId::B, 1));
    }),
    // ORB › CUSTOM by EDIT, SCALE still MINOR: its notes, the tritone
    // under the cursor, nothing toggled.
    ("orbit_custom_named", |ui| {
        to_ring(ui, 3);
        feed(ui, Input::press(ButtonId::Minus));
        tap(ui, ButtonId::Edit);
        feed(ui, Input::turn(EncoderId::A, 6));
    }),
    // RING 3's VOICE, its pad note made E(5,8) on RHYTHM: GATE 60, two
    // accents, a third into the bar, playing.
    ("orbit_voice", |ui| {
        to_ring(ui, 3);
        feed(ui, Input::turn(EncoderId::A, 7)); // STEPS 8
        feed(ui, Input::turn(EncoderId::B, 4)); // HITS 5
        tap(ui, ButtonId::Edit);
        feed(ui, Input::turn(EncoderId::A, -40)); // GATE 60
        feed(ui, Input::turn(EncoderId::C, 2)); // ACCENT 2
        let mut v = orbit_view(0.3);
        v.rings[2].step = 2;
        ui.set_orbit_view(&v);
    }),
    // RING 3's NOTES: CLEAR down's eight notes (MIX held), the fourth picked and
    // raised a tone, past two others: the sixth now.
    ("orbit_notes", |ui| {
        to_ring(ui, 3);
        tap(ui, ButtonId::Edit);
        tap(ui, ButtonId::Edit);
        feed(ui, Input::turn(EncoderId::E, -1).and_held(ButtonId::Mix));
        feed(ui, Input::turn(EncoderId::F, 3).and_held(ButtonId::Mix));
        feed(ui, Input::turn(EncoderId::F, 2));
    }),
    // SCN on ring 3: scene 5 saved, SAVE on 3, scene 2 queued, the
    // playing scene's loop past half way, playing.
    ("orbit_scn", |ui| {
        to_ring(ui, 3);
        plus(ui, 2);
        feed(ui, Input::turn(EncoderId::B, 4));
        tap(ui, ButtonId::Edit);
        feed(ui, Input::turn(EncoderId::B, -2));
        feed(ui, Input::turn(EncoderId::A, 1));
        let mut v = orbit_view(0.3);
        v.pos.bar = 2;
        ui.set_orbit_view(&v);
    }),
    // RING 2 as a STEP ring, CLEAR down's notes, step 4 picked; a third
    // into the bar, playing.
    ("orbit_notes_step", |ui| {
        to_ring(ui, 2);
        tap(ui, ButtonId::Edit);
        tap(ui, ButtonId::Edit);
        feed(ui, Input::turn(EncoderId::A, -1));
        feed(ui, Input::turn(EncoderId::E, -1).and_held(ButtonId::Mix));
        feed(ui, Input::turn(EncoderId::F, 3).and_held(ButtonId::Mix));
        ui.set_orbit_view(&orbit_view(0.3));
    }),
    // RING 2 as a 32-step STEP ring, CLEAR down's notes, step 32 picked:
    // the chip row scrolled to its last eight, NOTE's gestures under it.
    ("orbit_notes_step32", |ui| {
        to_ring(ui, 2);
        feed(ui, Input::turn(EncoderId::A, 40)); // STEPS 32
        tap(ui, ButtonId::Edit);
        tap(ui, ButtonId::Edit);
        feed(ui, Input::turn(EncoderId::A, -1));
        feed(ui, Input::turn(EncoderId::E, -1).and_held(ButtonId::Mix));
        feed(ui, Input::turn(EncoderId::F, 40).and_held(ButtonId::Mix));
    }),
];
