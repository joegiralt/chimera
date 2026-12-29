// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! WAVE's and PITCH's pictures (`ui::prism::picture::{wave, pitch}`)
//! against the glyph design's `G['WAVE']` and `G['PITCH']`.

use chimera_core::addr::Tone;
use chimera_core::dsp::algo::waves::WaveId;
use chimera_core::dsp::prism::params::{ModParams, ToneParams, Wave};
use chimera_core::dsp::prism::tone::WaveSource;
use chimera_core::ui::prism::ToneSel;
use chimera_core::ui::prism::colour::ink;
use chimera_core::ui::prism::picture::pitch::{self, CentsAxis, PitchEnv};
use chimera_core::ui::prism::picture::wave::{
    self, C4_HZ, HINT_ROWS, Layout, PANEL_S, Ruler, Shape, sounding_hz, strike_fall,
};
use chimera_core::ui::prism::picture::{PictureCtx, PrismPicture, RefNote, ToneLook, plot};
use chimera_core::ui::tape_strip::Paint;
use chimera_core::ui::theme;
use embedded_graphics::pixelcolor::Rgb565;

const GLASS: u8 = 21;
const RING: u8 = 16;
const AH: u8 = 19;

/// What a picture paints: its rects and its words.
#[derive(Default)]
struct Canvas {
    rects: Vec<(i32, i32, i32, i32, Rgb565)>,
    words: Vec<(String, i32, i32, Rgb565)>,
}

impl Paint for Canvas {
    fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: Rgb565) {
        self.rects.push((x, y, w, h, color));
    }

    fn line(&mut self, _: i32, _: i32, _: i32, _: i32, _: Rgb565) {}

    fn label(&mut self, text: &str, x: i32, y: i32, color: Rgb565) {
        self.words.push((text.to_owned(), x, y, color));
    }
}

impl Canvas {
    fn word(&self, text: &str) -> Option<&(String, i32, i32, Rgb565)> {
        self.words.iter().find(|word| word.0 == text)
    }

    /// The lit pixels' top row (background rects left out).
    fn top_lit(&self) -> i32 {
        self.rects
            .iter()
            .filter(|rect| rect.4 != theme::BG)
            .map(|rect| rect.1)
            .min()
            .expect("something drawn")
    }
}

fn tone(code: u8, level: u8, coarse: i8, fine: i8) -> ToneLook {
    ToneLook {
        on: true,
        tone: ToneParams {
            on: true,
            wave: Wave::from_code(code).expect("a WAVE code"),
            level,
            coarse,
            fine,
            ..ToneParams::DEFAULT
        },
        mods: ModParams::DEFAULT,
    }
}

fn off() -> ToneLook {
    ToneLook {
        on: false,
        tone: ToneParams::DEFAULT,
        mods: ModParams::DEFAULT,
    }
}

