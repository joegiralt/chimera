// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! FILTER's, L1/L2's and FADE's pictures (`ui::prism::picture::{filter,
//! lfo, fade}`) against the glyph design's `G['FILTER']`, `lfoPage` and
//! `G['FADE']`.

use chimera_core::addr::Tone;
use chimera_core::dsp::prism::lfo::LfoShape;
use chimera_core::dsp::prism::params::{ModParams, ToneLfo, ToneParams};
use chimera_core::dsp::prism::svf::FilterMode;
use chimera_core::ui::prism::ToneSel;
use chimera_core::ui::prism::colour::ink;
use chimera_core::ui::prism::picture::common::HzAxis;
use chimera_core::ui::prism::picture::{
    LfoPick, PictureCtx, Plot, PrismPicture, RefNote, ToneLook, fade, filter, lfo, plot,
};
use chimera_core::ui::tape_strip::Paint;
use chimera_core::ui::theme;
use embedded_graphics::pixelcolor::{Rgb565, RgbColor};

/// A 240 × 320 screen and the words drawn on it.
struct Screen {
    pixels: Vec<Rgb565>,
    words: Vec<(String, i32, i32, Rgb565)>,
    outside: usize,
}

impl Screen {
    fn new() -> Screen {
        Screen {
            pixels: vec![theme::BG; 240 * 320],
            words: Vec::new(),
            outside: 0,
        }
    }

    fn at(&self, x: i32, y: i32) -> Rgb565 {
        self.pixels[usize::try_from(y * 240 + x).expect("on screen")]
    }

    fn lit(&self, x: i32, y: i32) -> bool {
        self.at(x, y) != theme::BG
    }

    /// The column's lit rows.
    fn lit_rows(&self, x: i32, band: Plot) -> Vec<i32> {
        (band.top..band.bottom())
            .filter(|&y| self.lit(x, y))
            .collect()
    }

    fn said(&self, text: &str) -> bool {
        self.words.iter().any(|(words, ..)| words == text)
    }
}

impl Paint for Screen {
    fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: Rgb565) {
        for row in y..y + h {
            for col in x..x + w {
                if (0..240).contains(&col) && (0..320).contains(&row) {
                    self.pixels[usize::try_from(row * 240 + col).expect("on screen")] = color;
                } else {
                    self.outside += 1;
                }
            }
        }
    }

    fn line(&mut self, _: i32, _: i32, _: i32, _: i32, _: Rgb565) {}

    fn label(&mut self, text: &str, x: i32, y: i32, color: Rgb565) {
        self.words.push((text.to_owned(), x, y, color));
    }
}

fn off() -> ToneLook {
    ToneLook {
        on: false,
        tone: ToneParams::DEFAULT,
        mods: ModParams::DEFAULT,
    }
}

fn on(tone: ToneParams) -> ToneLook {
    ToneLook {
        on: true,
        tone: ToneParams { on: true, ..tone },
        mods: ModParams::DEFAULT,
    }
}

fn ctx(tones: [ToneLook; 4], sel: ToneSel, focus: usize, picture: PrismPicture) -> PictureCtx {
    PictureCtx {
        tones,
        sel,
        focus,
        reference: RefNote::C4,
        picture,
    }
}

fn lp(cutoff: f32, reso: u8) -> ToneParams {
    ToneParams {
        filter: FilterMode::Lp,
        cutoff,
        reso,
        ..ToneParams::DEFAULT
    }
}

fn draw_filter(ctx: &PictureCtx) -> (Screen, Plot) {
    let band = plot(false);
    let mut screen = Screen::new();
    filter::draw(&mut screen, band, ctx, &[0.0; 6]);
    (screen, band)
}

/// The first lit row in tone `tone`'s full ink, in column `x`.
fn ink_row(screen: &Screen, band: Plot, x: i32, tone: Tone) -> Option<i32> {
    let color = ink(tone);
    (band.top..band.bottom()).find(|&y| {
        let got = screen.at(x, y);
        got.r() >= color.r() && got.g() >= color.g() && got.b() >= color.b()
    })
}

fn column_of(band: Plot, hz: f32) -> i32 {
    let axis = HzAxis {
        low: band.left,
        high: band.right() - 1,
    };
    axis.at(hz).round() as i32
}

