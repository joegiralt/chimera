// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

pub const CASES: &[ScreenCase] = &[
    // The Algo cases walk from INIT Algo on Part 1, not NEW's TX BASS.
    ("engine_algo", |ui| {
        init_part(ui, PartId::ALL[0]);
        feed(ui, Input::turn(EncoderId::A, 2))
    }),
    ("algo_alg", |ui| {
        init_part(ui, PartId::ALL[0]);
        feed(ui, Input::turn(EncoderId::B, 16)); // ALG B = A17, from INIT's A1
        feed(ui, Input::turn(EncoderId::C, 50)); // MORPH 50: the diagrams blend
    }),
    ("algo_wave", |ui| {
        init_part(ui, PartId::ALL[0]);
        to_osc(ui);
        feed(ui, Input::turn(EncoderId::B, 5)); // operator 2's wave, a few steps in
    }),
    // Operators 5 and 6 are formants, so OSC gains FRM; the table ones dim.
    ("algo_formant_page", |ui| {
        use chimera_core::dsp::algo::kinds::OpKind;
        init_part(ui, PartId::ALL[0]);
        let algo = &mut ui.project_mut().edit_part(PartId::ALL[0]).sound.params.algo;
        for op in 4..6 {
            algo.try_set_kind(op, OpKind::Formant).unwrap();
        }
        to_osc(ui);
        to_osc_sub(ui, &chimera_core::ui::block_registry::ALGO_FORMANT);
        feed(ui, Input::turn(EncoderId::E, 9)); // operator 5 FRMT
    }),
    ("algo_level", |ui| {
        init_part(ui, PartId::ALL[0]);
        to_level_page(ui);
        feed(ui, Input::turn(EncoderId::B, 60)); // operator 2 LEVEL
    }),
    ("algo_ar", |ui| {
        use chimera_core::ui::block_registry::ALGO_AR;
        to_osc(ui);
        to_osc_sub(ui, &ALGO_AR);
        feed(ui, Input::turn(EncoderId::A, -20)); // operator 1 AR 11
    }),
    ("algo_d1l", |ui| {
        use chimera_core::ui::block_registry::{ALGO_D1L, ALGO_D1R};
        to_osc(ui);
        to_osc_sub(ui, &ALGO_D1R);
        feed(ui, Input::turn(EncoderId::B, 14)); // operator 2 D1R 14
        to_osc_sub(ui, &ALGO_D1L);
        feed(ui, Input::turn(EncoderId::B, -5)); // D1L 10
    }),
    ("algo_d2r", |ui| {
        use chimera_core::ui::block_registry::{ALGO_D1L, ALGO_D1R, ALGO_D2R};
        to_osc(ui);
        to_osc_sub(ui, &ALGO_D1R);
        feed(ui, Input::turn(EncoderId::A, 18)); // D1R 18
        to_osc_sub(ui, &ALGO_D1L);
        feed(ui, Input::turn(EncoderId::A, -3)); // D1L 12
        to_osc_sub(ui, &ALGO_D2R);
        feed(ui, Input::turn(EncoderId::A, 8)); // D2R 8
    }),
    ("algo_osc_last", |ui| {
        init_part(ui, PartId::ALL[0]);
        to_osc(ui);
        for _ in 0..12 {
            feed(ui, Input::press(ButtonId::Edit)); // FEEDBACK, the last sub-page
        }
        feed(ui, Input::turn(EncoderId::D, 3));
    }),
    // FINE on OP2 with DETUN off 0: the band reads the ratio and the cents
    // (ADR 0298).
    ("algo_fine_ratio", |ui| {
        use chimera_core::ui::block_registry::{ALGO_DETUNE, ALGO_FINE};
        init_part(ui, PartId::ALL[0]);
        to_osc(ui);
        to_osc_sub(ui, &ALGO_FINE);
        to_osc_sub(ui, &ALGO_DETUNE);
        feed(ui, Input::turn(EncoderId::B, 2));
        tap(ui, ButtonId::Seq); // back up to FINE
        feed(ui, Input::turn(EncoderId::B, 7));
    }),
    // ALG's chart after FDBK was turned on FBK's page (ADR 0298): OP1 at
    // 0.8 wears a soft loop, OP4 at 4.5 a bright one.
    ("algo_alg_loops", |ui| {
        use chimera_core::ui::block_registry::ALGO_FEEDBACK;
        init_part(ui, PartId::ALL[0]);
        to_osc(ui);
        to_osc_sub(ui, &ALGO_FEEDBACK);
        feed(ui, Input::turn(EncoderId::A, 8));
        feed(ui, Input::turn(EncoderId::D, 45));
        feed(ui, Input::press(ButtonId::Minus)); // back to ALG
    }),
    // OP3's page on INIT: its envelope and wave in the band.
    ("algo_op_page_3", |ui| {
        use chimera_core::ui::block_registry::ALGO_OP_PAGES;
        init_part(ui, PartId::ALL[0]);
        to_osc(ui);
        to_osc_sub(ui, &ALGO_OP_PAGES[2]);
    }),
    // OP2 a formant under a held C3: its cells, and the live grain with its
    // FC and BW_eff as the voice plays them.
    ("algo_op_page_frmt", |ui| {
        use chimera_core::dsp::algo::kinds::OpKind;
        use chimera_core::ui::block_registry::ALGO_OP_PAGES;
        init_part(ui, PartId::ALL[0]);
        let algo = &mut ui.project_mut().edit_part(PartId::ALL[0]).sound.params.algo;
        algo.try_set_kind(1, OpKind::Formant).unwrap();
        to_osc(ui);
        to_osc_sub(ui, &ALGO_OP_PAGES[1]);
        hold_note(ui, 48, 75);
    }),
    // OP3 a noise band, no note: its cells, and the bell at the stored
    // centre (C4).
    ("algo_op_page_nois", |ui| {
        use chimera_core::dsp::algo::kinds::OpKind;
        use chimera_core::ui::block_registry::ALGO_OP_PAGES;
        init_part(ui, PartId::ALL[0]);
        let algo = &mut ui.project_mut().edit_part(PartId::ALL[0]).sound.params.algo;
        algo.try_set_kind(2, OpKind::Noise).unwrap();
        to_osc(ui);
        to_osc_sub(ui, &ALGO_OP_PAGES[2]);
        feed(ui, Input::turn(EncoderId::C, 24)); // WIDTH
        feed(ui, Input::turn(EncoderId::D, 30)); // RES
    }),
    // The same with its LEVEL cell mid-turn: the UI hears no held note
    // until private #37, so the band has no playhead to show.
    ("algo_op_page_3_turned", |ui| {
        use chimera_core::ui::block_registry::ALGO_OP_PAGES;
        init_part(ui, PartId::ALL[0]);
        to_osc(ui);
        to_osc_sub(ui, &ALGO_OP_PAGES[2]);
        feed(ui, Input::turn(EncoderId::D, -20));
    }),
    ("bigviz_filter", |ui| {
        plus(ui, 2);
        feed(ui, Input::turn(EncoderId::C, 80)); // resonance
        feed(ui, Input::turn(EncoderId::F, -60)); // cutoff, focused
    }),
    ("flt_mode", |ui| {
        plus(ui, 2);
        feed(ui, Input::press(ButtonId::Edit)); // FLT › MOD
        feed(ui, Input::turn(EncoderId::C, 30)); // FM3: LFO 1 → FREQ
    }),
    // Each type's FLT and FLT › MOD (filter-types spec § 5).
    ("flt_clean", |ui| {
        on_flt(ui, FilterKind::Svf, false);
        ui.params_mut().filter.set_mode(FilterMode::Notch); // NOTCH1: 2 × FREQ
        feed(ui, Input::turn(EncoderId::F, -80)); // FREQ
        feed(ui, Input::turn(EncoderId::C, 40)); // Q
    }),
    ("flt_mod_clean", |ui| {
        on_flt(ui, FilterKind::Svf, true);
        feed(ui, Input::turn(EncoderId::E, 40)); // QM: ENV 3 → Q
    }),
    ("flt_2040", |ui| {
        on_flt(ui, FilterKind::K2040, false);
        feed(ui, Input::turn(EncoderId::F, -70)); // CUTOFF
        feed(ui, Input::turn(EncoderId::C, 90)); // RES: the pass band falls
    }),
    // KIND focused on the 2040: its readout names the mode it has no cell
    // for (layout A).
    ("flt_2040_kind", |ui| {
        on_flt(ui, FilterKind::K2040, false);
        feed(ui, Input::turn(EncoderId::A, 0)); // KIND focused, unmoved
    }),
    // Modulation draws a ghost beside the set curve (private #575): ENV AMT +40 on
    // the 2040, an LFO on CLEAN's FREQ.
    // ENV AMT on FLT › MOD, then back round to FLT (EDIT wraps).
    ("flt_2040_env_amt", |ui| {
        on_flt(ui, FilterKind::K2040, true);
        ui.params_mut().envelopes[0].sustain = 0.7; // held mid-note
        feed(ui, Input::turn(EncoderId::A, 40)); // ENV AMT
        feed(ui, Input::press(ButtonId::Edit)); // FLT › FX
        feed(ui, Input::press(ButtonId::Edit)); // FLT
        feed(ui, Input::turn(EncoderId::F, -80)); // CUTOFF
    }),
    ("flt_clean_lfo", |ui| {
        on_flt(ui, FilterKind::Svf, false);
        feed(ui, Input::turn(EncoderId::F, -80)); // FREQ
        lfo_on_freq(ui);
    }),
    ("flt_mod_2040", |ui| {
        on_flt(ui, FilterKind::K2040, true);
        feed(ui, Input::turn(EncoderId::B, 1)); // KEYBD HALF, stepped
    }),
    ("flt_2040_exp", |ui| {
        on_flt(ui, FilterKind::K2040, false);
        feed(ui, Input::turn(EncoderId::D, 1)); // VOICE EXP
    }),
    ("flt_dirty", |ui| {
        on_flt(ui, FilterKind::Dirty, false);
        ui.params_mut().filter.set_mode(FilterMode::Notch); // NOTCH1: at FREQ
        feed(ui, Input::turn(EncoderId::F, -70)); // FREQ
        feed(ui, Input::turn(EncoderId::C, 60)); // RES
    }),
    ("flt_mod_dirty", |ui| {
        // CLEAN's cells and words (spec § 4); flt_mode's FM3 turn would
        // draw the same screen.
        on_flt(ui, FilterKind::Dirty, true);
        feed(ui, Input::turn(EncoderId::A, 20)); // FM1
    }),
    // LADDER (ADR 0104): CLEAN's cells, its LP4's bass loss in the viz.
    ("flt_ladder", |ui| {
        on_flt(ui, FilterKind::Ladder, false);
        feed(ui, Input::turn(EncoderId::F, -70)); // FREQ
        feed(ui, Input::turn(EncoderId::C, 90)); // Q: the pass band falls
    }),
    // private #574: the resonance peak at its real height, a 2040 at RES 0.3 and a
    // LADDER at RES 0 (no peak).
    ("flt_2040_res_30", |ui| {
        on_flt(ui, FilterKind::K2040, false);
        ui.params_mut().filter.resonance = 0.3;
        feed(ui, Input::turn(EncoderId::D, -70)); // VOICE
    }),
    ("flt_clean_bp2", |ui| {
        on_flt(ui, FilterKind::Svf, false);
        ui.params_mut().filter.set_mode(FilterMode::Bp12);
        ui.params_mut().filter.resonance = 0.3;
        feed(ui, Input::turn(EncoderId::D, -70)); // MODE
    }),
    ("flt_ladder_res_0", |ui| {
        on_flt(ui, FilterKind::Ladder, false);
        feed(ui, Input::turn(EncoderId::D, -70)); // MODE
    }),
    ("flt_mod_ladder", |ui| {
        on_flt(ui, FilterKind::Ladder, true);
        feed(ui, Input::turn(EncoderId::A, 20)); // FM1
    }),
    // SEM (ADR 0192): MODE at the notch, RES high; OUTPUT on FLT › MOD's F
    // turned to BP, whose curve FLT then draws.
    ("flt_sem", |ui| {
        on_flt(ui, FilterKind::Sem, false);
        feed(ui, Input::turn(EncoderId::F, -70)); // FREQ
        feed(ui, Input::turn(EncoderId::C, 110)); // RES
        feed(ui, Input::turn(EncoderId::D, 64)); // MODE: the notch at FREQ
    }),
    ("flt_mod_sem", |ui| {
        on_flt(ui, FilterKind::Sem, true);
        feed(ui, Input::turn(EncoderId::F, 1)); // OUTPUT: BP
    }),
    ("flt_sem_bp", |ui| {
        on_flt(ui, FilterKind::Sem, false);
        ui.params_mut().filter.set_mode(FilterMode::Bp12); // OUTPUT: BP
        feed(ui, Input::turn(EncoderId::F, -70)); // FREQ
        feed(ui, Input::turn(EncoderId::C, 120)); // RES: the peak
    }),
    // The LEVEL LED (`LEDS`): beside INPUT on FLT › FX, and in FLT's viz
    // corner.
    ("flt_led_0", |ui| {
        on_flt_fx(ui, FilterKind::Svf, FxType::Off);
        feed(ui, Input::turn(EncoderId::A, 30)); // INPUT past unity
    }),
    ("flt_led_half", |ui| {
        on_flt_fx(ui, FilterKind::Svf, FxType::Off);
        feed(ui, Input::turn(EncoderId::A, 30));
    }),
    ("flt_led_full", |ui| {
        on_flt(ui, FilterKind::K2040, false);
        feed(ui, Input::turn(EncoderId::F, -60)); // CUTOFF
    }),
    ("flt_mod_repatched", |ui| {
        on_flt(ui, FilterKind::Svf, true);
        feed(ui, Input::turn(EncoderId::C, 30)); // FM3 on LFO 1
        feed(ui, Input::turn(EncoderId::E, 40)); // QM on ENV 3
        feed(ui, Input::press(ButtonId::Edit)); // FLT › FX
        feed(ui, Input::press(ButtonId::Edit)); // FLT › JACK (ADR 0190)
        feed(ui, Input::turn(EncoderId::C, 1)); // FM3 IN = LFO 2
        feed(ui, Input::turn(EncoderId::E, 20)); // QM IN = OP 6, the list's end
    }),
    // FB turned up on the 2040 (ADR 0190).
    ("flt_mod_fb", |ui| {
        on_flt(ui, FilterKind::K2040, true);
        feed(ui, Input::turn(EncoderId::D, 24));
    }),
    // FLT › FX (ADR 0155): OFF's dashes and dimmed MIX; SOFT's and FOLD's
    // words, a pot turned. FX and PLACE turned on FLT's front.
    ("flt_fx_off", |ui| {
        on_flt_fx(ui, FilterKind::Svf, FxType::Off)
    }),
    ("flt_fx_soft", |ui| {
        on_flt_fx(ui, FilterKind::Svf, FxType::Soft);
        feed(ui, Input::turn(EncoderId::B, 40)); // DRIVE
    }),
    ("flt_fx_fold", |ui| {
        on_flt_fx(ui, FilterKind::K2040, FxType::Fold);
        feed(ui, Input::turn(EncoderId::C, -20)); // SYMMETRY, its cell SYM
    }),
    // STABILITY in FLT › FX's F on LADDER, turned (ADR 0168).
    ("flt_fx_stab", |ui| {
        on_flt_fx(ui, FilterKind::Ladder, FxType::Off);
        feed(ui, Input::turn(EncoderId::F, -40));
    }),
    // FLT › FX with the set curve and the strip: SOFT PRE, FOLD POST.
    ("flt_fx_soft_pre", |ui| {
        on_flt_fx(ui, FilterKind::Svf, FxType::Soft);
        feed(ui, Input::turn(EncoderId::B, 60)); // DRIVE
    }),
    ("flt_fx_fold_post", |ui| {
        on_flt_fx(ui, FilterKind::Svf, FxType::Fold);
        feed(ui, Input::turn(EncoderId::B, 40)); // FOLD
    }),
    ("flt_front_fx", |ui| {
        on_flt(ui, FilterKind::Svf, false);
        feed(ui, Input::turn(EncoderId::B, 3)); // FX FOLD (past FUZZ): PLACE POST
        feed(ui, Input::turn(EncoderId::E, -1)); // PLACE PRE, focused
    }),
    // THEME's PAGES ROW (ADR 0145): FLT's three pages, no arrows; RES's
    // three; MOD at ENV2, cut on the right; OSC at D1R, cut both ways, and
    // at OP6, cut on the left; AMP, no pages, no row. Walked with
    // STACK's keys, then drawn under ROW.
    ("row_flt", |ui| {
        on_flt(ui, FilterKind::Svf, false);
        set_pages(ui, chimera_core::ui::theme_settings::Pages::Row);
    }),
    ("row_res", |ui| {
        load_init(ui, EngineType::Modal);
        plus(ui, 1);
        set_pages(ui, chimera_core::ui::theme_settings::Pages::Row);
    }),
    ("row_mod", |ui| {
        to_mod_sub(ui, 2, &reg::ENV_2);
        set_pages(ui, chimera_core::ui::theme_settings::Pages::Row);
    }),
    ("row_osc_mid", |ui| {
        init_part(ui, PartId::ALL[0]);
        to_osc(ui);
        to_osc_sub(ui, &chimera_core::ui::block_registry::ALGO_D1R);
        set_pages(ui, chimera_core::ui::theme_settings::Pages::Row);
    }),
    ("row_osc_last", |ui| {
        init_part(ui, PartId::ALL[0]);
        to_osc(ui);
        to_osc_sub(ui, &chimera_core::ui::block_registry::ALGO_OP_PAGES[5]);
        set_pages(ui, chimera_core::ui::theme_settings::Pages::Row);
    }),
    // ALGO PAGES at OPS (ADR 0300): OSC opens on OP1, the row runs
    // OPERATOR 1, 2, 3.
    ("row_osc_ops", |ui| {
        use chimera_core::ui::theme_settings::{AlgoFirst, ThemeSettings};
        init_part(ui, PartId::ALL[0]);
        ui.set_theme(ThemeSettings {
            algo_first: AlgoFirst::Operator,
            ..ui.theme()
        });
        to_osc(ui);
        feed(ui, Input::turn(EncoderId::E, 12)); // FEEDBACK 1.2, spelled out
        set_pages(ui, chimera_core::ui::theme_settings::Pages::Row);
    }),
    ("row_amp", |ui| {
        init_part(ui, PartId::ALL[0]);
        plus(ui, 3);
        set_pages(ui, chimera_core::ui::theme_settings::Pages::Row);
    }),
    // VA's OSC1 and OSC2 pages: the chain bar says OSC1 / OSC2, not OSCILLATOR n.
    ("va_osc1", |ui| {
        stack_map(ui);
        load_init(ui, EngineType::Va);
        tap(ui, ButtonId::Edit);
    }),
    ("va_osc2", |ui| {
        stack_map(ui);
        load_init(ui, EngineType::Va);
        tap(ui, ButtonId::Edit);
        tap(ui, ButtonId::Edit);
    }),
    ("row_va_osc1", |ui| {
        stack_map(ui);
        load_init(ui, EngineType::Va);
        tap(ui, ButtonId::Edit);
        set_pages(ui, chimera_core::ui::theme_settings::Pages::Row);
    }),
    ("row_va_osc2", |ui| {
        stack_map(ui);
        load_init(ui, EngineType::Va);
        tap(ui, ButtonId::Edit);
        tap(ui, ButtonId::Edit);
        set_pages(ui, chimera_core::ui::theme_settings::Pages::Row);
    }),
    ("env_a", |ui| {
        to_mod_sub(ui, 1, &reg::ENVELOPE);
        feed(ui, Input::turn(EncoderId::B, 6));
    }),
    ("env_b_env_ad", |ui| {
        to_e3(ui);
        feed(ui, Input::turn(EncoderId::B, 10)); // RISE
    }),
    ("env_b_env_ahr", |ui| {
        to_e3(ui);
        feed(ui, Input::turn(EncoderId::E, 1));
    }),
    ("env_b_env_cycle", |ui| {
        to_e3(ui);
        feed(ui, Input::turn(EncoderId::E, 2));
    }),
    ("env_b_lfo_free", |ui| {
        to_e3(ui);
        feed(ui, Input::turn(EncoderId::A, 1));
    }),
    ("env_b_lfo_sync", |ui| {
        to_e3(ui);
        feed(ui, Input::turn(EncoderId::A, 1));
        feed(ui, Input::turn(EncoderId::E, 1));
    }),
    ("env_b_lfo_lfv", |ui| {
        to_e3(ui);
        feed(ui, Input::turn(EncoderId::A, 1));
        feed(ui, Input::turn(EncoderId::E, 2));
    }),
    ("env_b_burst_ad", |ui| {
        to_e3(ui);
        feed(ui, Input::turn(EncoderId::A, 2));
    }),
    ("env_b_burst_ahr", |ui| {
        to_e3(ui);
        feed(ui, Input::turn(EncoderId::A, 2));
        feed(ui, Input::turn(EncoderId::E, 1));
    }),
    ("env_b_burst_cycle", |ui| {
        to_e3(ui);
        feed(ui, Input::turn(EncoderId::A, 2));
        feed(ui, Input::turn(EncoderId::E, 2));
    }),
    ("spd", |ui| {
        to_mod_sub(ui, 4, &reg::ENV_SPEED);
        feed(ui, Input::turn(EncoderId::B, -1)); // E2 SPEED → FAST
    }),
    ("lfo_classic", |ui| {
        to_mod_sub(ui, 5, &reg::LFO);
        feed(ui, Input::turn(EncoderId::A, 5)); // RATE
    }),
    ("lfo_func", |ui| {
        to_mod_sub(ui, 5, &reg::LFO);
        feed(ui, Input::turn(EncoderId::F, 1)); // TYPE → FUNC
    }),
    ("amp_vel_dimmed", |ui| {
        plus(ui, 3);
        feed(ui, Input::turn(EncoderId::A, 1)); // VEL focused, dimmed
    }),
    // AMP's gate (ADR 0195): LPG, DECAY and STRIKE up, STRIKE focused; VEL
    // live under the strike.
    ("amp_gate", |ui| {
        plus(ui, 3);
        feed(ui, Input::turn(EncoderId::B, 96));
        feed(ui, Input::turn(EncoderId::C, 64));
        feed(ui, Input::turn(EncoderId::D, 127));
    }),
    // AMP › STEREO (ADR 0294): PAN R20, WIDTH 32, WIDTH focused.
    ("amp_stereo", |ui| {
        plus(ui, 3);
        feed(ui, Input::press(ButtonId::Edit));
        feed(ui, Input::turn(EncoderId::A, 20));
        feed(ui, Input::turn(EncoderId::B, -32));
    }),
    // AMP › SENDS: the mixer's SENDS under AMP (after STEREO), REVERB up
    // and focused.
    ("amp_sends", |ui| {
        plus(ui, 3);
        feed(ui, Input::press(ButtonId::Edit));
        feed(ui, Input::press(ButtonId::Edit));
        feed(ui, Input::turn(EncoderId::C, 40));
    }),
    ("amp_vel_live", |ui| {
        plus(ui, 3);
        feed(ui, Input::turn(EncoderId::A, 1));
        prime(ui); // VEL primes the VCA: a permanent column, ALREADY ROUTED
        plus(ui, 1);
        to_matrix(ui); // ENV1 → FREQ
        feed(ui, Input::turn(EncoderId::A, 1)); // ENV2
        feed(ui, Input::turn(EncoderId::B, 2)); // VCA, the third fixed column
        feed(ui, Input::turn(EncoderId::E, 100)); // E2 → VCA
        feed(ui, Input::press(ButtonId::Minus)); // back to AMP: VEL live
    }),
    ("algo_pitch", |ui| {
        to_pitch(ui, EngineType::Algo);
        feed(ui, Input::turn(EncoderId::A, 7)); // PITCH +7
        feed(ui, Input::turn(EncoderId::B, -25)); // FINE -25, focused
    }),
    ("modal_pitch", |ui| {
        load_init(ui, EngineType::Modal);
        to_pitch(ui, EngineType::Modal);
        feed(ui, Input::turn(EncoderId::A, -12)); // PITCH -12, focused
    }),
    ("tape_pitch_musical", |ui| {
        load_init(ui, EngineType::Tape);
        to_pitch(ui, EngineType::Tape);
        feed(ui, Input::turn(EncoderId::E, 1)); // SNAP MUSICAL
        feed(ui, Input::turn(EncoderId::A, 3)); // PITCH +19, focused
    }),
    // PIT's tuner (ADR 0201): middle C sounding at PITCH +7 and FINE -25.
    ("algo_pitch_note", |ui| {
        to_pitch(ui, EngineType::Algo);
        ui.hear_note(
            chimera_core::project::PartId::ALL[0],
            chimera_core::MidiNote::new(60),
            true,
        );
        feed(ui, Input::turn(EncoderId::A, 7));
        feed(ui, Input::turn(EncoderId::B, -25));
    }),
    // A TAPE source with no known root, silent: ROOT ? and the shift, dim.
    ("tape_pitch_root_unknown", |ui| {
        load_init(ui, EngineType::Tape);
        let sound = &mut ui
            .project_mut()
            .edit_part(chimera_core::project::PartId::ALL[0])
            .sound;
        sound.source = Some(chimera_core::storage::TapeSource {
            r: chimera_core::storage::SourceRef {
                crc: 0x5EED,
                frames: 36_000,
                rate: 24_000,
            },
            tune: None,
        });
        sound.params.tape.period = 0.0;
        to_pitch(ui, EngineType::Tape);
        ui.hear_note(
            chimera_core::project::PartId::ALL[0],
            chimera_core::MidiNote::new(60),
            false,
        );
        feed(ui, Input::turn(EncoderId::A, 7));
    }),
    // VA under LARGE: the corner keeps to it.
    ("large_va_pitch_note", |ui| {
        load_init(ui, EngineType::Va);
        to_pitch(ui, EngineType::Va);
        ui.hear_note(
            chimera_core::project::PartId::ALL[0],
            chimera_core::MidiNote::new(57),
            true,
        );
        feed(ui, Input::turn(EncoderId::B, 13));
        large(ui);
    }),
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
        ui.project_mut().edit_part(p).sound.params.tape.position = 0.4; // FINGER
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
        ui.project_mut().edit_part(p).sound.params.tape.slice = SliceCode::new(6);
    }),
    // END before START: ONESHOT's slice 5 counts from START, PING-PONG
    // plays its sorted window.
    ("tape_strip_oneshot_slice_reversed", |ui| {
        tape_strip(ui, Way::One, Heads::NONE);
        let p = &mut ui
            .project_mut()
            .edit_part(chimera_core::project::PartId::ALL[0])
            .sound
            .params
            .tape;
        (p.start, p.end, p.slice) = (0.9, 0.1, SliceCode::new(6));
    }),
    ("tape_strip_pingpong_reversed", |ui| {
        tape_strip(ui, Way::Ping, Heads::new(20_000, None));
        let p = &mut ui
            .project_mut()
            .edit_part(chimera_core::project::PartId::ALL[0])
            .sound
            .params
            .tape;
        (p.start, p.end, p.size) = (0.9, 0.1, 0.8);
    }),
    // No note: TRON's LENGTH 0 (0.25 s) at ROOT.
    ("tape_strip_tron_idle", |ui| {
        tape_strip(ui, Way::Tron, Heads::NONE);
        let p = &mut ui
            .project_mut()
            .edit_part(chimera_core::project::PartId::ALL[0])
            .sound
            .params
            .tape;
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
    ("modal_exc", |ui| load_init(ui, EngineType::Modal)), // PLUCK: EXCITE, COLOR
    ("modal_exc_bank", |ui| {
        load_init(ui, EngineType::Modal);
        plus(ui, 1); // RES
        feed(ui, Input::turn(EncoderId::A, 1)); // MODEL → BANK
        feed(ui, Input::press(ButtonId::Minus)); // STRIKE: EXCITE, BURST
    }),
    ("modal_exc_bowed", |ui| {
        load_init(ui, EngineType::Modal);
        plus(ui, 1); // RES
        feed(ui, Input::turn(EncoderId::A, 2)); // MODEL → BOWED
        feed(ui, Input::press(ButtonId::Minus)); // BOW: FORCE, SPEED
    }),
    ("modal_home", |ui| {
        load_init(ui, EngineType::Modal);
        plus(ui, 1); // EXC · RES
    }),
    ("modal_mdl2_symp", |ui| {
        load_init(ui, EngineType::Modal);
        plus(ui, 1); // RES
        feed(ui, Input::turn(EncoderId::A, 3)); // MODEL → SYMP
        feed(ui, Input::press(ButtonId::Edit)); // MDL2
    }),
    ("modal_home_bowed", |ui| {
        load_init(ui, EngineType::Modal);
        plus(ui, 1); // RES
        feed(ui, Input::turn(EncoderId::A, 2)); // MODEL → BOWED: STRUCT dims
    }),
    ("modal_amp", |ui| {
        load_init(ui, EngineType::Modal);
        plus(ui, 3); // EXC · RES · FLT · AMP
    }),
    ("mixer_part", |ui| {
        feed(ui, Input::chord(ButtonId::Mix, ButtonId::B1));
        feed(ui, Input::press(ButtonId::Minus)); // SENDS → PART
        feed(ui, Input::turn(EncoderId::D, -8));
    }),
    // PRT › VOICES: a cap of 4, a reserve of 2 (ADR 0281).
    ("mixer_part_voices", |ui| {
        feed(ui, Input::chord(ButtonId::Mix, ButtonId::B1));
        feed(ui, Input::press(ButtonId::Minus)); // SENDS → PART
        feed(ui, Input::press(ButtonId::Edit)); // PART → VOICES
        feed(ui, Input::turn(EncoderId::B, 4));
        feed(ui, Input::turn(EncoderId::C, 2));
    }),
    ("mixer_sends", |ui| {
        feed(ui, Input::chord(ButtonId::Mix, ButtonId::B1));
        feed(ui, Input::turn(EncoderId::C, 40));
    }),
    // The chorus's FLANGER moiré and PHASER ray gun (ADR 0324), MODE in focus.
    ("mixer_fx_chorus_flanger", |ui| {
        to_fx(ui, CHO);
        feed(ui, Input::turn(EncoderId::A, 3)); // MODE I → FLANGER
    }),
    ("mixer_fx_chorus_phaser", |ui| {
        to_fx(ui, CHO);
        feed(ui, Input::turn(EncoderId::A, 4)); // MODE I → PHASER
    }),
    ("mixer_fx_delay", |ui| to_fx(ui, DLY)),
    ("mixer_fx_reverb", |ui| {
        to_fx(ui, REV);
        feed(ui, Input::turn(EncoderId::E, 40)); // SMEAR
    }),
    ("mixer_fx_reverb_more", |ui| {
        to_fx(ui, REV);
        feed(ui, Input::press(ButtonId::Edit)); // REV › MORE
        feed(ui, Input::turn(EncoderId::D, 20)); // RATE
    }),
    // HALL at SIZE 0: the SIZE cell reads PLATE (reverb TYPEs T10).
    ("mixer_fx_reverb_hall", |ui| {
        to_fx(ui, REV);
        feed(ui, Input::turn(EncoderId::A, 2)); // TYPE → HALL
        feed(ui, Input::turn(EncoderId::B, -128)); // SIZE 0: PLATE
    }),
    ("mixer_fx_reverb_hall_more", |ui| {
        to_fx(ui, REV);
        feed(ui, Input::turn(EncoderId::A, 2)); // TYPE → HALL
        feed(ui, Input::press(ButtonId::Edit)); // REV › MORE
        feed(ui, Input::turn(EncoderId::B, 20)); // DAMP
    }),
    // REV › MORE 2: HALL's DENSITY alone (ADR 0095 § HALL, as built).
    ("mixer_fx_reverb_hall_more2", |ui| {
        to_fx(ui, REV);
        feed(ui, Input::turn(EncoderId::A, 2)); // TYPE → HALL
        feed(ui, Input::press(ButtonId::Edit)); // REV › MORE
        feed(ui, Input::press(ButtonId::Edit)); // REV › DUCK
        feed(ui, Input::press(ButtonId::Edit)); // REV › MORE 2
        feed(ui, Input::turn(EncoderId::A, 20)); // DENSITY
    }),
    // REV › DUCK (ADR 0295): AMOUNT 64, RELEASE as set.
    ("mixer_fx_reverb_duck", |ui| {
        to_fx(ui, REV);
        feed(ui, Input::press(ButtonId::Edit)); // REV › MORE
        feed(ui, Input::press(ButtonId::Edit)); // REV › DUCK
        feed(ui, Input::turn(EncoderId::A, 64)); // AMOUNT
    }),
    ("mixer_fx_reverb_gate", |ui| {
        to_fx(ui, REV);
        feed(ui, Input::turn(EncoderId::A, 4)); // TYPE → GATE
        feed(ui, Input::turn(EncoderId::C, 10)); // TAIL
    }),
    ("mixer_fx_reverb_gate_more", |ui| {
        to_fx(ui, REV);
        feed(ui, Input::turn(EncoderId::A, 4)); // TYPE → GATE
        feed(ui, Input::press(ButtonId::Edit)); // REV › MORE
        feed(ui, Input::turn(EncoderId::B, 20)); // SHAPE
    }),
    // SYNC TIME, then LENGTH a note up: 1/8 (reverb TYPEs T12).
    ("mixer_fx_reverb_gate_sync", |ui| {
        to_fx(ui, REV);
        feed(ui, Input::turn(EncoderId::A, 4)); // TYPE → GATE
        feed(ui, Input::press(ButtonId::Edit)); // REV › MORE
        feed(ui, Input::turn(EncoderId::E, 1)); // SYNC TIME: LENGTH 1/16D
        feed(ui, Input::press(ButtonId::Edit)); // REV › DUCK
        feed(ui, Input::press(ButtonId::Edit)); // back to REV
        feed(ui, Input::turn(EncoderId::B, 1)); // LENGTH 1/8
    }),
    // BLOOM: SWELL first, and MORE's two empty cells (reverb TYPEs T11).
    ("mixer_fx_reverb_bloom", |ui| {
        to_fx(ui, REV);
        feed(ui, Input::turn(EncoderId::A, 3)); // TYPE → BLOOM
        feed(ui, Input::turn(EncoderId::B, -10)); // SWELL
    }),
    ("mixer_fx_reverb_bloom_more", |ui| {
        to_fx(ui, REV);
        feed(ui, Input::turn(EncoderId::A, 3)); // TYPE → BLOOM
        feed(ui, Input::press(ButtonId::Edit)); // REV › MORE
        feed(ui, Input::turn(EncoderId::A, 20)); // PRE-DLY
    }),
    ("mixer_fx_delay_char", |ui| {
        to_fx(ui, DLY);
        feed(ui, Input::press(ButtonId::Edit)); // DLY › CHAR
        feed(ui, Input::turn(EncoderId::A, 20)); // WOW
    }),
    // GRAIN (ADR 0202): DLY with TYPE GRAIN, then DLY › GRAIN.
    ("mixer_fx_delay_grain", |ui| {
        to_fx(ui, DLY);
        feed(ui, Input::turn(EncoderId::A, 1)); // TYPE → GRAIN
    }),
    ("mixer_fx_delay_grain_page", |ui| {
        to_fx(ui, DLY);
        feed(ui, Input::turn(EncoderId::A, 1)); // TYPE → GRAIN
        feed(ui, Input::press(ButtonId::Edit)); // DLY › CHAR
        feed(ui, Input::press(ButtonId::Edit)); // DLY › GRAIN
        feed(ui, Input::turn(EncoderId::C, 12)); // PITCH +12
    }),
    // Bank 2 closed: TYPE reads UPDATE (GRAIN plays as TAPE).
    ("mixer_fx_delay_grain_needs_update", |ui| {
        ui.set_bank2(chimera_core::bank2::Bank2Status::Empty);
        to_fx(ui, DLY);
        feed(ui, Input::turn(EncoderId::A, 1)); // TYPE → GRAIN
    }),
    // SYNC (ADR 0302): MIX + turn on TIME, which then reads its note.
    ("mixer_fx_delay_sync", |ui| {
        to_fx(ui, DLY);
        feed(ui, Input::held(ButtonId::Mix).and_turn(EncoderId::B, 1));
        feed(ui, Input::release(ButtonId::Mix));
    }),
    #[cfg(feature = "master-tape")]
    ("mixer_tape", |ui| {
        to_fx(ui, TAPE);
        feed(ui, Input::turn(EncoderId::A, 40)); // DRIVE
    }),
    ("mixer_master", |ui| {
        to_fx(ui, MST);
        feed(ui, Input::turn(EncoderId::B, 4)); // RATIO 4:1: the curve bends
    }),
    ("mixer_master_level", |ui| {
        to_fx(ui, MST);
        feed(ui, Input::press(ButtonId::Edit)); // MST › LEVEL
    }),
    // KEY at LOW (ADR 0303): named under the curve, its hint over it.
    ("mixer_master_key", |ui| {
        to_fx(ui, MST);
        feed(ui, Input::turn(EncoderId::B, 6)); // RATIO 10:1
        feed(ui, Input::turn(EncoderId::E, 1)); // KEY LOW
    }),
    // Part 1 on P2: the OUT warning on its mixer (ADR 0057).
    ("mixer_out_p2", |ui| {
        feed(ui, Input::chord(ButtonId::Mix, ButtonId::B1));
        feed(ui, Input::press(ButtonId::Minus)); // → PART
        feed(ui, Input::turn(EncoderId::C, 1)); // OUT P2
        feed(ui, Input::press(ButtonId::Plus)); // → SENDS
    }),
    // Part 1 on P3: the warning on its sound pages; ALGORITHM falls back to ALG.
    ("algo_out_p3", |ui| {
        init_part(ui, PartId::ALL[0]);
        feed(ui, Input::chord(ButtonId::Mix, ButtonId::B1));
        feed(ui, Input::press(ButtonId::Minus));
        feed(ui, Input::turn(EncoderId::C, 2)); // OUT P3
        feed(ui, Input::press(ButtonId::B1)); // back to the sound pages
    }),
    ("mod_matrix", mod_matrix),
    ("mod_matrix_wide", |ui| {
        mod_matrix(ui);
        // FLT › FX's INPUT, and SOFT's TONE, LEVEL and MIX: eight columns.
        for _ in 0..2 {
            feed(ui, Input::press(ButtonId::Minus)); // → FLT
        }
        feed(ui, Input::turn(EncoderId::B, 1)); // FX SOFT
        feed(ui, Input::press(ButtonId::Edit));
        feed(ui, Input::press(ButtonId::Edit)); // FLT › FX
        for enc in [EncoderId::A, EncoderId::C, EncoderId::D, EncoderId::E] {
            feed(ui, Input::turn(enc, 1));
            prime(ui);
        }
        plus(ui, 2);
        to_matrix(ui);
        feed(ui, Input::turn(EncoderId::B, 5)); // col 5: scrolled one, `<` and `>`
        feed(ui, Input::turn(EncoderId::A, 3)); // LFO1 → VELO
        feed(ui, Input::turn(EncoderId::E, -127));
    }),
    // ALGO's twelve rows: OP5 → FREQ routed, the cursor on OP5's X cell
    // under INPUT's primed column, its hint (filter-types spec § 7).
    ("mod_matrix_algo_taps", |ui| {
        init_part(ui, PartId::ALL[0]);
        plus(ui, 2); // FLT
        feed(ui, Input::press(ButtonId::Edit));
        feed(ui, Input::press(ButtonId::Edit)); // FLT › FX
        feed(ui, Input::turn(EncoderId::A, 1)); // INPUT
        prime(ui);
        plus(ui, 2);
        to_matrix(ui);
        feed(ui, Input::turn(EncoderId::A, 11)); // OP5
        feed(ui, Input::turn(EncoderId::E, 40)); // OP5 → FREQ
        feed(ui, Input::turn(EncoderId::B, 4)); // INPUT's column: an X cell
    }),
    // MODAL's eleven rows and the four fixed columns.
    ("mod_matrix_modal", |ui| {
        load_init(ui, EngineType::Modal);
        to_matrix_on(ui, EngineType::Modal);
        feed(ui, Input::turn(EncoderId::E, 30)); // ENV 1 → FREQ
    }),
    ("algo_alg_morph_dimmed", |ui| {
        init_part(ui, PartId::ALL[0]);
        feed(ui, Input::turn(EncoderId::B, -8)); // ALG B = T1 = ALG A
        feed(ui, Input::turn(EncoderId::C, 1)); // MORPH focused, dimmed
    }),
    // ENV1 → MORPH primed while it was live; then ALG B = ALG A (private #188).
    ("mod_matrix_morph_inert", |ui| {
        init_part(ui, PartId::ALL[0]);
        feed(ui, Input::turn(EncoderId::C, 1));
        prime(ui);
        plus(ui, 4);
        to_matrix(ui);
        feed(ui, Input::turn(EncoderId::B, 4)); // past the fixed four to MORPH
        feed(ui, Input::turn(EncoderId::E, 60));
        for _ in 0..4 {
            feed(ui, Input::press(ButtonId::Minus));
        }
        feed(ui, Input::turn(EncoderId::B, -8));
        plus(ui, 4);
    }),
    ("sound_browser", |ui| {
        let mut s = Sound::init(EngineType::Algo);
        s.name = chimera_core::name::Name::new("WARM BASS").unwrap();
        ui.project_mut().pool_store(SlotId::ALL[0], &s).unwrap();
        let mut s = Sound::init(EngineType::Modal);
        s.name = chimera_core::name::Name::new("GLASS PLUCK").unwrap();
        ui.project_mut().pool_store(SlotId::ALL[1], &s).unwrap();
        feed(ui, Input::chord(ButtonId::Edit, ButtonId::B1));
        feed(ui, Input::turn(EncoderId::A, 1));
    }),
    // Part 1 edited past the pool's free bytes: MIX + EDIT is refused,
    // and the band says by how much (sound-pool plan Task 6).
    ("sound_browser_pool_full", |ui| {
        use chimera_core::project::test_support::dense;
        feed(ui, Input::chord(ButtonId::Edit, ButtonId::B1));
        dense(ui.project_mut().edit_part(PartId::ALL[0]).sound, 7);
        for s in SlotId::ALL {
            if ui.project().pool().get(s).is_some() {
                continue;
            }
            let mut x = Sound::init(EngineType::Algo);
            dense(&mut x, s.index() as u64);
            let p = ui.project_mut();
            if p.pool_store(s, &x).is_err()
                && p.pool_store(s, &Sound::init(EngineType::Algo)).is_err()
            {
                break;
            }
        }
        feed(ui, Input::chord(ButtonId::Mix, ButtonId::Edit));
    }),
    ("library_empty", |ui| {
        library_tab(ui, MemStore::new(1), |_| {})
    }),
    ("library_no_card", |ui| {
        let mut st = MemStore::new(1);
        st.eject();
        library_tab(ui, st, |_| {})
    }),
    // The newest row: a dirty build's stamp.
    ("library_sounds", |ui| library_tab(ui, lib_card(), |_| {})),
    // The second: this build.
    ("library_this_build", |ui| {
        library_tab(ui, lib_card(), |r| r.feed(Input::turn(EncoderId::A, 1)))
    }),
    // The third, cut short: greyed, its message, no stamp.
    ("library_cut_short", |ui| {
        library_tab(ui, lib_card(), |r| r.feed(Input::turn(EncoderId::A, 2)))
    }),
    // Page 1 of 60, the cursor on OLDER ›.
    ("library_older", |ui| {
        library_tab(ui, lib_many(60), |r| r.feed(Input::turn(EncoderId::A, 60)))
    }),
    // Page 2, the cursor on ‹ NEWER.
    ("library_newer", |ui| {
        library_tab(ui, lib_many(60), |r| {
            r.feed(Input::turn(EncoderId::A, 60));
            r.feed(Input::press(ButtonId::Edit));
            for _ in 0..3 {
                r.feed(Input::turn(EncoderId::A, 0));
            }
        })
    }),
    ("library_wont_fit", |ui| {
        pool_nearly_full(ui);
        library_tab(ui, lib_card(), |_| {})
    }),
    ("library_pool_full", |ui| {
        pool_nearly_full(ui);
        library_tab(ui, lib_card(), |r| r.feed(Input::press(ButtonId::Edit)))
    }),
    ("library_naming", |ui| {
        library_tab(ui, lib_card(), |r| {
            r.feed(Input::chord(ButtonId::Mix, ButtonId::Edit))
        })
    }),
    // FACTORY: three tabs in the title, the row's description on line 2
    // and the set's stamp on line 3.
    ("factory_described", |ui| {
        factory_tab(ui, factory_card(), |_| {})
    }),
    ("factory_empty", |ui| {
        factory_tab(ui, MemStore::new(1), |_| {})
    }),
    ("factory_no_card", |ui| {
        let mut st = MemStore::new(1);
        st.eject();
        factory_tab(ui, st, |_| {})
    }),
    // A TAPE factory file, lowest id first: listed like any.
    ("factory_tape_row", |ui| {
        let mut st = factory_card();
        factory_file(
            &mut st,
            9_000_001,
            "OLD TAPE",
            EngineType::Tape,
            "A TAPE SOUND FROM THE TAPE SET",
        );
        factory_tab(ui, st, |_| {})
    }),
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
    // TEXT SIZE LARGE (ADR 0154): each its NORMAL case's screen, the
    // cells, the focus label, the hint and the lists a size up where each
    // fits.
    ("large_engine_algo", |ui| {
        init_part(ui, PartId::ALL[0]);
        feed(ui, Input::turn(EncoderId::A, 2));
        large(ui);
    }),
    ("large_algo_level", |ui| {
        init_part(ui, PartId::ALL[0]);
        to_level_page(ui);
        feed(ui, Input::turn(EncoderId::B, 60));
        large(ui);
    }),
    ("large_bigviz_filter", |ui| {
        plus(ui, 3);
        feed(ui, Input::turn(EncoderId::C, 80));
        feed(ui, Input::turn(EncoderId::B, -60));
        large(ui);
    }),
    ("large_modal_amp", |ui| {
        load_init(ui, EngineType::Modal);
        plus(ui, 3);
        large(ui);
    }),
    // VA's NOISE page (ADR 0197): EDIT three times from VA; then LEVEL
    // up, its level bar in the band; then KIND on DIGITAL.
    ("va_noise", |ui| {
        load_init(ui, EngineType::Va);
        for _ in 0..3 {
            tap(ui, ButtonId::Edit);
        }
    }),
    ("va_noise_level", |ui| {
        load_init(ui, EngineType::Va);
        for _ in 0..3 {
            tap(ui, ButtonId::Edit);
        }
        feed(ui, Input::turn(EncoderId::B, 60));
    }),
    ("va_noise_digital", |ui| {
        load_init(ui, EngineType::Va);
        for _ in 0..3 {
            tap(ui, ButtonId::Edit);
        }
        feed(ui, Input::turn(EncoderId::A, 3));
    }),
    ("large_va_drive", |ui| {
        load_init(ui, EngineType::Va);
        plus(ui, 1);
        large(ui);
    }),
    ("large_mixer_sends", |ui| {
        feed(ui, Input::chord(ButtonId::Mix, ButtonId::B1));
        feed(ui, Input::turn(EncoderId::C, 40));
        large(ui);
    }),
    ("large_settings_top", |ui| {
        tap(ui, ButtonId::Menu);
        large(ui);
    }),
    ("large_settings_personal", |ui| {
        to_leaf(ui, &["PERSONALIZE"]);
        large(ui);
    }),
    ("large_sound_browser", |ui| {
        let mut s = Sound::init(EngineType::Algo);
        s.name = chimera_core::name::Name::new("WARM BASS").unwrap();
        ui.project_mut().pool_store(SlotId::ALL[0], &s).unwrap();
        let mut s = Sound::init(EngineType::Modal);
        s.name = chimera_core::name::Name::new("GLASS PLUCK").unwrap();
        ui.project_mut().pool_store(SlotId::ALL[1], &s).unwrap();
        feed(ui, Input::chord(ButtonId::Edit, ButtonId::B1));
        feed(ui, Input::turn(EncoderId::A, 1));
        large(ui);
    }),
    // Long user names: the selected one takes its row whole at LARGE,
    // the other is cut with an ellipsis, one face down the column.
    ("large_sound_browser_long", |ui| {
        long_names(ui);
        large(ui);
    }),
    ("large_library_sounds", |ui| {
        library_tab(ui, lib_card(), |_| {});
        large(ui);
    }),
    // The leaf itself, SIZE turned from NORMAL to LARGE.
    ("large_settings_text_size", |ui| {
        to_leaf(ui, &["PERSONALIZE", "TEXT SIZE"]);
        feed(ui, Input::turn(EncoderId::A, 1));
    }),
    // MIDI MAP (spec § 8.2): every kind of control, a dead target, the
    // bar on the relative encoder, spelled out with its range and echo.
    #[cfg(feature = "midi-map")]
    ("midi_map_mixed", midi_map_mixed),
    // MIDI MAP's row 0 (ADR 0226): the Part's controller map, NONE, B to
    // pick, EDIT to save.
    #[cfg(feature = "midi-map")]
    ("midi_map_pick", |ui| {
        midi_map_mixed(ui);
        feed(ui, Input::turn(EncoderId::A, -6));
    }),
    // MIDI MAP with controller map EC4 picked (ADR 0226, 0255): row 0
    // names it, its rows (one shadowed by the Sound's CC 74) above the
    // Sound's, the bar on its first row.
    #[cfg(feature = "midi-map")]
    ("midi_map_layer", midi_map_layer),
    #[cfg(feature = "midi-map")]
    ("midi_map_layer_row0", |ui| {
        midi_map_layer(ui);
        feed(ui, Input::turn(EncoderId::A, -1));
    }),
    // A flat controller map (ADR 0323) on an INIT VA Part: ENV and LFO
    // rows live, ALGO's rows dimmed, the bar on the first dimmed one.
    #[cfg(feature = "midi-map")]
    ("midi_map_flat", |ui| midi_map_flat(ui, 9)),
    // The same map at 40 rows, the bar on `+ NEW BINDING` past them and
    // the Sound's rows: it adds to the map.
    #[cfg(feature = "midi-map")]
    ("midi_map_flat_new", |ui| midi_map_flat(ui, 40)),
    // MIDI MAP's last row (ADR 0288): `+ NEW BINDING` under INIT's map,
    // the bar on it, EDIT to point at a cell.
    #[cfg(feature = "midi-map")]
    ("midi_map_new_row", |ui| {
        init_part(ui, PartId::ALL[0]);
        midi_map_new_row(ui);
    }),
    // Pointing from it (ADR 0288): PIT, FINE turned to point at it, NEW
    // BINDING in the value's place, EDIT BINDS  MENU CANCELS under it.
    #[cfg(feature = "midi-map")]
    ("midi_map_pointing", |ui| {
        init_part(ui, PartId::ALL[0]);
        to_pitch(ui, EngineType::Algo);
        midi_map_new_row(ui);
        feed(ui, Input::press(ButtonId::Edit));
        feed(ui, Input::turn(EncoderId::B, 1));
    }),
    // INIT Algo's PIT, FINE bound to a PICKUP CC that waits below it: the
    // focus band says which way to turn (spec § 8.3).
    #[cfg(feature = "midi-map")]
    ("pickup_hint", pickup_hint),
    // DRUM's pages (ADR 0265): KIT on pad 2, LEVEL touched: the twelve
    // pads, pad 2 framed, the header naming it.
    ("drum_kit", |ui| {
        load_init(ui, EngineType::Drum);
        feed(ui, Input::turn(EncoderId::A, 1));
        feed(ui, Input::turn(EncoderId::C, -10));
    }),
    // PAD touched: its machine's icon large, its hint, MIX + -/+ PAD.
    ("drum_kit_hint", |ui| {
        load_init(ui, EngineType::Drum);
        feed(ui, Input::turn(EncoderId::A, 1));
    }),
    // MACHINE touched on pad 11: TONE COWBELL beside its icon, large; the
    // cell BELL, its short name, as COWBELL runs into LEVEL.
    ("drum_kit_machine", |ui| {
        load_init(ui, EngineType::Drum);
        feed(ui, Input::turn(EncoderId::A, 10));
        feed(ui, Input::turn(EncoderId::B, 1));
        feed(ui, Input::turn(EncoderId::B, -1));
    }),
    // MACHINE turned to NONE on pad 1, touched (ADR 0318): the cell
    // NONE, the focus band its shaded box, LEVEL and PAN dimmed, pad 1's
    // icon in the band the box.
    ("drum_kit_none", |ui| {
        load_init(ui, EngineType::Drum);
        let to = chimera_core::dsp::drum::types::PadMachine::None.index();
        feed(ui, Input::turn(EncoderId::B, to as i8));
    }),
    // TONAL on pad 3, touched (ADR 0270): C1 up plays it, tuned at C4.
    ("drum_kit_tonal", |ui| {
        load_init(ui, EngineType::Drum);
        feed(ui, Input::turn(EncoderId::E, 3));
    }),
    // TONAL on pad 4, CLAP: its band notes CLAP has no PITCH.
    ("drum_kit_tonal_clap", |ui| {
        load_init(ui, EngineType::Drum);
        feed(ui, Input::turn(EncoderId::E, 4));
    }),
    // KEYS on pad 3, CHOKE A, CHOKE touched.
    ("drum_keys", |ui| {
        load_init(ui, EngineType::Drum);
        feed(ui, Input::turn(EncoderId::A, 2));
        tap(ui, ButtonId::Edit);
        feed(ui, Input::turn(EncoderId::B, 1));
        feed(ui, Input::turn(EncoderId::B, -1));
    }),
    // KEYS on pad 3, CHOKE turned A to OFF: a 9th voice group, held
    // dimmed with its reason (ADR 0280).
    ("drum_keys_ninth", |ui| {
        load_init(ui, EngineType::Drum);
        feed(ui, Input::turn(EncoderId::A, 2));
        tap(ui, ButtonId::Edit);
        feed(ui, Input::turn(EncoderId::B, -1));
    }),
    // MCH on pad 1, TONE KICK: its six knobs in its own words.
    ("drum_mch_kick", |ui| {
        load_init(ui, EngineType::Drum);
        plus(ui, 1);
    }),
    // MCH on PLAIN NOISE: DECAY and TONE, the rest empty.
    ("drum_mch_noise", |ui| {
        load_init(ui, EngineType::Drum);
        let to = chimera_core::dsp::drum::types::Machine::PlainNoise.index();
        feed(ui, Input::turn(EncoderId::B, to as i8));
        plus(ui, 1);
    }),
    // MORE on TONE KICK: MACHINE, START, HARMONICS.
    ("drum_more", |ui| {
        load_init(ui, EngineType::Drum);
        plus(ui, 1);
        tap(ui, ButtonId::Edit);
    }),
    // DRUM's FLT on pad 2, LADDER (ADR 0269): the pad's curve, Q up and
    // FREQ down, FREQ touched; FX TYPE and FX PLACE the Part's.
    ("drum_flt_ladder", |ui| {
        load_init(ui, EngineType::Drum);
        feed(ui, Input::turn(EncoderId::A, 1));
        plus(ui, 2);
        feed(ui, Input::turn(EncoderId::A, 3));
        feed(ui, Input::turn(EncoderId::C, 60));
        feed(ui, Input::turn(EncoderId::F, -80));
    }),
    // A SEM pad, FREQ down: MODE (the LP-notch-HP pot) mid-way and
    // touched, the curve a notch.
    ("drum_flt_sem", |ui| {
        load_init(ui, EngineType::Drum);
        feed(ui, Input::turn(EncoderId::A, 1));
        plus(ui, 2);
        feed(ui, Input::turn(EncoderId::A, 4));
        feed(ui, Input::turn(EncoderId::F, -80));
        feed(ui, Input::turn(EncoderId::D, 64));
    }),
    // KIND touched: the band's hint, MIX + -/+ PAD.
    ("drum_flt_hint", |ui| {
        load_init(ui, EngineType::Drum);
        feed(ui, Input::turn(EncoderId::A, 1));
        plus(ui, 2);
        feed(ui, Input::turn(EncoderId::A, 1));
        feed(ui, Input::turn(EncoderId::A, -1));
    }),
    // FX TYPE touched, the Part's on the pad's page: MIX + -/+ steps the
    // pad there too, said in its band.
    ("drum_flt_fx_hint", |ui| {
        load_init(ui, EngineType::Drum);
        feed(ui, Input::turn(EncoderId::A, 1));
        plus(ui, 2);
        feed(ui, Input::turn(EncoderId::B, 1));
        feed(ui, Input::turn(EncoderId::B, -1));
    }),
    // FLT › MOD on a SEM pad: OUTPUT the pad's, touched, the header the pad.
    ("drum_fmd_sem", |ui| {
        load_init(ui, EngineType::Drum);
        feed(ui, Input::turn(EncoderId::A, 1));
        plus(ui, 2);
        feed(ui, Input::turn(EncoderId::A, 4));
        tap(ui, ButtonId::Edit);
        feed(ui, Input::turn(EncoderId::F, 1));
    }),
    // AMP on pad 2: its AHD, DECAY touched down from INF.
    ("drum_amp", |ui| {
        load_init(ui, EngineType::Drum);
        feed(ui, Input::turn(EncoderId::A, 1));
        plus(ui, 3);
        feed(ui, Input::turn(EncoderId::C, -40));
    }),
    // AMP › GATE: LPG up, touched.
    ("drum_gate", |ui| {
        load_init(ui, EngineType::Drum);
        feed(ui, Input::turn(EncoderId::A, 1));
        plus(ui, 3);
        tap(ui, ButtonId::Edit);
        feed(ui, Input::turn(EncoderId::B, 40));
    }),
    // MOD › PENV: the pad's mod envelope, ATTACK touched.
    ("drum_penv", |ui| {
        load_init(ui, EngineType::Drum);
        feed(ui, Input::turn(EncoderId::A, 1));
        plus(ui, 4);
        tap(ui, ButtonId::Edit);
        feed(ui, Input::turn(EncoderId::A, 20));
    }),
    // MOD › PLFO: WAVE SQUARE, touched, in full.
    ("drum_plfo", |ui| {
        load_init(ui, EngineType::Drum);
        feed(ui, Input::turn(EncoderId::A, 1));
        plus(ui, 4);
        tap(ui, ButtonId::Edit);
        tap(ui, ButtonId::Edit);
        feed(ui, Input::turn(EncoderId::A, 3));
    }),
    // MOD › ROUTE: route 2, SOURCE touched.
    ("drum_route", |ui| {
        load_init(ui, EngineType::Drum);
        feed(ui, Input::turn(EncoderId::A, 1));
        plus(ui, 4);
        for _ in 0..3 {
            tap(ui, ButtonId::Edit);
        }
        feed(ui, Input::turn(EncoderId::A, 1));
        feed(ui, Input::turn(EncoderId::B, 2));
    }),
];