/// The design's seed: A a GLASS an octave up, B a RING 6 ct flat, C an
/// AH 7 ct sharp, D off; A and C bend.
fn seed() -> [ToneLook; 4] {
    let mut glass = tone(GLASS, 112, 12, 0);
    glass.tone.random = 4;
    (
        glass.mods.pitch_start,
        glass.mods.pitch_t1,
        glass.mods.pitch_mid,
    ) = (60, 36, 15);
    (
        glass.mods.pitch_t2,
        glass.mods.pitch_t3,
        glass.mods.pitch_depth,
    ) = (54, 40, 30);
    let mut ah = tone(AH, 88, 0, 7);
    ah.tone.random = 12;
    [glass, tone(RING, 96, 0, -6), ah, off()]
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

fn wave_of(tones: [ToneLook; 4], sel: ToneSel, focus: usize) -> Canvas {
    let mut canvas = Canvas::default();
    let ctx = ctx(tones, sel, focus, PrismPicture::Wave);
    wave::draw(&mut canvas, plot(true), &ctx, &[0.0; 6]);
    canvas
}

fn pitch_of(tones: [ToneLook; 4], sel: ToneSel, focus: usize) -> Canvas {
    let mut canvas = Canvas::default();
    let ctx = ctx(tones, sel, focus, PrismPicture::Pitch);
    pitch::draw(&mut canvas, plot(false), &ctx, &[0.0; 6]);
    canvas
}

// ---------------------------------------------------------------- the waves

#[test]
fn coarse_and_fine_set_the_pitch() {
    let octave = tone(RING, 127, 12, 0);
    assert!((sounding_hz(&octave, 0.0) - 2.0 * C4_HZ).abs() < 0.01);
    let cent = tone(RING, 127, 0, 0);
    let ratio = sounding_hz(&cent, 100.0) / C4_HZ;
    assert!(
        (ratio - 2f32.powf(1.0 / 12.0)).abs() < 1e-4,
        "100 ct a semitone"
    );
}

#[test]
fn a_table_is_traced_from_algos_table() {
    let shape = Shape::of(WaveSource::Table(WaveId::SAW), C4_HZ);
    let table = WaveId::SAW.table(0);
    for step in [0_usize, 37, 128, 255] {
        let seconds = (step as f32 + 0.5) / 256.0 / C4_HZ;
        let want = f32::from(table[step]) / 32_767.0;
        assert!(
            (shape.at(C4_HZ, seconds) - want).abs() < 1e-6,
            "sample {step}"
        );
    }
}

#[test]
fn a_loop_is_its_recipes_harmonics_peaking_at_one() {
    let source = Wave::from_code(RING).expect("RING").source();
    let shape = Shape::of(source, C4_HZ);
    let samples: Vec<f32> = (0..512)
        .map(|step| shape.at(C4_HZ, step as f32 / 512.0 / C4_HZ))
        .collect();
    let peak = samples
        .iter()
        .fold(0.0_f32, |most, value| most.max(value.abs()));
    assert!((peak - 1.0).abs() < 0.03, "peak {peak}");
    // RING: 1, 3, 4 and 7 at 1, 0.5, 0.35, 0.2; its shape against the sum.
    let sum = |phase: f32| {
        [(1.0, 1.0), (3.0, 0.5), (4.0, 0.35), (7.0, 0.2)]
            .iter()
            .map(|(number, level): &(f32, f32)| {
                level * (std::f32::consts::TAU * number * phase).sin()
            })
            .sum::<f32>()
    };
    let (at, of) = (0.1_f32, 0.3_f32);
    let shown = shape.at(C4_HZ, at / C4_HZ) / shape.at(C4_HZ, of / C4_HZ);
    assert!(
        (shown - sum(at) / sum(of)).abs() < 1e-3,
        "the recipe's shape"
    );
}

#[test]
fn a_vowel_keeps_its_formants_at_every_pitch() {
    // AH's first formant at 730 Hz: an octave down it lies on the 5.6th
    // harmonic, not the 2.8th, so the period has more wiggles.
    let source = Wave::from_code(AH).expect("AH").source();
    let crossings = |hz: f32| {
        let shape = Shape::of(source, hz);
        let values: Vec<f32> = (0..400)
            .map(|step| shape.at(hz, step as f32 / 400.0 / hz))
            .collect();
        values
            .windows(2)
            .filter(|pair| (pair[0] < 0.0) != (pair[1] < 0.0))
            .count()
    };
    assert!(
        crossings(C4_HZ / 2.0) > crossings(C4_HZ),
        "more cycles a period lower down"
    );
}

#[test]
fn a_strike_falls_and_ends_and_a_loop_holds() {
    let glass = Wave::from_code(GLASS).expect("GLASS").source();
    assert!((strike_fall(glass, 0.0) - 1.0).abs() < 1e-6, "starts full");
    assert!(strike_fall(glass, 0.05) < strike_fall(glass, 0.01), "falls");
    assert_eq!(strike_fall(glass, PANEL_S + 0.001), 0.0, "ends by 150 ms");
    let ring = Wave::from_code(RING).expect("RING").source();
    assert_eq!(strike_fall(ring, 0.14), 1.0, "a loop holds");
}

#[test]
fn noise_is_fixed_and_in_range() {
    let shape = Shape::of(WaveSource::Noise, C4_HZ);
    let values: Vec<f32> = (0..200)
        .map(|step| shape.at(C4_HZ, step as f32 / 48_000.0))
        .collect();
    assert!(values.iter().all(|value| (-1.0..=1.0).contains(value)));
    let again: Vec<f32> = (0..200)
        .map(|step| shape.at(C4_HZ, step as f32 / 48_000.0))
        .collect();
    assert_eq!(values, again, "a fixed seed");
    let mean = values.iter().sum::<f32>() / 200.0;
    assert!(mean.abs() < 0.15, "centred: {mean}");
}

// ---------------------------------------------------------------- WAVE's layout

#[test]
fn wave_leaves_the_hint_its_strip() {
    let band = plot(true);
    let lay = Layout::of(band, false);
    assert_eq!(
        lay.top,
        band.top + HINT_ROWS + 2,
        "the scope below the hint"
    );
    let strike = Layout::of(band, true);
    assert_eq!(strike.top, lay.top + 13, "a strike's note pushes it down");
    assert_eq!(strike.note, Some(band.top + HINT_ROWS + 8));
    assert_eq!(lay.panel.0, lay.scope.1 + 6, "the panel beside the scope");
    assert_eq!(lay.ruler, (band.bottom() - 9, band.bottom() - 1));
    for sel in [ToneSel::One(Tone::A), ToneSel::One(Tone::B), ToneSel::All] {
        let canvas = wave_of(seed(), sel, 1);
        assert!(
            canvas.top_lit() >= band.top + HINT_ROWS,
            "{sel:?} keeps off the hint"
        );
    }
}

#[test]
fn the_ruler_spans_coarse_and_zooms_to_a_semitone() {
    let wide = Ruler {
        left: 14,
        right: 225,
        centre: 0.0,
        span: 48.0,
    };
    assert_eq!(wide.x(0.0), 119.5);
    assert_eq!(
        (wide.x(-48.0), wide.x(48.0)),
        (14.0, 225.0),
        "±48 st at the ends"
    );
    let zoomed = Ruler {
        centre: 12.0,
        span: 1.0,
        ..wide
    };
    assert_eq!(zoomed.x(13.0), 225.0, "+100 ct at the end");
}

// ---------------------------------------------------------------- WAVE's drawing

#[test]
fn a_picked_strike_says_it_is_one_and_ticks_its_partials() {
    let canvas = wave_of(seed(), ToneSel::One(Tone::A), 1);
    assert!(canvas.word("ONE-SHOT").is_some());
    let loop_tone = wave_of(seed(), ToneSel::One(Tone::B), 1);
    assert!(loop_tone.word("ONE-SHOT").is_none(), "a loop is not");
    // GLASS's upper partials at 2.76 and 5.40, as 3 px ticks in A's ink on
    // the ruler; 8.93 from +12 st runs past +48.
    let (top, _) = Layout::of(plot(true), true).ruler;
    let ticks = canvas
        .rects
        .iter()
        .filter(|rect| (rect.1, rect.2, rect.3, rect.4) == (top, 1, 3, ink(Tone::A)))
        .count();
    assert_eq!(ticks, 2);
}

#[test]
fn close_tones_print_their_beat() {
    // B 6 ct flat and C 7 ct sharp: 13 ct at C4 is 1.97 Hz.
    let canvas = wave_of(seed(), ToneSel::One(Tone::B), 1);
    let beat = canvas.word("B/C 2.0 HZ").expect("the beat");
    assert_eq!(beat.3, theme::INK2);
    assert!(canvas.word("A/B 2.0 HZ").is_none(), "A is an octave away");
}

#[test]
fn each_tone_is_tagged_at_the_panels_end() {
    let canvas = wave_of(seed(), ToneSel::One(Tone::B), 1);
    for tone in [Tone::A, Tone::B, Tone::C] {
        let letter = ToneSel::One(tone).letter();
        let tag = canvas.word(letter).unwrap_or_else(|| panic!("{letter}"));
        assert_eq!(tag.3, ink(tone), "{letter} in its ink");
    }
    assert!(canvas.word("D").is_none(), "an off tone is absent");
    assert!(canvas.word("150 MS").is_some());
}

#[test]
fn a_strikes_tag_keeps_off_its_fall() {
    use chimera_core::ui::prism::picture::common::label_width;
    for sel in [ToneSel::One(Tone::A), ToneSel::One(Tone::B), ToneSel::All] {
        let canvas = wave_of(seed(), sel, 1);
        let (text, x, y, _) = canvas.word("A").expect("A's tag");
        let width = label_width(text);
        let under = canvas.rects.iter().find(|rect| {
            rect.4 != theme::BG
                && rect.0 < x + width
                && *x < rect.0 + rect.2
                && rect.1 < *y
                && y - 8 < rect.1 + rect.3
        });
        assert_eq!(under, None, "{sel:?}: A at {x},{y} drawn over");
    }
}

#[test]
fn an_off_tone_picked_is_a_dark_ray() {
    let canvas = wave_of(seed(), ToneSel::One(Tone::D), 1);
    let tag = canvas.word("D").expect("its tag");
    assert_eq!(tag.3, theme::MID, "drawn dark");
}

#[test]
fn fine_and_rand_zoom_the_ruler() {
    for focus in [3, 5] {
        let canvas = wave_of(seed(), ToneSel::One(Tone::C), focus);
        assert!(canvas.word("100 CT").is_some(), "focus {focus}");
    }
    let canvas = wave_of(seed(), ToneSel::One(Tone::C), 2);
    assert!(canvas.word("100 CT").is_none(), "COARSE shows all of it");
    let all = wave_of(seed(), ToneSel::All, 5);
    assert!(all.word("100 CT").is_none(), "ALL has no tone to zoom to");
}

// ---------------------------------------------------------------- PITCH

#[test]
fn cents_map_to_a_log_scale_about_the_note() {
    let axis = CentsAxis::of(plot(false));
    let mid = axis.mid as f32;
    assert_eq!(axis.y(0.0), mid);
    assert!(
        (axis.y(1_200.0) - (mid - axis.half)).abs() < 1e-3,
        "an octave up fills it"
    );
    assert!((axis.y(-1_200.0) - (mid + axis.half)).abs() < 1e-3);
    assert!(mid - axis.y(5.0) >= 1.0, "5 ct still shows");
    assert!(
        axis.y(100.0) - axis.y(1_200.0) > axis.y(0.0) - axis.y(100.0),
        "log, not linear"
    );
}

#[test]
fn the_envelope_runs_start_mid_note() {
    let env = PitchEnv::of(&seed()[0]);
    assert!((env.cents(0.0) - 0.6 * env.depth).abs() < 1e-3, "START");
    assert!(
        (env.cents(env.t1) - 0.15 * env.depth).abs() < 1e-3,
        "MID at T1's end"
    );
    assert_eq!(env.cents(env.done()), 0.0, "back on the note");
    assert!(
        (env.release_from() - 0.15 * env.depth).abs() < 1e-3,
        "T3 from MID"
    );
}

#[test]
fn the_focused_stage_is_lit() {
    for (focus, lit) in [(1, "T1"), (3, "T2"), (4, "T3")] {
        let canvas = pitch_of(seed(), ToneSel::One(Tone::A), focus);
        for word in ["T1", "T2", "T3"] {
            let want = if word == lit {
                ink(Tone::A)
            } else {
                theme::MID
            };
            assert_eq!(
                canvas.word(word).expect(word).3,
                want,
                "focus {focus}: {word}"
            );
        }
    }
}

#[test]
fn pitch_ticks_a_semitone_and_an_octave_inside_its_band() {
    let band = plot(false);
    let canvas = pitch_of(seed(), ToneSel::One(Tone::A), 1);
    for word in ["1st", "8va"] {
        let label = canvas.word(word).expect(word);
        assert!(label.2 - 7 >= band.top, "{word} inside the band");
    }
    assert!(canvas.word("A").is_some(), "A's tag where it lands");
    assert!(canvas.word("50 MS").is_some(), "the scale bar");
}

#[test]
fn pitch_on_all_lights_every_tones_nodes() {
    let canvas = pitch_of(seed(), ToneSel::All, 1);
    // A big node (a 5 px row, 3 px where the band's left edge clips it)
    // in each bending tone's ink.
    let left = plot(false).left;
    for tone in [Tone::A, Tone::C] {
        let big = canvas.rects.iter().any(|rect| {
            (rect.2 == 5 || (rect.2 == 3 && rect.0 == left)) && rect.3 == 1 && rect.4 == ink(tone)
        });
        assert!(big, "{tone:?}");
    }
}
