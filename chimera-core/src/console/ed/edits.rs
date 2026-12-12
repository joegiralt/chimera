// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! `ed set <addr> <value|default>`: the value resolved here (`default`
//! at the pass: a push's, ADR 0389), bank 2's, queued for
//! the shell's UI pass, which applies it as a knob turn (`UiState::edit_to`,
//! ADR 0112's glide): never a snap, never a zipper. A pad's lands on that
//! pad, whichever the box has selected (ADR 0285); a Part's on that Part,
//! whichever the box shows (ADR 0289).

use core::fmt::{self, Write};
use core::mem::MaybeUninit;

use super::addr::{EdBlock, GlobalBlock};
use super::lit::{HERE, lit, quoted};
use super::project::ProjectCmd;
use super::route::{RouteCell, RouteDest, RouteTo};
use super::schema::Hashes;
use super::value::{engine_of, find};
use super::{EdAddr, EdTo, EdValue, OptIndex};
use crate::project::Line;
use crate::project::PartId;
use crate::ui::UiState;
use crate::ui::ed_cue::{LoadMark, Pass, RouteAt};
use crate::ui::page::ValFmt;
use crate::ui::{ed_cue, view};
use chimera_engine::params::EngineType;

mod refusals;
mod turn;

use turn::{dimmed, turn};

/// Sets waiting for the next UI pass. A lap of a browser's sliders is a
/// handful; more than this is the host outrunning the pass.
pub const CAP: usize = 16;

/// What a set was taken for, so it lands there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Taken {
    /// The followed Part's Sound (or kit, or a pad), on `engine`: a Part
    /// that changed engine since drops it.
    Sound { part: PartId, engine: EngineType },
    /// Part `n`'s mix or sends, whichever Part the box shows.
    Part(PartId),
    /// A bus: the mixer's, the same from any Part.
    Bus,
    /// THEME or MIDI CONFIG: the box's, the same from any Part.
    Global,
    /// RANDOMIZE on Part `n`, the followed and active one: a turn rolls
    /// the active Part's Sound (ADR 0232), so a box that has moved to
    /// another Part since drops it.
    Roll(PartId),
    /// ORBIT's: the song's, the same from any Part, through
    /// `OrbitSong::edit` (ADR 0082, 0083), never a Part's blocks.
    Orbit,
}

impl Taken {
    /// What a set of `at` is taken for while following `part` on
    /// `engine`; `None` for a block no set reaches yet.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.edits.of"))]
    fn of(at: EdBlock, part: PartId, engine: EngineType) -> Option<Taken> {
        match at {
            EdBlock::Sound(_) | EdBlock::Pad(..) => Some(Taken::Sound { part, engine }),
            EdBlock::Part(n, _) => Some(Taken::Part(n)),
            EdBlock::Bus(_) => Some(Taken::Bus),
            EdBlock::Global(GlobalBlock::Theme | GlobalBlock::Midi) => Some(Taken::Global),
            EdBlock::Global(GlobalBlock::Random) => Some(Taken::Roll(part)),
            EdBlock::Orbit(_) => Some(Taken::Orbit),
        }
    }

    /// The Part it lands on now; `None`: it is dropped.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.edits.lands"))]
    fn lands(self, ui: &UiState) -> Option<PartId> {
        match self {
            Taken::Sound { part, engine } => {
                (ui.project().part(part).sound.engine() == engine).then_some(part)
            }
            Taken::Part(n) => Some(n),
            Taken::Bus | Taken::Global | Taken::Orbit => Some(ui.active_part),
            Taken::Roll(n) => (ui.active_part == n).then_some(n),
        }
    }
}

/// A set as queued: its value, or the default it lands on.
#[derive(Clone, Copy)]
struct Queued {
    taken: Taken,
    addr: EdAddr,
    want: Want,
}

impl Queued {
    /// A slot nothing is queued in (`len` says so).
    const SPARE: Queued = Queued {
        taken: Taken::Bus,
        addr: EdAddr::SPARE,
        want: Want::To(To::Num(0.0)),
    };

