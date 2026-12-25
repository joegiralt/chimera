// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! HOME, AMP and F.ENV's pictures against the glyph design's
//! `G['HOME']`, `G['AMP']` and `G['F.ENV']`: where the handles sit, which
//! stage is lit, the words each page prints, the keys and pan strip, and
//! that nothing leaves its band or the tall pages' hint strip.

use chimera_core::addr::Tone;
use chimera_core::dsp::prism::params::{ModParams, ToneParams, Wave};
use chimera_core::dsp::prism::svf::FilterMode;
use chimera_core::ui::prism::ToneSel;
use chimera_core::ui::prism::colour::ink;
use chimera_core::ui::prism::picture::amp::{self, Stages, tone_gain};
use chimera_core::ui::prism::picture::common::{
    DB_RANGE, DbAxis, HzAxis, TagBox, TimeAxis, ZOOM_STEPS, add, db_numbers_left, label_width, px,
};
use chimera_core::ui::prism::picture::{
    PictureCtx, Plot, PrismPicture, RefNote, ToneLook, fenv, home, plot,
};
use chimera_core::ui::tape_strip::Paint;
use chimera_core::ui::theme;
use embedded_graphics::pixelcolor::Rgb565;
use std::sync::Mutex;

const SCREEN_W: usize = 240;
const SCREEN_H: usize = 320;

/// A screen that keeps its pixels and the words drawn on it.
struct Screen {
    px: Vec<Rgb565>,
    words: Vec<(String, i32, i32, Rgb565)>,
    /// Every rect drawn, for the bounds checks.
    rects: Vec<(i32, i32, i32, i32)>,
}

impl Screen {
    fn new() -> Screen {
        Screen {
            px: vec![theme::BG; SCREEN_W * SCREEN_H],
            words: Vec::new(),
            rects: Vec::new(),
        }
    }

    fn at(&self, x: i32, y: i32) -> Rgb565 {
        let (Ok(x), Ok(y)) = (usize::try_from(x), usize::try_from(y)) else {
            return theme::BG;
        };
        self.px.get(y * SCREEN_W + x).copied().unwrap_or(theme::BG)
    }

    fn word(&self, text: &str) -> Option<&(String, i32, i32, Rgb565)> {
        self.words.iter().find(|word| word.0 == text)
    }

    fn has(&self, text: &str) -> bool {
        self.word(text).is_some()
    }
}

impl Paint for Screen {
    fn rect(&mut self, x: i32, y: i32, width: i32, height: i32, color: Rgb565) {
        self.rects.push((x, y, width, height));
        for row in y..y + height {
            for col in x..x + width {
                if let (Ok(col), Ok(row)) = (usize::try_from(col), usize::try_from(row))
                    && col < SCREEN_W
                    && row < SCREEN_H
                {
                    self.px[row * SCREEN_W + col] = color;
                }
            }
        }
    }

    fn line(&mut self, _: i32, _: i32, _: i32, _: i32, _: Rgb565) {}

    fn label(&mut self, text: &str, x: i32, y: i32, color: Rgb565) {
        self.words.push((text.to_owned(), x, y, color));
    }
}

fn wave(code: u8) -> Wave {
    Wave::from_code(code).expect("a WAVE code")
}

