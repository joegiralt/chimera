// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// The glyph design's Sound (`seed()` in the design's tools): A a GLASS
/// strike an octave up, band-passed; B a slow RING swell; C an AH pad
/// from C3 up; D off. Its pictures compare with the design's pages.
fn layered(ui: &mut UiState) {
    use chimera_core::addr::Tone;
    use chimera_core::dsp::prism::params::{Adsr, ToneParams, Wave};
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
    // wave, level, low, pan, coarse, fine, mode, cutoff, reso, F.KEYF,
    // F.VEL, F.ENV, amp, A.VEL, A.KEYB, filter envelope.
    let tones = [
        (
            Tone::A,
            21,
            112,
            36,
            -14,
            12,
            0,
            Mode::Bp,
            3_200.0,
            35,
            40,
            30,
            24,
        ),
        (
            Tone::B,
            16,
            96,
            0,
            -34,
            0,
            -6,
            Mode::Lp,
            2_400.0,
            22,
            50,
            12,
            30,
        ),
        (
            Tone::C,
            19,
            88,
            48,
            34,
            0,
            7,
            Mode::Lp,
            1_300.0,
            40,
            30,
            0,
            18,
        ),
    ];
    let envelopes = [
        (adsr(0, 56, 0, 44), 80, -2, adsr(0, 50, 0, 40)),
        (adsr(70, 86, 96, 92), 40, 0, adsr(66, 90, 60, 90)),
        (adsr(82, 90, 110, 98), 30, 1, adsr(80, 94, 80, 96)),
    ];
    for (tone, (amp, amp_vel, key_bias, filter_env)) in tones.into_iter().zip(envelopes) {
        let (at, wave, level, low, pan, coarse, fine, filter, cutoff, reso, key, vel, depth) = tone;
        *prism.tone_mut(at) = ToneParams {
            on: true,
            wave: Wave::from_code(wave).expect("a WAVE"),
            level,
            low,
            pan,
            coarse,
            fine,
            filter,
            cutoff,
            reso,
            filter_key: key,
            filter_vel: vel,
            filter_env: depth,
            amp,
            amp_vel,
            key_bias,
            ..ToneParams::DEFAULT
        };
        prism.mods_mut(at).filter_env = filter_env;
    }
}

/// Page `taps` EDITs down TONES, on the design's Sound.
fn layered_page(ui: &mut UiState, taps: usize) {
    layered(ui);
    for _ in 0..taps {
        tap(ui, ButtonId::Edit);
    }
}

/// MIX + MINUS: the tone before (A to ALL).
fn tone_back(ui: &mut UiState) {
    feed(ui, Input::chord(ButtonId::Mix, ButtonId::Minus));
    feed(ui, Input::release(ButtonId::Minus));
    feed(ui, Input::release(ButtonId::Mix));
}

pub const CASES: &[ScreenCase] = &[
    // TONES HOME on PRISM INIT (PRISM plan Task 7): tone A's cells, the
    // chain bar TONES · FLT · AMP · MOD.
    ("prism_home", |ui| {
        load_init(ui, EngineType::Prism);
    }),
    // FILTER on ALL (PRISM pictures plan Task 5, ADR 0417): A, B and C
    // on, low-passed, CUTOFF moved +12 steps on all three; its cell reads
    // +12 beside three bars, the band ALL CUTOFF, the responses outlined.
    ("prism_all_filter", |ui| {
        use chimera_core::addr::Tone;
        load_init(ui, EngineType::Prism);
        let part = PartId::ALL[0];
        let sound = &mut ui.project_mut().edit_part(part).sound;
        let prism = sound.params.prism_mut().expect("a PRISM Sound");
        for (tone, cutoff) in [(Tone::A, 2_000.0), (Tone::B, 600.0), (Tone::C, 5_000.0)] {
            let tone = prism.tone_mut(tone);
            tone.on = true;
            tone.filter = chimera_core::dsp::prism::svf::FilterMode::Lp;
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
    // L1 at its deepest: A's depths at their ends, the widest lane words
    // (`F -6.00 OCT`) clear of the traces.
    ("prism_l1_deep", |ui| {
        glass_bellpad(ui);
        let sound = &mut ui.project_mut().edit_part(PartId::ALL[0]).sound;
        let prism = sound.params.prism_mut().expect("a PRISM Sound");
        let lfo = &mut prism.mods_mut(chimera_core::addr::Tone::A).lfos[0];
        (lfo.pitch, lfo.filter, lfo.amp) = (-100, -120, -100);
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
    // The glyph design's pictures on its Sound: HOME with A picked, its
    // tones in time, the white ALL sum and the keys and pan strip.
    ("prism_home_layers", |ui| layered_page(ui, 0)),
    // HOME, LOW in focus: the keyboard, C4 and A's LOW (C2).
    ("prism_home_low", |ui| {
        layered_page(ui, 0);
        ui.focus_for_test(3);
    }),
    // HOME's MIX, LEVEL in focus: A's fader lit, its level capped white.
    ("prism_home_level", |ui| {
        layered_page(ui, 0);
        ui.focus_for_test(2);
    }),
    // HOME's MIX on ALL: every fader an outline, the palette itself.
    ("prism_home_all", |ui| {
        layered_page(ui, 0);
        tone_back(ui);
    }),
    // HOME's KEYS, PAN in focus: A's cap on the crossfader, lit.
    ("prism_home_pan", |ui| {
        layered_page(ui, 0);
        ui.focus_for_test(5);
    }),
    // HOME's KEYS, HIGH in focus: A's top edge lit, its note named.
    ("prism_home_high", |ui| {
        layered_page(ui, 0);
        ui.focus_for_test(4);
    }),
    // HOME's KEYS on ALL, LOW in focus: every tone's LOW edge lit.
    ("prism_home_keys_all", |ui| {
        layered_page(ui, 0);
        tone_back(ui);
        ui.focus_for_test(3);
    }),
    // HOME's KEYS on a split: A below C4, B from C4 up, C a layer over
    // the middle octave, D over the top two octaves; A picked, HIGH in
    // focus.
    ("prism_home_keys_split", |ui| {
        use chimera_core::addr::Tone;
        layered(ui);
        let sound = &mut ui.project_mut().edit_part(PartId::ALL[0]).sound;
        let prism = sound.params.prism_mut().expect("a PRISM Sound");
        for (tone, low, high) in [
            (Tone::A, 0, 59),
            (Tone::B, 60, 127),
            (Tone::C, 54, 66),
            (Tone::D, 96, 127),
        ] {
            let tone = prism.tone_mut(tone);
            (tone.on, tone.low, tone.high) = (true, low, high);
        }
        ui.focus_for_test(4);
    }),
    // AMP, A.ATK in focus: A's handles and its attack lit, the soft hit.
    ("prism_amp", |ui| layered_page(ui, 4)),
    // AMP on ALL, A.DEC in focus: every tone's handles, D lit.
    ("prism_amp_all", |ui| {
        layered_page(ui, 4);
        tone_back(ui);
        ui.focus_for_test(1);
    }),
    // F.ENV, F.DEC in focus: A's band-pass falls from its peak.
    ("prism_fenv", |ui| {
        layered_page(ui, 7);
        ui.focus_for_test(1);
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