    /// As it lands on Part `at`: a default read at the pass, under the
    /// choices the Part has then (a TYPE queued before it counts); refused
    /// where the cell has none it could store.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.edits.land"))]
    fn land(self, ui: &mut UiState, at: PartId) -> Result<Pending, Line> {
        let to = match self.want {
            Want::To(to) => to,
            Want::Fresh => fresh_to(ui, at, self.addr).ok_or(Line::new(NO_DEFAULT.get()))?,
        };
        Ok(Pending {
            taken: self.taken,
            addr: self.addr,
            to,
        })
    }
}

/// What a set asks for: a value, or `default`: what a push gives.
#[derive(Clone, Copy)]
enum Want {
    To(To),
    Fresh,
}

/// A set as it lands: its value resolved.
#[derive(Clone, Copy)]
struct Pending {
    taken: Taken,
    addr: EdAddr,
    to: To,
}

/// `a`'s default on Part `at`, a push's (ADR 0389): a fresh Sound's value
/// under the Part's choices, a pad cell's under its own pad's; else its
/// spec's. Read with the pad selected, as its turn lands.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.edits.fresh_to"))]
fn fresh_to(ui: &mut UiState, at: PartId, a: EdAddr) -> Option<To> {
    let cell = a.param();
    let was = ui.project().selected_pad(at);
    if let Some(pad) = a.pad() {
        ui.project_mut().select_pad(at, pad);
    }
    // Without push encoders there is no push: the spec's default.
    #[cfg(feature = "push-encoders")]
    let fresh = crate::ui::feel::fresh::default_in(ui, at, cell);
    #[cfg(not(feature = "push-encoders"))]
    let fresh = None;
    let value = fresh.or_else(|| cell.spec().map(|spec| spec.default));
    // The cell as its pad's page shows it: a choice stores its option's index.
    let names = fmt_of(ui, a).and_then(super::describe::names);
    ui.project_mut().select_pad(at, was);
    match names {
        Some(names) => option_of(value?, names.len()).map(To::Opt),
        None => value.map(To::Num),
    }
}

/// `value` as one of `count` options: a whole number below `count`. Each
/// option compared exactly, not a float-to-int cast (the cast ratchet,
/// chimera#3): a choice has a few dozen at most.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.edits.option_of"))]
fn option_of(value: f32, count: usize) -> Option<OptIndex> {
    (0..=u8::MAX)
        .take(count)
        .find(|&index| f32::from(index).to_bits() == value.to_bits())
        .map(OptIndex::new)
}

/// A set's value: a choice's option, or a continuous param's number.
#[derive(Clone, Copy, Debug, PartialEq)]
enum To {
    Opt(OptIndex),
    Num(f32),
}

impl To {
    /// As the cell stores it.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.edits.stored"))]
    fn stored(self) -> f32 {
        match self {
            To::Opt(i) => f32::from(i.get()),
            To::Num(v) => v,
        }
    }
}

/// Commands queued beside the sets (ADR 0289): a lap of a patch bay's
/// cables is a handful.
pub const ACTS: usize = 8;

/// A command queued for the UI pass, after the sets.
#[derive(Clone, Copy)]
enum Act {
    /// `ed route`: kept from pass to pass until the cell holds its amount
    /// (a step a pass, never a jump), or the box leaves the Part it was
    /// taken for, or a Sound or a project is loaded under it (`mark`): the
    /// act was that Sound's. `to` `None` removes the route.
    Route {
        taken: Taken,
        at: RouteAt,
        to: Option<i8>,
        mark: LoadMark,
    },
    /// `ed projects`: kept until the card is free to list (BUSY).
    Projects,
    /// `ed project …`: kept until the card is free; checked again then.
    Project(ProjectCmd),
    /// `ed map …`, `ed maps`, `ed learn`: checked again in the pass, a
    /// listing kept until no map job waits, learn behind a load.
    #[cfg(feature = "midi-map")]
    Map(super::map::MapAct),
    /// `ed orbit`, `ed scene`, `ed chord|scale|step|pool`: checked again
    /// in the pass; the transport kept until every command before it is
    /// applied.
    Orbit(super::orbit::OrbitCmd),
}