/// A sustaining SAW: every stage 64 (0.256 s), sustain half.
fn saw() -> ToneParams {
    let mut tone = ToneParams {
        on: true,
        ..ToneParams::DEFAULT
    };
    tone.amp.attack = 64;
    tone.amp.decay = 64;
    tone.amp.sustain = 64;
    tone.amp.release = 64;
    tone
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
        tone,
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

/// The pictures keep their windows between frames (hysteresis): one
/// draw at a time, each from a blank frame.
static SERIAL: Mutex<()> = Mutex::new(());

fn draw(picture: PrismPicture, ctx: &PictureCtx) -> (Screen, Plot) {
    let _serial = SERIAL.lock().unwrap_or_else(|poison| poison.into_inner());
    let blank = PictureCtx {
        tones: [off(); 4],
        ..*ctx
    };
    paint(picture, &blank);
    paint(picture, ctx)
}

fn paint(picture: PrismPicture, ctx: &PictureCtx) -> (Screen, Plot) {
    let mut screen = Screen::new();
    let tall = matches!(picture, PrismPicture::Home | PrismPicture::FilterEnv);
    let band = plot(tall);
    let anim = [0.0; 6];
    match picture {
        PrismPicture::Home => home::draw(&mut screen, band, ctx, &anim),
        PrismPicture::Amp => amp::draw(&mut screen, band, ctx, &anim),
        PrismPicture::FilterEnv => fenv::draw(&mut screen, band, ctx, &anim),
        other @ (PrismPicture::Wave
        | PrismPicture::Pitch
        | PrismPicture::Filter
        | PrismPicture::Lfo(_)
        | PrismPicture::Fade) => panic!("not this suite's page: {other:?}"),
    }
    (screen, band)
}

/// The window `need` seconds snap to from nothing (the suite's cases all
/// need the smallest step that fits).
fn axis(band: Plot, need: f32) -> TimeAxis {
    let window = ZOOM_STEPS
        .iter()
        .copied()
        .find(|&step| step >= need)
        .expect("a step");
    TimeAxis {
        left: band.left,
        right: band.right() - 1,
        window,
    }
}

// ---------------------------------------------------------------- AMP

/// Stage word `word`'s colour: on the short band's last baseline.
fn stage_word(screen: &Screen, band: Plot, word: &str) -> Rgb565 {
    screen
        .words
        .iter()
        .find(|drawn| drawn.0 == word && drawn.2 == band.bottom() - 2)
        .map(|drawn| drawn.3)
        .unwrap_or_else(|| panic!("no stage word {word}: {:?}", screen.words))
}

/// AMP's dB axis on the short band.
fn amp_axis(band: Plot) -> DbAxis {
    DbAxis {
        top: band.top + 2,
        base: band.bottom() - 13,
        range: DB_RANGE,
    }
}

#[test]
fn amp_handles_sit_on_the_stage_times() {
    let tone = saw();
    let tones = [on(tone), off(), off(), off()];
    let (screen, band) = draw(
        PrismPicture::Amp,
        &ctx(tones, ToneSel::One(Tone::A), 0, PrismPicture::Amp),
    );
    let stages = Stages::of(tone.amp);
    let note_off = stages.note_off();
    let time = axis(band, note_off + stages.release);
    let peak_x = px(time.x(stages.attack));
    let gain = tone_gain(&tone, 100, 60);
    let peak_y = px(amp_axis(band).y(20.0 * gain.log10()));
    // A.ATK in focus: its two ends large in A's ink, the rest small INK2.
    assert_eq!(
        screen.at(peak_x + 2, peak_y),
        ink(Tone::A),
        "the peak's handle is large and lit"
    );
    let release_end = px(time.x(note_off + stages.release));
    let base = amp_axis(band).base;
    assert_eq!(
        screen.at(release_end, base),
        theme::INK2,
        "the release's end is a small INK2 dot"
    );
    assert_eq!(
        screen.at(release_end + 2, base),
        theme::FAINT,
        "small: radius 1, the base line beside it"
    );
}

#[test]
fn amp_lights_the_focused_stage_word() {
    let tones = [on(saw()), off(), off(), off()];
    for (focus, word) in ["A", "D", "S", "R"].into_iter().enumerate() {
        let (screen, band) = draw(
            PrismPicture::Amp,
            &ctx(tones, ToneSel::One(Tone::A), focus, PrismPicture::Amp),
        );
        for other in ["A", "D", "S", "R"] {
            let color = stage_word(&screen, band, other);
            let want = if other == word {
                ink(Tone::A)
            } else {
                theme::MID
            };
            assert_eq!(color, want, "focus {focus}: {other}");
        }
    }
}

#[test]
fn amp_reads_the_soft_hit_and_the_octave() {
    let mut tone = saw();
    tone.key_bias = 6;
    let tones = [on(tone), off(), off(), off()];
    let sel = ToneSel::One(Tone::A);
    let (soft, _) = draw(PrismPicture::Amp, &ctx(tones, sel, 4, PrismPicture::Amp));
    // A.VEL 50: 1 − ½(1 − 32/127) over 1 − ½(1 − 100/127) is −3.1 dB.
    assert!(soft.has("SOFT -3.1 DB"), "{:?}", soft.words);
    let (octave, _) = draw(PrismPicture::Amp, &ctx(tones, sel, 5, PrismPicture::Amp));
    assert!(octave.has("C5 +6 DB"), "{:?}", octave.words);
    let (all, _) = draw(
        PrismPicture::Amp,
        &ctx(tones, ToneSel::All, 4, PrismPicture::Amp),
    );
    assert!(
        !all.words.iter().any(|drawn| drawn.0.starts_with("SOFT")),
        "no soft word on ALL"
    );
}

#[test]
fn amp_on_all_gives_every_tone_handles_and_a_tag() {
    let mut second = saw();
    second.amp.attack = 80;
    let tones = [on(saw()), on(second), off(), off()];
    let (screen, band) = draw(
        PrismPicture::Amp,
        &ctx(tones, ToneSel::All, 1, PrismPicture::Amp),
    );
    assert!(screen.has("A") && screen.has("B"), "both tags");
    let base = amp_axis(band).base;
    let starts = (band.left..band.left + 2)
        .filter(|&x| screen.at(x, base) == ink(Tone::A) || screen.at(x, base) == ink(Tone::B))
        .count();
    assert_eq!(starts, 0, "A.DEC lit: the starts are small dots, INK2");
    assert_eq!(screen.at(band.left, base), theme::INK2, "the start's dot");
}

#[test]
fn amp_tags_clear_the_curves_handles_and_ticks() {
    let shaped = |(attack, decay, sustain, release)| {
        let mut tone = saw();
        (tone.amp.attack, tone.amp.decay) = (attack, decay);
        (tone.amp.sustain, tone.amp.release) = (sustain, release);
        on(tone)
    };
    // The design Sound's: a strike over two pads, on the 2 s window.
    let tones = [
        shaped((0, 56, 0, 44)),
        shaped((70, 86, 96, 92)),
        shaped((82, 90, 110, 98)),
        off(),
    ];
    for focus in 0..6 {
        let (screen, band) = draw(
            PrismPicture::Amp,
            &ctx(tones, ToneSel::All, focus, PrismPicture::Amp),
        );
        // Handles (discs) and dB ticks: the rects no column run draws.
        let marks: Vec<_> = screen
            .rects
            .iter()
            .filter(|rect| matches!((rect.2, rect.3), (3, 1) | (5, 3)))
            .collect();
        // The axis's own row (a strike's tag sits on it) left out.
        let base = amp_axis(band).base;
        for (text, tag) in boxes(&screen, &["A", "B", "C"]) {
            if tag.y >= band.bottom() - 2 {
                continue; // a stage word, under the axis
            }
            let drawn = (tag.x..tag.x + tag.width)
                .flat_map(|x| (tag.y - 8..tag.y.min(base)).map(move |y| (x, y)))
                .find(|&(x, y)| screen.at(x, y) != theme::BG);
            assert_eq!(drawn, None, "focus {focus}: {text} {tag:?} over a curve");
            for &&(x, y, width, height) in &marks {
                let clear = x + width <= tag.x
                    || tag.x + tag.width <= x
                    || y + height <= tag.y - 8
                    || tag.y <= y;
                assert!(
                    clear,
                    "focus {focus}: {text} {tag:?} on a mark at {x},{y} {width}×{height}"
                );
            }
        }
    }
}

#[test]
fn amp_draws_a_picked_off_tone_dark() {
    let tones = [on(saw()), off(), off(), off()];
    let (screen, band) = draw(
        PrismPicture::Amp,
        &ctx(tones, ToneSel::One(Tone::B), 0, PrismPicture::Amp),
    );
    let b_ink = ink(Tone::B);
    let lit_b = (band.left..band.right())
        .flat_map(|x| (band.top..band.bottom()).map(move |y| (x, y)))
        .any(|(x, y)| screen.at(x, y) == b_ink);
    assert!(!lit_b, "an off tone never draws in its ink");
    let color = stage_word(&screen, band, "A");
    assert_eq!(color, theme::MID, "its lit stage word is MID");
}

// ---------------------------------------------------------------- HOME

/// The tall band's first row below the status line's hint.
const BELOW_HINT: i32 = 43;

#[test]
fn home_tags_each_tone_and_the_sum_in_white() {
    let mut low = saw();
    low.level = 90;
    let tones = [on(saw()), on(low), off(), off()];
    let (screen, _) = draw(
        PrismPicture::Home,
        &ctx(tones, ToneSel::One(Tone::A), 0, PrismPicture::Home),
    );
    assert!(screen.has("A") && screen.has("B"), "{:?}", screen.words);
    let (_, _, _, color) = screen.word("ALL").expect("the sum's tag");
    assert_eq!(*color, theme::INK, "the sum is white");
    assert!(screen.has("2 TONES"), "the scale bar counts the tones");
    for numbers in ["-6", "-12", "-24"] {
        assert!(screen.has(numbers), "tall: the dB axis is numbered");
    }
}

/// The boxes of `screen`'s words among `texts`.
fn boxes(screen: &Screen, texts: &[&str]) -> Vec<(String, TagBox)> {
    screen
        .words
        .iter()
        .filter(|word| texts.contains(&word.0.as_str()))
        .map(|(text, x, y, _)| {
            let width = label_width(text);
            (
                text.clone(),
                TagBox {
                    x: *x,
                    y: *y,
                    width,
                },
            )
        })
        .collect()
}

const TAGS: [&str; 5] = ["A", "B", "C", "D", "ALL"];

#[test]
fn home_tags_clear_the_db_numbers_and_each_other() {
    let lone = ToneParams {
        on: true,
        ..ToneParams::DEFAULT
    };
    let mut cases = vec![[on(lone), off(), off(), off()]];
    for level in (24..=127).step_by(4) {
        let mut held = saw();
        held.level = level;
        let mut lower = saw();
        lower.level = level / 2;
        cases.push([on(lone), on(held), on(lower), off()]);
    }
    for tones in cases {
        for sel in [ToneSel::One(Tone::A), ToneSel::All] {
            let (screen, band) = draw(PrismPicture::Home, &ctx(tones, sel, 0, PrismPicture::Home));
            let tags = boxes(&screen, &TAGS);
            assert!(tags.iter().any(|tag| tag.0 == "ALL"), "{:?}", screen.words);
            for (text, tag) in &tags {
                assert!(
                    tag.x + tag.width < db_numbers_left(band),
                    "{text} at {tag:?} runs into the numbers' column"
                );
                for (number, at) in boxes(&screen, &["-6", "-12", "-24"]) {
                    assert!(!tag.touches(at), "{text} {tag:?} on {number} {at:?}");
                }
                for (other, at) in &tags {
                    assert!(
                        other == text || !tag.touches(*at),
                        "{text} {tag:?} on {other} {at:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn home_sum_line_is_dotted() {
    let tones = [on(saw()), on(saw()), off(), off()];
    let (screen, band) = draw(
        PrismPicture::Home,
        &ctx(tones, ToneSel::All, 0, PrismPicture::Home),
    );
    let white = add(theme::BG, amp::shade(theme::INK, 0.95));
    let dots: Vec<_> = (band.left..band.right())
        .flat_map(|x| (band.top..band.bottom()).map(move |y| (x, y)))
        .filter(|&(x, y)| screen.at(x, y) == white)
        .collect();
    assert!(dots.len() > 20, "the sum is drawn: {}", dots.len());
    assert!(
        dots.iter().all(|&(x, y)| (x + y) % 2 == 0),
        "every other pixel"
    );
}

#[test]
fn home_leaves_the_hint_strip_to_the_hint() {
    let mut loud = saw();
    loud.amp_vel = 0;
    let tones = [on(loud), on(saw()), on(saw()), on(saw())];
    for focus in 0..6 {
        let (screen, band) = draw(
            PrismPicture::Home,
            &ctx(tones, ToneSel::One(Tone::A), focus, PrismPicture::Home),
        );
        for &(x, y, width, height) in &screen.rects {
            assert!(
                y >= BELOW_HINT
                    && x >= band.left
                    && x + width <= band.right()
                    && y + height <= band.bottom(),
                "focus {focus}: rect {x},{y} {width}×{height} outside the picture's body"
            );
        }
        for (text, x, y, _) in &screen.words {
            assert!(
                *y - 7 >= BELOW_HINT
                    && *x >= band.left
                    && x + label_width(text) <= band.right() + 1,
                "focus {focus}: {text} at {x},{y}"
            );
        }
    }
}

#[test]
fn home_keys_run_low_to_high_on_the_tones_row() {
    let mut tone = saw();
    (tone.low, tone.high) = (36, 84);
    let tones = [on(tone), off(), off(), off()];
    let (screen, band) = draw(
        PrismPicture::Home,
        &ctx(tones, ToneSel::One(Tone::A), 0, PrismPicture::Home),
    );
    let bottom = band.bottom() - 1;
    // Strip 9 px: the base 11 above the band's last row, the rows 3 below it.
    let row = bottom - 11 + 3;
    let (left, right) = (band.left, bottom_keys_right(band));
    let kx = |note: f32| left as f32 + note / 127.0 * (right - left) as f32;
    let a_lit = add(theme::BG, ink(Tone::A));
    let lit = |x: i32| screen.at(x, row) == a_lit;
    assert!(lit(px(kx(40.0))) && lit(px(kx(80.0))), "inside the range");
    assert!(!lit(px(kx(30.0))) && !lit(px(kx(90.0))), "outside it");
}

/// The keys' right end: 36 px short of the band's, the pan beside it.
fn bottom_keys_right(band: Plot) -> i32 {
    band.right() - 1 - 36
}

#[test]
fn home_low_and_high_show_a_keyboard_and_the_note() {
    let mut tone = saw();
    tone.low = 48;
    let tones = [on(tone), off(), off(), off()];
    let (screen, _) = draw(
        PrismPicture::Home,
        &ctx(tones, ToneSel::One(Tone::A), 3, PrismPicture::Home),
    );
    assert!(screen.has("C4"), "C4 marked");
    let (_, _, _, color) = screen.word("C3").expect("LOW's note");
    assert_eq!(*color, ink(Tone::A), "in the tone's ink");
}

#[test]
fn home_level_marks_the_picked_tones_peak() {
    let tones = [on(saw()), off(), off(), off()];
    let (screen, band) = draw(
        PrismPicture::Home,
        &ctx(tones, ToneSel::One(Tone::A), 2, PrismPicture::Home),
    );
    let tone = saw();
    let stages = Stages::of(tone.amp);
    let note_off = stages.note_off();
    let time = axis(band, note_off + stages.release);
    let top = BELOW_HINT + 2;
    let base = band.bottom() - 1 - 9 - 2;
    let db_axis = DbAxis {
        top,
        base,
        range: DB_RANGE,
    };
    let peak = (
        px(time.x(stages.attack)),
        px(db_axis.y(20.0 * tone_gain(&tone, 100, 60).log10())),
    );
    assert_eq!(
        screen.at(peak.0 - 2, peak.1),
        ink(Tone::A),
        "a large dot in A's ink at the peak"
    );
}

#[test]
fn home_pan_ticks_sit_on_their_side() {
    let mut left = saw();
    left.pan = -64;
    let mut right = saw();
    right.pan = 63;
    let tones = [on(left), on(right), off(), off()];
    let (screen, band) = draw(
        PrismPicture::Home,
        &ctx(tones, ToneSel::All, 5, PrismPicture::Home),
    );
    let row = band.bottom() - 1 - 11 + 3;
    let x1 = band.right() - 1;
    let (from, to) = (x1 - 26, x1 - 4);
    let centre = (from + to) / 2;
    let a_lit = add(theme::BG, ink(Tone::A));
    let b_lit = add(theme::BG, ink(Tone::B));
    assert_eq!(screen.at(from, row), a_lit, "A hard left on its row");
    assert_eq!(screen.at(to, row + 2), b_lit, "B hard right on the next");
    assert_eq!(screen.at(centre, row + 4), theme::MID, "the centre line");
    assert!(screen.has("L") && screen.has("R"), "PAN focused: L and R");
}

// ---------------------------------------------------------------- F.ENV

#[test]
fn fenv_numbers_its_hz_axis_when_tall() {
    let tones = [on(saw()), off(), off(), off()];
    let (screen, _) = draw(
        PrismPicture::FilterEnv,
        &ctx(tones, ToneSel::One(Tone::A), 0, PrismPicture::FilterEnv),
    );
    for hz in ["100", "1K", "10K"] {
        assert!(screen.has(hz), "{hz}: {:?}", screen.words);
    }
}

#[test]
fn fenv_hz_words_sit_clear_of_their_ticks() {
    let tones = [on(saw()), off(), off(), off()];
    let (screen, band) = draw(
        PrismPicture::FilterEnv,
        &ctx(tones, ToneSel::One(Tone::A), 0, PrismPicture::FilterEnv),
    );
    let ticks: Vec<i32> = screen
        .rects
        .iter()
        .filter(|rect| (rect.0, rect.2, rect.3) == (band.left, 3, 1))
        .map(|rect| rect.1)
        .collect();
    assert_eq!(ticks.len(), 3, "a tick a mark: {ticks:?}");
    for hz in ["100", "1K", "10K"] {
        let (_, _, baseline, _) = screen.word(hz).expect("numbered");
        // The word covers rows baseline − 8 to baseline − 1; a row clear.
        let near = ticks
            .iter()
            .find(|&&tick| (baseline - 9..=*baseline).contains(&tick));
        assert_eq!(
            near, None,
            "{hz} at baseline {baseline} beside its tick: reads as a minus"
        );
        assert!(
            ticks.iter().any(|&tick| tick == baseline + 1),
            "{hz} sits a row above its tick"
        );
    }
}

#[test]
fn fenv_filter_off_is_a_ceiling_tagged_off() {
    let tones = [on(saw()), off(), off(), off()];
    let (screen, _) = draw(
        PrismPicture::FilterEnv,
        &ctx(tones, ToneSel::One(Tone::A), 0, PrismPicture::FilterEnv),
    );
    assert!(screen.has("A OFF"), "{:?}", screen.words);
    assert!(!screen.has("A"), "no envelope tag");
}

/// A low-pass tone at 500 Hz, F.ENV +40 (two octaves), F.VEL and KEYF 0,
/// its filter envelope every stage 64, sustain half.
fn swept() -> ToneLook {
    let tone = ToneParams {
        filter: FilterMode::Lp,
        cutoff: 500.0,
        filter_env: 40,
        ..saw()
    };
    let mut mods = ModParams::DEFAULT;
    mods.filter_env.attack = 64;
    mods.filter_env.decay = 64;
    mods.filter_env.sustain = 64;
    mods.filter_env.release = 64;
    ToneLook {
        on: true,
        tone,
        mods,
    }
}

#[test]
fn fenv_peak_handle_is_two_octaves_up() {
    let look = swept();
    let tones = [look, off(), off(), off()];
    let (screen, band) = draw(
        PrismPicture::FilterEnv,
        &ctx(tones, ToneSel::One(Tone::A), 1, PrismPicture::FilterEnv),
    );
    let stages = Stages::of(look.mods.filter_env);
    let note_off = stages.note_off();
    let time = axis(band, note_off + stages.release);
    let (top, base) = (BELOW_HINT + 2, band.bottom() - 1 - 12);
    let hz = HzAxis {
        low: base,
        high: top,
    };
    let peak = (px(time.x(stages.attack)), px(hz.at(2_000.0)));
    // F.DEC in focus: the peak starts the lit stage, a large dot.
    assert_eq!(screen.at(peak.0 + 2, peak.1), ink(Tone::A), "at 2 kHz");
    assert!(screen.has("DEPTH +2.00 OCT"), "{:?}", screen.words);
    let (_, _, _, color) = screen.word("D").expect("D");
    assert_eq!(*color, ink(Tone::A), "D lit");
}

#[test]
fn fenv_and_amp_stay_in_their_bands() {
    let mut strike = saw();
    strike.wave = wave(21);
    let mut hp = swept();
    hp.tone.filter = FilterMode::Hp;
    let mut bp = swept();
    bp.tone.filter = FilterMode::Bp;
    bp.tone.filter_env = -120;
    let tones = [swept(), hp, bp, on(strike)];
    for picture in [PrismPicture::Amp, PrismPicture::FilterEnv] {
        for sel in ToneSel::ORDER {
            for focus in 0..6 {
                let (screen, band) = draw(picture, &ctx(tones, sel, focus, picture));
                let top = if band.tall() { BELOW_HINT } else { band.top };
                for &(x, y, width, height) in &screen.rects {
                    assert!(
                        y >= top
                            && x >= band.left
                            && x + width <= band.right()
                            && y + height <= band.bottom(),
                        "{picture:?} {sel:?} {focus}: rect {x},{y} {width}×{height}"
                    );
                }
            }
        }
    }
}

#[test]
fn the_pictures_time_law_is_the_engines() {
    use chimera_core::dsp::prism::params::time_s;
    for byte in 0..=127_u8 {
        assert_eq!(
            amp::seconds(byte).to_bits(),
            time_s(byte).to_bits(),
            "byte {byte}"
        );
    }
}
