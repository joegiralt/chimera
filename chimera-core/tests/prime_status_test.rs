// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Mod-priming feedback (private issue #21): MIX+PLUS reports its outcome in the
//! focus band — `ADDED`, `ALREADY ROUTED`, `NOT MODULATABLE`, `MATRIX
//! FULL` — until the next encoder, button or page change, and the matrix
//! page's hint says where priming actually works.

mod screen;

use chimera_core::mod_path::RegistryError;
use chimera_core::project::PartId;
use chimera_core::ui::perf::PerfStats;
use chimera_core::ui::theme;
use chimera_core::ui::{PrimeStatus, UiState};
use chimera_hal::{ButtonId, EncoderId};
use screen::*;

/// Focus a slot, then MIX + Plus.
fn prime(ui: &mut UiState, enc: EncoderId) {
    feed(ui, Input::turn(enc, 1));
    feed(ui, Input::chord(ButtonId::Mix, ButtonId::Plus));
}

#[test]
fn mix_plus_on_a_fresh_modulatable_param_reports_added() {
    let mut ui = crate::screen::stack_ui(); // Part 1, LEVEL page: slot A is operator 1's LEVEL
    to_level_page(&mut ui);
    prime(&mut ui, EncoderId::A);
    assert_eq!(ui.prime_status(), Some(PrimeStatus::Added));
}

#[test]
fn mix_plus_on_an_already_routed_param_reports_already_routed() {
    let mut ui = crate::screen::stack_ui();
    to_level_page(&mut ui);
    prime(&mut ui, EncoderId::A);
    assert_eq!(ui.prime_status(), Some(PrimeStatus::Added));

    // Same slot, primed again: still focused (no other input in between).
    feed(&mut ui, Input::chord(ButtonId::Mix, ButtonId::Plus));
    assert_eq!(ui.prime_status(), Some(PrimeStatus::AlreadyRouted));
}

/// Mirrors `ui_routing_test::priming_a_non_modulatable_param_is_refused`
/// (LFO RATE, on the LFO sub-page under the matrix node), now also checking
/// the reported status.
#[test]
fn mix_plus_on_a_non_modulatable_param_reports_not_modulatable() {
    let mut ui = crate::screen::stack_ui();
    for _ in 0..5 {
        feed(&mut ui, Input::press(ButtonId::Plus)); // -> MOD node
    }
    for _ in 0..5 {
        feed(&mut ui, Input::press(ButtonId::Edit)); // E1, E2, E3, SPD, L1
    }
    assert_eq!(
        ui.page(),
        chimera_core::ui::page::PageKey::Part {
            def: chimera_core::ui::block_registry::LFO.id,
            op: chimera_core::addr::Op::A
        }
    );
    prime(&mut ui, EncoderId::A);
    assert_eq!(ui.prime_status(), Some(PrimeStatus::NotModulatable));
}

/// LFO DEPTH primes (private #876), and primed again reports it.
#[test]
fn mix_plus_on_lfo_depth_primes() {
    let mut ui = crate::screen::stack_ui();
    for _ in 0..5 {
        feed(&mut ui, Input::press(ButtonId::Plus)); // -> MOD node
    }
    for _ in 0..5 {
        feed(&mut ui, Input::press(ButtonId::Edit)); // E1, E2, E3, SPD, L1
    }
    prime(&mut ui, EncoderId::E);
    assert_eq!(ui.prime_status(), Some(PrimeStatus::Added));
    feed(&mut ui, Input::chord(ButtonId::Mix, ButtonId::Plus));
    assert_eq!(ui.prime_status(), Some(PrimeStatus::AlreadyRouted));
}

/// The UI's mapping from the registry's refusals to the shown status;
/// `priming_past_matrix_capacity_on_the_algo_chain_reports_full` below
/// reaches `Full` through real input.
#[test]
fn registry_full_maps_to_the_full_status() {
    assert_eq!(PrimeStatus::from(RegistryError::Full), PrimeStatus::Full);
    assert_eq!(
        PrimeStatus::from(RegistryError::NotModulatable),
        PrimeStatus::NotModulatable
    );
}

#[test]
fn an_encoder_turn_clears_the_status() {
    let mut ui = crate::screen::stack_ui();
    to_level_page(&mut ui);
    prime(&mut ui, EncoderId::A);
    assert_eq!(ui.prime_status(), Some(PrimeStatus::Added));

    feed(&mut ui, Input::turn(EncoderId::B, 1)); // touches a different slot
    assert_eq!(ui.prime_status(), None);
}

#[test]
fn a_page_change_clears_the_status() {
    let mut ui = crate::screen::stack_ui();
    to_level_page(&mut ui);
    prime(&mut ui, EncoderId::A);
    assert_eq!(ui.prime_status(), Some(PrimeStatus::Added));

    feed(&mut ui, Input::press(ButtonId::Plus)); // bare Plus: next node
    assert_eq!(ui.prime_status(), None);
}