/// What `EdState::push` made of a set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pushed {
    Queued,
    Full,
}

/// The refusals `ed since` says at most: the newest.
pub const REFUSED: usize = 4;

/// A set the box refused at its turn, on its Part, and why: the toast's
/// words.
#[derive(Clone, Copy)]
struct Refused {
    part: PartId,
    addr: EdAddr,
    why: Line,
}

/// The turns refused since `ed since` last said them, oldest first: the
/// newest `REFUSED`, one an address (a second refusal there only takes its
/// words), and one a Part's full matrix (the drops after its first only
/// counted). The count of refusals no line says, those and the oldest
/// dropped, is `len`'s top bits (`MORE_MAX` at most), so counting them
/// takes no ITCM. Uninit past the items' count, so `EdState::new` writes
/// one byte for them. `push` shifts the items by hand: core's rotate would
/// link into bank 1.
#[derive(Clone, Copy)]
pub(super) struct Refusals {
    items: [MaybeUninit<Refused>; REFUSED],
    /// The items' count (`COUNT`'s bits), and `more` above them.
    len: u8,
}

/// `len`'s bits for the items' count, `REFUSED` at most.
const COUNT: u8 = 0b111;
/// The unlisted count's most: 31, said as at least that many.
pub const MORE_MAX: u8 = u8::MAX >> 3;

// The count fits `COUNT`'s bits, and `Refusals` keeps 0.4's 217 B (ITCM).
const _: () = assert!(REFUSED <= COUNT as usize);
const _: () = assert!(core::mem::size_of::<Refusals>() == 217);

impl Refusals {
    /// `refused <ADDR> "<why>"`, one line each of `part`'s: an address
    /// names no Part, so another's would read as this one's. Then, if any
    /// went unlisted, `refused more <n>`: the answer says the Part followed.
    /// An answer to its client's own number clears this list alone.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_ed.edits.refusals_write")
    )]
    pub(super) fn write(&self, part: PartId, w: &mut dyn Write) -> fmt::Result {
        let mut i = 0;
        while i < self.count() {
            // SAFETY: `push` writes every item below the count before
            // raising it, and the count never passes `REFUSED`.
            let r = unsafe { self.items[i].assume_init_ref() };
            if r.part == part {
                w.write_str(REFUSED_HEAD.get())?;
                r.addr.write(w)?;
                quoted(w, r.why.as_str())?;
            }
            i += 1;
        }
        if self.more() > 0 {
            w.write_str(REFUSED_MORE.get())?;
            super::lit::uint(w, u32::from(self.more()))?;
            w.write_char('\n')?;
        }
        Ok(())
    }
}

/// What the console keeps for `ed`, which the shell owns: the sets taken
/// and not yet applied by the UI pass (as `Hands` queues `Gesture`s, a fixed
/// array), the turns refused since `ed since` last said so, and its copy of
/// what it last reported.
pub struct EdState {
    items: [Queued; CAP],
    len: u8,
    /// `ed part`'s Part, for the same pass: the last asked wins.
    part: Option<PartId>,
    /// The turns refused, for `ed since`'s `refused` lines: each client's.
    pub(super) refused: [Refusals; super::since::CLIENTS],
    /// `ed since`'s copy and number (`since.rs`).
    pub(super) since: super::EdSince,
    /// `ed schema`'s hashes, made once a boot.
    pub(super) hashes: Hashes,
    /// Commands for the UI pass, uninit past `acts_len`: `EdState::new`
    /// writes one byte for them.
    acts: [MaybeUninit<Act>; ACTS],
    acts_len: u8,
}

impl EdState {
    /// Sets the queue holds.
    pub const CAP: usize = CAP;

    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.edits.new"))]
    pub const fn new() -> Self {
        EdState {
            items: [Queued::SPARE; CAP],
            len: 0,
            part: None,
            refused: [Refusals::new(), Refusals::new()],
            since: super::EdSince::new(),
            hashes: Hashes::new(),
            acts: [MaybeUninit::uninit(); ACTS],
            acts_len: 0,
        }
    }

