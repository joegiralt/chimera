// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! MIDI learn (MIDI map spec § 4, phase 1 § 6.3): MIX+SEQ arms on the
//! focused cell; the first control on the Part's channel maps to it, and
//! learn senses its kind from what it sends till MIX+SEQ, a nav key, a page
//! change or a turn ends it. What learn says, it says in the focus band
//! (ADR 0017), under the cell's own label. Bank 1 keeps the state and the
//! band; hearing, sensing and the words are bank 2's (`ui::midi::learn`).

use chimera_hal::{ALL_ENCODERS, ButtonId, ButtonState, Controls};

use super::nav::OrbitKey;
use super::page::PageLayout;
use super::view::{self, View};
use super::{PrimeStatus, UiState};
use crate::MidiChannel;
use crate::midi_in::Cc;
use crate::midi_map::Mappable;
use crate::project::PartId;
use crate::ui::fmt::FmtBuf;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Learn {
    #[default]
    Off,
    /// On Part `part`'s focused cell; `note` the last refusal, if any.
    Armed {
        part: PartId,
        note: Option<LearnNote>,
    },
    /// Part `part`'s map entry `entry` is the control heard, its kind
    /// sensed from what it sends (the samples bank 2's, in AXI).
    Sensing { part: PartId, entry: u8 },
    /// MIDI MAP's pointing (ADR 0288): no control is heard; EDIT on the
    /// cell pointed at binds it.
    Pointing(Point),
}

/// MIDI MAP's pointing (ADR 0288): whose map, what EDIT does to the cell
/// pointed at, and whether a cell is pointed at on the page shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Point {
    pub part: PartId,
    pub aim: Aim,
    pub at: Pointer,
    /// The Part's loads when pointing began: a load since (a program
    /// change, a library load) ends it, so no bind lands in a map it
    /// wasn't started on.
    pub loads: crate::project::Loads,
}

/// What a bind does (ADR 0288).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aim {
    /// `+ NEW BINDING`: a new row, on the first CC no row uses.
    New,
    /// The Sound's row on this target: only its target changes.
    Retarget(Mappable),
}

/// Pointing's progress on the page shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pointer {
    /// No cell pointed at here yet: EDIT walks the pages as ever.
    Walking,
    /// A turn pointed at this cell: EDIT binds it while it is the cell
    /// focused, never another (a rechained page, a moved focus).
    At(Cell),
}

/// A cell of a page: its page's `BlockDef::id` and its slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub page: u16,
    /// The slot, by the encoder that turns it.
    pub slot: chimera_hal::EncoderId,
}

/// What pointing says in the value's place (bank 2's `point_say`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pointed {
    /// No cell pointed at: `NEW BINDING` or `NEW TARGET`.
    Walking(AimKind),
    /// The cell pointed at takes it: EDIT binds.
    Binds(AimKind),
    /// The cell pointed at no control may drive.
    NotMappable,
    /// Another row holds the cell's param.
    Bound,
}

/// `Aim` without its target: what the band names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AimKind {
    New,
    Retarget,
}

impl Aim {
    pub fn kind(self) -> AimKind {
        match self {
            Aim::New => AimKind::New,
            Aim::Retarget(_) => AimKind::Retarget,
        }
    }
}

impl Pointed {
    /// EDIT binds: the hint says so; else EDIT walks.
    #[inline(always)]
    pub fn binds(self) -> bool {
        matches!(self, Pointed::Binds(_))
    }
}

/// What reaches pointing (ADR 0288), bank 2's to judge: a ladder key, a
/// frame's ORBIT keys, a move, MENU held.
#[derive(Clone, Copy, Debug)]
pub enum PointAct<'a> {
    Nav(super::nav::NavKey),
    Orbit(&'a [Option<OrbitKey>]),
    Moved(super::nav::Location),
    /// MENU held: it cancels, as MENU tapped does.
    MenuHeld,
}

/// What pointing made of an act.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Took {
    /// A bind or the cancel: the frame is pointing's.
    Frame,
    /// Not pointing's: the key walks as ever.
    Walk,
}

