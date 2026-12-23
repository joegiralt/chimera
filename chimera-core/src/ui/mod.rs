// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

pub mod about_page;
pub mod alg_layout;
pub mod animation;
pub mod audio_page;
pub mod block_def;
pub mod block_registry;
pub mod browser;
pub mod builtin_cc;
pub mod busy;
pub mod cc;
pub mod cell_text;
pub mod components;
pub mod delay_sync;
pub mod draw;
pub mod dungeon_map;
pub(crate) mod ed_cue;
pub mod feel;
pub mod file_buf;
pub mod filter_panel;
pub mod fmt;
pub mod focus;
pub mod fx_panel;
pub mod glyph;
pub mod held;
pub mod hint;
pub mod hold;
pub mod installing;
pub mod jog;
pub mod kit_band;
pub mod kit_groups;
pub mod learn;
pub mod led;
pub mod lfo_glyph;
pub mod library;
pub mod meter;
pub mod midi;
pub mod param_dump;
pub mod param_out;
pub mod part_meter;
pub use chimera_engine::midi_settings;
pub mod mod_grid;
pub mod mod_panel;
pub mod nav;
pub mod notes;
pub mod onset;
pub mod op_page;
pub mod orbit;
pub mod page;
pub mod part_page;
pub mod part_voices;
pub mod perf;
pub mod pit_tuner;
// SMART EQ's band (ADR 0296): the paint bank 2's, the view bank 1's.
pub mod smart_eq;
pub mod smart_view;
// MIDI MAP's pointing (ADR 0288): bank 2's, an S4 group.
#[cfg(feature = "midi-map")]
pub mod pointing;
pub mod pool_page;
pub mod push;
pub mod region;
pub mod renderer;
pub mod reverb_panel;
pub mod saver;
pub mod settings;
pub mod source_cell;
pub mod splash;
pub mod tape_glyph;
pub mod tape_strip;
pub mod theme;
pub mod theme_settings;
pub mod tuning;
pub mod tuning_walk;
pub mod turns;
pub mod view;
pub mod viz;
pub(crate) mod walk;

mod blocks;
mod edits;
mod input;
mod keys;
mod modal_input;
mod orbit_input;
mod page_state;
mod part_actions;
mod passes;
mod place;
mod prime;
mod project_io;
mod prompts;
mod render;
mod system;
mod update;

use core::mem::MaybeUninit;
use core::ptr::addr_of_mut;

use crate::storage::Card;

use crate::addr::{BlockRef, Op, ParamAddr};
use crate::boot::RomDfu;
use crate::dsp::algo::engine::FormantView;
use crate::dsp::lfo::Lfo;
use crate::dsp::reverb::KnobMemory;
use crate::dsp::tape_engine::{Heads, TapeEngineParams};
use crate::in_place::uninit_at;
use crate::instrument::{LfoView, PartHeads};
use crate::project::Kits;
use crate::project::arena::ArenaWriter;
use crate::project::{Line, PartId, PartSet, Project, StatusCache, TemplateCrc};
use crate::storage::SourceRef;

/// SCRUB's FINGER: the address DECK's POSITION cell edits.
const SCRUB_FINGER: ParamAddr = ParamAddr::new(BlockRef::TapeEngine, TapeEngineParams::POSITION);
use crate::randomize::Randomize;
use block_def::BlockDef;
use block_def::VizType;
use blocks::UiRead;
use hold::HoldGates;
pub(crate) use input::list_turn;
use midi_settings::MidiSettings;
use mod_grid::MatrixState;
use nav::{Location, Recall};
use page::{PageKey, PageLayout};
use page_state::page_values;
use place::{nav_cx, page_def};
pub use prime::PrimeStatus;
use renderer::Renderer;
use settings::Modal;
use settings::job::Job;
use settings::listing::Listing;
use settings::replace::said::Said;
use theme_settings::{AlgoFirst, ThemeSettings};
use view::SlotCtx;

