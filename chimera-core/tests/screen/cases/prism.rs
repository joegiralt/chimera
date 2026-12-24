// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

pub const CASES: &[ScreenCase] = &[
    // TONES HOME on PRISM INIT (PRISM plan Task 7): tone A's cells, the
    // chain bar TONES · FLT · AMP · MOD.
    ("prism_home", |ui| {
        load_init(ui, EngineType::Prism);
    }),
    // FILTER on ALL (PRISM pictures plan Task 5, ADR 0417): A, B and C
    // on, CUTOFF moved +12 steps on all three; its cell reads +12 over
    // three bars, the band ALL CUTOFF.
    ("prism_all_filter", |ui| {
        use chimera_core::addr::Tone;
        load_init(ui, EngineType::Prism);
        let part = PartId::ALL[0];
        let sound = &mut ui.project_mut().edit_part(part).sound;
        let prism = sound.params.prism_mut().expect("a PRISM Sound");
        for (tone, cutoff) in [(Tone::A, 2_000.0), (Tone::B, 600.0), (Tone::C, 5_000.0)] {
            let tone = prism.tone_mut(tone);
            tone.on = true;
            tone.cutoff = cutoff;
        }
        for _ in 0..3 {
            tap(ui, ButtonId::Edit);
        }
        feed(ui, Input::chord(ButtonId::Mix, ButtonId::Minus));
        feed(ui, Input::release(ButtonId::Minus));
        feed(ui, Input::release(ButtonId::Mix));
        feed(ui, Input::turn(EncoderId::B, 12));
    }), // HOME carrying tone A onto C (PRISM pictures plan Task 6): the band
    // reads LET GO OF MIX COPIES A TO C.
    ("prism_copy_carry", |ui| {
        load_init(ui, EngineType::Prism);
        feed(ui, Input::chord(ButtonId::Mix, ButtonId::Plus).at(0));
        feed(
            ui,
            Input::held(ButtonId::Mix).and_held(ButtonId::Plus).at(600),
        );
        feed(
            ui,
            Input::release(ButtonId::Plus)
                .and_held(ButtonId::Mix)
                .at(610),
        );
        feed(ui, Input::chord(ButtonId::Mix, ButtonId::Plus).at(700));
        feed(ui, Input::held(ButtonId::Mix).at(710));
    }),    // MIXER › PRT › VOICES on a PRISM Part, MAX VOICES in focus, three
    // tones sounding (PRISM pictures plan Task 7): N OF M TONES.
    ("prism_voices_tones", |ui| {
        use chimera_core::dsp::algo::engine::FormantView;
        load_init(ui, EngineType::Prism);
        let sound = &mut ui.project_mut().edit_part(PartId::ALL[0]).sound;
        let prism = sound.params.prism_mut().expect("a PRISM Sound");
        for tone in &mut prism.tones {
            tone.on = true;
        }
        let mut views = [FormantView::NONE; chimera_core::hw::MAX_PARTS];
        views[0].tones = 3;
        ui.set_formant_views(&views);
        feed(ui, Input::chord(ButtonId::Mix, ButtonId::B1));
        feed(ui, Input::press(ButtonId::Minus)); // SENDS → PART
        feed(ui, Input::press(ButtonId::Edit)); // PART → VOICES
        ui.focus_for_test(1); // MAX VOICES
    }),
];