/// What a learn heard or found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LearnNote {
    /// The focused cell isn't `Mappable`: a CC is ignored.
    NotMappable,
    WrongChannel {
        cc: Cc,
        got: MidiChannel,
        part: MidiChannel,
    },
    Reserved(Cc),
    /// Sensing the control heard: `TURN IT RIGHT, THEN LEFT`, then the guess.
    Sensing(Sensed),
    /// Sixteen entries, the cell's param not among them.
    Full,
    /// MIDI MAP's pointing (ADR 0288).
    Point(Pointed),
}

impl LearnNote {
    /// The band's words, `label` the cell's: bank 2's (`note_words`).
    pub fn text(&self, label: &str, out: &mut FmtBuf) {
        super::cc::learn_note(Some(*self), label, out);
    }
}

/// What sensing has made of the control: the entry's input as guessed and
/// whether the guess is sure, packed in three bytes so the band's status
/// stays as small as learn's other notes. Bank 2 packs and reads it
/// (`Sensed::new`, `input`, in `ui::midi::learn`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sensed(pub(super) [u8; 3]);

impl Sensed {
    #[inline(always)]
    pub fn sure(self) -> bool {
        self.0[0] & 1 != 0
    }
}

/// Which of sensing's lines `learn::words` writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    /// `CC 21 → CUTOFF`.
    Label,
    /// `TURN IT RIGHT, THEN LEFT`, or the guess in words.
    Words,
}

/// MIX + SEQ ends sensing, once the guess is sure: the hint line's.
#[cfg(feature = "midi-map")]
pub const DONE: super::hint::Hint = &[super::hint::Gesture("MIX + SEQ", "DONE")];
/// `DONE`'s width at NORMAL, px: what a BigViz status line must leave for
/// it (`hint::width`, held by a test).
#[cfg(feature = "midi-map")]
pub const DONE_W: i32 = 101;

/// Sensing's label line (spec § 8.1), `CC 21 → CUTOFF` on the cell
/// labelled `label`, into `out`.
#[cfg(feature = "midi-map")]
#[inline(always)]
pub fn label_line(s: Sensed, label: &str, out: &mut FmtBuf) {
    super::cc::learn_words(s, label, Line::Label, out);
}

/// Armed, nothing heard yet: `MOVE A KNOB · CUTOFF` (bank 2's).
pub fn armed_text(label: &str, out: &mut FmtBuf) {
    super::cc::learn_note(None, label, out);
}

impl UiState {
    pub fn learn(&self) -> Learn {
        self.learn
    }

    /// The focused cell's param, if a CC may drive it.
    pub(super) fn learn_target(&self) -> Option<Mappable> {
        view::view(self.page_def(), self.focused_slot(), &self.ctx())
            .addr()
            .and_then(Mappable::new)
    }

    /// What the focus band says in the value's place: learn's while armed
    /// or sensing.
    #[inline(never)]
    pub(super) fn band_status(&self) -> Option<PrimeStatus> {
        #[cfg(feature = "midi-map")]
        match self.learn {
            Learn::Armed { note, .. } => {
                let not = || self.learn_target().is_none();
                return Some(PrimeStatus::Learn(
                    note.or_else(|| not().then_some(LearnNote::NotMappable)),
                ));
            }
            Learn::Sensing { .. } => {
                return self
                    .sensed()
                    .map(|s| PrimeStatus::Learn(Some(LearnNote::Sensing(s))));
            }
            Learn::Pointing(_) => {
                return self
                    .point_say()
                    .map(|p| PrimeStatus::Learn(Some(LearnNote::Point(p))));
            }
            Learn::Off => {}
        }
        self.prime_status
    }

    /// Pointing's hint (ADR 0288) for the band's `status`: bank 2's words.
    #[cfg(feature = "midi-map")]
    pub(super) fn point_band(status: Option<PrimeStatus>) -> Option<super::hint::Hint> {
        let Some(PrimeStatus::Learn(Some(LearnNote::Point(p)))) = status else {
            return None;
        };
        super::cc::point_hint(p)
    }

    /// The band's words as drawn: the tests' read.
    #[cfg(any(test, feature = "test-support"))]
    pub fn status_text(&self) -> Option<FmtBuf> {
        let v = view::view(self.page_def(), self.focused_slot(), &self.ctx());
        self.band_status().map(|s| s.text(v.label()))
    }

