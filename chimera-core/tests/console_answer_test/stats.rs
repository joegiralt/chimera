// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn stats_reads_audio_load_and_the_loop() {
    let mut u = Fake::new();
    let mut a = audio();
    (
        a.load_avg,
        a.load_peak,
        a.overruns,
        a.desyncs,
        a.sources,
        a.stack_used,
    ) = (23, 41, 0, 2, 2, 12_288);
    (a.dma_errors, a.fifo_errors, a.load_sheds) = (3, 4, 6);
    a.drops[..2].copy_from_slice(&[5, 7]);
    a.read_peak = 12;
    a.record_voices(5, 60, Peaks::Kept);
    a.record_voices(3, 47, Peaks::Kept);
    u.stats = Some(Stats {
        audio: a,
        loop_avg_us: 812,
        loop_peak_us: 4210,
        streams: None,
        usb: None,
        panel: None,
    });
    assert_eq!(
        ask(&mut u, "stats\n"),
        "load_pct 23\npeak_pct 12\npeak_boot_pct 41\noverruns 0\nload_sheds 6\ndrops 5 7\ndesyncs 2\ndma_errors 3\nfifo_errors 4\nstack_bytes 12288\nvoices 3 5 of 12\ncost_pct 47\nloop_avg_us 812\nloop_peak_us 4210\nOK\n"
    );
    for (sources, want) in [
        (1, "\ndrops 5\n"),
        (0, "\ndrops -\n"),
        (200, "\ndrops 5 7 0\n"),
    ] {
        a.sources = sources;
        u.stats = Some(Stats {
            audio: a,
            loop_avg_us: 0,
            loop_peak_us: 0,
            streams: None,
            usb: None,
            panel: None,
        });
        assert!(ask(&mut u, "stats\n").contains(want), "{sources} sources");
    }
}

/// A build that streams adds the streams' and the card IRQ's lines after
/// the loop's (slice 1 § 8, § 9, § 12).
#[test]
fn stats_prints_the_streams_lines() {
    let mut u = Fake::new();
    u.stats = Some(Stats {
        audio: audio(),
        loop_avg_us: 1,
        loop_peak_us: 2,
        streams: Some(StreamTally {
            underruns: 3,
            cold: 17,
            unplanned: 1,
            card_faults: 7,
            frame_errors: 0,
            unreadable: 2,
            held_at_cap: 4,
            late_refused: 5,
            quiet_ms_max: Millis::new(38),
            quiets: 6,
            irq_us_max: Micros::new(312),
            irq_own_us_max: Micros::new(140),
            irq_share: PerMille::of(4, 1_000),
        }),
        usb: None,
        panel: None,
    });
    let got = ask(&mut u, "stats\n");
    assert!(
        got.ends_with(
            "loop_avg_us 1\nloop_peak_us 2\n\
             stream_underruns 3\nstream_cold 17\nstream_unplanned 1\nstream_frame_errors 0\n\
             stream_unreadable 2\nstream_held_at_cap 4\nstream_late_refused 5\n\
             card_faults 7\ncard_quiet_ms_max 38\ncard_quiets 6\n\
             card_irq_us_max 312\ncard_irq_own_us_max 140\ncard_irq_pct 0.4\nOK\n"
        ),
        "{got}"
    );
}

/// A build with the USB interrupt ends on its lines.
#[test]
fn stats_prints_the_usb_lines() {
    let mut u = Fake::new();
    u.stats = Some(Stats {
        audio: audio(),
        loop_avg_us: 1,
        loop_peak_us: 2,
        streams: None,
        usb: Some(UsbTally {
            irq_share: PerMille::of(12, 1_000),
            irq_us_max: Micros::new(41),
            storms: StormKinds {
                entries: 1,
                tick: 2,
                ui: 4,
            },
            rx_parks: 9,
            midi_in_drops: 5,
            midi_out_drops: 6,
        }),
        panel: None,
    });
    let got = ask(&mut u, "stats\n");
    assert!(
        got.ends_with(
            "loop_peak_us 2\nusb_irq_pct 1.2\nusb_irq_us_max 41\nusb_storms 7 1 2 4\nusb_rx_parks 9\nusb_midi_drops 5 6\nOK\n"
        ),
        "{got}"
    );
}

/// The card IRQ's share, in tenths of a percent: rounded to nearest,
/// capped at the whole, nothing of nothing.
#[test]
fn irq_share_rounds_in_tenths() {
    let pct = |p: PerMille| p.to_string();
    assert_eq!(pct(PerMille::of(4, 1_000)), "0.4");
    assert_eq!(pct(PerMille::of(1_049, 100_000)), "1.0");
    assert_eq!(pct(PerMille::of(1_051, 100_000)), "1.1");
    assert_eq!(pct(PerMille::of(0, 0)), "0.0");
    assert_eq!(pct(PerMille::of(9, 1)), "100.0");
    assert_eq!(pct(PerMille::of(u64::MAX, u64::MAX)), "100.0");
}

#[test]
fn only_stats_reads_the_stats() {
    let mut u = Fake::new();
    for l in ["help\n", "status\n", "bench\n", "shot\n", "dfu\n", "nope\n"] {
        ask(&mut u, l);
    }
    assert_eq!(u.stats_reads, 0);
    ask(&mut u, "stats\n");
    assert_eq!(u.stats_reads, 1);
}

/// The card IRQ's u32 cycles wrap every 8.9 s of its time at 480 MHz:
/// folded every UI pass into 64 bits, a 10-minute gap at 2 % reads 2 %
/// (private #596 review), not the wrapped remainder.
#[test]
fn irq_cycles_fold_past_the_wrap() {
    use chimera_core::stream::stats::{IrqCycles, IrqTotal};
    let (hz, pass_ms, share) = (480_000_000u64, 33u64, 0.02);
    let per_pass = (hz as f64 * share * pass_ms as f64 / 1e3) as u64;
    let passes = 10 * 60 * 1_000 / pass_ms;
    let (mut raw, mut f) = (0u32, IrqCycles::new(0));
    let unmasked = IrqTotal::new();
    let start = f.fold(raw);
    for _ in 0..passes {
        raw = raw.wrapping_add(per_pass as u32);
        assert_eq!(unmasked.fold(raw), f.fold(raw));
    }
    let own = f.total() - start;
    assert_eq!(own, per_pass * passes);
    assert!(own > u64::from(u32::MAX), "the raw counter wrapped");
    let wall = passes * pass_ms * hz / 1_000;
    assert_eq!(PerMille::of(own, wall).to_string(), "2.0");
}

/// The display link's counters after the loop's lines (ADR 0326).
#[test]
fn stats_prints_the_panel_lines() {
    let mut u = Fake::new();
    u.stats = Some(Stats {
        audio: audio(),
        loop_avg_us: 1,
        loop_peak_us: 2,
        streams: None,
        usb: None,
        panel: Some(|t: &mut dyn core::fmt::Write| {
            t.write_str(
                "panel_armed 1
panel_reinits 3
spi_errors 7
",
            )
        }),
    });
    assert!(
        ask(&mut u, "stats\n")
            .ends_with("loop_peak_us 2\npanel_armed 1\npanel_reinits 3\nspi_errors 7\nOK\n")
    );
}