#[test]
fn un_priming_also_clears_the_status() {
    let mut ui = crate::screen::stack_ui();
    to_level_page(&mut ui);
    prime(&mut ui, EncoderId::A);
    assert_eq!(ui.prime_status(), Some(PrimeStatus::Added));

    feed(&mut ui, Input::chord(ButtonId::Mix, ButtonId::Minus));
    assert_eq!(ui.prime_status(), None);
}

/// Direction A (ADR 0016): each of the matrix's hints fits its row (ADR
/// 0086; widths from `theme`, the budget every row is checked against).
#[test]
fn matrix_hint_fits_its_row() {
    use chimera_core::ui::{hint, mod_grid};
    for h in [mod_grid::DELETE, mod_grid::PRIME] {
        let w = hint::width(h);
        assert!(
            w <= theme::SCREEN_W - 2 * theme::MARGIN_X,
            "hint is {w}px wide"
        );
    }
}

/// Review Focus (private #21): the message is redrawn through the dirty-region
/// system, not painted over the old frame — a dirty render with a status
/// shown must equal a full render (the `all_pages_walk_test` pattern). The
/// first `render_dirty_with_scope` call on a fresh `UiState` always redraws
/// every region (its cache starts at sentinel values), which would make
/// this pass trivially even if `RegionData::Focus` never carried the status
/// at all; priming only *after* an initial settled render exercises the
/// actual region-diff path that `RegionData::Focus`'s new `status` field
/// has to feed.
#[test]
fn dirty_render_with_a_status_message_equals_full_render() {
    let mut ui = crate::screen::stack_ui();
    to_level_page(&mut ui);
    feed(&mut ui, Input::turn(EncoderId::A, 1)); // focus LEVEL, no prime yet
    settle(&mut ui);
    let scope = scope_fixture();
    let mut dirty = Fb::new();
    ui.render_dirty_with_scope(&mut dirty, &PerfStats::zero(), &scope); // seeds the region cache, no status

    feed(&mut ui, Input::chord(ButtonId::Mix, ButtonId::Plus)); // prime -> ADDED
    settle(&mut ui);
    assert_eq!(ui.prime_status(), Some(PrimeStatus::Added));

    let flushed = ui.render_dirty_with_scope(&mut dirty, &PerfStats::zero(), &scope);
    assert!(
        flushed.iter().any(|&(a, b)| a != b),
        "priming must dirty at least the focus band, not silently no-op: {flushed:?}"
    );
    let mut full = Fb::new();
    ui.render_with_scope(&mut full, &PerfStats::zero(), &scope);
    assert!(
        dirty.px == full.px,
        "dirty render with a status message must equal a full render"
    );
}

// ── BigViz pages (final review I1) ──────────────────────────────────────
//
// BigViz layouts have no focus band, so the status draws as one line at the
// top of the viz band, above `viz::PLOT_TOP` — where no curve and no
// touched-value readout ever reach (the readout is clamped to the plot).

use chimera_core::ui::viz;

fn full(ui: &UiState) -> Fb {
    let mut fb = Fb::new();
    ui.render_with_scope(&mut fb, &PerfStats::zero(), &scope_fixture());
    fb
}

/// Pixels that differ between `a` and `b` in rows `top..bottom`.
fn diff_rows(a: &Fb, b: &Fb, top: i32, bottom: i32) -> usize {
    let w = theme::SCREEN_W as usize;
    (top as usize * w..bottom as usize * w)
        .filter(|&i| a.px[i] != b.px[i])
        .count()
}

/// ALG → OSC → FLT, CUTOFF focused.
fn filter_page() -> UiState {
    let mut ui = crate::screen::stack_ui();
    feed(&mut ui, Input::press(ButtonId::Plus));
    feed(&mut ui, Input::press(ButtonId::Plus));
    feed(&mut ui, Input::turn(EncoderId::E, 1));
    settle(&mut ui);
    ui
}

/// E1 (BigViz), slot C focused.
fn envelope_page() -> UiState {
    let mut ui = crate::screen::stack_ui();
    to_mod_sub(&mut ui, 1, &chimera_core::ui::block_registry::ENVELOPE);
    feed(&mut ui, Input::turn(EncoderId::C, 1));
    settle(&mut ui);
    ui
}

