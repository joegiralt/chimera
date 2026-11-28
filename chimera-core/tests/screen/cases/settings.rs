// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

pub const CASES: &[ScreenCase] = &[
    ("settings_personal_theme", |ui| {
        to_leaf(ui, &["PERSONALIZE", "THEME"]);
        feed(ui, Input::turn(EncoderId::C, 1)); // ACCENT AMBER, focused
    }),
    // PERSONALIZE › CHAIN MAP (ADR 0145): PAGES turned to ROW, focused.
    ("settings_personal_chain_map", |ui| {
        to_leaf(ui, &["PERSONALIZE", "CHAIN MAP"]);
        feed(ui, Input::turn(EncoderId::A, -1));
    }),
    // Long user names (ADR 0154's NORMAL pair for the LARGE case).
    ("sound_browser_long", long_names),
    // PERSONALIZE › TEXT SIZE (ADR 0154): SIZE at NORMAL, the default.
    ("settings_personal_text_size", |ui| {
        to_leaf(ui, &["PERSONALIZE", "TEXT SIZE"]);
    }),
    // PERSONALIZE › PAD FOLLOW (ADR 0268): IDLE, the default, focused.
    ("settings_personal_pad_follow", |ui| {
        to_leaf(ui, &["PERSONALIZE", "PAD FOLLOW"]);
        feed(ui, Input::turn(EncoderId::A, 1));
        feed(ui, Input::turn(EncoderId::A, -1));
    }),
    // PERSONALIZE › ALGO PAGES (ADR 0300): FIRST turned to OPERATOR.
    ("settings_personal_algo", |ui| {
        to_leaf(ui, &["PERSONALIZE", "ALGO PAGES"]);
        feed(ui, Input::turn(EncoderId::A, 1));
    }),
    // MIDI CONFIG › SYNC (ADR 0080): EXT, the default, focused.
    ("settings_midi_sync", |ui| {
        to_leaf(ui, &["MIDI CONFIG", "SYNC"]);
        feed(ui, Input::turn(EncoderId::A, 1));
    }),
    // MIDI CONFIG › MPE: the lower zone on 15 channels, LOWER focused.
    ("settings_midi_mpe", |ui| {
        to_leaf(ui, &["MIDI CONFIG", "MPE"]);
        feed(ui, Input::turn(EncoderId::A, 15));
    }),
    // AUDIO ROUTING › USB AUDIO: USB IN at -6 dB, focused.
    #[cfg(feature = "usb-audio")]
    ("settings_audio_usb", |ui| {
        to_leaf(ui, &["AUDIO ROUTING", "USB AUDIO"]);
        feed(ui, Input::turn(EncoderId::A, -2));
    }),
    ("settings_system_diag_aud_load", |ui| {
        to_leaf(ui, &["SYSTEM", "DIAGNOSTICS", "AUDIO LOAD"])
    }),
    // PROJECT › POOL on NEW: the bar, SOUNDS, SOURCES, FREE.
    ("settings_project_pool", |ui| {
        to_leaf(ui, &["PROJECT", "POOL"])
    }),
    ("settings_top", |ui| tap(ui, ButtonId::Menu)),
    // Part 3's LIVE SNAP (plan Task 15): SNAP CHORD, HELD RE-SNAP focused.
    ("settings_part_live_snap", |ui| {
        tap(ui, ButtonId::B3);
        to_leaf(ui, &["PART", "LIVE SNAP"]);
        feed(ui, Input::turn(EncoderId::A, 2));
        feed(ui, Input::turn(EncoderId::B, 1));
    }),
    // Part 1's RANDOMIZE (ADR 0232): SEED turned to 42, its hint in the band.
    ("settings_part_randomize", |ui| {
        tap(ui, ButtonId::B1);
        to_leaf(ui, &["PART", "RANDOMIZE"]);
        feed(ui, Input::turn(EncoderId::E, 42));
    }),
    // SETTINGS › ORBIT (plan Task 17): the bar on CLEAR, RENAME later,
    // RELOAD dimmed with nothing to drop.
    ("settings_orbit", |ui| {
        to_leaf(ui, &["ORBIT"]);
        plus(ui, 1);
    }),
    // Its SAVE TO PROJ, slot 3 saved: the bar on the playing one.
    ("settings_orbit_save_to", |ui| {
        use chimera_core::orbit::scene::SceneIdx;
        use chimera_core::project::{Confirmed, SceneSlot};
        let c = Confirmed::<SceneSlot>::unasked(ui.project().orbit(), SceneIdx::ALL[2]);
        ui.project_mut().orbit_mut().overwrite_scene(c).unwrap();
        to_leaf(ui, &["ORBIT"]);
        plus(ui, 2);
        feed(ui, Input::press(ButtonId::Edit));
    }),
    // ALPHA loaded, the bar on BETA.
    ("settings_load", |ui| {
        let (s, [a, ..]) = three();
        let mut r = Rig::new(ui, s);
        r.load(a);
        r.to(&["PROJECT", "LOAD PROJECT"]);
        r.bar_to(1);
    }),
    ("settings_prompt_load", prompt_load),
    ("settings_naming", naming_save_as),
    // RING 3's RHYTHM at a third of the bar, HITS focused: 1/1, the
    // pad's one held note a bar.
];
