// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_core::audio_out::{
    DacSample, Half, HalfPlan, Heartbeat, LSI_MAX_HZ, LSI_NOMINAL_HZ, WATCHDOG_TIMEOUT_MS,
    desynced, interleave, iwdg_reload_at_div4, kick_gap_us, plan_halves, rearm_due, to_dac,
    trail_verdict,
};
use chimera_core::hw::{BLOCK_SIZE, DAC_PAIRS};
use chimera_core::instrument::DacOut;
use chimera_core::part::DacPair;
use chimera_hal::SAMPLE_RATE;

#[test]
fn full_scale_is_the_24_bit_extremes_left_justified() {
    assert_eq!(to_dac(1.0).get(), 0x7FFF_FF00);
    assert_eq!(to_dac(-1.0).get(), -0x7FFF_FF00);
    assert_eq!(to_dac(0.0), DacSample::ZERO);
    assert_eq!(DacSample::ZERO.get(), 0);
}

#[test]
fn out_of_range_clamps_to_full_scale() {
    assert_eq!(to_dac(1.5), to_dac(1.0));
    assert_eq!(to_dac(-7.0), to_dac(-1.0));
}

#[test]
fn rounds_to_the_nearest_24_bit_step() {
    assert_eq!(to_dac(0.5).get(), 4_194_304 << 8);
    assert_eq!(to_dac(-0.5).get(), -(4_194_304 << 8));
    assert_eq!(to_dac(1.0 / 8_388_607.0).get(), 1 << 8);
}

#[test]
fn the_low_byte_is_always_zero() {
    for i in -1000..=1000 {
        let x = i as f32 / 997.0;
        assert_eq!(to_dac(x).get() & 0xFF, 0, "{x}");
    }
}

#[test]
fn non_finite_input_is_silent_or_clamped() {
    assert_eq!(to_dac(f32::NAN), DacSample::ZERO);
    assert_eq!(to_dac(f32::INFINITY), to_dac(1.0));
    assert_eq!(to_dac(f32::NEG_INFINITY), to_dac(-1.0));
}

/// ADR 0050: the desktop plays each word's level, so it hears the DAC's
/// clamp and 24-bit steps, not a softer curve of its own.
#[test]
fn a_words_level_is_what_the_dac_plays() {
    assert_eq!(to_dac(1.0).level(), 1.0);
    assert_eq!(to_dac(-1.0).level(), -1.0);
    assert_eq!(to_dac(3.0).level(), 1.0, "clamped");
    assert_eq!(to_dac(f32::NAN).level(), 0.0);
    for i in -1000..=1000 {
        let x = i as f32 / 997.0;
        let step = to_dac(x).level();
        assert!(
            (step - chimera_core::dsp::clampf(x, -1.0, 1.0)).abs() <= 0.5 / 8_388_607.0 + 1e-7,
            "{x}"
        );
    }
}

#[test]
fn interleave_converts_one_pair_in_slot_order() {
    let mut dac: DacOut = [[0.0; BLOCK_SIZE * 2]; DAC_PAIRS];
    for (p, pair) in dac.iter_mut().enumerate() {
        for (i, s) in pair.iter_mut().enumerate() {
            let sign = if i % 2 == 0 { 1.0 } else { -1.0 };
            *s = sign * (p as f32 + 1.0) * 0.1 + i as f32 * 1e-4;
        }
    }
    for pair in DacPair::ALL {
        let mut out = [DacSample::ZERO; BLOCK_SIZE * 2];
        interleave(&dac, pair, &mut out);
        for i in 0..BLOCK_SIZE * 2 {
            assert_eq!(out[i], to_dac(dac[pair.index()][i]), "{pair:?} word {i}");
        }
    }
}

#[test]
fn dac_pairs_in_order() {
    assert_eq!(DacPair::ALL, [DacPair::P1, DacPair::P2, DacPair::P3]);
    assert_eq!((Half::First.index(), Half::Second.index()), (0, 1));
}

#[test]
fn half_transfer_renders_the_first_half() {
    assert_eq!(
        plan_halves(true, false),
        HalfPlan {
            halves: [Some(Half::First), None],
            overrun: false
        }
    );
}

#[test]
fn transfer_complete_renders_the_second_half() {
    assert_eq!(
        plan_halves(false, true),
        HalfPlan {
            halves: [Some(Half::Second), None],
            overrun: false
        }
    );
}

#[test]
fn both_flags_render_both_halves_oldest_first_and_count_one_overrun() {
    assert_eq!(
        plan_halves(true, true),
        HalfPlan {
            halves: [Some(Half::First), Some(Half::Second)],
            overrun: true
        }
    );
}

#[test]
fn no_flag_renders_nothing() {
    assert_eq!(
        plan_halves(false, false),
        HalfPlan {
            halves: [None, None],
            overrun: false
        }
    );
}

#[test]
fn desync_tolerates_16_words_either_way_across_the_wrap() {
    assert!(!desynced(128, 128, 256, 16));
    assert!(!desynced(128, 144, 256, 16));
    assert!(!desynced(144, 128, 256, 16));
    assert!(!desynced(4, 244, 256, 16));
    assert!(desynced(128, 145, 256, 16));
    assert!(desynced(0, 128, 256, 16));
}

