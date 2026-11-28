// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// `AudioStats` fixture for AUDIO LOAD's and ABOUT's goldens and tests.
pub fn audio_fixture() -> AudioStats {
    let mut s = AudioStats::new(
        SiliconRev::V,
        chimera_core::board::BoardId::Lqfp176,
        480_000_000,
        ResetCause::Watchdog,
    );
    s.load_avg = 23;
    s.load_peak = 41;
    s.overruns = 2;
    s.desyncs = 1;
    s.drops[..2].copy_from_slice(&[0, 3]);
    s.sources = 2;
    s.stack_used = 12_000;
    s
}

/// THEME's PAGES at `pages`.
pub fn set_pages(ui: &mut UiState, pages: chimera_core::ui::theme_settings::Pages) {
    let t = ui.theme();
    ui.set_theme(chimera_core::ui::theme_settings::ThemeSettings { pages, ..t });
}

/// Two long user names in the pool, the browser open on the first.
pub(super) fn long_names(ui: &mut UiState) {
    for (slot, name, engine) in [
        (0, "CATHEDRAL ORGANS", EngineType::Algo),
        (1, "SUBMERGED STRING", EngineType::Modal),
    ] {
        let mut s = Sound::init(engine);
        s.name = chimera_core::name::Name::new(name).unwrap();
        ui.project_mut().pool_store(SlotId::ALL[slot], &s).unwrap();
    }
    feed(ui, Input::chord(ButtonId::Edit, ButtonId::B1));
    feed(ui, Input::turn(EncoderId::A, 0));
}

/// TEXT SIZE LARGE, set after a case's keys: each large case is its
/// NORMAL golden's screen, a size up.
pub(super) fn large(ui: &mut UiState) {
    set_text(ui, chimera_core::ui::theme::TextSize::Large);
}

/// TEXT SIZE at `text` (ADR 0154).
pub fn set_text(ui: &mut UiState, text: chimera_core::ui::theme::TextSize) {
    let t = ui.theme();
    ui.set_theme(chimera_core::ui::theme_settings::ThemeSettings { text, ..t });
}

/// A fresh UI under STACK: ADR 0081's keys, EDIT down and SEQ up, which
/// the suites walk pages with (ROW flips them, ADR 0145).
pub fn stack_ui() -> UiState {
    let mut ui = UiState::new();
    stack_map(&mut ui);
    ui
}

/// The map as the goldens before ROW drew it.
pub fn stack_map(ui: &mut UiState) {
    set_pages(ui, chimera_core::ui::theme_settings::Pages::Stack);
}

/// Build case `name`'s screen: a fresh UiState, the case's input, settled lerps.
pub fn ui_for(name: &str) -> UiState {
    let (_, setup) = CASES
        .iter()
        .find(|c| c.0 == name)
        .unwrap_or_else(|| panic!("no case {name}"));
    let mut ui = UiState::new();
    // The LFO page's playhead from a view no audio publishes: parked.
    static QUIET: chimera_core::instrument::LfoView = chimera_core::instrument::LfoView::new();
    ui.hear_lfo(&QUIET);
    // PIT's tuner from no note, whatever another test plays.
    ui.hear_note(chimera_core::project::PartId::ALL[0], None, false);
    // Recorded under STACK (ADR 0145); a `row_` case sets ROW itself.
    stack_map(&mut ui);
    setup(&mut ui);
    settle(&mut ui);
    if let Some(&(_, clip)) = LEDS.iter().find(|l| l.0 == name) {
        ui.show_clip(clip);
    }
    ui
}

/// Overlays the goldens lock, each drawn alone on a blank screen: on the
/// device it lands on whatever the last frame left.
pub const OVERLAYS: &[(&str, Overlay)] = &[
    ("busy", Overlay::Busy),
    ("toast_saved", Overlay::Toast("SAVED")),
    ("toast_exfat", Overlay::Toast("CARD IS EXFAT: FORMAT FAT32")),
    ("installing", Overlay::Installing("0.2.0 02e440e2")),
    ("installing_writing", Overlay::Writing("0.2.0 02e440e2")),
    (
        "install_refused",
        Overlay::Refused(chimera_image::Slot::Mixer),
    ),
];