#[test]
fn filter_off_is_flat_at_0_db() {
    let tones = [on(ToneParams::DEFAULT), off(), off(), off()];
    let (screen, band) = draw_filter(&ctx(tones, ToneSel::One(Tone::A), 1, PrismPicture::Filter));
    // +18 … −36 dB from 10 rows below the band's top to its last row.
    let zero = band.top + 10 + ((band.bottom() - 2 - band.top - 10) as f32 / 3.0).round() as i32;
    let rows: Vec<_> = [30, 100, 200]
        .into_iter()
        .map(|x| ink_row(&screen, band, x, Tone::A))
        .collect();
    assert!(
        rows.iter()
            .all(|row| row.is_some_and(|row| (row - zero).abs() <= 1)),
        "OFF is a flat line on 0 dB (row {zero}): {rows:?}"
    );
}

#[test]
fn lp_falls_above_its_cutoff() {
    let tones = [on(lp(1_000.0, 0)), off(), off(), off()];
    let (screen, band) = draw_filter(&ctx(tones, ToneSel::One(Tone::A), 1, PrismPicture::Filter));
    let below = ink_row(&screen, band, column_of(band, 250.0), Tone::A).expect("a curve at 250 Hz");
    let above =
        ink_row(&screen, band, column_of(band, 4_000.0), Tone::A).expect("a curve at 4 kHz");
    assert!(
        above > below + 10,
        "4 kHz ({above}) sits well under 250 Hz ({below})"
    );
}

#[test]
fn hp_rises_and_bp_peaks() {
    let hp = ToneParams {
        filter: FilterMode::Hp,
        ..lp(1_000.0, 0)
    };
    let tones = [on(hp), off(), off(), off()];
    let (screen, band) = draw_filter(&ctx(tones, ToneSel::One(Tone::A), 2, PrismPicture::Filter));
    let low = ink_row(&screen, band, column_of(band, 250.0), Tone::A).expect("HP at 250 Hz");
    let high = ink_row(&screen, band, column_of(band, 4_000.0), Tone::A).expect("HP at 4 kHz");
    assert!(low > high + 10, "HP: 250 Hz ({low}) under 4 kHz ({high})");
    let bp = ToneParams {
        filter: FilterMode::Bp,
        ..lp(1_000.0, 60)
    };
    let tones = [on(bp), off(), off(), off()];
    let (screen, band) = draw_filter(&ctx(tones, ToneSel::One(Tone::A), 2, PrismPicture::Filter));
    let row = |hz| ink_row(&screen, band, column_of(band, hz), Tone::A).expect("BP");
    assert!(
        row(1_000.0) < row(150.0) && row(1_000.0) < row(7_000.0),
        "BP peaks at its cutoff"
    );
}

#[test]
fn the_picked_tone_is_filled_and_all_is_outlines() {
    let tones = [on(lp(1_000.0, 0)), on(lp(4_000.0, 0)), off(), off()];
    let (screen, band) = draw_filter(&ctx(tones, ToneSel::One(Tone::A), 1, PrismPicture::Filter));
    let x = column_of(band, 100.0);
    let curve = ink_row(&screen, band, x, Tone::A).expect("A's curve");
    assert!(screen.lit(x, curve + 15), "under the picked curve is lit");
    let (screen, band) = draw_filter(&ctx(tones, ToneSel::All, 1, PrismPicture::Filter));
    let x = column_of(band, 6_000.0);
    let rows = screen.lit_rows(x, band);
    assert!(
        rows.len() <= 6,
        "on ALL only outlines (and the base's ticks) light a column: {rows:?}"
    );
}

#[test]
fn a_peak_over_18_db_prints_its_level() {
    let tones = [on(lp(1_000.0, 100)), off(), off(), off()];
    let (screen, _) = draw_filter(&ctx(tones, ToneSel::One(Tone::A), 2, PrismPicture::Filter));
    let peak = screen
        .words
        .iter()
        .find(|(words, ..)| words.ends_with(" dB"))
        .expect("the peak's level");
    assert!(peak.0.starts_with('+'), "a boost: {}", peak.0);
    let level: i32 = peak
        .0
        .trim_start_matches('+')
        .trim_end_matches(" dB")
        .parse()
        .expect("dB");
    // RESO 100: damping 0.04, a 28 dB peak.
    assert!((26..=30).contains(&level), "the real level: {level}");
}

