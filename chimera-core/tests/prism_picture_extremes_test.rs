// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Every PRISM picture at the params' ends (PRISM pictures plan, Review
//! Focus): each picture, on each selection and focus, over times and
//! sustains at their ends, LEVEL at its ends, every tone off, every wave
//! at COARSE −48 and +48 and the pitch depths at ±100, draws without a
//! panic and only inside its band: every rect, line end and word.

use chimera_core::addr::Tone;
use chimera_core::dsp::prism::lfo::LfoShape;
use chimera_core::dsp::prism::params::{Adsr, ModParams, ToneLfo, ToneParams, Wave};
use chimera_core::dsp::prism::svf::FilterMode;
use chimera_core::ui::prism::ToneSel;
use chimera_core::ui::prism::picture::common::label_width;
use chimera_core::ui::prism::picture::{
    LfoPick, PictureCtx, Plot, PrismPicture, RefNote, ToneLook, amp, fade, fenv, filter, home, lfo,
    pitch, plot, wave,
};
use chimera_core::ui::tape_strip::Paint;
use embedded_graphics::pixelcolor::Rgb565;

/// The label face's rows above its baseline.
const LABEL_RISE: i32 = 7;

/// What a picture drew outside `band`.
struct Fence {
    band: Plot,
    strays: Vec<String>,
}

impl Fence {
    fn new(band: Plot) -> Fence {
        Fence {
            band,
            strays: Vec::new(),
        }
    }

    fn inside(&self, (x, y): (i32, i32)) -> bool {
        (self.band.left..self.band.right()).contains(&x)
            && (self.band.top..self.band.bottom()).contains(&y)
    }
}

impl Paint for Fence {
    fn rect(&mut self, x: i32, y: i32, width: i32, height: i32, _: Rgb565) {
        if width <= 0 || height <= 0 {
            return;
        }
        if !(self.inside((x, y)) && self.inside((x + width - 1, y + height - 1))) {
            self.strays
                .push(format!("rect ({x}, {y}) {width} x {height}"));
        }
    }

    fn line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, _: Rgb565) {
        if !(self.inside((x0, y0)) && self.inside((x1, y1))) {
            self.strays
                .push(format!("line ({x0}, {y0}) to ({x1}, {y1})"));
        }
    }

    fn label(&mut self, text: &str, x: i32, y: i32, _: Rgb565) {
        let width = label_width(text);
        if !(self.inside((x, y - LABEL_RISE)) && self.inside((x + width - 1, y))) {
            self.strays
                .push(format!("{text:?} at ({x}, {y}), {width} wide"));
        }
    }
}

fn on(tone: ToneParams, mods: ModParams) -> ToneLook {
    ToneLook {
        on: true,
        tone: ToneParams { on: true, ..tone },
        mods,
    }
}

fn off() -> ToneLook {
    ToneLook {
        on: false,
        tone: ToneParams::DEFAULT,
        mods: ModParams::DEFAULT,
    }
}

/// A tone with every time at `time`, every sustain at `sustain` and
/// LEVEL at `level`, its depths at `depth`.
fn ends(time: u8, sustain: u8, level: u8, depth: i8) -> ToneLook {
    let adsr = Adsr {
        attack: time,
        decay: time,
        sustain,
        release: time,
    };
    let lfo = ToneLfo {
        shape: LfoShape::Random,
        rate: time,
        delay: time,
        fade: time,
        key_trigger: false,
        pitch: depth,
        filter: depth,
        amp: depth,
    };
    on(
        ToneParams {
            level,
            amp: adsr,
            filter: FilterMode::Lp,
            ..ToneParams::DEFAULT
        },
        ModParams {
            pitch_start: depth,
            pitch_t1: time,
            pitch_mid: depth.saturating_neg(),
            pitch_t2: time,
            pitch_t3: time,
            pitch_depth: depth,
            filter_env: adsr,
            lfos: [
                lfo,
                ToneLfo {
                    shape: LfoShape::Sqr,
                    ..lfo
                },
            ],
        },
    )
}

/// Wave `code` at COARSE `coarse`.
fn waved(code: u8, coarse: i8) -> ToneLook {
    on(
        ToneParams {
            wave: Wave::from_code(code).expect("a wave"),
            coarse,
            ..ToneParams::DEFAULT
        },
        ModParams::DEFAULT,
    )
}

