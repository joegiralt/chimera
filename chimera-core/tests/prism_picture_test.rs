// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The picture band's plumbing (PRISM pictures plan Tasks 2–4): the tone
//! colours, the plot, and each tone's look with the page's glide laid
//! over its stored values. The drawings themselves wait for the owner's
//! glyph designs.

mod common;

use chimera_core::addr::Tone;
use chimera_core::dsp::prism::params::ToneParams;
use chimera_core::params::ParamSnapshot;
use chimera_core::ui::block_def::BlockDef;
use chimera_core::ui::nav::PartChain;
use chimera_core::ui::prism::colour::{fill, ink};
use chimera_core::ui::prism::picture::{plot, tone_view};
use chimera_core::ui::prism::{PrismUi, ToneSel};
use chimera_core::ui::theme;
use chimera_core::ui::view::SlotCtx;
use common::prism::bell_pad;
use embedded_graphics::pixelcolor::{Rgb565, RgbColor};

/// TONES' page `short`.
fn page(short: &str) -> &'static BlockDef {
    let tones = &PartChain::Prism.def().blocks[0];
    std::iter::once(tones.def)
        .chain(tones.sub_pages.iter().copied())
        .find(|def| def.short == short)
        .expect("a TONES page")
}

fn ctx(sound: &ParamSnapshot, sel: ToneSel) -> SlotCtx {
    let mut ctx = SlotCtx::read(sound, chimera_core::addr::Op::A);
    ctx.prism = PrismUi {
        sel,
        ..PrismUi::NEW
    };
    ctx
}

/// The page's six stored values, as the display rests on them.
fn stored(def: &BlockDef, sound: &ParamSnapshot, ctx: &SlotCtx) -> [f32; 6] {
    chimera_core::ui::part_page::values_under(def, sound, ctx)
}

#[test]
fn tone_colours_are_the_mockups() {
    let want = [(13, 52, 24), (29, 44, 9), (28, 30, 17), (19, 35, 28)];
    for (tone, (red, green, blue)) in Tone::ALL.into_iter().zip(want) {
        assert_eq!(ink(tone), Rgb565::new(red, green, blue), "{tone:?}");
        // A fifth of the way from the background to the ink.
        let (bg, full, soft) = (theme::BG, ink(tone), fill(tone));
        for (lo, hi, got) in [
            (bg.r(), full.r(), soft.r()),
            (bg.g(), full.g(), soft.g()),
            (bg.b(), full.b(), soft.b()),
        ] {
            let want = f32::from(lo) + 0.2 * (f32::from(hi) - f32::from(lo));
            assert!(
                (f32::from(got) - want).abs() <= 0.5,
                "{tone:?}: {got} for {want}"
            );
        }
    }
}

#[test]
fn the_plot_lies_inside_the_band() {
    let at = plot();
    assert!(at.top >= theme::VIZ_BAND_TOP && at.bottom() <= theme::VIZ_BAND_BOTTOM);
    assert!(at.left >= theme::VIZ_LEFT && at.right() <= theme::VIZ_RIGHT);
    assert!(at.width > 0 && at.height > 0);
}

#[test]
fn tone_view_reads_the_stored_tones() {
    let mut sound = bell_pad();
    sound.prism_mut().unwrap().tone_mut(Tone::D).on = false;
    let ctx = ctx(&sound, ToneSel::One(Tone::A));
    let home = page("HOME");
    let looks = tone_view(&sound, home, &ctx, &stored(home, &sound, &ctx));
    assert!(looks[0].on && looks[1].on && looks[2].on);
    assert!(!looks[3].on, "D is off");
    for tone in Tone::ALL {
        assert_eq!(
            looks[tone.index()].tone,
            *sound.prism().tone(tone),
            "{tone:?} at rest"
        );
    }
}

#[test]
fn tone_view_lays_the_glide_over_the_selected_tone() {
    let sound = bell_pad();
    let amp = page("AMP");
    let ctx = ctx(&sound, ToneSel::One(Tone::B));
    let mut anim = stored(amp, &sound, &ctx);
    // AMP's first cell is A.ATK: halfway from B's to its maximum.
    let was = sound.prism().tone(Tone::B).amp.attack;
    anim[0] = 0.5 * (anim[0] + 1.0);
    let looks = tone_view(&sound, amp, &ctx, &anim);
    let now = looks[Tone::B.index()].tone.amp.attack;
    assert!(now > was && now < 127, "B's attack {was} glides to {now}");
    let other = |tone: Tone| looks[tone.index()].tone;
    assert_eq!(other(Tone::A), *sound.prism().tone(Tone::A), "A untouched");
    assert_eq!(
        ToneParams {
            amp: other(Tone::B).amp,
            ..*sound.prism().tone(Tone::B)
        },
        other(Tone::B),
        "only the envelope moves"
    );
}