    /// The unit's, in place (`bank2::ed_make`).
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.edits.make"))]
    pub fn make(at: &'static mut MaybeUninit<EdState>) -> &'static mut EdState {
        at.write(EdState::new())
    }

    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.edits.push"))]
    fn push(&mut self, taken: Taken, addr: EdAddr, want: Want) -> Pushed {
        match self.items.get_mut(usize::from(self.len)) {
            None => Pushed::Full,
            Some(slot) => {
                *slot = Queued { taken, addr, want };
                self.len += 1;
                Pushed::Queued
            }
        }
    }

    /// The acts queued, oldest first.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.edits.acts"))]
    fn acts(&self) -> &[MaybeUninit<Act>] {
        self.acts.get(..usize::from(self.acts_len)).unwrap_or(&[])
    }

    /// Act `i`, queued.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.edits.act"))]
    fn act(&self, i: usize) -> Option<Act> {
        // SAFETY: `acts()` is the first `acts_len` slots, each written by
        // `push_act` before `acts_len` counted it.
        self.acts().get(i).map(|a| unsafe { a.assume_init() })
    }

    /// `ed route` queued: a route already queued on the same cell,
    /// wherever it is among the acts, takes the new amount (and the new
    /// mark), so a drag keeps one act and a cell never has two pulling it
    /// apart.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_ed.edits.push_route")
    )]
    fn push_route(&mut self, taken: Taken, at: RouteAt, to: Option<i8>, mark: LoadMark) -> Pushed {
        let new = Act::Route {
            taken,
            at,
            to,
            mark,
        };
        let mut i = 0;
        while let Some(b) = self.act(i) {
            if let Act::Route {
                taken: t, at: a, ..
            } = b
                && t == taken
                && a == at
            {
                if let Some(slot) = self.acts.get_mut(i) {
                    slot.write(new);
                }
                return Pushed::Queued;
            }
            i += 1;
        }
        self.push_act(new)
    }

    /// `ed map set` queued: one on the same row and field takes the new
    /// value, so a drag keeps one act; any other after the rest.
    #[cfg(feature = "midi-map")]
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.edits.push_map"))]
    fn push_map(&mut self, a: super::map::MapAct) -> Pushed {
        use super::map::MapAct;
        if let MapAct::Set {
            part,
            row,
            was,
            field,
        } = a
        {
            let mut i = 0;
            while let Some(b) = self.act(i) {
                if let Act::Map(MapAct::Set {
                    part: p,
                    row: r,
                    was: v,
                    field: f,
                }) = b
                    && p == part
                    && r == row
                    && v == was
                    && core::mem::discriminant(&f) == core::mem::discriminant(&field)
                {
                    if let Some(slot) = self.acts.get_mut(i) {
                        slot.write(Act::Map(a));
                    }
                    return Pushed::Queued;
                }
                i += 1;
            }
        }
        self.push_act(Act::Map(a))
    }

    /// `a` queued after the rest.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.edits.push_act"))]
    fn push_act(&mut self, a: Act) -> Pushed {
        match self.acts.get_mut(usize::from(self.acts_len)) {
            None => Pushed::Full,
            Some(slot) => {
                slot.write(a);
                self.acts_len += 1;
                Pushed::Queued
            }
        }
    }

    /// Every act, oldest first, on the Part it was taken for while the box
    /// still edits it; an unfinished route stays for the next pass, unless
    /// its Sound was loaded over.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_ed.edits.apply_acts")
    )]
    fn apply_acts(&mut self, ui: &mut UiState) {
        let (mut i, mut kept) = (0, 0);
        while let Some(a) = self.act(i) {
            i += 1;
            let pass = match a {
                Act::Route {
                    taken,
                    at,
                    to,
                    mark,
                } => match taken.lands(ui) {
                    Some(p) if p == ui.active_part && ed_cue::load_mark(ui, p) == mark => {
                        // `route` sets the band's status only when the
                        // registry refuses: said as a refused set is, at
                        // its destination. Else the band keeps its own.
                        let was = ui.take_prime_status();
                        let pass = ed_cue::route(ui, at, to);
                        match ui.take_prime_status() {
                            Some(why) => {
                                ui.put_prime_status(Some(why));
                                if let RouteAt::Reg(_, a) = at
                                    && let Some(addr) = EdAddr::sound(a)
                                {
                                    let full = matches!(why, crate::ui::PrimeStatus::Full);
                                    self.refuse(p, addr, Line::new(route_words(why)), full);
                                }
                            }
                            None => ui.put_prime_status(was),
                        }
                        pass
                    }
                    Some(_) | None => Pass::Done,
                },
                Act::Projects => ed_cue::card(ui, None),
                Act::Project(c) => ed_cue::card(ui, Some(c)),
                #[cfg(feature = "midi-map")]
                Act::Map(m) => super::map::apply(ui, m),
                Act::Orbit(c) => ed_cue::orbit(ui, c),
            };
            if let Pass::Wait = pass
                && let Some(slot) = self.acts.get_mut(kept)
            {
                slot.write(a);
                kept += 1;
            }
        }
        self.acts_len = kept as u8;
    }

    /// Refused, for each client to hear.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.edits.refuse"))]
    fn refuse(&mut self, part: PartId, addr: EdAddr, why: Line, route: bool) {
        let mut at = 0;
        while let Some(list) = self.refused.get_mut(at) {
            list.push(part, addr, why, route);
            at += 1;
        }
    }

    /// Follow `p` on the next UI pass, as its key would.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.edits.follow"))]
    pub fn follow(&mut self, p: PartId) {
        self.part = Some(p);
    }

    /// Every queued set, oldest first, as a knob turn on the Part it was
    /// taken for (a Part that has changed engine since drops its Sound's
    /// sets), then the Part to follow: the sets were taken for theirs.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.edits.apply"))]
    pub fn apply(&mut self, ui: &mut UiState) {
        let mut i = 0;
        while i < usize::from(self.len) {
            if let Some(&queued) = self.items.get(i)
                && let Some(at) = queued.taken.lands(ui)
            {
                let refused = match queued.land(ui, at) {
                    Ok(landing) => turn(ui, at, landing),
                    Err(why) => Some(why),
                };
                if let Some(why) = refused {
                    self.refuse(at, queued.addr, why, false);
                }
            }
            i += 1;
        }
        self.len = 0;
        self.apply_acts(ui);
        if let Some(p) = self.part.take() {
            ui.follow_part(p);
        }
        // The pass runs after the hand's input and its flush: ORBIT's
        // edits go to the runner's log here, before the frame's publish
        // (ADR 0082). Nothing touched, nothing sent.
        ui.flush_orbit();
    }
}

