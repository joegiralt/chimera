// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! `ed since`'s clients (ADR 0354): two, told apart by the numbers they
//! hold, over one copy of what was last reported. An answer to one brings
//! the copy up to date, so it notes what the other hasn't been told: a bit
//! a value (`Unsaid`), a section owed whole for anything else.

use super::{Gen, MIXER_SLOTS, ORBIT_WORDS, SLOTS, Section, Sections};
use crate::project::PartId;

/// The clients kept: the editor, and another (`chimera-usb`, a second tab).
/// A third takes the place of the one that asked longest ago.
pub(in crate::console::ed) const CLIENTS: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Client {
    First,
    Second,
}

impl Client {
    const ALL: [Client; CLIENTS] = [Client::First, Client::Second];

    #[inline(always)]
    const fn other(self) -> Client {
        match self {
            Client::First => Client::Second,
            Client::Second => Client::First,
        }
    }
}

/// What the number a client asks with says of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Asker {
    /// The last it was given.
    Current,
    /// The one before: an answer never reached it.
    LostOne,
    /// No client's here: another client, or one that lost its place.
    New,
}

/// Numbers given to the other client after which a place lapses, about a
/// minute of an editor's polling: a page left behind costs nothing more.
const LAPSE: u32 = 1_800;

/// What a client holds and is owed.
#[derive(Clone, Copy)]
struct Place {
    /// Its last answer's number: `None` before any.
    issued: Option<Gen>,
    /// The one before: a client still holding it lost an answer.
    before: Option<Gen>,
    owed: Sections,
}

pub(super) struct Clients {
    places: [Place; CLIENTS],
    /// Who was answered last.
    last: Client,
    /// Each section's values not told, and SETTINGS' lines (`SetLine`).
    pub(super) part: Unsaid<{ SLOTS.div_ceil(32) }>,
    pub(super) mixer: Unsaid<{ MIXER_SLOTS.div_ceil(32) }>,
    pub(super) orbit: Unsaid<ORBIT_WORDS>,
    pub(super) settings: Unsaid<1>,
    pub(super) lines: Unsaid<1>,
}

impl Clients {
    /// Not a constant: bank 1 would hold its bytes.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_ed.since.clients_new")
    )]
    pub(super) fn new() -> Clients {
        Clients {
            places: [Place {
                issued: None,
                before: None,
                owed: Sections::NONE,
            }; CLIENTS],
            last: Client::Second,
            part: Unsaid::NONE,
            mixer: Unsaid::NONE,
            orbit: Unsaid::NONE,
            settings: Unsaid::NONE,
            lines: Unsaid::NONE,
        }
    }

    #[inline(always)]
    const fn place(&self, who: Client) -> &Place {
        let [first, second] = &self.places;
        match who {
            Client::First => first,
            Client::Second => second,
        }
    }

    #[inline(always)]
    const fn place_mut(&mut self, who: Client) -> &mut Place {
        let [first, second] = &mut self.places;
        match who {
            Client::First => first,
            Client::Second => second,
        }
    }

    /// Whose `held` is, and what it says of that client. A number no client
    /// holds takes the place not answered last.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.since.asking"))]
    pub(super) fn asking(&self, held: Option<Gen>) -> (Client, Asker) {
        if held.is_some() {
            let mut at = 0;
            while let Some(&who) = Client::ALL.get(at) {
                let place = self.place(who);
                if place.issued == held {
                    return (who, Asker::Current);
                }
                if place.before == held {
                    return (who, Asker::LostOne);
                }
                at += 1;
            }
        }
        (self.last.other(), Asker::New)
    }

    /// The next answer's number: after the last given to anyone.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_ed.since.client_next")
    )]
    pub(super) fn next(&self) -> Gen {
        match self.place(self.last).issued {
            Some(last) => last.next(),
            None => Gen::FIRST,
        }
    }

    #[inline(always)]
    pub(super) const fn owed(&self, who: Client) -> Sections {
        self.place(who).owed
    }

    /// Answer `number` goes to `who`, who is still owed `left`.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_ed.since.client_issue")
    )]
    pub(super) fn issue(&mut self, who: Client, number: Gen, left: Sections) {
        let place = self.place_mut(who);
        place.before = place.issued;
        place.issued = Some(number);
        place.owed = left;
        self.last = who;
        let other = self.place_mut(who.other());
        // Never asked for long: whole when it comes back, as a new client.
        if other
            .issued
            .is_some_and(|last| number.get().wrapping_sub(last.get()) >= LAPSE)
        {
            (other.issued, other.before) = (None, None);
        }
    }

    /// The other client has an answer to be kept in step with.
    #[inline(always)]
    pub(super) const fn other_listens(&self, who: Client) -> bool {
        self.place(who.other()).issued.is_some()
    }

    #[inline(always)]
    pub(super) const fn owe_other(&mut self, who: Client, section: Section) {
        let place = self.place_mut(who.other());
        place.owed = place.owed.with(section);
    }
}

/// SETTINGS' lines beside its values.
#[derive(Clone, Copy)]
pub(super) enum SetLine {
    Project,
    Toast,
    Listing,
    Sound(PartId),
    Engine(PartId),
}

impl SetLine {
    /// Its bit of `Clients::lines`.
    #[inline(always)]
    pub(super) const fn slot(self) -> Slot {
        const PARTS: usize = PartId::ALL.len();
        const _: () = assert!(3 + 2 * PARTS <= 32, "SETTINGS' lines in one word");
        Slot(match self {
            SetLine::Project => 0,
            SetLine::Toast => 1,
            SetLine::Listing => 2,
            SetLine::Sound(part) => 3 + part.index(),
            SetLine::Engine(part) => 3 + PARTS + part.index(),
        })
    }
}

/// The values of a copy of `32 * WORDS` each client hasn't been told since
/// the other's answer moved them.
#[derive(Clone, Copy)]
pub(super) struct Unsaid<const WORDS: usize>([[u32; WORDS]; CLIENTS]);

impl<const WORDS: usize> Unsaid<WORDS> {
    pub(super) const NONE: Unsaid<WORDS> = Unsaid([[0; WORDS]; CLIENTS]);

    #[inline(always)]
    pub(super) fn split(&mut self, who: Client) -> Split<'_> {
        let [first, second] = &mut self.0;
        match who {
            Client::First => Split {
                mine: first,
                theirs: second,
            },
            Client::Second => Split {
                mine: second,
                theirs: first,
            },
        }
    }
}

/// A value's or a line's place in its section's copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Slot(pub(super) usize);

impl Slot {
    const fn word(self) -> usize {
        self.0 / 32
    }

    const fn bit(self) -> u32 {
        1 << (self.0 % 32)
    }
}

/// A client's values not told, and the other's.
pub(super) struct Split<'a> {
    mine: &'a mut [u32],
    theirs: &'a mut [u32],
}

impl Split<'_> {
    /// Value `slot` is owed to the client.
    #[inline(always)]
    pub(super) fn owes(&self, slot: Slot) -> bool {
        self.mine
            .get(slot.word())
            .is_some_and(|word| word & slot.bit() != 0)
    }

    /// Value `slot` is told to the client now; `moved`, the other hasn't
    /// heard it.
    #[inline(always)]
    pub(super) fn said(&mut self, slot: Slot, moved: bool) {
        let bit = slot.bit();
        if let Some(word) = self.mine.get_mut(slot.word()) {
            *word &= !bit;
        }
        if moved && let Some(word) = self.theirs.get_mut(slot.word()) {
            *word |= bit;
        }
    }
}
