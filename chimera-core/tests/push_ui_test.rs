// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! SYSTEM's PUSH ENCODERS through the UI (ADR 0140): a push let go with no
//! turn sets the cell to its default, a turn while pushed steps a tenth,
//! MIX wins over the push, cells with no value take nothing, OFF changes
//! nothing, and a value cell's band hints the pushes. The editor's
//! double-click, `ed set <addr> default`, lands where a push does.

#![cfg(feature = "push-encoders")]

mod common;
mod screen;

use chimera_core::addr::{BlockRead, BlockRef, ParamAddr};
use chimera_core::block::{Block, ParamKind};
use chimera_core::console::{EdAddr, Round};
use chimera_core::dsp::drum::sound::RouteId;
use chimera_core::dsp::drum::types::PadId;
use chimera_core::params::EngineType;
use chimera_core::project::PartId;
use chimera_core::ui::block_def::PageAt;
use chimera_core::ui::midi_settings::MidiSettings;
use chimera_core::ui::nav::{Location, PartChain};
use chimera_core::ui::push::{self, Push, PushStep};
use chimera_core::ui::view;
use chimera_core::ui::{UiState, hint, theme};
use chimera_hal::{ALL_ENCODERS, ButtonId, ButtonState, Controls, Edges, EncoderId, Ms};
use common::console_fake::{Fake, ask};
use screen::render_ui;

/// One frame: turns, pushes, MIX.
#[derive(Default)]
struct Frame {
    enc: Vec<(EncoderId, i8)>,
    push: Vec<(EncoderId, Edges)>,
    mix: bool,
}

impl Controls for Frame {
    fn encoder_delta(&self, id: EncoderId) -> i8 {
        self.enc.iter().find(|e| e.0 == id).map_or(0, |e| e.1)
    }
    fn button_state(&self, id: ButtonId) -> ButtonState {
        if id == ButtonId::Mix && self.mix {
            ButtonState::Held
        } else {
            ButtonState::Up
        }
    }
    fn push(&self, id: EncoderId) -> Edges {
        self.push
            .iter()
            .find(|p| p.0 == id)
            .map_or(Edges::default(), |p| p.1)
    }
}

const DOWN: Edges = Edges {
    down: true,
    pressed_at: Some(Ms(0)),
    released_at: None,
};
const HELD: Edges = Edges {
    down: true,
    pressed_at: None,
    released_at: None,
};
const UP: Edges = Edges {
    down: false,
    pressed_at: None,
    released_at: Some(Ms(0)),
};

fn feed(ui: &mut UiState, f: Frame) {
    ui.handle_input(&f);
}

fn pushed(e: EncoderId, edges: Edges) -> Frame {
    Frame {
        push: vec![(e, edges)],
        ..Frame::default()
    }
}

/// Push `e` down and let it go, no turn.
fn tap(ui: &mut UiState, e: EncoderId) {
    feed(ui, pushed(e, DOWN));
    feed(ui, pushed(e, UP));
}

/// A UI with PUSH ENCODERS `on`, on Part 1's mixer `PART` page (MIX + B1,
/// then MINUS from SENDS), or on SENDS.
fn ui(on: bool, part_page: bool) -> Box<UiState> {
    let mut ui = Box::new(UiState::new());
    ui.set_midi(MidiSettings::DEFAULT.with_push(on));
    screen::feed(&mut ui, screen::Input::chord(ButtonId::Mix, ButtonId::B1));
    if part_page {
        screen::feed(&mut ui, screen::Input::press(ButtonId::Minus));
    }
    ui
}

fn level(ui: &UiState) -> f32 {
    ui.project().part(PartId::ALL[0]).mix.level
}

/// D is LEVEL: 0.8 by default, a step 1/128.
#[test]
fn a_tap_sets_the_default() {
    let mut ui = ui(true, true);
    screen::feed(&mut ui, screen::Input::turn(EncoderId::D, -10));
    assert_ne!(level(&ui), 0.8);
    tap(&mut ui, EncoderId::D);
    assert_eq!(level(&ui), 0.8);
}