/// Why `ed set` can't take a value: each its own `ERR`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetRefusal {
    /// `#n` past the choice's last option.
    NoSuchOption,
    /// A name or `#n` on a continuous param.
    TakesANumber,
    /// A word that names none of the choice's options.
    TakesAName,
}

impl SetRefusal {
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.edits.words"))]
    pub fn words(self) -> &'static str {
        match self {
            SetRefusal::NoSuchOption => NO_SUCH_OPTION.get(),
            SetRefusal::TakesANumber => TAKES_A_NUMBER.get(),
            SetRefusal::TakesAName => TAKES_A_NAME.get(),
        }
    }
}

/// Why `EdState::stored_set` won't take a stored value.
#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoredRefusal {
    /// `describe` lists no such address for the followed Part's engine.
    NotHere,
    /// NaN or an infinity.
    NotFinite,
    /// What `ed set` says of it.
    Set(SetRefusal),
}

#[cfg(any(test, feature = "test-support"))]
impl EdState {
    /// What `ed set <addr>` stores for the stored value `v`, sent as the
    /// cell's own kind says (a choice's `#n`, else the number): checked as
    /// `set` checks it, nothing queued. For a mirror of the unit's screens
    /// (chimera-screen), which writes it itself.
    pub fn stored_set(&mut self, ui: &UiState, addr: EdAddr, v: f32) -> Result<f32, StoredRefusal> {
        if !v.is_finite() {
            return Err(StoredRefusal::NotFinite);
        }
        if !self.since.lists(engine_of(ui), addr) {
            return Err(StoredRefusal::NotHere);
        }
        let val = match fmt_of(ui, addr).and_then(super::describe::names) {
            Some(_) => match option_of(v, usize::from(u8::MAX) + 1) {
                Some(index) => EdValue::Index(index),
                None => return Err(StoredRefusal::Set(SetRefusal::NoSuchOption)),
            },
            None => EdValue::Num(v, super::super::Word::new(b"")),
        };
        resolve(ui, addr, val)
            .map(To::stored)
            .map_err(StoredRefusal::Set)
    }
}

