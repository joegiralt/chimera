// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! PRISM's pages (PRISM firmware plan Task 7): TONES · FLT · AMP · MOD,
//! TONES' pages editing the selected tone, MIX + MINUS / PLUS stepping it
//! A to D, ALL and round, and each tone cell's band saying so.

mod common;
mod screen;

use std::collections::BTreeSet;

use chimera_core::addr::{BlockRead, BlockRef, Tone};
use chimera_core::block::ParamId;
use chimera_core::dsp::prism::params::{ModParams, ToneParams};
use chimera_core::params::EngineType;
use chimera_core::project::PartId;
use chimera_core::ui::UiState;
use chimera_core::ui::block_def::{BlockDef, Half, SlotBinding};
use chimera_core::ui::nav::PartChain;
use chimera_core::ui::prism::{PrismCell, ToneSel};
use chimera_core::ui::prism::hints::TONE_HINT;
use chimera_core::ui::view::{self, View};
use chimera_hal::{ButtonId, EncoderId};
use screen::{Input, feed, load_init, page_def_id, stack_ui, tap};

const P1: PartId = PartId::ALL[0];

/// Part 1 on PRISM INIT, on its home.
fn prism() -> UiState {
    let mut ui = stack_ui();
    load_init(&mut ui, EngineType::Prism);
    ui
}

fn mix(ui: &mut UiState, button: ButtonId) {
    feed(ui, Input::chord(ButtonId::Mix, button));
    feed(ui, Input::release(button));
    feed(ui, Input::release(ButtonId::Mix));
}

/// TONES' pages: its home, then its sub-pages.
fn tone_pages() -> Vec<&'static BlockDef> {
    let tones = &PartChain::Prism.def().blocks[0];
    std::iter::once(tones.def)
        .chain(tones.sub_pages.iter().copied())
        .collect()
}

#[test]
fn the_chain_is_tones_flt_amp_mod() {
    let map: Vec<_> = PartChain::Prism
        .def()
        .blocks
        .iter()
        .map(|block| block.map.unwrap_or(block.def.short))
        .collect();
    assert_eq!(map, ["TONES", "FLT", "AMP", "MOD"]);
    let shorts: Vec<_> = tone_pages().iter().map(|def| def.short).collect();
    assert_eq!(
        &shorts[..6],
        ["HOME", "WAVE", "PITCH", "FILTER", "AMP", "L1"],
        "the spec's order; the rest follow"
    );
    let ui = prism();
    assert_eq!(page_def_id(&ui), tone_pages()[0].id, "a load lands on HOME");
}

#[test]
fn every_tone_param_is_on_a_page() {
    let mut seen = BTreeSet::new();
    for def in tone_pages() {
        for slot in &def.params {
            if let SlotBinding::SelectedTone(id, half) = slot.binding {
                seen.insert((half == Half::Mod, id.0));
            }
            // FAMILY is ON (its OFF) and the wave's family; WAVE is WAVE.
            if slot.binding == SlotBinding::Prism(PrismCell::Family) {
                seen.insert((false, ToneParams::ON.0));
            }
            if let SlotBinding::Prism(PrismCell::Family | PrismCell::Wave) = slot.binding {
                seen.insert((false, ToneParams::WAVE.0));
            }
        }
    }
    let tone = BlockRef::PrismTone(Tone::A).specs();
    let mods = BlockRef::PrismMod(Tone::A).specs();
    for (is_mod, specs) in [(false, tone), (true, mods)] {
        for spec in specs {
            assert!(
                seen.contains(&(is_mod, spec.id.0)),
                "{} ({}) is on no page",
                spec.label,
                if is_mod { "TMOD" } else { "TONE" }
            );
        }
    }
    assert_eq!(seen.len(), tone.len() + mods.len(), "a cell off the tables");
}

#[test]
fn mix_steps_tones_and_wraps() {
    let mut ui = prism();
    let home = page_def_id(&ui);
    assert_eq!(ui.selected_tone(), ToneSel::One(Tone::A));
    for want in [
        ToneSel::One(Tone::B),
        ToneSel::One(Tone::C),
        ToneSel::One(Tone::D),
        ToneSel::All,
        ToneSel::One(Tone::A),
    ] {
        mix(&mut ui, ButtonId::Plus);
        assert_eq!(ui.selected_tone(), want, "PLUS");
        assert_eq!(page_def_id(&ui), home, "the page stays");
    }
    mix(&mut ui, ButtonId::Minus);
    assert_eq!(ui.selected_tone(), ToneSel::All, "A wraps back to ALL");
    // Every TONES page steps it, not only HOME.
    tap(&mut ui, ButtonId::Edit);
    assert_ne!(page_def_id(&ui), home);
    mix(&mut ui, ButtonId::Plus);
    assert_eq!(ui.selected_tone(), ToneSel::One(Tone::A), "on WAVE too");
}

#[test]
fn a_tone_cell_edits_the_selected_tone() {
    let mut ui = prism();
    mix(&mut ui, ButtonId::Plus); // tone B
    let level = |ui: &UiState, tone: Tone| {
        ui.project()
            .part(P1)
            .sound
            .params
            .block(BlockRef::PrismTone(tone))
            .unwrap()
            .get(ToneParams::LEVEL)
    };
    let (level_a, level_b) = (level(&ui, Tone::A), level(&ui, Tone::B));
    // HOME: TONE, WAVE, LEVEL, …
    feed(&mut ui, Input::turn(EncoderId::C, -20));
    assert_eq!(level(&ui, Tone::A), level_a, "A untouched");
    assert!(level(&ui, Tone::B) < level_b, "B's LEVEL down");
}