#[test]
fn a_turn_pushed_is_a_tenth_and_its_release_no_tap() {
    let mut ui = ui(true, true);
    feed(&mut ui, pushed(EncoderId::D, DOWN));
    feed(
        &mut ui,
        Frame {
            enc: vec![(EncoderId::D, 4)],
            push: vec![(EncoderId::D, HELD)],
            ..Frame::default()
        },
    );
    let fine = 0.8 + 1.0 / 1280.0;
    assert!((level(&ui) - fine).abs() < 1e-6, "{}", level(&ui));
    feed(&mut ui, pushed(EncoderId::D, UP));
    assert!((level(&ui) - fine).abs() < 1e-6, "the release keeps it");
}

/// MIX + turn snaps, pushed or not.
#[test]
fn mix_wins_over_the_push() {
    let turn = |on_push: bool| {
        let mut ui = ui(true, true);
        if on_push {
            feed(&mut ui, pushed(EncoderId::D, DOWN));
        }
        feed(
            &mut ui,
            Frame {
                enc: vec![(EncoderId::D, -1)],
                push: if on_push {
                    vec![(EncoderId::D, HELD)]
                } else {
                    vec![]
                },
                mix: true,
            },
        );
        level(&ui)
    };
    assert_eq!(turn(true), turn(false));
    assert!(
        (turn(true) - (0.8 - 0.1 / 128.0)).abs() > 1e-3,
        "no fine step"
    );
}

/// SENDS' D, E and F are empty: a tap there changes nothing.
#[test]
fn a_tap_on_an_empty_cell_does_nothing() {
    let mut ui = ui(true, false);
    let before = format!("{:?}", ui.params());
    for e in [EncoderId::D, EncoderId::E, EncoderId::F] {
        tap(&mut ui, e);
    }
    assert_eq!(format!("{:?}", ui.params()), before);
}

/// OFF: a push is no tap, and a pushed turn is the plain turn.
#[test]
fn off_changes_nothing() {
    let mut ui = ui(false, true);
    screen::feed(&mut ui, screen::Input::turn(EncoderId::D, -10));
    let turned = level(&ui);
    tap(&mut ui, EncoderId::D);
    assert_eq!(level(&ui), turned, "no default");
    feed(&mut ui, pushed(EncoderId::D, DOWN));
    feed(
        &mut ui,
        Frame {
            enc: vec![(EncoderId::D, 1)],
            push: vec![(EncoderId::D, HELD)],
            ..Frame::default()
        },
    );
    assert_eq!(level(&ui), turned + 1.0 / 128.0, "a whole step");
}

/// The focus band's hint line: INK pixels in it.
fn hint_ink(ui: &UiState) -> usize {
    let fb = render_ui(ui);
    (theme::MARGIN_X..theme::SCREEN_W - theme::MARGIN_X)
        .flat_map(|x| (hint::FOCUS_Y - 7..=hint::FOCUS_Y).map(move |y| (x, y)))
        .filter(|&(x, y)| fb.at(x, y) == theme::INK)
        .count()
}

/// LEVEL touched: ON, its band hints the pushes, not LEARN. It fits.
#[test]
fn a_value_cell_hints_the_pushes_when_on() {
    let touched = |on| {
        let mut ui = ui(on, true);
        screen::feed(&mut ui, screen::Input::turn(EncoderId::D, 1));
        hint_ink(&ui)
    };
    // OFF, LEVEL shows its own hint (LEARN with the MIDI map), or none.
    assert!(touched(true) > 0);
    assert_ne!(touched(true), touched(false));
    assert!(hint::width(push::HINT) <= theme::CONTENT_W);
}

fn step(p: &mut Push, e: Edges, turned: bool) -> PushStep {
    p.step(e, turned)
}

#[test]
fn push_steps() {
    let mut p = Push::default();
    let none = PushStep::default();
    let fine = PushStep {
        fine: true,
        tap: false,
    };
    let tap = PushStep {
        fine: false,
        tap: true,
    };
    assert_eq!(step(&mut p, Edges::default(), true), none, "not pushed");
    assert_eq!(step(&mut p, DOWN, false), none);
    assert_eq!(step(&mut p, UP, false), tap, "let go, no turn");
    assert_eq!(step(&mut p, DOWN, true), fine, "pressed and turned at once");
    assert_eq!(step(&mut p, UP, false), none, "turned: no tap");
    let in_frame = Edges {
        down: false,
        pressed_at: Some(Ms(0)),
        released_at: Some(Ms(5)),
    };
    assert_eq!(step(&mut p, in_frame, false), tap, "tapped inside a frame");
    // Let go and pushed again in one frame: the old push taps.
    step(&mut p, DOWN, false);
    let again = Edges {
        down: true,
        pressed_at: Some(Ms(9)),
        released_at: Some(Ms(8)),
    };
    assert_eq!(step(&mut p, again, false), tap);
    assert_eq!(step(&mut p, HELD, true), fine, "the new push is held");
}

