// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

pub const CASES: &[ScreenCase] = &[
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
];