impl Default for EdState {
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.edits.default"))]
    fn default() -> Self {
        Self::new()
    }
}

/// `a`'s format as the Part shows it now: its cell's where a page shows
/// it, else its spec's (as `ed get` reads it).
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.edits.fmt_of"))]
fn fmt_of(ui: &UiState, a: EdAddr) -> Option<ValFmt> {
    let own = ui.cell_own();
    match find(ui, &own, a) {
        Some((def, i, ctx)) => Some(view::view(def, i, &ctx).fmt()),
        None => Some(a.param().spec()?.fmt),
    }
}

/// The stored value `val` means for `a`, or why not: a choice's name (its
/// own, matched exactly, the typed word kept), its option number, or a
/// number.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.edits.resolve"))]
fn resolve(ui: &UiState, a: EdAddr, val: EdValue) -> Result<To, SetRefusal> {
    let names = fmt_of(ui, a).and_then(super::describe::names);
    match (val, names) {
        (EdValue::Index(n), Some(names)) => match names.get(usize::from(n.get())) {
            Some(_) => Ok(To::Opt(n)),
            None => Err(SetRefusal::NoSuchOption),
        },
        (EdValue::Index(_), None) => Err(SetRefusal::TakesANumber),
        (EdValue::Num(_, word) | EdValue::Name(word), Some(names)) => {
            let mut i = 0;
            while i < names.len() {
                if names[i].as_bytes() == word.as_bytes() {
                    return u8::try_from(i)
                        .map(|n| To::Opt(OptIndex::new(n)))
                        .map_err(|_| SetRefusal::NoSuchOption);
                }
                i += 1;
            }
            Err(SetRefusal::TakesAName)
        }
        (EdValue::Num(n, _), None) => Ok(To::Num(n)),
        (EdValue::Name(_), None) => Err(SetRefusal::TakesANumber),
    }
}

/// `ed route`'s answer, `OK queued` or `ERR`: on the followed Part's
/// engine, a tap's cell only on ALGO.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.edits.route"))]
pub(super) fn route(
    c: RouteCell,
    to: RouteTo,
    ui: &UiState,
    q: Option<&mut EdState>,
    w: &mut dyn Write,
) -> fmt::Result {
    let Some(q) = q else {
        return w.write_str(ROUTE_UNBUILT.get());
    };
    let engine = engine_of(ui);
    if !c.on(engine) {
        w.write_str(ROUTE_HAS_NO.get())?;
        c.write(w)?;
        return w.write_str(HERE.get());
    }
    let at = match c {
        RouteCell::Matrix {
            src,
            dest: RouteDest::Fixed(f),
        } => RouteAt::Fixed(src.row(), f),
        RouteCell::Matrix {
            src,
            dest: RouteDest::Reg(a),
        } => RouteAt::Reg(src.row(), a.param()),
        RouteCell::Jack(j) => RouteAt::Jack(j),
    };
    let to = match to {
        RouteTo::Amount(a) => Some(a.get()),
        RouteTo::Off => None,
    };
    let taken = Taken::Sound {
        part: ui.active_part,
        engine,
    };
    let mark = ed_cue::load_mark(ui, ui.active_part);
    match q.push_route(taken, at, to, mark) {
        Pushed::Full => w.write_str(BUSY.get()),
        Pushed::Queued => w.write_str(QUEUED.get()),
    }
}