/// A choice made on INIT: a cell and the value it is set to.
type Choice = (ParamAddr, f32);

/// A fresh Part 1 on INIT `engine` with `choice` made, on page `at` of
/// its chain.
fn fresh(engine: EngineType, choice: Option<Choice>, at: Option<PageAt>) -> Box<UiState> {
    let mut ui = Box::new(UiState::new());
    ui.set_midi(MidiSettings::DEFAULT.with_push(true));
    screen::init_part_engine(&mut ui, PartId::ALL[0], engine);
    if let Some((cell, value)) = choice {
        ui.edit_to(PartId::ALL[0], cell, value);
    }
    if let Some(at) = at {
        ui.go_for_test(Location::pages(PartId::ALL[0], at));
    }
    ui
}

/// Each page of Part 1's chain.
fn pages(ui: &UiState) -> Vec<PageAt> {
    let chain = PartChain::of(&ui.project().part(PartId::ALL[0]).sound).def();
    (0..chain.blocks.len())
        .flat_map(|node| {
            let subs = chain.blocks[node].sub_pages.len().max(1);
            (0..subs).filter_map(move |sub| chain.page(node, sub))
        })
        .collect()
}

/// Slot `slot`'s param on the page shown.
fn addr(ui: &UiState, slot: usize) -> Option<ParamAddr> {
    view::view(ui.page_def(), slot, &ui.slot_ctx_for_test()).addr()
}

/// INIT `engine`, and INIT with each choice its pages show made, each of
/// its other values (TYPE, FX, MODEL, an ENV's MODE, a pad's MACHINE, …).
fn choices(engine: EngineType) -> Vec<Option<Choice>> {
    let mut out = vec![None];
    let mut ui = fresh(engine, None, None);
    for at in pages(&ui) {
        ui.go_for_test(Location::pages(PartId::ALL[0], at));
        for slot in 0..ALL_ENCODERS.len() {
            let Some(cell) = addr(&ui, slot) else {
                continue;
            };
            let Some(spec) = cell
                .spec()
                .filter(|spec| spec.kind == ParamKind::Enum && !spec.patching)
            else {
                continue;
            };
            let now = ui.stored_value_for_test(cell);
            for index in spec.min as i32..=spec.max as i32 {
                let choice = Some((cell, index as f32));
                if now != Some(index as f32) && !out.contains(&choice) {
                    out.push(choice);
                }
            }
        }
    }
    out
}

/// Whether slot `slot` takes a push (ADR 0140): a param that is no jack
/// and not dimmed. A route cell's push is 0, which every fresh Sound's
/// matrix cell on these pages is.
fn takes_push(ui: &UiState, slot: usize) -> bool {
    let ctx = ui.slot_ctx_for_test();
    let cell = view::view(ui.page_def(), slot, &ctx);
    let sound = &ui.project().part(PartId::ALL[0]).sound;
    cell.addr()
        .and_then(|at| at.spec())
        .is_some_and(|spec| !spec.patching)
        && !view::is_dimmed(&cell, sound, &ctx)
}

/// Every value Part 1 holds, its Sound's and its kit's pads', as bits: a
/// cell put back after a push leaves it as it was.
fn fingerprint(ui: &UiState) -> Vec<u32> {
    let mut bits = Vec::new();
    let mut take = |block: &dyn Block| {
        bits.extend(
            block
                .specs()
                .iter()
                .map(|spec| block.get(spec.id).to_bits()),
        );
    };
    for which in BlockRef::ALL {
        if let Some(view) = ui.params().block(which) {
            take(&*view);
        }
    }
    let kit = ui.project().kit(PartId::ALL[0]);
    for id in PadId::ALL {
        let pad = kit.pad(id);
        take(pad);
        let sound = pad.sound();
        take(sound.filter());
        take(sound.amp());
        take(sound.env());
        take(sound.lfo());
        for route in RouteId::ALL {
            take(sound.routes().route(route));
        }
    }
    bits
}

