// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! All-pages walk: every page the UI can show, driven hard, rendered both
//! ways. On every frame the dirty-region render must equal a full render,
//! and neither may draw outside 240×320.
//!
//! Each page is visited through the real controls (chain buttons, PLUS,
//! EDIT for sub-pages), its focused slot primed for modulation (MIX + PLUS,
//! so the matrix fills up), every encoder turned to both extremes, and the
//! header's audio load shown at 0, 65 and 85 %; each step renders several
//! frames while the lerps run and the live output moves.
//!
//! The exhaustive walk is slow in a debug build, so it is ignored by default:
//!
//!     cargo test -p chimera-core --test all_pages_walk_test -- --ignored --nocapture
//!
//! `representative_pages_walk` runs a trimmed subset on every `just check`.
//!
//! The LARGE walks (ADR 0154) do the same with TEXT SIZE at LARGE, and also
//! fail on any text drawn in a LARGE face outside its slot
//! (`draw::overflow`): a cell's label into its value, a value past its
//! column, a hint into the gauge.

mod screen;

use chimera_core::dsp::algo::kinds::OpKind;
use chimera_core::params::EngineType;
use chimera_core::project::PartId;
use chimera_core::scope::SCOPE_LEN;
use chimera_core::ui::UiState;
use chimera_core::ui::animation::UiTick;
use chimera_core::ui::block_def::ChainDef2;
use chimera_core::ui::block_registry::{
    ALGO_FORMANT_CHAIN, MIXER_CHANNEL_CHAIN, MIXER_HOME, MIXER_PART,
};
use chimera_core::ui::draw::overflow;
use chimera_core::ui::nav::chain_def_for;
use chimera_core::ui::perf::PerfStats;
use chimera_core::ui::theme::TextSize;
use chimera_hal::{ButtonId, EncoderId};
use screen::*;

const ENCODERS: [EncoderId; 6] = [
    EncoderId::A,
    EncoderId::B,
    EncoderId::C,
    EncoderId::D,
    EncoderId::E,
    EncoderId::F,
];
const B: [ButtonId; 6] = [
    ButtonId::B1,
    ButtonId::B2,
    ButtonId::B3,
    ButtonId::B4,
    ButtonId::B5,
    ButtonId::B6,
];

/// Which pages a walk visits.
#[derive(Clone, Copy, Debug)]
enum Context {
    /// Part 1 with `EngineType`'s init Sound loaded.
    Part(EngineType),
    /// Part 1 on ALGO with operator 1 a formant: the chain has FRM.
    Formant,
    /// MIX + B<n> (0-based): its PART and SENDS.
    Mixer(usize),
    /// The shared FX, from Part 6's SENDS.
    Fx,
    /// A SETTINGS leaf, DEMO's among them, by its index in `leaves()`.
    Leaf(usize),
}