/// What lists, Screens and the Sound rung show for a page: six empty
/// slots, under an id no chain uses (`no_page_id_is_reserved`).
pub static NO_PAGE: BlockDef = BlockDef {
    id: NO_PAGE_ID,
    name: "",
    short: "",
    layout: PageLayout::CellGrid,
    viz: VizType::None,
    params: [block_def::ParamSlot::EMPTY; 6],
};
/// No page has it: `focus` keeps no slot for it.
pub const NO_PAGE_ID: u16 = u16::MAX;

/// The boot's toast once the sweep stopped for doubts.
pub const SWEEP_STOPPED: &str = "CARD NEEDS A CHECK: SWEEP OFF";

/// Top-level UI state. Owns navigation, parameters, and display animation.
/// Portable across desktop and hardware — only depends on HAL traits.
pub struct UiState {
    /// Where the UI is (ADR 0066).
    loc: Location,
    /// What leaving a place remembers.
    recall: Recall,
    /// MENU and SEQ: tap on release, hold at `hold::HOLD_MS`.
    gates: HoldGates,
    /// A SETTINGS list's first row shown.
    list_first: u8,
    /// The pool, the Parts and the FX: what a project file holds.
    project: Project,
    /// NEW's CRC, computed when the project was built.
    template: TemplateCrc,
    pub active_part: PartId,
    pub renderer: Renderer,
    pub matrix_state: MatrixState,
    /// Set on every move, and when the project is replaced:
    /// `render_dirty_with_scope` redraws the Sound rung's browser only
    /// then, and clears the flag once flushed (#7).
    browser_dirty: bool,
    /// MIX is down this frame: a mixer cell's band says its PART jump in
    /// place of the fine turn (ADR 0279).
    mix_held: bool,
    page: PageKey,
    /// Selected operator — one global selection, as before (spec §5).
    sel_op: Op,
    /// The selected pad's route the route cells edit: one selection, the
    /// UI's, never saved (ADR 0269).
    sel_route: crate::dsp::drum::sound::RouteId,
    /// PRISM's selected tone the tone pages edit: one selection, the
    /// UI's, never saved, as the operator's.
    sel_tone: crate::addr::Tone,
    region_set: region::RegionSet,
    /// Last-touched slot per page: the focus band and MIX + Plus/Minus.
    focus: focus::FocusMemory,
    /// Display-side LFO for animating modulated parameters
    display_lfos: [Lfo; 3],
    /// The last MIX+PLUS outcome; `None` once retired (private issue #21).
    prime_status: Option<PrimeStatus>,
    /// A WAVE or ALG choice the budget refused, shown dimmed (ADR 0151).
    held: Option<(PartId, held::Held)>,
    /// A save the pool had no room for, in the browser's band until the
    /// next input (ADR 0017's convention).
    refusal: Option<Line>,
    /// SETTINGS › THEME; boot sets it from SYSTEM (`set_theme`).
    theme: ThemeSettings,
    /// ALGO PAGES' FIRST as the Parts' chains are laid out now: the
    /// theme's, taken up by `order_pages` (ADR 0300).
    algo_first: AlgoFirst,
    /// SETTINGS › MIDI CONFIG's SYNC; boot sets it from SYSTEM (`set_midi`).
    midi: MidiSettings,
    /// SETTINGS › PART › RANDOMIZE's amounts and seed: never stored.
    random: Randomize,
    /// RANDOMIZE's base kit on a DRUM Part (ADR 0372): never stored.
    kit_base: Option<crate::randomize::KitBase>,
    /// The screensaver's idle timer, whether it has been drawn since the
    /// screen last woke, and the frames since it last redrew.
    idle: saver::Idle,
    saver_drawn: bool,
    saver_frames: u8,
    /// What the last card operation said, for a moment.
    toast: busy::ToastTimer,
    /// `project_status`, refreshed by `handle_input` and `update` inside
    /// SETTINGS; render only reads it.
    status: StatusCache,
    /// Animation phase for the renderer.
    clock: animation::UiClock,
    /// A prompt or NAMING: while open it takes every key but B*n*.
    modal: Option<Modal>,
    /// The card's projects, as LOAD and MANAGE show them.
    listing: Listing,
    /// Card work for `card_work`, at most one a frame.
    job: Option<Job>,
    /// The card as `sync_system` last saw it, for ABOUT.
    card: Card,
    /// Bank 2 as the boot judged it; `None` where there is none (the
    /// desktop).
    bank2: Option<crate::bank2::Bank2Status>,
    /// ORBIT's transport and the runner's last view.
    orbit: orbit::OrbitUi,
    /// The front-panel LED: ORBIT's beat.
    led: led::Led,
    /// OS UPGRADE's yes, until the shell takes it.
    dfu: Option<Said<RomDfu>>,
    /// SCRUB's FINGER: the active Part's reel, turned and let go.
    jog: jog::Jog,
    /// Each encoder's push, under SYSTEM's PUSH ENCODERS (ADR 0140).
    pushes: [push::Push; chimera_hal::NUM_ENCODERS],
    /// TAPE's strip: the source its overview is of (`None`: none held),
    /// the overview, the heads read each frame, and where from: the
    /// audio's (`instrument::HEADS`) but in tests.
    strip_of: Option<SourceRef>,
    overview: tape_strip::Overview,
    heads: Heads,
    heads_from: &'static PartHeads,
    /// An LFO page's playhead (ADR 0177): its slot's newest voice on the
    /// active Part, read each frame, and where from: the audio's
    /// (`instrument::LFO_VIEW`) but in tests.
    lfo_head: Option<lfo_glyph::Head>,
    lfo_from: &'static LfoView,
    /// PIT's tuner: each Part's last note and the corner (ADR 0201).
    tuner: pit_tuner::Tuner,
    /// The edited Part's newest voice's formant view, as the audio last
    /// published it: what an OP page's band draws.
    formant: FormantView,
    /// TAPE's SOURCE cell: the card's rows, the heads, a load, the
    /// per-source memory.
    src: source_cell::SourceCell,
    /// The Sound rung's LIBRARY tab: its page, and a load in flight.
    lib: library::LibState,
    /// Each Part's filter LEVEL LED: its meter, held and falling.
    clip: [ClipHold; crate::hw::MAX_PARTS],
    /// MIXER › PRT's meters and key marks (ADR 0293): bank 2's to step.
    meters: part_meter::PartMeters,
    /// The Parts with a voice sounding, as the audio last published.
    live: PartSet,
    /// Each reverb TYPE's knobs as last left: a TYPE nudge away and back
    /// loses nothing. RAM only; a project load clears it.
    rev_knobs: KnobMemory,
    /// Bindings' state (`ui::midi`): in AXI, lent once.
    cc: &'static mut cc::MidiSlot,
    /// MIX+SEQ's MIDI learn (spec § 4).
    learn: learn::Learn,
    /// Each Part's TUNING its table plays, and a turn waiting (`ui::tuning`).
    tuned: tuning::Tuned,
}