/// `ed projects`' answer: one re-list queued, however often asked.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.edits.projects"))]
pub(super) fn projects(q: Option<&mut EdState>, w: &mut dyn Write) -> fmt::Result {
    let Some(q) = q else {
        return w.write_str(PROJECTS_UNBUILT.get());
    };
    let mut i = 0;
    while let Some(a) = q.act(i) {
        if let Act::Projects = a {
            return w.write_str(QUEUED.get());
        }
        i += 1;
    }
    queued(q.push_act(Act::Projects), w)
}

/// `ed project …`'s answer: what the box would refuse now is said at
/// once; the rest is queued, and checked again in the UI pass.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.edits.project"))]
pub(super) fn project(
    c: ProjectCmd,
    ui: &UiState,
    q: Option<&mut EdState>,
    w: &mut dyn Write,
) -> fmt::Result {
    let Some(q) = q else {
        return w.write_str(PROJECT_UNBUILT.get());
    };
    match super::project::check(c, ui) {
        Err(why) => why.write(w),
        Ok(()) => queued(q.push_act(Act::Project(c)), w),
    }
}

/// `ed map …`'s answer: what the box would refuse now is said at once;
/// the rest is queued, and checked again in the UI pass.
#[cfg(feature = "midi-map")]
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.edits.map"))]
pub(super) fn map(
    c: super::map::MapCmd,
    ui: &UiState,
    q: Option<&mut EdState>,
    w: &mut dyn Write,
) -> fmt::Result {
    let Some(q) = q else {
        return w.write_str(MAP_UNBUILT.get());
    };
    match super::map::check(c, ui) {
        Err(why) => why.write(w),
        Ok(a) => queued(q.push_map(a), w),
    }
}

/// `ed maps`' answer: one listing queued, however often asked.
#[cfg(feature = "midi-map")]
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.edits.maps"))]
pub(super) fn maps(q: Option<&mut EdState>, w: &mut dyn Write) -> fmt::Result {
    let Some(q) = q else {
        return w.write_str(MAP_UNBUILT.get());
    };
    let mut i = 0;
    while let Some(a) = q.act(i) {
        if let Act::Map(super::map::MapAct::List) = a {
            return w.write_str(QUEUED.get());
        }
        i += 1;
    }
    queued(q.push_act(Act::Map(super::map::MapAct::List)), w)
}

/// `ed learn`'s answer: an address `describe` lists for the followed Part
/// on a Part's own page or its mixer, a knob a control may drive.
#[cfg(feature = "midi-map")]
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.edits.learn"))]
pub(super) fn learn(
    c: super::map::LearnCmd,
    ui: &UiState,
    q: Option<&mut EdState>,
    w: &mut dyn Write,
) -> fmt::Result {
    let Some(q) = q else {
        return w.write_str(MAP_UNBUILT.get());
    };
    let listed = match c {
        super::map::LearnCmd::At(a) => q.since.lists(engine_of(ui), a),
        super::map::LearnCmd::Off => true,
    };
    match super::map::learn_check(c, ui, listed) {
        Err(why) => why.write(w),
        Ok(a) => queued(q.push_map(a), w),
    }
}

/// `ed orbit|scene|chord|scale|step|pool …`'s answer: what the box would
/// refuse now is said at once; the rest is queued, and checked again in
/// the UI pass.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.edits.orbit"))]
pub(super) fn orbit(
    c: super::orbit::OrbitCmd,
    ui: &UiState,
    q: Option<&mut EdState>,
    w: &mut dyn Write,
) -> fmt::Result {
    let Some(q) = q else {
        return super::orbit::NotNow::Unbuilt.write(w);
    };
    match super::orbit::check(c, ui) {
        Err(why) => why.write(w),
        Ok(()) => queued(q.push_act(Act::Orbit(c)), w),
    }
}

/// `OK queued`, or `ERR busy` past the queue.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.edits.queued"))]
fn queued(p: Pushed, w: &mut dyn Write) -> fmt::Result {
    match p {
        Pushed::Full => w.write_str(BUSY.get()),
        Pushed::Queued => w.write_str(QUEUED.get()),
    }
}