#[test]
fn the_cutoff_marker_sits_at_the_held_cutoff() {
    let tones = [on(lp(1_000.0, 0)), off(), off(), off()];
    let (screen, band) = draw_filter(&ctx(tones, ToneSel::One(Tone::A), 0, PrismPicture::Filter));
    let x = column_of(band, 1_000.0);
    let dashes = (band.top + 10..band.bottom())
        .filter(|&y| screen.at(x, y) == theme::INK)
        .count();
    assert!(
        dashes >= 6,
        "the disc and its dashes in INK at 1 kHz: {dashes}"
    );
}

#[test]
fn the_mod_marks_light_with_their_cell() {
    let mut tone = on(lp(1_000.0, 0));
    tone.tone.filter_env = 40;
    let tones = [tone, off(), off(), off()];
    let (screen, band) = draw_filter(&ctx(tones, ToneSel::One(Tone::A), 5, PrismPicture::Filter));
    let held = column_of(band, 1_000.0);
    let peak = column_of(band, 4_000.0);
    let row = band.top + 1;
    assert_eq!(
        screen.at((held + peak) / 2, row),
        ink(Tone::A),
        "F.ENV's mark lit"
    );
    assert_eq!(screen.at(peak, row - 1), theme::INK, "its end tick");
    let (screen, _) = draw_filter(&ctx(tones, ToneSel::One(Tone::A), 0, PrismPicture::Filter));
    assert_eq!(
        screen.at((held + peak) / 2, row),
        theme::FAINT,
        "unlit off its cell"
    );
}

#[test]
fn pictures_stay_inside_the_band_at_the_extremes() {
    let mut low = on(ToneParams {
        filter: FilterMode::Hp,
        cutoff: 20.0,
        reso: 100,
        filter_vel: -120,
        filter_env: -120,
        filter_key: -100,
        ..ToneParams::DEFAULT
    });
    let mut high = on(ToneParams {
        filter: FilterMode::Bp,
        cutoff: 20_000.0,
        reso: 100,
        filter_vel: 120,
        filter_env: 120,
        filter_key: 100,
        ..ToneParams::DEFAULT
    });
    let fast = ToneLfo {
        shape: LfoShape::Random,
        rate: 127,
        delay: 127,
        fade: 127,
        key_trigger: false,
        pitch: -100,
        filter: 120,
        amp: -100,
    };
    let slow = ToneLfo {
        shape: LfoShape::Sqr,
        rate: 0,
        delay: 0,
        fade: 0,
        key_trigger: true,
        pitch: 100,
        filter: -120,
        amp: 100,
    };
    low.mods.lfos = [fast, slow];
    high.mods.lfos = [slow, fast];
    let tones = [low, high, on(lp(300.0, 50)), off()];
    for sel in [
        ToneSel::One(Tone::A),
        ToneSel::One(Tone::B),
        ToneSel::One(Tone::D),
        ToneSel::All,
    ] {
        for focus in 0..6 {
            let band = plot(false);
            let mut screen = Screen::new();
            let ctx = ctx(tones, sel, focus, PrismPicture::Filter);
            filter::draw(&mut screen, band, &ctx, &[0.0; 6]);
            lfo::draw(&mut screen, band, &ctx, &[0.0; 6], LfoPick::L1);
            lfo::draw(&mut screen, band, &ctx, &[0.0; 6], LfoPick::L2);
            fade::draw(&mut screen, band, &ctx, &[0.0; 6]);
            assert_eq!(
                screen.outside, 0,
                "{sel:?} focus {focus}: nothing off screen"
            );
            for y in 0..320 {
                for x in 0..240 {
                    let inside = (band.left..band.right()).contains(&x)
                        && (band.top..band.bottom()).contains(&y);
                    assert!(
                        inside || !screen.lit(x, y),
                        "{sel:?} focus {focus}: ({x}, {y}) lit outside the band"
                    );
                }
            }
        }
    }
}

fn lfo_tone(lfo: ToneLfo) -> ToneLook {
    let mut tone = on(ToneParams::DEFAULT);
    tone.mods.lfos = [lfo, ToneLfo::DEFAULT];
    tone
}

fn draw_lfo(tones: [ToneLook; 4], sel: ToneSel, focus: usize) -> (Screen, Plot) {
    let band = plot(false);
    let mut screen = Screen::new();
    let ctx = ctx(tones, sel, focus, PrismPicture::Lfo(LfoPick::L1));
    lfo::draw(&mut screen, band, &ctx, &[0.0; 6], LfoPick::L1);
    (screen, band)
}