/// How long the LEVEL LED takes to fall from a peak to dark.
pub const CLIP_FALL_MS: u16 = 150;

/// The LEVEL LED's fill (filter-types spec § 2, H1): a peak is held, then
/// falls linearly to 0 over `CLIP_FALL_MS`; a reading under the falling
/// fill doesn't cut it short.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ClipHold {
    /// The last peak, 0..=1.
    v: f32,
    /// Ms since it.
    held: u16,
}

impl ClipHold {
    /// `dt_ms` on, then the meter's reading (`ClipMeter::take`): the fill.
    pub fn step(&mut self, meter: f32, dt_ms: u16) -> f32 {
        self.held = self.held.saturating_add(dt_ms);
        if meter > 0.0 && meter >= self.fill() {
            *self = ClipHold {
                v: meter.min(1.0),
                held: 0,
            };
        }
        self.fill()
    }

    /// 0..=1: the peak less its fall so far.
    pub fn fill(&self) -> f32 {
        let left = CLIP_FALL_MS.saturating_sub(self.held);
        self.v * f32::from(left) / f32::from(CLIP_FALL_MS)
    }

    /// Drawn: a peak whose fall hasn't ended.
    pub fn lit(&self) -> bool {
        self.fill() > 0.0
    }
}

crate::in_place::field_list!(UiState => UiState {
    loc,
    recall,
    gates,
    list_first,
    project,
    template,
    active_part,
    renderer,
    matrix_state,
    browser_dirty,
    mix_held,
    page,
    sel_op,
    sel_route,
    sel_tone,
    region_set,
    focus,
    display_lfos,
    prime_status,
    held,
    refusal,
    theme,
    algo_first,
    midi,
    random,
    kit_base,
    idle,
    saver_drawn,
    saver_frames,
    toast,
    status,
    clock,
    modal,
    listing,
    job,
    card,
    bank2,
    orbit,
    led,
    dfu,
    jog,
    pushes,
    strip_of,
    overview,
    heads,
    heads_from,
    lfo_head,
    lfo_from,
    tuner,
    formant,
    src,
    lib,
    clip,
    meters,
    live,
    rev_knobs,
    cc,
    learn,
    tuned,
});