/// The answer, `OK queued` or `ERR`: whole, for `answer_in`.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.edits.set"))]
pub(super) fn set(
    addr: EdAddr,
    val: EdTo,
    ui: &UiState,
    q: Option<&mut EdState>,
    w: &mut dyn Write,
) -> fmt::Result {
    let part = ui.active_part;
    let engine = engine_of(ui);
    let Some(q) = q else {
        return w.write_str(SET_UNBUILT.get());
    };
    let taken = Taken::of(addr.at(), part, engine);
    let Some(taken) = taken.filter(|_| q.since.lists(engine, addr)) else {
        w.write_str(SET_HAS_NO.get())?;
        addr.write(w)?;
        return w.write_str(HERE.get());
    };
    if let Taken::Orbit = taken
        && dimmed(ui, addr)
    {
        w.write_str(SET.get())?;
        addr.write(w)?;
        return w.write_str(DIMMED.get());
    }
    let resolved = match val {
        EdTo::Default => Ok(Want::Fresh),
        EdTo::Value(val) => resolve(ui, addr, val).map(Want::To),
    };
    let want = match resolved {
        Ok(want) => want,
        Err(why) => {
            w.write_str(SET.get())?;
            addr.write(w)?;
            w.write_char(' ')?;
            w.write_str(why.words())?;
            return w.write_char('\n');
        }
    };
    match q.push(taken, addr, want) {
        Pushed::Full => w.write_str(BUSY.get()),
        Pushed::Queued => w.write_str(QUEUED.get()),
    }
}

lit!(
    /// A refused set's line's head.
    REFUSED_HEAD = "refused "
);
lit!(
    /// The unlisted refusals' line's head, before their count.
    REFUSED_MORE = "refused more "
);
lit!(MATRIX_FULL = "MATRIX FULL");
lit!(NOT_MODULATABLE = "NOT MODULATABLE");
lit!(ALREADY_ROUTED = "ALREADY ROUTED");

/// A dropped route's words, the focus band's (`PrimeStatus::label`), kept
/// here: the band's copy would split out of bank 1 for this call.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_ed.edits.route_words")
)]
fn route_words(why: crate::ui::PrimeStatus) -> &'static str {
    use crate::ui::PrimeStatus;
    // Every status, so a new one names its words here. The registry
    // refuses only the first three (`From<RegistryError>`).
    match why {
        PrimeStatus::Full => MATRIX_FULL.get(),
        PrimeStatus::NotModulatable => NOT_MODULATABLE.get(),
        PrimeStatus::AlreadyRouted => ALREADY_ROUTED.get(),
        PrimeStatus::Added => ADDED.get(),
        PrimeStatus::SourceInUse => SOURCE_IN_USE.get(),
        #[cfg(feature = "midi-map")]
        PrimeStatus::Learn(_) => "",
    }
}
lit!(ADDED = "ADDED");
lit!(SOURCE_IN_USE = "SOURCE IN USE");
lit!(NO_SUCH_OPTION = "has no such option");
lit!(
    /// A set of a dimmed cell's tail: BPM while a MIDI clock leads.
    DIMMED = " is dimmed: a MIDI clock leads\n"
);
lit!(TAKES_A_NUMBER = "takes a number");
lit!(TAKES_A_NAME = "takes one of its names");
lit!(
    /// `ed set <addr> default` where the cell has no default it could store.
    NO_DEFAULT = "NO DEFAULT"
);
lit!(ROUTE_UNBUILT = "ERR ed route is not in this build\n");
lit!(PROJECTS_UNBUILT = "ERR ed projects is not in this build\n");
lit!(PROJECT_UNBUILT = "ERR ed project is not in this build\n");
#[cfg(feature = "midi-map")]
lit!(MAP_UNBUILT = "ERR ed map is not in this build\n");
lit!(ROUTE_HAS_NO = "ERR ed route has no ");
lit!(SET_UNBUILT = "ERR ed set is not in this build\n");
lit!(SET_HAS_NO = "ERR ed set has no ");
lit!(
    /// A set's refusal's head, before its address and why.
    SET = "ERR ed set "
);
lit!(
    /// The queue is full.
    BUSY = "ERR busy\n"
);
lit!(
    /// A set or route taken, for the UI pass.
    QUEUED = "OK queued\n"
);

#[cfg(test)]
mod tests;