impl Context {
    fn chain(self) -> &'static ChainDef2 {
        match self {
            Context::Part(e) => chain_def_for(e),
            Context::Formant => &ALGO_FORMANT_CHAIN,
            Context::Mixer(_) | Context::Fx => &MIXER_CHANNEL_CHAIN,
            Context::Leaf(i) => leaves()[i].of.chain(),
        }
    }

    /// The nodes this context owns on its chain.
    fn owns(self, node: usize) -> bool {
        match self {
            Context::Mixer(_) => node == MIXER_PART || node == MIXER_HOME,
            Context::Fx => node > MIXER_HOME,
            _ => true,
        }
    }

    /// Drive the UI to `node`, `sub` through the real controls.
    fn reach(self, ui: &mut UiState, node: usize, sub: usize) {
        match self {
            Context::Part(_) | Context::Formant => {
                if let Context::Formant = self {
                    // The last page's encoders may have turned every FRM away.
                    let sound = &mut ui.project_mut().edit_part(PartId::ALL[0]).sound;
                    let _ = sound
                        .params
                        .algo_mut()
                        .expect("an ALGO Sound")
                        .try_set_kind(0, OpKind::Formant);
                }
                feed(ui, Input::press(ButtonId::B2));
                feed(ui, Input::press(ButtonId::B1));
                for _ in 0..self.chain().len() {
                    feed(ui, Input::press(ButtonId::Minus));
                }
                plus(ui, node);
            }
            Context::Mixer(n) => {
                // From outside its last place, the mixer opens on SENDS.
                tap(ui, ButtonId::Menu);
                feed(ui, Input::chord(ButtonId::Mix, B[n]));
                if node == MIXER_PART {
                    feed(ui, Input::press(ButtonId::Minus));
                }
            }
            Context::Fx => {
                // MORE 2 holds HALL's DENSITY; under another TYPE, EDIT
                // goes round past it (private #637). The last page's encoders may
                // have turned TYPE away.
                let more2 = self.chain().active_def(node, sub).map(|d| d.id)
                    == Some(chimera_core::ui::block_registry::EFX_MORE2.id);
                if more2 {
                    ui.project_mut().edit_fx().reverb.kind =
                        chimera_core::dsp::reverb::ReverbType::Hall;
                }
                to_fx(ui, node)
            }
            Context::Leaf(i) => to_leaf(ui, &leaves()[i].labels),
        }
        for _ in 0..sub {
            feed(ui, Input::press(ButtonId::Edit));
        }
        let def = self.chain().active_def(node, sub).unwrap();
        assert_eq!(page_def_id(ui), def.id, "{self:?} reached {}", def.name);
    }

    fn start(self, text: TextSize) -> UiState {
        let mut ui = crate::screen::stack_ui();
        set_text(&mut ui, text);
        match self {
            Context::Part(engine) => load_init(&mut ui, engine),
            Context::Formant => {
                load_init(&mut ui, EngineType::Algo);
                let sound = &mut ui.project_mut().edit_part(PartId::ALL[0]).sound;
                sound
                    .params
                    .algo_mut()
                    .expect("an ALGO Sound")
                    .try_set_kind(0, OpKind::Formant)
                    .unwrap();
            }
            _ => {}
        }
        ui
    }
}

fn plus(ui: &mut UiState, n: usize) {
    for _ in 0..n {
        feed(ui, Input::press(ButtonId::Plus));
    }
}

/// One UiState under test, a framebuffer only ever updated by
/// `render_dirty`, and counters.
struct Walk {
    ui: UiState,
    dirty: Fb,
    frames: usize,
    tick: usize,
    load_pct: u8,
    frames_per_step: usize,
}

impl Walk {
    fn new(ctx: Context, frames_per_step: usize, text: TextSize) -> Self {
        overflow::take();
        Self {
            ui: ctx.start(text),
            dirty: Fb::new(),
            frames: 0,
            tick: 0,
            load_pct: 0,
            frames_per_step,
        }
    }

    /// The fixture's waveform, shifted each frame so the live output moves.
    fn scope(&self) -> [f32; SCOPE_LEN] {
        let base = scope_fixture();
        core::array::from_fn(|i| base[(i + self.tick * 7) % SCOPE_LEN])
    }

    /// Several frames: advance the lerps, render dirty and full, compare.
    fn frames(&mut self, what: &str) {
        for _ in 0..self.frames_per_step {
            self.ui.update(UiTick::for_test());
            let scope = self.scope();
            let perf = PerfStats {
                audio_load_pct: self.load_pct,
                ..PerfStats::zero()
            };
            self.ui
                .render_dirty_with_scope(&mut self.dirty, &perf, &scope);
            let mut full = Fb::new();
            self.ui.render_with_scope(&mut full, &perf, &scope);
            let page = format!("{:?}", self.ui.location());
            let spills = overflow::take();
            assert!(
                spills.is_empty(),
                "{what} on {page}: LARGE text left its slot (first 64 shown):\n{}",
                spills.join("\n")
            );
            assert_eq!(full.oob, 0, "{what} on {page}: full render drew off screen");
            assert_eq!(
                self.dirty.oob, 0,
                "{what} on {page}: dirty render drew off screen"
            );
            if self.dirty.px != full.px {
                let y = (0..H)
                    .find(|&y| self.dirty.px[y * W..(y + 1) * W] != full.px[y * W..(y + 1) * W])
                    .unwrap();
                panic!(
                    "{what} on {page} (frame {}): dirty render != full render, first at row {y}",
                    self.frames
                );
            }
            self.frames += 1;
            self.tick += 1;
        }
    }