/// The traces' first column on the L1 page: the band's left, the widest
/// lane word (`F +6.35 OCT`, 71 px) and 4 px for the playhead ring.
const TRACE_LEFT: i32 = 87;

/// Lane `lane`'s midline row on the L1 page.
fn lane_mid(band: Plot, lane: i32) -> i32 {
    (band.top as f32 + band.height as f32 / 3.0 * (lane as f32 + 0.5)).round() as i32
}

#[test]
fn lfo_waits_its_delay_then_moves() {
    let tones = [
        lfo_tone(ToneLfo {
            rate: 60,
            delay: 96,
            pitch: 50,
            ..ToneLfo::DEFAULT
        }),
        off(),
        off(),
        off(),
    ];
    let (screen, band) = draw_lfo(tones, ToneSel::One(Tone::A), 2);
    let mid = lane_mid(band, 0);
    // DELAY 96: 4.096 s; with two cycles of RATE 60 (0.97 Hz) the
    // window snaps to 10 s, from the traces' first column to 227.
    let span = (227 - TRACE_LEFT) as f32;
    let delay_x = TRACE_LEFT + (4.096_f32 / 10.0 * span).round() as i32;
    for x in TRACE_LEFT + 4..delay_x - 2 {
        let rows: Vec<_> = screen
            .lit_rows(x, band)
            .into_iter()
            .filter(|&y| y < lane_mid(band, 1) - 8)
            .collect();
        assert!(
            rows.iter().all(|&y| (y - mid).abs() <= 2),
            "flat through DELAY at x {x}: {rows:?}"
        );
    }
    let moved = (delay_x + 2..228).any(|x| {
        screen
            .lit_rows(x, band)
            .iter()
            .any(|&y| (y - mid).abs() > 4 && y < lane_mid(band, 1) - 8)
    });
    assert!(moved, "it moves after DELAY");
    assert!(
        screen.at(delay_x, mid + 3) == ink(Tone::A),
        "DELAY's tick, lit with its cell"
    );
    assert!(
        screen.said("DELAY 4.10 S"),
        "focused, DELAY prints: {:?}",
        screen.words
    );
    assert!(
        screen.said("P +300 CT"),
        "the lane's depth in cents: {:?}",
        screen.words
    );
    assert!(
        screen.said("F 0") && screen.said("A 0"),
        "still lanes read 0"
    );
}

#[test]
fn a_negative_depth_runs_upside_down() {
    let first_move = |pitch: i8| {
        let tones = [
            lfo_tone(ToneLfo {
                rate: 60,
                pitch,
                ..ToneLfo::DEFAULT
            }),
            off(),
            off(),
            off(),
        ];
        let (screen, band) = draw_lfo(tones, ToneSel::One(Tone::A), 3);
        let mid = lane_mid(band, 0);
        // A triangle starts at its peak.
        let rows = screen.lit_rows(TRACE_LEFT + 2, band);
        rows.into_iter()
            .filter(|&y| y < lane_mid(band, 1) - 8)
            .map(|y| y - mid)
            .min_by_key(|offset| -offset.abs())
            .expect("the trace at its start")
    };
    assert!(first_move(50) < -3, "up for a positive depth");
    assert!(first_move(-50) > 3, "down for a negative one");
}

#[test]
fn past_12_cycles_the_rate_is_printed() {
    // RATE 100 (7.1 Hz) under L2 at 0.05 Hz: a 10 s window, 12 cycles in
    // 1.7 s.
    let mut tone = lfo_tone(ToneLfo {
        rate: 100,
        ..ToneLfo::DEFAULT
    });
    tone.mods.lfos[1].rate = 0;
    let (screen, band) = draw_lfo([tone, off(), off(), off()], ToneSel::One(Tone::A), 1);
    assert!(
        screen.said("7.1 HZ"),
        "the rate past 12 cycles: {:?}",
        screen.words
    );
    let mid = lane_mid(band, 2);
    let band_rows = screen
        .lit_rows(150, band)
        .into_iter()
        .filter(|&y| (y - mid).abs() <= 3)
        .count();
    assert!(
        band_rows >= 1,
        "a band past the cap: {:?}",
        screen.lit_rows(150, band)
    );
}

