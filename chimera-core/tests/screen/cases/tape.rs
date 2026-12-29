// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

pub const CASES: &[ScreenCase] = &[
    // TAPE's pages (TAPE Task 15): SRC, then DECK and the model page per
    // machine, MODEL turned from WALK (index 0, MODE LOOP).
    ("tape_src", |ui| load_init(ui, EngineType::Tape)),
    // A source the pool doesn't hold: SOURCE MISSING, focused.
    ("tape_src_missing", |ui| {
        load_init(ui, EngineType::Tape);
        let r = chimera_core::storage::SourceRef {
            crc: 0x5EED,
            frames: 36_000,
            rate: 24_000,
        };
        ui.project_mut()
            .edit_part(chimera_core::project::PartId::ALL[0])
            .sound
            .source = Some(chimera_core::storage::TapeSource { r, tune: None });
        feed(ui, Input::turn(EncoderId::A, 1));
    }),
    ("tape_deck_oneshot", |ui| {
        tape_deck(ui, Way::One);
    }),
    ("tape_page_oneshot", |ui| {
        tape_deck(ui, Way::One);
        feed(ui, Input::press(ButtonId::Edit));
    }),
    ("tape_deck_loop", |ui| tape_deck(ui, Way::Loop)),
    // Bank 2 closed: the header warns UPDATE, MODEL reads NEEDS UPDATE (ADR 0141).
    ("tape_deck_needs_update", |ui| {
        ui.set_bank2(chimera_core::bank2::Bank2Status::Empty);
        tape_deck(ui, Way::Loop);
    }),
    ("tape_page_loop", |ui| {
        tape_deck(ui, Way::Loop);
        feed(ui, Input::press(ButtonId::Edit));
    }),
    ("tape_deck_tron", |ui| tape_deck(ui, Way::Tron)),
    ("tape_page_tron", |ui| {
        tape_deck(ui, Way::Tron);
        feed(ui, Input::press(ButtonId::Edit));
    }),
    ("tape_deck_stretch", |ui| tape_deck(ui, Way::Stretch)),
    ("tape_page_stretch", |ui| {
        tape_deck(ui, Way::Stretch);
        feed(ui, Input::press(ButtonId::Edit));
    }),
    // An unpitched source's TYPE in focus: too wide for the numerals.
    ("tape_page_stretch_type", |ui| {
        tape_deck(ui, Way::Stretch);
        feed(ui, Input::press(ButtonId::Edit));
        feed(ui, Input::turn(EncoderId::E, 1));
    }),
    ("tape_deck_transwave", |ui| tape_deck(ui, Way::Wave)),
    ("tape_page_transwave", |ui| {
        tape_deck(ui, Way::Wave);
        feed(ui, Input::press(ButtonId::Edit));
    }),
    ("tape_deck_scrub", |ui| tape_deck(ui, Way::Scrub)),
    ("tape_page_scrub", |ui| {
        tape_deck(ui, Way::Scrub);
        feed(ui, Input::press(ButtonId::Edit));
    }),
    ("tape_deck_pingpong", |ui| {
        tape_deck(ui, Way::Ping);
    }),
    // WALK (ADR 0203): REVERSE's footsteps, and DRIFT's scatter on LOOP.
    ("tape_deck_reverse", |ui| {
        tape_deck(ui, Way::One);
        feed(ui, Input::turn(EncoderId::D, 1));
    }),
    ("tape_deck_drift", |ui| {
        tape_deck(ui, Way::Loop);
        feed(ui, Input::turn(EncoderId::F, 64));
    }),
    ("tape_page_pingpong", |ui| {
        tape_deck(ui, Way::Ping);
        feed(ui, Input::press(ButtonId::Edit));
    }),
    // The strip (TAPE Task 16): each machine over the plucks (a transwave
    // for TRANSWAVE), with the heads the audio would store.
    ("tape_strip_oneshot", |ui| {
        tape_strip(ui, Way::One, Heads::new(9_000, None));
    }),
    // A loop's fade: the second head plays on.
    ("tape_strip_loop", |ui| {
        tape_strip(ui, Way::Loop, Heads::new(20_000, Some(2_000)))
    }),
    ("tape_strip_tron", |ui| {
        tape_strip(ui, Way::Tron, Heads::new(6_000, Some(30_000)))
    }),
    ("tape_strip_stretch", |ui| {
        tape_strip(ui, Way::Stretch, Heads::new(12_000, Some(13_200)))
    }),
    ("tape_strip_transwave", |ui| {
        tape_strip(ui, Way::Wave, Heads::new(2, Some(3)))
    }),
    ("tape_strip_scrub", |ui| {
        tape_strip(ui, Way::Scrub, Heads::new(16_000, None));
        let p = chimera_core::project::PartId::ALL[0];
        ui.project_mut()
            .edit_part(p)
            .sound
            .params
            .tape_mut()
            .expect("a TAPE Sound")
            .position = 0.4; // FINGER
    }),
    ("tape_strip_pingpong", |ui| {
        tape_strip(ui, Way::Ping, Heads::new(25_000, None));
    }),
    // END before START on SRC: LOOP plays reversed.
    ("tape_strip_loop_reversed", |ui| {
        tape_strip(ui, Way::Loop, Heads::new(20_000, None));
        feed(ui, Input::press(ButtonId::Minus)); // SRC
        feed(ui, Input::turn(EncoderId::B, 100)); // START
        feed(ui, Input::turn(EncoderId::C, -80)); // END
    }),
    // SLICE 5 (a loaded Sound's: no cell sets it now).
    ("tape_strip_oneshot_slice", |ui| {
        tape_strip(ui, Way::One, Heads::new(10_000, None)); // in slice 5
        let p = chimera_core::project::PartId::ALL[0];
        ui.project_mut()
            .edit_part(p)
            .sound
            .params
            .tape_mut()
            .expect("a TAPE Sound")
            .slice = SliceCode::new(6);
    }),
    // END before START: ONESHOT's slice 5 counts from START, PING-PONG
    // plays its sorted window.
    ("tape_strip_oneshot_slice_reversed", |ui| {
        tape_strip(ui, Way::One, Heads::NONE);
        let p = ui
            .project_mut()
            .edit_part(chimera_core::project::PartId::ALL[0])
            .sound
            .params
            .tape_mut()
            .expect("a TAPE Sound");
        (p.start, p.end, p.slice) = (0.9, 0.1, SliceCode::new(6));
    }),
    ("tape_strip_pingpong_reversed", |ui| {
        tape_strip(ui, Way::Ping, Heads::new(20_000, None));
        let p = ui
            .project_mut()
            .edit_part(chimera_core::project::PartId::ALL[0])
            .sound
            .params
            .tape_mut()
            .expect("a TAPE Sound");
        (p.start, p.end, p.size) = (0.9, 0.1, 0.8);
    }),
    // No note: TRON's LENGTH 0 (0.25 s) at ROOT.
    ("tape_strip_tron_idle", |ui| {
        tape_strip(ui, Way::Tron, Heads::NONE);
        let p = ui
            .project_mut()
            .edit_part(chimera_core::project::PartId::ALL[0])
            .sound
            .params
            .tape_mut()
            .expect("a TAPE Sound");
        p.size = 0.0;
    }),
    // SRC on a pool row, SOURCE focused.
    ("tape_src_pool", |ui| {
        load_init(ui, EngineType::Tape);
        strip_source(ui, false);
        feed(ui, Input::turn(EncoderId::A, 0));
    }),
    // SOURCE on a card row (TAPE Task 17): CHOIR's name and cost, MIX +
    // PLUS's hint and the meter's preview; full, WON'T FIT; loaded, the
    // Part plays it; the card gone mid-load, CARD READ FAILED.
    ("tape_src_card", |ui| src_card(ui, CardRow::On)),
    ("tape_src_wont_fit", |ui| src_card(ui, CardRow::Full)),
    ("tape_src_loaded", |ui| src_card(ui, CardRow::Loaded)),
    ("tape_src_read_failed", |ui| src_card(ui, CardRow::Failed)),
];