/// The two faces of the one overlay component.
#[derive(Clone, Copy, Debug)]
pub enum Overlay {
    Busy,
    Toast(&'static str),
    /// Bank 2's install, the whole screen, with the version it installs.
    Installing(&'static str),
    /// The same, its phase line at WRITING.
    Writing(&'static str),
    /// The install refused: the slot holds other code.
    Refused(chimera_image::Slot),
}

/// Every case name: the screens, then the overlays.
pub fn case_names() -> impl Iterator<Item = &'static str> {
    CASES
        .iter()
        .map(|c| c.0)
        .chain(OVERLAYS.iter().map(|o| o.0))
}

/// Overlay `o` on a blank screen, and the band it reports.
pub fn render_overlay(o: Overlay) -> (Fb, (u16, u16)) {
    let mut fb = Fb::new();
    let band = match o {
        Overlay::Busy => draw_busy(&mut fb),
        Overlay::Toast(text) => draw_toast(&mut fb, text),
        Overlay::Installing(line) => {
            chimera_core::ui::installing::draw(&mut fb, line);
            (0, chimera_hal::SCREEN_HEIGHT)
        }
        Overlay::Writing(line) => {
            use chimera_core::ui::installing;
            installing::draw(&mut fb, line);
            installing::phase(&mut fb, chimera_image::Phase::Writing);
            (0, chimera_hal::SCREEN_HEIGHT)
        }
        Overlay::Refused(slot) => {
            chimera_core::ui::installing::refused(&mut fb, slot);
            (0, chimera_hal::SCREEN_HEIGHT)
        }
    };
    (fb, band)
}

/// Full render of case `name`.
pub fn render(name: &str) -> Fb {
    // The audio's process-wide state a screen reads (the held keys, PRT's
    // meters and their watch, ADR 0293): one case at a time, each from
    // rest, whatever ran before or beside it.
    static GLOBALS: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _g = GLOBALS.lock().unwrap_or_else(|e| e.into_inner());
    chimera_core::played::clear_held();
    chimera_core::part_peaks::watch(chimera_core::part_peaks::Watch::Down);
    for m in &chimera_core::part_peaks::PART_PEAKS {
        m.take();
    }
    if let Some(&(_, label)) = OVERLAYS.iter().find(|o| o.0 == name) {
        let (fb, _) = render_overlay(label);
        fb.dump(name);
        return fb;
    }
    let fb = render_ui(&ui_for(name));
    fb.dump(name);
    fb
}

/// Full render of `ui` with the goldens' audio and scope fixtures.
/// Whether the first cell's value line lights `text`'s pixels and no
/// others, a column wide.
#[allow(dead_code)]
pub fn first_cell_reads(shot: &Fb, text: &str) -> bool {
    cell_reads(shot, 0, text)
}

/// Whether cell `col` of the top row reads `text` exactly, in its value's
/// place.
pub fn cell_reads(shot: &Fb, col: i32, text: &str) -> bool {
    use chimera_core::ui::theme::{CELL_COL_W, CELL_LABEL_Y, CELL_ROW_H, CELL_VALUE_DY, MARGIN_X};
    // Cells 3 to 5 are the second row's.
    let x = MARGIN_X + (col % 3) * CELL_COL_W;
    reads_at(
        shot,
        text,
        x,
        CELL_LABEL_Y + CELL_VALUE_DY + (col / 3) * CELL_ROW_H,
        CELL_COL_W - 4,
        0,
    )
}

/// Whether the focus band's value reads `text` at the status size (a
/// value too wide for the numerals: `NEEDS UPDATE`).
pub fn band_reads(shot: &Fb, text: &str) -> bool {
    use chimera_core::ui::theme::{FOCUS_VALUE_Y, LABEL_TRACKING, MARGIN_X, SCREEN_W};
    reads_at(
        shot,
        text,
        MARGIN_X,
        FOCUS_VALUE_Y,
        SCREEN_W - 2 * MARGIN_X,
        LABEL_TRACKING,
    )
}

/// `text` in the value font at `(x, y)`: every row it lights, across
/// `x..x + w`, lit in `shot` exactly where it is.
fn reads_at(shot: &Fb, text: &str, x: i32, y: i32, w: i32, tracking: i32) -> bool {
    use chimera_core::ui::theme::{BG, FONT_VALUE, INK, SCREEN_H};
    let mut want = Fb::new();
    chimera_core::ui::draw::text_tracked(&mut want, &FONT_VALUE, text, x, y, INK, tracking);
    let cols = x..x + w;
    let lit = |x, y| want.at(x, y) != Rgb565::BLACK;
    (0..SCREEN_H)
        .filter(|&y| cols.clone().any(|x| lit(x, y)))
        .all(|y| cols.clone().all(|x| (shot.at(x, y) != BG) == lit(x, y)))
}

pub fn render_ui(ui: &UiState) -> Fb {
    let mut fb = Fb::new();
    ui.render_with_audio(
        &mut fb,
        &PerfStats::zero(),
        Some(&audio_fixture()),
        &scope_fixture(),
    );
    fb
}

/// Render case `name` through `render_dirty` from a fresh region set.
pub fn render_dirty(name: &str) -> Fb {
    let mut ui = ui_for(name);
    let mut fb = Fb::new();
    ui.render_dirty_with_audio(
        &mut fb,
        &PerfStats::zero(),
        Some(&audio_fixture()),
        &scope_fixture(),
    );
    fb
}
