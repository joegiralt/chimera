// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Where the UI is, and where each key takes it: one `Location` and a pure
//! `step` (ADR 0044, amended by ADR 0066; its D-pad by ADR 0081).

use crate::hw::MAX_PARTS;
use crate::orbit::{RINGS, RingIdx};
use crate::project::PartId;
use crate::ui::block_def::refocus;
use crate::ui::block_registry::{
    self, ALGO_CHAIN, CHORUS, MIXER_CHANNEL_CHAIN, MIXER_HOME, MIXER_PART,
};
use crate::ui::orbit::{ORB_NODE, ORBIT_CHAIN, RING_NODE};
use crate::ui::settings::{Act, Screen};
use crate::ui::theme_settings::Pages;

pub use crate::ui::block_def::PageAt;
pub use crate::ui::browser::Browse;

mod location;
mod orbit_at;
mod part_chain;
pub use part_chain::Bank2Chain;
mod settings_at;
mod steps;

use steps::mix_loc;
pub use steps::{chain_def_for, sub_move};
pub(crate) use steps::{step_clamped, step_wrapped};

/// Path depth limit of the SETTINGS tree.
const MAX_DEPTH: usize = 4;
/// The mixer's first shared FX node, after PART and SENDS.
const FX_FIRST: u8 = if MIXER_HOME > MIXER_PART {
    MIXER_HOME as u8 + 1
} else {
    MIXER_PART as u8 + 1
};
const _: () = assert!(MIXER_CHANNEL_CHAIN.blocks[FX_FIRST as usize].def.id == CHORUS.id);

// The mixer's home is SENDS: from outside it, B*n* and MIX+B*n* open there.
const _: () = assert!(MIXER_CHANNEL_CHAIN.home().node() as usize == MIXER_HOME);

/// A mixer chain page, checked at compile time.
const fn mixer_page(node: usize) -> PageAt {
    match MIXER_CHANNEL_CHAIN.page(node, 0) {
        Some(p) => p,
        None => panic!("not a mixer node"),
    }
}
const PART_PAGE: PageAt = mixer_page(MIXER_PART);
/// VOICES' place among PART's sub-pages (ADR 0281): the first under it.
const VOICES_SUB: usize = 1;
/// PART's sub-page, VOICES.
const VOICES_PAGE: PageAt = match MIXER_CHANNEL_CHAIN.page(MIXER_PART, VOICES_SUB) {
    Some(p) => p,
    None => panic!("PART has VOICES"),
};
const _: () = assert!(
    MIXER_CHANNEL_CHAIN.blocks[MIXER_PART].sub_pages[VOICES_SUB - 1].id
        == block_registry::PART_VOICES.id
);
/// EQ's place among PART's sub-pages (ADR 0284): under VOICES.
const EQ_SUB: usize = 2;
/// PART's second sub-page, EQ.
const EQ_PAGE: PageAt = match MIXER_CHANNEL_CHAIN.page(MIXER_PART, EQ_SUB) {
    Some(p) => p,
    None => panic!("PART has EQ"),
};
const _: () = assert!(
    MIXER_CHANNEL_CHAIN.blocks[MIXER_PART].sub_pages[EQ_SUB - 1].id == block_registry::PART_EQ.id
);
const SENDS_PAGE: PageAt = mixer_page(MIXER_HOME);
const FX_FIRST_PAGE: PageAt = mixer_page(FX_FIRST as usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MixPage {
    Part,
    /// PART's sub-page: MAX VOICES and RESERVE (ADR 0281).
    Voices,
    /// PART's second sub-page: TILT and LO CUT (ADR 0284).
    Eq,
    Sends,
}

/// The mixer page B*n* and MIX+B*n* reopen from outside the mixer: its
/// home (SENDS), or the FX page last left; never PART, whose C is OUT
/// (ADR 0057).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MixAt {
    Home,
    Fx(PageAt),
}

impl MixPage {
    fn page(self) -> PageAt {
        match self {
            MixPage::Part => PART_PAGE,
            MixPage::Voices => VOICES_PAGE,
            MixPage::Eq => EQ_PAGE,
            MixPage::Sends => SENDS_PAGE,
        }
    }
}

/// What a SETTINGS place shows besides its bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    /// A list, or a Screen's rows.
    List,
    Leaf,
    /// MANAGE PROJECTS: which column has the bar.
    Manage(Column),
}

/// MANAGE PROJECTS' columns (ADR 0066).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    Projects,
    Command(u8),
}

/// A SETTINGS list: only `SettingsAt::list` makes one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListAt(SettingsAt);