#[test]
fn tone_hint_shows_on_tone_cells() {
    let ui = prism();
    let ctx = ui.slot_ctx_for_test();
    for def in tone_pages() {
        for cell in 0..def.params.len() {
            let shown = view::view(def, cell, &ctx);
            if shown == View::Empty {
                continue;
            }
            assert_eq!(
                view::cell_words(def, &shown, &ctx).hint(),
                TONE_HINT,
                "{} cell {cell}",
                def.short
            );
        }
    }
    // FLT's cells are the Sound's: no tone step there.
    let flt = PartChain::Prism.def().blocks[1].def;
    let shown = view::view(flt, 0, &ctx);
    assert_ne!(view::cell_words(flt, &shown, &ctx).hint(), TONE_HINT);
}

#[test]
fn the_mod_half_reads_the_mod_block() {
    let ui = prism();
    let ctx = ui.slot_ctx_for_test();
    let id = ModParams::P_DEPTH;
    let def = tone_pages()
        .into_iter()
        .find(|def| {
            def.params
                .iter()
                .any(|slot| slot.binding == SlotBinding::SelectedTone(id, Half::Mod))
        })
        .expect("P.DEPTH on a page");
    let cell = def
        .params
        .iter()
        .position(|slot| slot.binding == SlotBinding::SelectedTone(id, Half::Mod))
        .unwrap();
    let addr = view::view(def, cell, &ctx).addr().unwrap();
    assert_eq!(addr.block, BlockRef::PrismMod(Tone::A));
    assert_eq!(addr.param, ParamId(id.0));
}

/// Step 4's walk, scripted: every tone on, every cell of every TONES page
/// turned on each tone, then a note played from the edited Sound.
#[test]
fn every_cell_turns_on_every_tone_and_the_sound_plays() {
    use chimera_core::hw::SampleBudget;
    use common::inst_rig::InstRig;
    let mut ui = prism();
    let pages = tone_pages();
    let encoders = [
        EncoderId::A,
        EncoderId::B,
        EncoderId::C,
        EncoderId::D,
        EncoderId::E,
        EncoderId::F,
    ];
    let read = |ui: &UiState, def: &BlockDef, cell: usize| {
        let ctx = ui.slot_ctx_for_test();
        view::view(def, cell, &ctx).addr().map(|addr| {
            ui.project()
                .part(P1)
                .sound
                .params
                .block(addr.block)
                .unwrap()
                .get(addr.param)
        })
    };
    for tone in Tone::ALL {
        assert_eq!(ui.selected_tone(), ToneSel::One(tone));
        for def in &pages {
            assert_eq!(page_def_id(&ui), def.id, "{tone:?} {}", def.short);
            for (cell, &enc) in encoders.iter().enumerate() {
                if let SlotBinding::Prism(kind @ (PrismCell::Family | PrismCell::Wave)) =
                    def.params[cell].binding
                {
                    let tone_of = |ui: &UiState| {
                        let params = ui.project().part(P1).sound.params.prism().tone(tone);
                        (params.on, params.wave)
                    };
                    let before = tone_of(&ui);
                    feed(&mut ui, Input::turn(enc, 1));
                    let after = tone_of(&ui);
                    assert_ne!(
                        after,
                        before,
                        "{tone:?} {} {kind:?}",
                        def.short
                    );
                    if kind == PrismCell::Family {
                        assert!(after.0, "{tone:?}: FAMILY up turns the tone on");
                    }
                    continue;
                }
                let Some(was) = read(&ui, def, cell) else {
                    continue;
                };
                feed(&mut ui, Input::turn(enc, 4));
                if read(&ui, def, cell) == Some(was) {
                    feed(&mut ui, Input::turn(enc, -4));
                }
                let now = read(&ui, def, cell);
                assert_ne!(now, Some(was), "{tone:?} {} cell {cell}", def.short);
            }
            tap(&mut ui, ButtonId::Edit);
        }
        assert_eq!(page_def_id(&ui), pages[0].id, "EDIT wraps to HOME");
        mix(&mut ui, ButtonId::Plus);
    }
    let sound = ui.project().part(P1).sound.params.clone();
    for tone in Tone::ALL {
        assert!(sound.prism().tone(tone).on, "{tone:?} on");
    }
    chimera_core::bank2::DOOR_CELL.open_host_if_linked();
    let mut rig = InstRig::with_budget(SampleBudget::for_cpu(u32::MAX));
    *rig.shared.parts[0].params = sound;
    rig.note_on(0, 60);
    let mut peak = 0.0f32;
    for _ in 0..375 {
        rig.render(1);
        for frame in rig.out().iter() {
            for &sample in frame {
                assert!(sample.is_finite());
                peak = peak.max(sample.abs());
            }
        }
    }
    rig.note_off(0, 60);
    rig.render(375);
    // Quiet: the turned cells (F.MODE among them) thin it; it sounds.
    assert!(peak > 1e-5, "the edited Sound plays: peak {peak}");
}
