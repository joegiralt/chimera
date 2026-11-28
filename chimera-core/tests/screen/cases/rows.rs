// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

pub const CASES: &[ScreenCase] = &[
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
];