/// A place in SETTINGS: a path, the bar on `row`, and what it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SettingsAt {
    path: [u8; MAX_DEPTH],
    depth: u8,
    row: u8,
    at: At,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Loc {
    /// A Part's sound pages.
    Pages(PartId, PageAt),
    /// A Part's rung: its mixer pages.
    Part(PartId, MixPage),
    /// The shared FX, `node` from CHORUS on the mixer chain, reached from
    /// Part n's mixer: it counts as Part n's own mixer.
    Fx(PartId, PageAt),
    /// The Sound rung, its browser where it was left.
    Sound(PartId, Browse),
    Settings(SettingsAt),
    /// ORBIT, a place of its own: SEQ hold goes in, MENU leaves.
    Orbit(OrbitAt),
}

/// ORB › CUSTOM, checked at compile time.
const CUSTOM_PAGE: PageAt = match ORBIT_CHAIN.page(ORB_NODE, 1) {
    Some(p) => p,
    None => panic!("ORB has no CUSTOM"),
};

/// RING's first sub-page, checked at compile time.
const RING_PAGE: PageAt = match ORBIT_CHAIN.page(RING_NODE, 0) {
    Some(p) => p,
    None => panic!("no RING"),
};

/// A place in ORBIT: one of `ORBIT_CHAIN`'s pages, and the ring it edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OrbitAt {
    page: PageAt,
    ring: RingIdx,
}

/// A key in ORBIT, already decided (`UiState::orbit_keys`). It has no SEQ
/// hold and no B*n* that jumps to a Part's pages: only `Cross`, a held
/// B*n*, leaves for a Part, and only `MenuTap` for where ORBIT was entered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrbitKey {
    /// B1–B5 tapped: the ring, on RING.
    Ring(RingIdx),
    /// B1–B5 held: the ring's Part's pages.
    Cross(RingIdx),
    /// MIX + B1–B5.
    Mute(RingIdx),
    /// B6.
    PlayStop,
    Plus,
    Minus,
    Edit,
    SeqTap,
    MenuTap,
}

/// What an ORBIT key asks `UiState` to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrbitAct {
    PlayStop,
    Mute(RingIdx),
    /// EDIT on SCN: `live` to SAVE's slot, asking over another saved one.
    SaveTo,
}

/// What ORBIT's keys read from the project.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OrbitCx {
    /// Each ring's Part: where a held B*n* crosses to.
    pub targets: [PartId; RINGS],
}

/// Where `Recall` starts, before anything is left: re-resolved on use.
const PLACEHOLDER: Loc = Loc::Pages(PartId::ALL[0], ALGO_CHAIN.home());

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Location(Loc);

/// Which rung of the ladder `Location` is on, without its private memory
/// (the Sound rung's browser): the public mirror of `Loc`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rung {
    Pages(PartId, PageAt),
    Mixer(PartId, MixPage),
    Fx(PartId, PageAt),
    Sound(PartId),
    Settings(SettingsAt),
    Orbit(OrbitAt),
}

/// A sound-side `Location`, neither SETTINGS nor ORBIT: where MENU at
/// SETTINGS' top, and MENU in ORBIT, return.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outside(Loc);

impl Outside {
    pub fn new(l: Location) -> Option<Outside> {
        match l.0 {
            Loc::Settings(_) | Loc::Orbit(_) => None,
            l => Some(Outside(l)),
        }
    }

    pub fn get(self) -> Location {
        Location(self.0)
    }
}

#[derive(Clone, Copy, Debug)]
struct SoundPage {
    chain: PartChain,
    at: PageAt,
}

/// What leaving a place remembers (ADR 0044).
#[derive(Clone, Copy, Debug)]
pub struct Recall {
    pages: [Option<SoundPage>; MAX_PARTS],
    mix: MixAt,
    settings_from: Outside,
    /// The ORBIT page last left.
    orbit: OrbitAt,
    /// Where SEQ hold entered ORBIT from.
    orbit_from: Outside,
    /// RING's sub-page last shown: B1–B5 reopen it.
    ring_page: PageAt,
}

impl Default for Recall {
    fn default() -> Self {
        Self::new()
    }
}

impl Recall {
    pub const fn new() -> Self {
        Self {
            pages: [None; MAX_PARTS],
            mix: MixAt::Home,
            settings_from: Outside(PLACEHOLDER),
            orbit: OrbitAt::HOME,
            orbit_from: Outside(PLACEHOLDER),
            ring_page: RING_PAGE,
        }
    }

    pub fn settings_from(&self) -> Location {
        self.settings_from.get()
    }

    pub fn orbit_from(&self) -> Location {
        self.orbit_from.get()
    }