    fn step(&mut self, input: Input, what: &str) {
        feed(&mut self.ui, input);
        self.frames(what);
    }

    /// Drive the current page: prime it, every encoder in `encoders` to both
    /// extremes, then the three audio loads.
    fn exercise(&mut self, encoders: &[EncoderId]) {
        self.frames("arrive");
        self.step(Input::chord(ButtonId::Mix, ButtonId::Plus), "prime");
        for &e in encoders {
            self.step(Input::turn(e, 127), "encoder max");
            self.step(Input::turn(e, -127), "encoder toward min");
            self.step(Input::turn(e, -127), "encoder min");
        }
        for pct in [0, 65, 85] {
            self.load_pct = pct;
            self.frames("audio load");
        }
        self.load_pct = 0;
    }
}

/// Visit every node and sub-page `ctx` owns (or only those `keep`
/// accepts), exercising each. Returns the frames rendered.
fn walk(
    ctx: Context,
    frames_per_step: usize,
    encoders: &[EncoderId],
    keep: impl Fn(usize, usize) -> bool,
) -> usize {
    walk_at(TextSize::Normal, ctx, frames_per_step, encoders, keep)
}

/// `walk` with TEXT SIZE at `text`.
fn walk_at(
    text: TextSize,
    ctx: Context,
    frames_per_step: usize,
    encoders: &[EncoderId],
    keep: impl Fn(usize, usize) -> bool,
) -> usize {
    let mut w = Walk::new(ctx, frames_per_step, text);
    for (node, block) in ctx.chain().blocks.iter().enumerate() {
        for sub in 0..block.sub_page_count().max(1) {
            if !ctx.owns(node) || !keep(node, sub) {
                continue;
            }
            ctx.reach(&mut w.ui, node, sub);
            w.exercise(encoders);
        }
    }
    w.frames
}

/// Every page reached by PLUS and EDIT alone, rendered on arrival before any
/// encoder moves (private #78): pages that differ only by their def must still
/// redraw. Returns the frames rendered.
fn arrive_untouched(ctx: Context, frames_per_step: usize) -> usize {
    arrive_untouched_at(TextSize::Normal, ctx, frames_per_step)
}

/// `arrive_untouched` with TEXT SIZE at `text`.
fn arrive_untouched_at(text: TextSize, ctx: Context, frames_per_step: usize) -> usize {
    let mut w = Walk::new(ctx, frames_per_step, text);
    for (node, block) in ctx.chain().blocks.iter().enumerate() {
        if !ctx.owns(node) {
            continue;
        }
        ctx.reach(&mut w.ui, node, 0);
        w.frames("arrive, untouched");
        for _ in 1..block.sub_page_count().max(1) {
            w.step(Input::press(ButtonId::Edit), "EDIT, untouched");
        }
    }
    w.frames
}

fn every_context() -> Vec<Context> {
    let mut all: Vec<Context> = EngineType::ALL
        .iter()
        .map(|&engine| Context::Part(engine))
        .collect();
    all.push(Context::Formant);
    all.extend((0..6).map(Context::Mixer));
    all.push(Context::Fx);
    all.extend((0..leaves().len()).map(Context::Leaf));
    all
}

#[test]
#[ignore = "slow: run with --ignored"]
fn every_page_walk() {
    let t = std::time::Instant::now();
    let mut frames = 0;
    for ctx in every_context() {
        frames += arrive_untouched(ctx, 4);
        frames += walk(ctx, 4, &ENCODERS, |_, _| true);
    }
    println!(
        "all-pages walk: {frames} frames, dirty == full, 0 off-screen writes, {:.1?}",
        t.elapsed()
    );
}