#[test]
fn the_playhead_ring_marks_the_picked_tone() {
    let tones = [
        lfo_tone(ToneLfo::DEFAULT),
        lfo_tone(ToneLfo::DEFAULT),
        off(),
        off(),
    ];
    let (screen, band) = draw_lfo(tones, ToneSel::One(Tone::B), 0);
    let mid = lane_mid(band, 0);
    assert_eq!(
        screen.at(TRACE_LEFT + 2, mid - 2),
        theme::INK2,
        "the ring's top"
    );
    assert_ne!(screen.at(TRACE_LEFT + 2, mid), theme::INK2, "hollow");
}

fn draw_fade(tones: [ToneLook; 4], sel: ToneSel, focus: usize) -> (Screen, Plot) {
    let band = plot(false);
    let mut screen = Screen::new();
    let ctx = ctx(tones, sel, focus, PrismPicture::Fade);
    fade::draw(&mut screen, band, &ctx, &[0.0; 6]);
    (screen, band)
}

#[test]
fn fade_opens_a_cone() {
    let tones = [
        lfo_tone(ToneLfo {
            rate: 110,
            fade: 72,
            filter: 120,
            ..ToneLfo::DEFAULT
        }),
        off(),
        off(),
        off(),
    ];
    let (screen, band) = draw_fade(tones, ToneSel::One(Tone::A), 0);
    let mid = (band.top as f32 + band.height as f32 / 4.0).round() as i32;
    let reach = |x: i32| {
        screen
            .lit_rows(x, band)
            .into_iter()
            .filter(|&y| y < mid + 16)
            .map(|y| (y - mid).abs())
            .max()
            .unwrap_or(0)
    };
    // FADE 72: 0.51 s of a 1 s window.
    assert!(
        reach(50) < reach(200),
        "the cone opens: {} then {}",
        reach(50),
        reach(200)
    );
    assert!(screen.said("L1") && screen.said("L2"), "the lanes' names");
}

#[test]
fn keytrig_on_rings_and_off_shades_the_phases() {
    let lfo = ToneLfo {
        rate: 60,
        fade: 64,
        amp: 60,
        ..ToneLfo::DEFAULT
    };
    let mut keyed = lfo_tone(lfo);
    let (screen, band) = draw_fade([keyed, off(), off(), off()], ToneSel::One(Tone::A), 1);
    let mid = (band.top as f32 + band.height as f32 / 4.0).round() as i32;
    let left = band.left + 18;
    assert_eq!(
        screen.at(left, mid - 2),
        theme::INK2,
        "ON: the playhead ring"
    );
    let x = 200;
    let on_rows = screen
        .lit_rows(x, band)
        .into_iter()
        .filter(|&y| y < mid + 16)
        .count();
    keyed.mods.lfos[0].key_trigger = false;
    let (screen, _) = draw_fade([keyed, off(), off(), off()], ToneSel::One(Tone::A), 1);
    assert_ne!(screen.at(left, mid - 2), theme::INK2, "OFF: no ring");
    let off_rows = screen
        .lit_rows(x, band)
        .into_iter()
        .filter(|&y| y < mid + 16)
        .count();
    assert!(
        off_rows > on_rows + 8,
        "OFF shades its phase band: {off_rows} vs {on_rows}"
    );
}

#[test]
fn tone_view_reads_cutoff_on_its_octave_law() {
    use chimera_core::params::{EngineType, ParamSnapshot};
    use chimera_core::ui::nav::PartChain;
    use chimera_core::ui::prism::PrismView;
    use chimera_core::ui::prism::picture::tone_view;
    use chimera_core::ui::view::SlotCtx;
    let mut sound = ParamSnapshot::for_engine(EngineType::Prism);
    let tone = sound.prism_mut().expect("a PRISM Sound").tone_mut(Tone::A);
    (tone.on, tone.filter, tone.cutoff) = (true, FilterMode::Lp, 3_200.0);
    let tones = &PartChain::Prism.def().blocks[0];
    let page = tones
        .sub_pages
        .iter()
        .copied()
        .find(|def| def.short == "FILTER")
        .expect("FILTER");
    let mut ctx = SlotCtx::read(&sound, chimera_core::addr::Op::A);
    ctx.prism = PrismView {
        sel: ToneSel::One(Tone::A),
        ..PrismView::NEW
    };
    let anim = chimera_core::ui::part_page::values_under(page, &sound, &ctx);
    let cutoff = tone_view(&sound, page, &ctx, &anim)[0].tone.cutoff;
    assert!(
        (cutoff - 3_200.0).abs() < 1.0,
        "CUTOFF at rest reads 3.2 kHz, not {cutoff}"
    );
}