    fn leave(&mut self, from: Location, to: Location, cx: &NavCtx) {
        match from.0 {
            Loc::Pages(p, at) => {
                self.pages[p.index()] = Some(SoundPage {
                    chain: cx.chain(p),
                    at,
                })
            }
            Loc::Part(..) => self.mix = MixAt::Home,
            Loc::Fx(_, at) => self.mix = MixAt::Fx(at),
            Loc::Orbit(o) => {
                if o.on(RING_NODE) {
                    self.ring_page = o.page;
                }
                if to.orbit().is_none() {
                    self.orbit = o;
                }
            }
            _ => {}
        }
        if let (Some(o), Some(_)) = (Outside::new(from), to.settings()) {
            self.settings_from = o;
        }
        // Into ORBIT: from here, or from SETTINGS where it was opened.
        if from.orbit().is_none() && to.orbit().is_some() {
            self.orbit_from = Outside::new(from).unwrap_or(self.settings_from);
        }
    }

    /// Part n's pages left, kept by page id if on the same engine; else
    /// its home.
    fn pages_of(&self, p: PartId, cx: &NavCtx) -> PageAt {
        let now = cx.chain(p);
        match self.pages[p.index()] {
            Some(s) if s.chain.engine() == now.engine() => refocus(s.chain.def(), s.at, now.def()),
            _ => now.def().home(),
        }
    }

    /// Part n's mixer from outside it.
    fn mix_entry(&self, n: PartId) -> Loc {
        match self.mix {
            MixAt::Home => mix_loc(n, MIXER_CHANNEL_CHAIN.home()),
            MixAt::Fx(at) => Loc::Fx(n, at),
        }
    }

    /// MENU at the top: where it was pressed.
    fn close_settings(&self, cx: &NavCtx) -> Location {
        self.resolve(self.settings_from, cx)
    }

    /// `o`, a page re-resolved in case the engine changed meanwhile.
    fn resolve(&self, o: Outside, cx: &NavCtx) -> Location {
        match o.0 {
            Loc::Pages(p, _) => Location(Loc::Pages(p, self.pages_of(p, cx))),
            l => Location(l),
        }
    }
}

pub struct NavCtx {
    pub chains: [PartChain; MAX_PARTS],
    /// The reverb's TYPE: REV › MORE 2 shows only under a TYPE with cells
    /// there (HALL's DENSITY).
    pub rev: crate::dsp::reverb::ReverbType,
    /// A Screen's row count.
    pub dyn_rows: u8,
    pub orbit: OrbitCx,
    /// THEME's PAGES: which way SEQ and EDIT step a sub-page (`sub_move`).
    pub pages: Pages,
    /// Where each Part's Sound rung opens: on the row it came from.
    pub opens: [Browse; MAX_PARTS],
}

impl NavCtx {
    fn chain(&self, p: PartId) -> PartChain {
        self.chains[p.index()]
    }
}

/// A Part's page chain: its engine's, picked per Sound. Its number is
/// the header and map keys' (`UiState::loc_tag`, private #1068).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum PartChain {
    Algo = 0,
    /// ALGO with a FORMANT page: an operator is a formant or noise band.
    AlgoFormant = 1,
    /// ALGO, OSC opening on the operators' own pages (ADR 0300).
    AlgoOps = 2,
    /// `AlgoOps` with a FORMANT page.
    AlgoOpsFormant = 3,
    Modal = 4,
    Tape = 5,
    Va = 6,
    Drum = 7,
    Prism = 8,
}

// `loc_tag`'s Part places, `64 + 8 × chain + Part`, stay apart and in a
// byte: chains under 24, Parts at most 8.
const _: () = assert!((PartChain::Prism as usize) < 24 && crate::hw::MAX_PARTS <= 8);

/// An already-decided key: taps act on release (`ui::hold`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavKey {
    Part(PartId),
    MixPart(PartId),
    EditPart(PartId),
    Plus,
    Minus,
    Edit,
    SeqTap,
    MenuTap,
    /// Encoder 1 on a list.
    Bar(i8),
    /// SEQ held: into ORBIT.
    SeqHold,
    /// SEQ pressed under MIX: MIDI learn, `UiState`'s; no place moves.
    MixSeq,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Go(Location),
    Act(Act),
    /// EDIT on a Screen row: `UiState` lists it, then goes in.
    Screen(Screen),
    /// EDIT inside a Screen: `UiState` decides; on MANAGE, `column()` says which.
    Run,
    /// An ORBIT key's act: `UiState` runs it.
    Orbit(OrbitAct),
    Stay,
}