/// A trimmed walk: the Algo chain (CellGrid, BigViz filter and envelope, the matrix),
/// the Mixer on Part 1, the FX, the first DEMO page and THEME; two encoders,
/// two frames per step.
#[test]
fn representative_pages_walk() {
    let enc = [EncoderId::A, EncoderId::E];
    walk(Context::Part(EngineType::Algo), 2, &enc, |_, sub| {
        sub <= 1 || sub >= 13
    });
    walk(Context::Formant, 2, &enc, |_, sub| sub <= 2 || sub >= 14);
    walk(Context::Mixer(0), 2, &enc, |_, _| true);
    walk(Context::Fx, 2, &enc, |_, sub| sub == 0);
    let leaf =
        |labels: &[&str]| Context::Leaf(leaves().iter().position(|l| l.labels == labels).unwrap());
    if cfg!(debug_assertions) {
        walk(
            leaf(&["SYSTEM", "DIAGNOSTICS", "DEMO", "WAV"]),
            2,
            &enc,
            |_, _| true,
        );
    }
    walk(leaf(&["PERSONALIZE", "THEME"]), 2, &enc, |_, _| true);
    for ctx in every_context() {
        arrive_untouched(ctx, 1);
    }
}

/// Every page at LARGE, driven as `every_page_walk` drives them.
#[test]
#[ignore = "slow: run with --ignored"]
fn every_page_walk_large() {
    let mut frames = 0;
    for ctx in every_context() {
        frames += arrive_untouched_at(TextSize::Large, ctx, 4);
        frames += walk_at(TextSize::Large, ctx, 4, &ENCODERS, |_, _| true);
    }
    println!("LARGE walk: {frames} frames, no text out of its slot");
}

/// Every page arrived at with TEXT SIZE LARGE, and the representative
/// pages driven: no LARGE text leaves its slot, dirty == full, nothing
/// off screen (ADR 0154).
#[test]
fn representative_pages_walk_large() {
    let enc = [EncoderId::A, EncoderId::E];
    let large = TextSize::Large;
    walk_at(large, Context::Part(EngineType::Algo), 2, &enc, |_, sub| {
        sub <= 1 || sub >= 13
    });
    for e in [EngineType::Modal, EngineType::Va] {
        walk_at(large, Context::Part(e), 1, &enc, |_, sub| sub == 0);
    }
    walk_at(large, Context::Mixer(0), 2, &enc, |_, _| true);
    walk_at(large, Context::Fx, 2, &enc, |_, sub| sub == 0);
    for ctx in every_context() {
        arrive_untouched_at(large, ctx, 1);
    }
}

/// Every SETTINGS list and leaf at LARGE, the bar on each row in turn: no
/// LARGE text leaves its slot, nothing off screen.
#[test]
fn every_settings_screen_large() {
    let (perf, scope, audio) = (PerfStats::zero(), scope_fixture(), audio_fixture());
    let mut ui = crate::screen::stack_ui();
    set_text(&mut ui, TextSize::Large);
    overflow::take();
    for node in tree() {
        to_leaf(&mut ui, &node.labels);
        // More than the longest list: PLUS stops on the last row.
        for row in 0..16 {
            settle(&mut ui);
            let mut fb = Fb::new();
            ui.render_with_audio(&mut fb, &perf, Some(&audio), &scope);
            let spills = overflow::take();
            assert!(
                spills.is_empty(),
                "{} row {row}: LARGE text left its slot:\n{}",
                node.name(),
                spills.join("\n")
            );
            assert_eq!(fb.oob, 0, "{} drew off screen", node.name());
            feed(&mut ui, Input::press(ButtonId::Plus));
        }
    }
}

/// Each SETTINGS leaf redraws on arrival from another (private #69): they share a
/// layout and some read no values, so only their def tells them apart.
#[test]
fn settings_leaves_redraw_on_arrival() {
    let (perf, scope, audio) = (PerfStats::zero(), scope_fixture(), audio_fixture());
    let mut ui = crate::screen::stack_ui();
    let mut fb = Fb::new();
    for leaf in leaves() {
        to_leaf(&mut ui, &leaf.labels);
        settle(&mut ui);
        ui.render_dirty_with_audio(&mut fb, &perf, Some(&audio), &scope);
        let mut full = Fb::new();
        ui.render_with_audio(&mut full, &perf, Some(&audio), &scope);
        assert!(fb.px == full.px, "{}", leaf.name());
    }
}