/// The status shows on a BigViz page, confined to the strip between the
/// header and the plot: the viz (and its readout) below is untouched.
fn assert_status_line_shows(mut ui: UiState, name: &str) {
    let before = full(&ui);
    feed(&mut ui, Input::chord(ButtonId::Mix, ButtonId::Plus));
    settle(&mut ui);
    let status = ui.prime_status();
    assert!(status.is_some(), "{name}: MIX+PLUS set no status");
    let after = full(&ui);
    after.dump(name);

    let strip = diff_rows(&before, &after, theme::HEADER_BOTTOM, viz::PLOT_TOP);
    assert!(
        strip > 40,
        "{name}: {status:?} not drawn ({strip} px changed)"
    );
    assert_eq!(
        diff_rows(&before, &after, 0, theme::HEADER_BOTTOM),
        0,
        "{name}: status leaked into the header"
    );
    assert_eq!(
        diff_rows(&before, &after, viz::PLOT_TOP, theme::BIGVIZ_BOTTOM),
        0,
        "{name}: status overlaps the plot / readout"
    );
}

#[test]
fn the_status_shows_on_the_filter_page() {
    assert_status_line_shows(filter_page(), "prime_status_filter");
}

#[test]
fn the_status_shows_on_the_envelope_page() {
    assert_status_line_shows(envelope_page(), "prime_status_envelope");
}

/// Dirty render == full render when the status appears on a BigViz page
/// (region cache seeded first, so this can't pass on sentinels), and again
/// when the next input clears it — and the clear really restores the strip.
#[test]
fn bigviz_status_appears_and_clears_through_the_dirty_regions() {
    let mut ui = filter_page();
    let scope = scope_fixture();
    let mut dirty = Fb::new();
    ui.render_dirty_with_scope(&mut dirty, &PerfStats::zero(), &scope);
    let before = full(&ui);

    feed(&mut ui, Input::chord(ButtonId::Mix, ButtonId::Plus));
    settle(&mut ui);
    assert!(ui.prime_status().is_some());
    ui.render_dirty_with_scope(&mut dirty, &PerfStats::zero(), &scope);
    assert!(dirty.px == full(&ui).px, "appear: dirty != full");
    assert!(diff_rows(&before, &dirty, theme::HEADER_BOTTOM, viz::PLOT_TOP) > 0);

    feed(&mut ui, Input::press(ButtonId::Mix)); // any input retires it
    settle(&mut ui);
    assert_eq!(ui.prime_status(), None);
    ui.render_dirty_with_scope(&mut dirty, &PerfStats::zero(), &scope);
    let cleared = full(&ui);
    assert!(dirty.px == cleared.px, "clear: dirty != full");
    assert_eq!(
        diff_rows(&before, &dirty, theme::HEADER_BOTTOM, viz::PLOT_TOP),
        0,
        "clear left the status on screen"
    );
}

/// Final review M8: on a Focus-band page, the status clearing on the next
/// input redraws the focus band — dirty == full, and the value is back.
#[test]
fn focus_band_status_clearing_redraws_through_the_dirty_regions() {
    let mut ui = crate::screen::stack_ui();
    to_level_page(&mut ui);
    feed(&mut ui, Input::turn(EncoderId::A, 1));
    settle(&mut ui);
    let before = full(&ui);
    feed(&mut ui, Input::chord(ButtonId::Mix, ButtonId::Plus));
    settle(&mut ui);
    let scope = scope_fixture();
    let mut dirty = Fb::new();
    ui.render_dirty_with_scope(&mut dirty, &PerfStats::zero(), &scope); // status shown

    feed(&mut ui, Input::press(ButtonId::Mix)); // retires it, changes no value
    settle(&mut ui);
    assert_eq!(ui.prime_status(), None);
    let flushed = ui.render_dirty_with_scope(&mut dirty, &PerfStats::zero(), &scope);
    assert!(
        flushed.iter().any(|&(a, b)| a != b),
        "clearing redrew nothing"
    );
    let cleared = full(&ui);
    assert!(dirty.px == cleared.px, "clear: dirty != full");
    assert_eq!(
        diff_rows(&before, &cleared, theme::HEADER_BOTTOM, theme::FOCUS_BOTTOM),
        0,
        "the focus band did not return to the value readout"
    );
}

// ── Matrix capacity (final review I2) ───────────────────────────────────

const ALL_SLOTS: [EncoderId; 6] = [
    EncoderId::A,
    EncoderId::B,
    EncoderId::C,
    EncoderId::D,
    EncoderId::E,
    EncoderId::F,
];

/// MIX+PLUS each of `slots` on the current page; collects each status set.
fn prime_every_slot(ui: &mut UiState, slots: &[EncoderId], out: &mut Vec<PrimeStatus>) {
    for &enc in slots {
        feed(ui, Input::turn(enc, 1));
        feed(ui, Input::chord(ButtonId::Mix, ButtonId::Plus));
        out.extend(ui.prime_status());
    }
}