/// The sets of four tones to draw.
fn sets() -> Vec<[ToneLook; 4]> {
    let mut sets = vec![[off(); 4]];
    for (time, sustain) in [(0, 0), (0, 127), (127, 0), (127, 127)] {
        for level in [0, 127] {
            for depth in [-100, 100] {
                let tone = ends(time, sustain, level, depth);
                sets.push([tone; 4]);
                sets.push([
                    tone,
                    ends(127 - time, 127 - sustain, 127 - level, -depth),
                    off(),
                    tone,
                ]);
            }
        }
    }
    for code in 0..=25 {
        for coarse in [-48, 48] {
            let tone = waved(code, coarse);
            sets.push([tone; 4]);
            sets.push([off(), tone, waved(25 - code, -coarse), off()]);
        }
    }
    sets
}

const PICTURES: [PrismPicture; 9] = [
    PrismPicture::Home,
    PrismPicture::Wave,
    PrismPicture::Pitch,
    PrismPicture::Filter,
    PrismPicture::Amp,
    PrismPicture::Lfo(LfoPick::L1),
    PrismPicture::Lfo(LfoPick::L2),
    PrismPicture::FilterEnv,
    PrismPicture::Fade,
];

/// Picture `picture` of `ctx` onto `on`, in its page's band.
fn draw(on: &mut Fence, ctx: &PictureCtx) {
    let band = on.band;
    let anim = [0.0_f32; 6];
    match ctx.picture {
        PrismPicture::Home => home::draw(on, band, ctx, &anim),
        PrismPicture::Wave => wave::draw(on, band, ctx, &anim),
        PrismPicture::Pitch => pitch::draw(on, band, ctx, &anim),
        PrismPicture::Filter => filter::draw(on, band, ctx, &anim),
        PrismPicture::Amp => amp::draw(on, band, ctx, &anim),
        PrismPicture::Lfo(pick) => lfo::draw(on, band, ctx, &anim, pick),
        PrismPicture::FilterEnv => fenv::draw(on, band, ctx, &anim),
        PrismPicture::Fade => fade::draw(on, band, ctx, &anim),
    }
}

/// HOME, WAVE and F.ENV are tall pages.
fn band_of(picture: PrismPicture) -> Plot {
    plot(matches!(
        picture,
        PrismPicture::Home | PrismPicture::Wave | PrismPicture::FilterEnv
    ))
}

#[test]
fn every_picture_stays_inside_its_band_at_the_extremes() {
    let mut strays = Vec::new();
    for tones in sets() {
        for picture in PICTURES {
            for sel in ToneSel::ORDER {
                for focus in 0..6 {
                    let ctx = PictureCtx {
                        tones,
                        sel,
                        focus,
                        reference: RefNote::C4,
                        picture,
                    };
                    let mut fence = Fence::new(band_of(picture));
                    draw(&mut fence, &ctx);
                    if let Some(stray) = fence.strays.first() {
                        let wave = tones.map(|look| (look.on, look.tone.wave.code()));
                        strays.push(format!(
                            "{picture:?} {sel:?} focus {focus} {wave:?}: {stray} ({} in all)",
                            fence.strays.len()
                        ));
                    }
                }
            }
        }
    }
    strays.dedup_by(|later, earlier| later.split(':').next() == earlier.split(':').next());
    assert!(
        strays.is_empty(),
        "{} draws outside the band, first: {:#?}",
        strays.len(),
        strays.iter().take(12).collect::<Vec<_>>()
    );
}

#[test]
fn in_time_is_bounded_at_extremes() {
    for picture in [
        PrismPicture::Amp,
        PrismPicture::FilterEnv,
        PrismPicture::Pitch,
    ] {
        for time in [0, 127] {
            let ctx = PictureCtx {
                tones: [ends(time, 127, 127, 100); 4],
                sel: ToneSel::One(Tone::A),
                focus: 0,
                reference: RefNote::C4,
                picture,
            };
            let mut fence = Fence::new(band_of(picture));
            draw(&mut fence, &ctx);
            assert!(
                fence.strays.is_empty(),
                "{picture:?} at {time}: {:?}",
                fence.strays
            );
        }
    }
}

#[test]
fn every_wave_draws_inside_the_band() {
    for code in 0..=25 {
        let ctx = PictureCtx {
            tones: [waved(code, 0), off(), off(), off()],
            sel: ToneSel::One(Tone::A),
            focus: 1,
            reference: RefNote::C4,
            picture: PrismPicture::Wave,
        };
        let mut fence = Fence::new(band_of(PrismPicture::Wave));
        draw(&mut fence, &ctx);
        assert!(fence.strays.is_empty(), "wave {code}: {:?}", fence.strays);
    }
}