#[cfg(any(test, feature = "test-support"))]
impl Default for UiState {
    fn default() -> Self {
        Self::new()
    }
}

impl UiState {
    /// On an arena of its own, leaked (host tests).
    #[cfg(any(test, feature = "test-support"))]
    pub fn new() -> Self {
        Self::with_arena(ArenaWriter::leaked(), Kits::leaked())
    }

    /// By value, its pool's Sounds in `arena`, its Parts' kits in `kits`:
    /// the desktop's. Host only: the chip builds its state in place
    /// (`init_in_place`).
    #[cfg(not(target_os = "none"))]
    pub fn with_arena(arena: ArenaWriter, kits: &'static mut Kits) -> Self {
        // SAFETY: `init_in_place` writes every field of the slot.
        unsafe { crate::in_place::by_value(|s| Self::init_in_place(s, arena, kits)) }
    }

    // In place so the state never passes through the firmware's stack.
    pub fn init_in_place<'a>(
        slot: &'a mut MaybeUninit<Self>,
        arena: ArenaWriter,
        kits: &'static mut Kits,
    ) -> &'a mut Self {
        let p = slot.as_mut_ptr();
        // SAFETY: `p` is valid and unaliased; the project is built in
        // place before it is borrowed, and every other field is written
        // once, all before `assume_init_mut`.
        unsafe {
            let template =
                Project::init_in_place(uninit_at(addr_of_mut!((*p).project)), arena, kits);
            let project = &mut *addr_of_mut!((*p).project);
            let cx = nav_cx(project, ThemeSettings::DEFAULT.algo_first);
            let loc = Location::home(&cx);
            let def = page_def(loc, &cx);
            let page = PageKey::from_location(loc, def, Op::A);
            let mut renderer = Renderer::new();
            let theme = ThemeSettings::DEFAULT;
            let midi = MidiSettings::DEFAULT;
            let read = UiRead {
                project,
                part: PartId::ALL[0],
                theme: &theme,
                midi: &midi,
                random: &Randomize::DEFAULT,
            };
            renderer.snap_to_current(page_values(page, def, &read, &SlotCtx::read(&read, Op::A)));
            addr_of_mut!((*p).loc).write(loc);
            addr_of_mut!((*p).recall).write(Recall::new());
            addr_of_mut!((*p).gates).write(HoldGates::new());
            addr_of_mut!((*p).list_first).write(0);
            addr_of_mut!((*p).template).write(template);
            addr_of_mut!((*p).active_part).write(PartId::ALL[0]);
            addr_of_mut!((*p).renderer).write(renderer);
            addr_of_mut!((*p).matrix_state).write(MatrixState::new());
            addr_of_mut!((*p).jog).write(jog::Jog::new());
            addr_of_mut!((*p).pushes).write([push::Push::default(); chimera_hal::NUM_ENCODERS]);
            addr_of_mut!((*p).strip_of).write(None);
            addr_of_mut!((*p).overview).write(tape_strip::Overview::EMPTY);
            addr_of_mut!((*p).heads).write(Heads::NONE);
            addr_of_mut!((*p).heads_from).write(&crate::instrument::HEADS);
            addr_of_mut!((*p).lfo_head).write(None);
            addr_of_mut!((*p).lfo_from).write(&crate::instrument::LFO_VIEW);
            addr_of_mut!((*p).tuner).write(pit_tuner::Tuner::NEW);
            addr_of_mut!((*p).formant).write(FormantView::NONE);
            addr_of_mut!((*p).src).write(source_cell::SourceCell::NEW);
            library::LibState::init_in_place(uninit_at(addr_of_mut!((*p).lib)));
            addr_of_mut!((*p).browser_dirty).write(false);
            addr_of_mut!((*p).mix_held).write(false);
            addr_of_mut!((*p).page).write(page);
            addr_of_mut!((*p).sel_op).write(Op::A);
            addr_of_mut!((*p).sel_route).write(crate::dsp::drum::sound::RouteId::ALL[0]);
            addr_of_mut!((*p).sel_tone).write(crate::addr::Tone::A);
            addr_of_mut!((*p).region_set).write(region::RegionSet::new());
            addr_of_mut!((*p).focus).write(focus::FocusMemory::new());
            addr_of_mut!((*p).display_lfos).write([Lfo::new(); 3]);
            addr_of_mut!((*p).prime_status).write(None);
            addr_of_mut!((*p).held).write(None);
            addr_of_mut!((*p).refusal).write(None);
            addr_of_mut!((*p).theme).write(theme);
            addr_of_mut!((*p).algo_first).write(theme.algo_first);
            addr_of_mut!((*p).midi).write(midi);
            addr_of_mut!((*p).random).write(Randomize::DEFAULT);
            addr_of_mut!((*p).kit_base).write(None);
            addr_of_mut!((*p).idle).write(saver::Idle::new());
            addr_of_mut!((*p).saver_drawn).write(false);
            addr_of_mut!((*p).saver_frames).write(saver::REDRAW_FRAMES);
            addr_of_mut!((*p).toast).write(busy::ToastTimer::new());
            addr_of_mut!((*p).status).write(StatusCache::new());
            addr_of_mut!((*p).clock).write(animation::UiClock::new());
            addr_of_mut!((*p).modal).write(None);
            addr_of_mut!((*p).listing).write(Listing::new());
            addr_of_mut!((*p).job).write(None);
            addr_of_mut!((*p).card).write(Card::new());
            addr_of_mut!((*p).bank2).write(None);
            addr_of_mut!((*p).live).write(PartSet::EMPTY);
            addr_of_mut!((*p).clip).write([ClipHold::default(); crate::hw::MAX_PARTS]);
            addr_of_mut!((*p).meters).write(part_meter::PartMeters::REST);
            addr_of_mut!((*p).orbit).write(orbit::OrbitUi::new());
            addr_of_mut!((*p).led).write(led::Led::OFF);
            addr_of_mut!((*p).dfu).write(None);
            addr_of_mut!((*p).rev_knobs).write(KnobMemory::new());
            addr_of_mut!((*p).cc).write(cc::MidiSlot::take());
            addr_of_mut!((*p).learn).write(learn::Learn::Off);
            addr_of_mut!((*p).tuned).write(tuning::Tuned::NEW);
            let ui = slot.assume_init_mut();
            ui.load_matrix(PartId::ALL[0]);
            ui
        }
    }
}