/// The Algo chain reaches 13 registry addresses (MORPH, VOL, six LEVELs,
/// on FLT › FX under SOFT the filter's LEVEL (INPUT), TONE, LEVEL and
/// MIX, and AMP's LPG); CUTOFF, RESO and FX (SOFT's DRIVE) are permanent columns, so
/// priming them reports ALREADY ROUTED. Then each ENV's ATTACK, DECAY and
/// SUSTAIN: through real input, exactly `MAX_MOD_DESTS` report ADDED, then
/// MATRIX FULL, and the matrix holds every added one.
#[test]
fn priming_past_matrix_capacity_on_the_algo_chain_reports_full() {
    use chimera_core::modulation::MAX_MOD_DESTS;
    use chimera_core::ui::block_registry::{ENV_2, ENV_3, ENVELOPE};
    let mut ui = crate::screen::stack_ui();
    let mut seen = Vec::new();

    prime_every_slot(&mut ui, &ALL_SLOTS[2..5], &mut seen); // ALGO: MORPH, TRNSP (refused), VOL
    to_level_page(&mut ui);
    prime_every_slot(&mut ui, &ALL_SLOTS, &mut seen); // six LEVELs
    // Filter: CUTOFF, RESO fixed (KIND, MODE, FX, PLACE refused); C's
    // turn picks FX SOFT.
    feed(&mut ui, Input::press(ButtonId::Plus));
    prime_every_slot(&mut ui, &ALL_SLOTS, &mut seen);
    feed(&mut ui, Input::press(ButtonId::Edit)); // FLT › MOD: routes and jacks
    prime_every_slot(&mut ui, &ALL_SLOTS, &mut seen);
    feed(&mut ui, Input::press(ButtonId::Edit)); // FLT › FX: INPUT, the pots, MIX
    prime_every_slot(&mut ui, &ALL_SLOTS, &mut seen);
    feed(&mut ui, Input::press(ButtonId::Plus)); // AMP: VEL (the VCA), LPG
    prime_every_slot(&mut ui, &ALL_SLOTS[..2], &mut seen);
    let chain = seen.iter().filter(|&&s| s == PrimeStatus::Added).count();
    assert!(chain < MAX_MOD_DESTS, "{seen:?}");
    for (n, def) in [(1, &ENVELOPE), (2, &ENV_2), (3, &ENV_3)] {
        // Via Part 2, then MINUS back: Part 1's home (B*n* keeps the page, private #957).
        feed(&mut ui, Input::press(ButtonId::B2));
        feed(&mut ui, Input::press(ButtonId::B1));
        for _ in 0..8 {
            feed(&mut ui, Input::press(ButtonId::Minus));
        }
        to_mod_sub(&mut ui, n, def);
        // ATTACK, DECAY, SUSTAIN
        prime_every_slot(&mut ui, &ALL_SLOTS[..3], &mut seen);
    }

    let added = seen.iter().filter(|&&s| s == PrimeStatus::Added).count();
    assert_eq!(added, MAX_MOD_DESTS, "{seen:?}");
    let first_full = seen.iter().position(|&s| s == PrimeStatus::Full);
    let added_before = first_full.map(|i| {
        seen[..i]
            .iter()
            .filter(|&&s| s == PrimeStatus::Added)
            .count()
    });
    assert_eq!(
        added_before,
        Some(MAX_MOD_DESTS),
        "the 17th distinct address must report MATRIX FULL: {seen:?}"
    );
    assert_eq!(ui.matrix_state.num_dests, MAX_MOD_DESTS);
    assert_eq!(
        ui.project().part(PartId::ALL[0]).sound.dest_registry.len(),
        MAX_MOD_DESTS
    );
}

/// The hidden LEVEL and TIME are primed from the cells that own them: A,
/// D, R and H prime TIME; S primes LEVEL (Decisions table).
#[test]
fn stage_cells_prime_time_and_sustain_primes_level() {
    use chimera_core::addr::{BlockRef, ParamAddr};
    use chimera_core::dsp::modulator::EnvSlot;
    use chimera_core::params::EnvParams;
    let mut ui = crate::screen::stack_ui();
    to_mod_sub(&mut ui, 1, &chimera_core::ui::block_registry::ENVELOPE);
    prime(&mut ui, EncoderId::A); // ATTACK
    assert_eq!(ui.prime_status(), Some(PrimeStatus::Added));
    prime(&mut ui, EncoderId::C); // SUSTAIN
    assert_eq!(ui.prime_status(), Some(PrimeStatus::Added));
    let reg = &ui.project().part(PartId::ALL[0]).sound.dest_registry;
    let primed: Vec<ParamAddr> = (0..reg.len()).map(|i| reg.get(i).unwrap().addr).collect();
    let has = |id| {
        primed
            .iter()
            .any(|a| a.block == BlockRef::Env(EnvSlot::Env1) && a.param == id)
    };
    assert!(has(EnvParams::TIME) && has(EnvParams::LEVEL), "{primed:?}");
}
