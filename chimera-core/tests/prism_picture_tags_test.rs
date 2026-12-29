// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Tone tags on every PRISM picture: tones whose curves are the same end
//! in the same place, and their tags stack clear of each other there
//! instead of printing over each other (`common::tone_tag`).

use chimera_core::dsp::prism::params::{ModParams, ToneParams};
use chimera_core::dsp::prism::svf::FilterMode;
use chimera_core::ui::prism::ToneSel;
use chimera_core::ui::prism::picture::common::{TagBox, label_width};
use chimera_core::ui::prism::picture::{
    LfoPick, PictureCtx, PrismPicture, RefNote, ToneLook, amp, fade, fenv, filter, home, lfo,
    pitch, plot, wave,
};
use chimera_core::ui::tape_strip::Paint;
use embedded_graphics::pixelcolor::Rgb565;

/// The tone tags drawn: a letter A–D, alone or before a word.
#[derive(Default)]
struct Tags(Vec<(String, TagBox)>);

impl Paint for Tags {
    fn rect(&mut self, _: i32, _: i32, _: i32, _: i32, _: Rgb565) {}

    fn line(&mut self, _: i32, _: i32, _: i32, _: i32, _: Rgb565) {}

    fn label(&mut self, text: &str, x: i32, y: i32, _: Rgb565) {
        let mut words = text.split(' ');
        let is_tag = matches!(words.next(), Some("A" | "B" | "C" | "D"));
        if is_tag {
            let width = label_width(text);
            self.0.push((text.to_owned(), TagBox { x, y, width }));
        }
    }
}

/// Four tones alike, the filter `mode` on each.
fn alike(mode: FilterMode) -> [ToneLook; 4] {
    let tone = ToneLook {
        on: true,
        tone: ToneParams {
            on: true,
            filter: mode,
            cutoff: 2_000.0,
            ..ToneParams::DEFAULT
        },
        mods: ModParams {
            pitch_start: 40,
            pitch_t1: 60,
            pitch_depth: 50,
            ..ModParams::DEFAULT
        },
    };
    [tone; 4]
}

fn draw(on: &mut Tags, ctx: &PictureCtx) {
    let tall = matches!(
        ctx.picture,
        PrismPicture::Home | PrismPicture::Wave | PrismPicture::FilterEnv
    );
    let band = plot(tall);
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

#[test]
fn tones_alike_get_tags_clear_of_each_other() {
    let pictures = [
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
    for mode in [FilterMode::Lp, FilterMode::Off] {
        for picture in pictures {
            for sel in ToneSel::ORDER {
                let ctx = PictureCtx {
                    tones: alike(mode),
                    sel,
                    focus: 0,
                    reference: RefNote::C4,
                    picture,
                };
                let mut tags = Tags::default();
                draw(&mut tags, &ctx);
                for (at, (text, tag)) in tags.0.iter().enumerate() {
                    for (other, box_of) in tags.0.iter().skip(at + 1) {
                        assert!(
                            !tag.touches(*box_of),
                            "{picture:?} {mode:?} {sel:?}: {text:?} {tag:?} on {other:?} {box_of:?}"
                        );
                    }
                }
            }
        }
    }
}