/// The editor's double-click on slot `slot`'s `cell` of the console's UI:
/// `ed set <addr> default`, applied as the UI pass applies it; the cell's
/// stored value after.
fn double_click(fake: &mut Fake, cell: ParamAddr, slot: usize) -> f32 {
    let part = PartId::ALL[0];
    let addr = if cell.block.is_pad() {
        EdAddr::on_pad(fake.ui.project().selected_pad(part), cell)
    } else {
        EdAddr::shown(cell, Round::Shared)
    }
    .unwrap();
    let said = ask(fake, &format!("ed set {addr} default\n"));
    assert_eq!(said, "OK queued\n", "{addr}");
    chimera_core::bank2::DOOR_CELL.open_host_if_linked();
    chimera_core::bank2::ed_apply(fake.ed.as_mut().unwrap(), &mut fake.ui);
    fake.ui.stored_values_for_test()[slot]
}

/// Turns slot `slot` off `held` (5 detents, else 5 back); whether it moved.
fn turn_off(ui: &mut UiState, slot: usize, held: f32) -> bool {
    let enc = ALL_ENCODERS[slot];
    let moved = |ui: &UiState| (ui.stored_values_for_test()[slot] - held).abs() > 1e-6;
    for detents in [5, -5] {
        let turn = Frame {
            enc: vec![(enc, detents)],
            ..Frame::default()
        };
        feed(ui, turn);
        if moved(ui) {
            return true;
        }
    }
    false
}

/// A push lands where a fresh Sound is (ADR 0389, chimera#62): on every
/// page of each engine, on INIT and with each choice made, a cell that
/// takes a push, turned off its value and pushed, reads what the fresh
/// Sound held there (the choice's own cell, INIT's), and so does the
/// editor's double-click after the same turn. One UI each for the push
/// and the editor, put back where a cell left the Part changed: every
/// host `UiState` leaks its arena, so building one a cell runs to GBs.
#[test]
fn every_push_lands_where_a_fresh_sound_is() {
    let mut bad = Vec::new();
    for engine in [
        EngineType::Algo,
        EngineType::Modal,
        EngineType::Va,
        EngineType::Tape,
        EngineType::Drum,
    ] {
        let mut console = Fake::new();
        let mut init = fresh(engine, None, None);
        for choice in choices(engine) {
            let mut ui = fresh(engine, choice, None);
            console.ui = fresh(engine, choice, None);
            for at in pages(&ui) {
                let page = Location::pages(PartId::ALL[0], at);
                ui.go_for_test(page);
                console.ui.go_for_test(page);
                init.go_for_test(page);
                let held = ui.stored_values_for_test();
                let before = fingerprint(&ui);
                for (slot, &enc) in ALL_ENCODERS.iter().enumerate() {
                    if !takes_push(&ui, slot) {
                        continue;
                    }
                    let cell = addr(&ui, slot);
                    let want = match choice {
                        Some((made, _)) if Some(made) == cell => {
                            init.stored_values_for_test()[slot]
                        }
                        _ => held[slot],
                    };
                    if !turn_off(&mut ui, slot, held[slot]) {
                        continue;
                    }
                    // The editor turns the same cell, then double-clicks it.
                    assert!(turn_off(&mut console.ui, slot, held[slot]));
                    let clicked = double_click(&mut console, cell.unwrap(), slot);
                    if (clicked - want).abs() > 1e-5 {
                        bad.push(format!(
                            "{engine:?} {choice:?} {} {cell:?}: double-clicked {clicked}, fresh {want}",
                            ui.page_def().name,
                        ));
                    }
                    tap(&mut ui, enc);
                    let got = ui.stored_values_for_test()[slot];
                    if (got - want).abs() > 1e-5 {
                        bad.push(format!(
                            "{engine:?} {choice:?} {} {cell:?}: pushed {got}, fresh {want}",
                            ui.page_def().name,
                        ));
                    }
                    if fingerprint(&ui) != before {
                        ui = fresh(engine, choice, Some(at));
                    }
                    if fingerprint(&console.ui) != before {
                        console.ui = fresh(engine, choice, Some(at));
                    }
                }
            }
        }
    }
    assert!(
        bad.is_empty(),
        "{} pushes off a fresh Sound:\n{}",
        bad.len(),
        bad.join("\n")
    );
}