#[test]
fn heartbeat_is_alive_only_when_the_block_count_moves() {
    let mut h = Heartbeat::default();
    assert!(!h.advanced(0));
    assert!(h.advanced(1));
    assert!(!h.advanced(1));
    assert!(h.advanced(u32::MAX));
    assert!(h.advanced(0));
}

#[test]
fn watchdog_outlasts_the_healthy_kick_gap_at_the_fastest_lsi() {
    // 2 × 2 ms ticks + a 1.334 ms block.
    assert_eq!(kick_gap_us(500, 64, SAMPLE_RATE), 5_334);
    let shortest_us = WATCHDOG_TIMEOUT_MS as u64 * 1000 * LSI_NOMINAL_HZ as u64 / LSI_MAX_HZ as u64;
    assert!(
        shortest_us > kick_gap_us(500, 64, SAMPLE_RATE) as u64,
        "{shortest_us}"
    );
}

/// The count does not depend on the real LSI rate, which only stretches or
/// shrinks the time it takes.
#[test]
fn watchdog_timeout_fits_the_12_bit_reload_at_div4() {
    assert_eq!(iwdg_reload_at_div4(WATCHDOG_TIMEOUT_MS), 800);
    assert!(iwdg_reload_at_div4(WATCHDOG_TIMEOUT_MS) <= 0xFFF);
}

#[test]
fn kicks_are_live_once_audio_and_the_tick_both_move() {
    use chimera_core::audio_out::LiveCheck;
    let c = LiveCheck::start(10, 500);
    assert!(!c.live(10, 500));
    assert!(!c.live(40, 501), "the tick moved once");
    assert!(!c.live(11, 900), "audio moved once");
    assert!(c.live(12, 502));
    let wrap = LiveCheck::start(u32::MAX, u32::MAX - 1);
    assert!(wrap.live(1, 0), "counters wrap");
}

/// A UI loop that stops passing keeps its beat `UI_HANG` at most, across
/// the ms clock's wrap too; a beat starts it over.
#[test]
fn a_hung_ui_loop_stops_the_kicks_after_its_window() {
    use chimera_core::audio_out::{UI_HANG, UiBeat};
    use chimera_hal::Ms;
    const UI_HANG_MS: u32 = UI_HANG.get();
    for start in [0, 12_345, u32::MAX - UI_HANG_MS / 2] {
        let ui = UiBeat::new();
        let at = |ms: u32| Ms(start.wrapping_add(ms));
        ui.beat(at(0));
        assert!(ui.alive(at(0)));
        assert!(ui.alive(at(UI_HANG_MS - 1)));
        assert!(!ui.alive(at(UI_HANG_MS)), "hung from {start}");
        ui.beat(at(UI_HANG_MS - 1));
        assert!(ui.alive(at(2 * UI_HANG_MS - 2)));
    }
}

/// The UI's window outlasts every wait that beats only as it starts.
const _: () = {
    use chimera_core::audio_out::UI_HANG;
    const UI_HANG_MS: u32 = UI_HANG.get();
    assert!(
        chimera_image::regs::ERASE_TIMEOUT_MS < UI_HANG_MS,
        "an erase"
    );
    // A whole render and flush with nothing playing: an estimate, not read
    // on the unit (the flush alone is 25 ms, 153,600 B at 50 MHz).
    const LAP_MS: u32 = 100;
    // The least a full voice budget leaves the UI.
    const UI_PERCENT: u32 = 100 - chimera_core::hw::AUDIO_BUDGET_PERCENT;
    assert!(
        LAP_MS * 100 / UI_PERCENT < UI_HANG_MS,
        "a lap under a full voice budget"
    );
    assert!(chimera_core::console::ANSWER_MS < UI_HANG_MS, "an answer");
    assert!(
        chimera_core::console::STALL_MS < UI_HANG_MS,
        "a stalled answer"
    );
    #[cfg(feature = "card-put")]
    assert!(
        chimera_core::console::PUT_STALL_MS < UI_HANG_MS,
        "a put's byte"
    );
};

#[test]
fn rearm_waits_for_stream_0s_wrap() {
    assert!(rearm_due(true, true));
    assert!(!rearm_due(true, false));
    assert!(!rearm_due(false, true));
}

#[test]
fn trail_verdict_counts_each_cause_apart() {
    let v = trail_verdict(true, false, true, false, true);
    assert!(v.transfer_error && !v.drift && !v.fifo_error);
    let v = trail_verdict(false, true, false, false, true);
    assert!(v.fifo_error && !v.transfer_error);
    let v = trail_verdict(false, false, true, false, true);
    assert!(v.drift);
    // A stream waiting for its re-arm is frozen, not drifting.
    assert!(!trail_verdict(false, false, true, true, true).drift);
    // The start-up's FIFO errors are not counted.
    assert!(!trail_verdict(false, true, false, false, false).fifo_error);
    assert_eq!(
        trail_verdict(false, false, false, false, true),
        Default::default()
    );
}