    /// Sensing's label line, the words in the value's place, and whether
    /// `MIX + SEQ  DONE` follows: the tests' read.
    #[cfg(all(feature = "midi-map", any(test, feature = "test-support")))]
    pub fn learn_text(&self) -> Option<(FmtBuf, FmtBuf, bool)> {
        let Some(PrimeStatus::Learn(Some(LearnNote::Sensing(s)))) = self.band_status() else {
            return None;
        };
        let v = view::view(self.page_def(), self.focused_slot(), &self.ctx());
        let (mut top, mut words) = (FmtBuf::new(), FmtBuf::new());
        super::cc::learn_words(s, v.label(), Line::Label, &mut top);
        super::cc::learn_words(s, v.label(), Line::Words, &mut words);
        Some((top, words, s.sure()))
    }

    /// MIX + SEQ: arms on a Part's page, never in SETTINGS; cancels when
    /// armed. Bank 2 closed, it never arms: `NEEDS UPDATE` (spec § 7.3).
    #[cfg(feature = "midi-map")]
    #[cfg_attr(feature = "midi-map", inline(never))]
    pub(super) fn toggle_learn(&mut self) {
        let on_page = self.loc.settings().is_none() && self.loc.page(&self.cx()).is_some();
        self.learn = match self.learn {
            Learn::Off if on_page && !super::cc::map_open() => {
                self.show_boot_fault(crate::bank2::NEEDS_UPDATE);
                Learn::Off
            }
            Learn::Off if on_page => Learn::Armed {
                part: self.active_part,
                note: None,
            },
            Learn::Off | Learn::Armed { .. } | Learn::Sensing { .. } | Learn::Pointing(_) => {
                Learn::Off
            }
        };
    }

    /// ORBIT's learn keys (private #512): MIX + SEQ arms or ends it, as on a
    /// Part's page, and takes the frame (`true`); any other ORBIT key ends
    /// it. Out of line: `input` is big enough.
    #[cfg_attr(feature = "midi-map", inline(never))]
    pub(super) fn orbit_learn(&mut self, c: &impl Controls, keys: &[Option<OrbitKey>]) -> bool {
        if !cfg!(feature = "midi-map") {
            return false;
        }
        // Pointing judges the frame's keys first (ADR 0288).
        #[cfg(feature = "midi-map")]
        if matches!(self.learn, Learn::Pointing(_)) {
            return self.point(PointAct::Orbit(keys)) == Took::Frame;
        }
        let mix = c.edges(ButtonId::Mix).down;
        if mix && c.button_state(ButtonId::Seq) == ButtonState::Pressed {
            #[cfg(feature = "midi-map")]
            self.toggle_learn();
            return true;
        }
        if keys.iter().any(Option::is_some) {
            self.learn = Learn::Off;
        }
        false
    }

    /// Armed or pointing, a turn moves the focus and never a value;
    /// sensing, a turn ends it with its guess and moves nothing. `true`
    /// while learning.
    /// Out of line: `input` is big enough.
    #[cfg_attr(feature = "midi-map", inline(never))]
    pub(super) fn learn_turns(&mut self, c: &impl Controls) -> bool {
        let then = match self.learn {
            _ if !cfg!(feature = "midi-map") => return false,
            Learn::Off => return false,
            Learn::Armed { part, .. } => Learn::Armed { part, note: None },
            // Pointing: a turn points at its cell (ADR 0288), below.
            p @ Learn::Pointing(_) => p,
            Learn::Sensing { .. } => {
                if ALL_ENCODERS.iter().any(|&e| c.encoder_delta(e) != 0) {
                    self.learn = Learn::Off;
                }
                return true;
            }
        };
        let (def, ctx) = (self.page_def(), self.ctx());
        // Pointing on MOD MATRIX: its own keys move its cursor and edit
        // nothing (`input`'s matrix arm); no route is a cell to point at.
        if let (Learn::Pointing(_), PageLayout::Matrix) = (then, def.layout) {
            return false;
        }
        for (i, &enc) in ALL_ENCODERS.iter().enumerate() {
            if c.encoder_delta(enc) != 0 && view::view(def, i, &ctx) != View::Empty {
                self.focus.touch(def.id, i);
                self.learn = match then {
                    Learn::Pointing(p) => Learn::Pointing(Point {
                        at: Pointer::At(Cell {
                            page: def.id,
                            slot: enc,
                        }),
                        ..p
                    }),
                    l @ (Learn::Off | Learn::Armed { .. } | Learn::Sensing { .. }) => l,
                };
            }
        }
        true
    }
}
