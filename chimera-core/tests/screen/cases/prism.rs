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
    }), // MIXER › PRT › VOICES on a PRISM Part, MAX VOICES in focus, three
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
    // FILTER on the glyph design's GLASS BELLPAD, tone A (BP) picked,
    // MODE focused (glyph design `G['FILTER']`).
    ("prism_filter", |ui| {
        glass_bellpad(ui);
        for _ in 0..3 {
            tap(ui, ButtonId::Edit);
        }
    }),
    // FILTER on the same Sound on ALL: every tone an outline, no fill.
    ("prism_filter_all", |ui| {
        glass_bellpad(ui);
        for _ in 0..3 {
            tap(ui, ButtonId::Edit);
        }
        feed(ui, Input::chord(ButtonId::Mix, ButtonId::Minus));
        feed(ui, Input::release(ButtonId::Minus));
        feed(ui, Input::release(ButtonId::Mix));
    }),
    // L1 on the same Sound, tone A picked (glyph design `lfoPage`).
    ("prism_l1", |ui| {
        glass_bellpad(ui);
        for _ in 0..5 {
            tap(ui, ButtonId::Edit);
        }
    }),
    // FADE on the same Sound, tone A picked (glyph design `G['FADE']`).
    ("prism_fade", |ui| {
        glass_bellpad(ui);
        for _ in 0..8 {
            tap(ui, ButtonId::Edit);
        }
    }),
];

/// The glyph design's GLASS BELLPAD (`seed()` in its b-waves-sound.js):
/// a GLASS BP strike, a RING LP pad, an AH LP pad, D off.
fn glass_bellpad(ui: &mut UiState) {
    use chimera_core::addr::Tone;
    use chimera_core::dsp::prism::lfo::LfoShape;
    use chimera_core::dsp::prism::params::{Adsr, ToneLfo, ToneParams, Wave};
    use chimera_core::dsp::prism::svf::FilterMode as Mode;
    load_init(ui, EngineType::Prism);
    let sound = &mut ui.project_mut().edit_part(PartId::ALL[0]).sound;
    let prism = sound.params.prism_mut().expect("a PRISM Sound");
    let adsr = |attack, decay, sustain, release| Adsr {
        attack,
        decay,
        sustain,
        release,
    };
    let lfo = |shape, rate, delay, fade, key_trigger, (pitch, filter, amp)| ToneLfo {
        shape,
        rate,
        delay,
        fade,
        key_trigger,
        pitch,
        filter,
        amp,
    };
    let still = lfo(LfoShape::Tri, 93, 0, 0, true, (0, 0, 0));
    let tones = [
        (
            ToneParams {
                on: true,
                wave: Wave::from_code(21).expect("GLASS"),
                level: 112,
                low: 36,
                pan: -14,
                coarse: 12,
                random: 4,
                filter: Mode::Bp,
                cutoff: 3_200.0,
                reso: 35,
                filter_key: 40,
                filter_vel: 30,
                filter_env: 24,
                amp: adsr(0, 56, 0, 44),
                amp_vel: 80,
                key_bias: -2,
                ..ToneParams::DEFAULT
            },
            adsr(0, 50, 0, 40),
            [still, lfo(LfoShape::Random, 40, 0, 0, true, (0, 8, 0))],
        ),
        (
            ToneParams {
                on: true,
                wave: Wave::from_code(16).expect("RING"),
                level: 96,
                pan: -34,
                fine: -6,
                filter: Mode::Lp,
                cutoff: 2_400.0,
                reso: 22,
                filter_key: 50,
                filter_vel: 12,
                filter_env: 30,
                amp: adsr(70, 86, 96, 92),
                amp_vel: 40,
                ..ToneParams::DEFAULT
            },
            adsr(66, 90, 60, 90),
            [
                lfo(LfoShape::Tri, 82, 80, 90, true, (9, 0, 0)),
                lfo(LfoShape::Random, 46, 0, 0, false, (0, 14, 0)),
            ],
        ),
        (
            ToneParams {
                on: true,
                wave: Wave::from_code(19).expect("AH"),
                level: 88,
                low: 48,
                pan: 34,
                fine: 7,
                random: 12,
                filter: Mode::Lp,
                cutoff: 1_300.0,
                reso: 40,
                filter_key: 30,
                filter_env: 18,
                amp: adsr(82, 90, 110, 98),
                amp_vel: 30,
                key_bias: 1,
                ..ToneParams::DEFAULT
            },
            adsr(80, 94, 80, 96),
            [
                lfo(LfoShape::Tri, 60, 40, 70, true, (0, 20, 0)),
                lfo(LfoShape::Saw, 30, 0, 0, false, (0, 0, 12)),
            ],
        ),
    ];
    for ((tone, filter_env, lfos), at) in tones.into_iter().zip(Tone::ALL) {
        *prism.tone_mut(at) = tone;
        let mods = prism.mods_mut(at);
        mods.filter_env = filter_env;
        mods.lfos = lfos;
    }
}
