// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! `ed since <n>`: the editor pulls what changed. `<n>` is the number of
//! the last answer it got (`0`: nothing yet). The unit keeps, per section,
//! a copy of what it last reported, and each of two clients' last answer's
//! number (`Gen`) and what it hasn't been told since (`clients`, ADR 0354);
//! if `<n>` is a client's, each section's live state is compared with its
//! copy, at f32 bits, and only what differs or wasn't told is answered,
//! else everything (ADR 0276, 0285, 0289). The answer:
//!
//! ```text
//! (an empty line, opening every answer holding a whole section)
//! part <n> <ENGINE>                       PART, whole
//! panel <name> <variant>
//! val <addr> <normalized> <stored> "<text>"
//! held <addr> <normalized> "<text>"       (a refused choice the box dims)
//! source "<text>"
//! routes <n>                              ROUTES, whole
//! route <SRC>:<DEST> <amount> "<text>"
//! unroute <SRC>:<DEST>                    (a diff's: the route gone)
//! map <n> <"<name>"|none> keep <on|off>   MAP, whole
//! row S<i> <input> <kind> <addr> <min> <max> <on|off> <live|dead>
//! row M<i> … <live|dead|shadowed>
//! learn <off|armed <addr>|sensing S<i>|pointing> "<note>"
//! mapfile "<name>"
//! mixer                                   MIXER, whole
//! panel REVERB <TYPE>
//! panel DELAY <FREE|SYNC>
//! val PART3.LEVEL …
//! orbit                                   ORBIT, whole
//! song <playing|stopped> clock <INT|EXT> scene <n> queued <n|-> edited <yes|no>
//! slot <n> <saved|neutral> rev <r>
//! val RING2.HITS …
//! chord <seg> <degree>
//! scale <mask>
//! step <ring> <i> <note>
//! pool <ring> <note>…
//! settings                                SETTINGS, whole
//! val THEME.ACCENT …
//! project "<name>" <id|new> <clean|edited> gen <g|->
//! sound <n> "<name>" <clean|edited|stale>
//! toast "<text>"
//! projects <n> [more]                     (the listing, whole on a re-list)
//! proj <id> "<name>" <ok|bad|newer> gen <g|->
//! OK <m> [more]
//! ```
//!
//! A section answers whole after another Part or engine (PART), a change
//! in what its texts read beside the bits, or when it is owed. A whole
//! section opens with its header, and the editor drops what it held for
//! that section. Sections are measured first and taken in order while the
//! answer fits `ANSWER_BYTES_MAX`; one that doesn't is owed, and the
//! answer ends `OK <m> more`: the editor asks again at once. A section
//! past the bound by itself is `ERR ed since too large`, keeping nothing.
//!
//! `m` is the new number. A `val` is `ed get`'s own line (`value::reading`),
//! so the two never disagree. A `refused` line is a set the box refused
//! at its turn since the last answer (`edits::Refusals`, the newest four),
//! in its toast's words, at the end of PART; one refused at `ERR` time is
//! said in that answer alone. Only the followed Part's, and only while PART
//! is a diff: a whole PART says none, and every answer to a client's own
//! number drops that client's; a new client takes on those the one answered
//! last wasn't told (ADR 0337, 0354). The
//! number moves before the answer is written, so an answer that never
//! reached the editor leaves it asking with a stale one: everything again.
//!
//! Runs only in the console's answer path, never in audio. The unit never
//! pushes: no sequence numbers, timers or hashes.

use core::fmt::{self, Write};
use core::mem::MaybeUninit;

use core::num::NonZeroU32;

use super::EdAddr;
use super::addr::{BusBlock, EdBlock, GlobalBlock, OrbitBlock};
use super::edits::Refusals;
use super::lit::{SOURCE, UNQUOTE, lit};
use super::route::Routes;
use super::schema::Schema;
use super::value::{engine_of, source_text, text_ctx};
use crate::addr::BlockRef;
use crate::console::ANSWER_BYTES_MAX;
use crate::dsp::chorus::ChorusMode;
use crate::dsp::delay::{DelaySync, DelayType};
use crate::dsp::reverb::ReverbType;
use crate::orbit::scene::{SCENES, SceneIdx};
use crate::project::{PartId, PartStatus, ProjectStatus, part_status};
use crate::ui::UiState;
use crate::ui::cell_text::CellOwn;
use crate::ui::view::SlotCtx;
use chimera_engine::block::DiskCode;
use chimera_engine::fmt_buf::{ByteCount, Fnv64};
use chimera_engine::params::EngineType;

mod clients;
mod clock;
mod panels;
mod sections;
mod slots;
mod walk;

pub(super) use clients::CLIENTS;
use clients::{Asker, Client, Clients, SetLine};
use clock::ClockSeen;
use panels::{PANELS, panels, same_panels, shown_at};
pub use panels::{PANELS_MAX, panels_used};
pub(super) use slots::Described;
use slots::described_in;
pub use slots::slots_used;
use walk::{Say, values};

/// The number of an answer: never 0 (that is the editor's "I have
/// nothing"), and under a billion so it fits the nine digits `ed since`
/// takes. Past the last it wraps to 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gen(u32);

impl Gen {
    const LAST: u32 = 999_999_999;
    pub const FIRST: Gen = Gen(1);

    /// `n` as a number: `None` for 0, which is no answer at all.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.since.new"))]
    pub const fn new(n: u32) -> Option<Gen> {
        if n == 0 || n > Gen::LAST {
            None
        } else {
            Some(Gen(n))
        }
    }

    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.since.next"))]
    pub const fn next(self) -> Gen {
        if self.0 == Gen::LAST {
            Gen::FIRST
        } else {
            Gen(self.0 + 1)
        }
    }

    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.since.get"))]
    pub const fn get(self) -> u32 {
        self.0
    }
}

/// A value's f32 bits as last reported.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Bits(u32);

impl Bits {
    /// Never a stored value (an f32 NaN): a block the Sound lacks, so a
    /// block that appears is reported whatever it holds.
    const ABSENT: Bits = Bits(u32::MAX);

    /// A refused choice the box dims in the slot's cell, by its code, over
    /// the cell's stored value: a NaN no stored value is, nor `ABSENT`,
    /// that moves when either does. A choice stores a whole code below
    /// 256, whose f32 bits all sit in the top 16, the sign 0: those 15
    /// and the held code's 8 fill the NaN's 23.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.since.held"))]
    fn held(stored: f32, code: u8) -> Bits {
        let top = (stored.to_bits() >> 16_u32) & 0x7FFF_u32;
        Bits(0x7F80_0000 | (top << 8_u32) | u32::from(code))
    }
}

/// The values PART keeps: one for each param of every block the followed
/// engine's schema has (`reachable`), in `block_at` order, a block the
/// Sound lacks included (so a slot never moves). DRUM's twelve pads take
/// the most; a test says it holds every engine's. 712 with OUT's WIDTH
/// (ADR 0294); 725 with each pad's VARIETY and KIT VARIETY (ADR 0372).
pub const SLOTS: usize = 725;
/// The values MIXER keeps: each Part's mix and sends, then the buses.
pub const MIXER_SLOTS: usize = mixer_slots();
/// `Described`'s words: the most slots a schema has.
const MASK_WORDS: usize = SLOTS.div_ceil(32);

/// The mixer's slots, counted from its blocks' tables.
const fn mixer_slots() -> usize {
    let parts = PartId::ALL.len()
        * (BlockRef::Part.specs().len() + chimera_engine::params::OutParams::SENDS.len());
    let mut n = parts;
    let mut i = 0;
    while i < BusBlock::ALL.len() {
        n += BusBlock::ALL[i].block().specs().len();
        i += 1;
    }
    n
}

const _: () = assert!(MIXER_SLOTS <= SLOTS);

/// The values SETTINGS keeps: THEME's, MIDI CONFIG's and RANDOMIZE's. A
/// Part's (CHANNELS, OUTPUTS, TUNING, LIVE SNAP) are the mixer's slots.
pub const SETTINGS_SLOTS: usize = settings_slots();
/// SETTINGS' described mask's words: two since CAMERA made 33 (ADR 0398).
const SETTINGS_WORDS: usize = SETTINGS_SLOTS.div_ceil(32);

const _: () = assert!(SETTINGS_SLOTS <= SLOTS);

/// The values ORBIT keeps: the chords', each ring's, the tempo's.
pub const ORBIT_SLOTS: usize = orbit_slots();
/// ORBIT's described mask's words.
const ORBIT_WORDS: usize = ORBIT_SLOTS.div_ceil(32);

const _: () = assert!(ORBIT_SLOTS <= SLOTS);

const fn orbit_slots() -> usize {
    let mut n = 0;
    let mut i = 0;
    while i < OrbitBlock::ALL.len() {
        n += OrbitBlock::ALL[i].block().specs().len();
        i += 1;
    }
    n
}

const fn settings_slots() -> usize {
    let mut n = 0;
    let mut i = 0;
    while i < GlobalBlock::ALL.len() {
        n += GlobalBlock::ALL[i].block().specs().len();
        i += 1;
    }
    n
}

/// What an answer's sections read: the box, its cells' context, the
/// refusals PART says, and the synced cells' clock, read once so both
/// passes see one fold (private #1059); and whose answer it is.
#[derive(Clone, Copy)]
struct Reading<'a> {
    ui: &'a UiState,
    own: &'a CellOwn,
    refused: &'a Refusals,
    clock: ClockSeen,
    who: Client,
}

lit!(
    /// MIXER's header, whole.
    MIXER = "mixer\n"
);
lit!(
    /// SETTINGS' header, whole.
    SETTINGS = "settings\n"
);
lit!(
    /// ORBIT's header, whole.
    ORBIT = "orbit\n"
);
lit!(
    /// After `OK <m>`: sections are owed.
    MORE = " more"
);
lit!(
    /// The answer's last line's head.
    OK = "OK "
);

/// What a pass of `since`'s answer does with it.
#[derive(Clone, Copy)]
enum Pass {
    /// Count its bytes; keep nothing.
    Measure,
    /// Write it, and keep what it said.
    Commit,
    /// Count the lines beside the values and the refusals: what another
    /// client must hear whole once this answer brings the copy up to date.
    Beside,
}

/// A part of `since`'s answer, with its own copy and its own rule for
/// answering whole, in the order an answer takes them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    /// The followed Part's Sound (and kit): protocol 3's answer.
    Part,
    /// The followed Part's mod matrix: every present cell.
    Routes,
    /// The followed Part's MIDI MAP: its Sound's rows, its controller
    /// map's, learn, the card's maps.
    Map,
    /// Every Part's mix and sends, the buses.
    Mixer,
    /// ORBIT's chords, rings and tempo, the song's line, its slots, and
    /// the scene's chords, CUSTOM set, steps and pools.
    Orbit,
    /// THEME, MIDI CONFIG, RANDOMIZE; the project's and Parts' state, the
    /// toast, the listing.
    Settings,
}

impl Section {
    pub const ALL: [Section; 6] = [
        Section::Part,
        Section::Routes,
        Section::Map,
        Section::Mixer,
        Section::Orbit,
        Section::Settings,
    ];

    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.since.bit"))]
    const fn bit(self) -> u8 {
        match self {
            Section::Part => 1,
            Section::Routes => 2,
            Section::Map => 4,
            Section::Mixer => 8,
            Section::Orbit => 32,
            Section::Settings => 16,
        }
    }

    /// The section that reports `a`.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.since.of"))]
    pub(super) const fn of(a: EdBlock) -> Section {
        match a {
            EdBlock::Sound(_) | EdBlock::Pad(..) => Section::Part,
            EdBlock::Part(..) | EdBlock::Bus(_) => Section::Mixer,
            EdBlock::Global(_) => Section::Settings,
            EdBlock::Orbit(_) => Section::Orbit,
        }
    }
}

/// Sections, as a set: the ones an answer owes.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Sections(u8);

impl Sections {
    const NONE: Sections = Sections(0);
    const ALL: Sections = {
        let mut b = 0;
        let mut i = 0;
        while i < Section::ALL.len() {
            b |= Section::ALL[i].bit();
            i += 1;
        }
        Sections(b)
    };

    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.since.has_sec"))]
    const fn has(self, s: Section) -> bool {
        self.0 & s.bit() != 0
    }

    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.since.with"))]
    const fn with(self, s: Section) -> Sections {
        Sections(self.0 | s.bit())
    }
}

/// The context PART's texts read: `value::text_ctx` without what only a
/// mixer cell reads. The delay's SYNC makes its TIME cell the note (ADR
/// 0302), a MIXER page's, so its flip is `MixSeen`'s and no text of
/// PART's moves. The other mixer fields stay as protocol 3 compared them.
#[derive(Clone, Copy, PartialEq)]
struct PartCtx(SlotCtx);

impl PartCtx {
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.since.part_ctx"))]
    fn of(mut c: SlotCtx) -> PartCtx {
        c.delay_sync = DelaySync::Free;
        PartCtx(c)
    }
}

/// What the Part looked like when last reported.
#[derive(Clone, Copy)]
struct Seen {
    part: PartId,
    engine: EngineType,
    panels: [&'static str; PANELS],
    /// What the box's text reads beside the bits (`cell_text`), as
    /// `value::text_ctx` has it: the cells resolve against it, so a change
    /// moves texts under unchanged bits and the values are answered whole.
    ctx: PartCtx,
    /// Bank 2 can't play: `closed_text` reads FILTER.KIND and VOICEFX.TYPE as
    /// NEEDS UPDATE then, so it moves those texts under unchanged bits.
    closed: bool,
}

/// What the mixer's texts read beside the bits, when last reported: a
/// change answers MIXER whole.
#[derive(Clone, Copy, PartialEq, Eq)]
struct MixSeen {
    rev: ReverbType,
    chorus: ChorusMode,
    delay: DelayType,
    /// The delay's SYNC: TIME's cell is the ms or the note (ADR 0302).
    sync: DelaySync,
    plate: bool,
    closed: bool,
}

/// The tempo in quarters of a BPM, the grid it is published on
/// (`meter::clock_word`): 16 bits hold every tempo the word does.
#[derive(Clone, Copy, PartialEq, Eq)]
struct QuarterBpm(u16);

impl QuarterBpm {
    /// `t`, which sits on the grid already (`meter::rev_clock` reads it
    /// off the word): a cast, where `clock_word`'s round is bank 1's.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_ed.since.quarter_bpm")
    )]
    fn of(t: crate::dsp::rev::sync::Tempo) -> QuarterBpm {
        QuarterBpm((t.0 * 4.0) as u16)
    }
}

/// PART's copy: protocol 3's.
struct PartCopy {
    seen: Option<Seen>,
    last: [Bits; SLOTS],
    /// Built on the first answer that has values, again for another engine.
    described: Option<Described>,
}

/// ROUTES' copy: the Part's routes as last reported, and whose. `kept`
/// is uninit while `seen` is `None`: `EdState::new` writes no copy.
struct RoutesCopy {
    seen: Option<(PartId, EngineType)>,
    kept: MaybeUninit<Routes>,
}

impl RoutesCopy {
    /// The copy, if one was kept for `(part, engine)`.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.since.routes_of"))]
    fn of(&self, part: PartId, engine: EngineType) -> Option<&Routes> {
        match self.seen {
            // SAFETY: `seen` is set only by `keep`, after it writes `kept`.
            Some(s) if s == (part, engine) => Some(unsafe { self.kept.assume_init_ref() }),
            Some(_) | None => None,
        }
    }

    /// `r` kept for `(part, engine)`.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_ed.since.routes_keep")
    )]
    fn keep(&mut self, part: PartId, engine: EngineType, r: Routes) {
        self.kept.write(r);
        self.seen = Some((part, engine));
    }
}

/// MAP's copy: what its lines read when last reported, hashed. The rows
/// (with the header and the card's maps) whole on any change; learn alone. None
/// without `midi-map`.
#[cfg_attr(
    not(feature = "midi-map"),
    expect(dead_code, reason = "only midi-map's edits fill it")
)]
struct MapCopy {
    seen: Option<MapSeen>,
}

/// MAP's lines as last reported: what the rows and learn's line read,
/// hashed (`map::rows_hash`, `learn_hash`).
#[derive(Clone, Copy)]
#[cfg_attr(
    not(feature = "midi-map"),
    expect(dead_code, reason = "only midi-map's edits fill it")
)]
struct MapSeen {
    rows: u32,
    learn: u32,
}

/// MIXER's copy.
struct MixerCopy {
    seen: Option<MixSeen>,
    /// The clock MIXER's last answer read; none before any.
    clock: Option<ClockSeen>,
    last: [Bits; MIXER_SLOTS],
    described: Option<Described>,
}

/// What SETTINGS' texts read beside the bits, when last reported: CHAIN
/// MAP's PAGES and the CONTROL channels a Part's own takes (they dim). A
/// change answers SETTINGS whole.
#[derive(Clone, Copy, PartialEq, Eq)]
struct SetSeen {
    pages: crate::ui::theme_settings::Pages,
    clash: u16,
}

/// A line as last reported: a hash of its bytes (`None`: none said).
#[derive(Clone, Copy, PartialEq, Eq)]
struct LineSeen(Option<NonZeroU32>);

impl LineSeen {
    const NONE: LineSeen = LineSeen(None);

    /// `line`'s bytes, hashed.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.since.line_of"))]
    fn of(line: impl Fn(&mut dyn Write) -> fmt::Result) -> Result<LineSeen, fmt::Error> {
        let mut h = Fnv64::NEW;
        line(&mut h)?;
        let fold = (h.0 ^ (h.0 >> 32)) as u32;
        Ok(LineSeen(Some(
            NonZeroU32::new(fold).unwrap_or(NonZeroU32::MIN),
        )))
    }
}

/// The project's and each Part's marks (`project_status`, `part_status`)
/// as last hashed, at the project's revision then. The project's CRC costs
/// about 1.7 ms on the chip (`StatusCache`): while the project moves, the
/// marks are hashed again at most once every `MARKS_EVERY` answers, so a
/// drag polled at 30 Hz costs a fifth of a millisecond an answer and a
/// mark lags at most a quarter second; a whole SETTINGS hashes them now.
#[derive(Clone, Copy)]
struct Marks {
    rev: u32,
    project: ProjectStatus,
    sounds: [PartStatus; PartId::ALL.len()],
    /// Answers since they were hashed.
    age: u8,
}

const MARKS_EVERY: u8 = 8;

impl Marks {
    /// The marks now.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.since.marks_now"))]
    fn now(ui: &UiState) -> Marks {
        let p = ui.project();
        Marks {
            rev: p.rev(),
            project: ui.project_status(),
            sounds: PartId::ALL.map(|n| part_status(p, n)),
            age: 0,
        }
    }
}

/// SETTINGS' copy: its values, and its lines as last reported.
struct SettingsCopy {
    seen: Option<SetSeen>,
    /// What `describe` lists of its slots, its words.
    listed: Option<[u32; SETTINGS_WORDS]>,
    marks: Option<Marks>,
    last: [Bits; SETTINGS_SLOTS],
    project: LineSeen,
    sounds: [LineSeen; PartId::ALL.len()],
    /// Each Part's engine as last said (`settings::engine_line`).
    engines: [LineSeen; PartId::ALL.len()],
    toast: LineSeen,
    /// The listing's revision as last reported.
    listing: Option<u16>,
}

/// What ORBIT's texts read beside the bits, when last reported: the
/// clock that leads (BPM dims under a MIDI clock) and bank 2's door
/// (closed, its cells read NEEDS UPDATE). A change answers ORBIT whole.
#[derive(Clone, Copy, PartialEq, Eq)]
struct OrbitSeen {
    clock: crate::orbit::clock::ClockSource,
    closed: bool,
}

/// ORBIT's lines as last reported: the song line's hash, the slots', the
/// values and the scene's notes and chords.
#[derive(Clone, Copy)]
struct OrbitKept {
    song: LineSeen,
    slots: [super::orbit::SlotLine; SCENES],
    last: [Bits; ORBIT_SLOTS],
    notes: super::orbit::Notes,
}

/// ORBIT's copy, made on its first use (a set's check or an answer):
/// `EdState::new` writes a byte for it.
struct OrbitCopy {
    /// What `describe` lists of its slots, its words.
    listed: [u32; ORBIT_WORDS],
    seen: Option<OrbitSeen>,
    /// `None` until an answer has values.
    kept: Option<OrbitKept>,
}

impl OrbitCopy {
    /// The copy, made now if it wasn't.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_ed.since.orbit_copy")
    )]
    fn made(c: &mut Option<OrbitCopy>) -> &mut OrbitCopy {
        c.get_or_insert_with(|| {
            let mut words = None;
            Described::kept(Schema::Orbit, &mut words);
            OrbitCopy {
                listed: words.unwrap_or([0; ORBIT_WORDS]),
                seen: None,
                kept: None,
            }
        })
    }
}

/// What `ed since` keeps: its clients, and each section's copy, which they
/// share. The shell owns it, in `EdState`.
pub struct EdSince {
    /// Made by the first answer.
    clients: Option<Clients>,
    part: PartCopy,
    routes: RoutesCopy,
    mixer: MixerCopy,
    orbit: Option<OrbitCopy>,
    settings: SettingsCopy,
    map: MapCopy,
}

impl EdSince {
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.since.new.1"))]
    pub const fn new() -> EdSince {
        EdSince {
            clients: None,
            part: PartCopy {
                seen: None,
                last: [Bits(0); SLOTS],
                described: None,
            },
            routes: RoutesCopy {
                seen: None,
                kept: MaybeUninit::uninit(),
            },
            map: MapCopy { seen: None },
            orbit: None,
            mixer: MixerCopy {
                seen: None,
                clock: None,
                last: [Bits(0); MIXER_SLOTS],
                described: None,
            },
            settings: SettingsCopy {
                seen: None,
                listed: None,
                marks: None,
                last: [Bits(0); SETTINGS_SLOTS],
                project: LineSeen::NONE,
                sounds: [LineSeen::NONE; PartId::ALL.len()],
                engines: [LineSeen::NONE; PartId::ALL.len()],
                toast: LineSeen::NONE,
                listing: None,
            },
        }
    }

    /// `describe` lists `a` for the Part followed on `engine`: `set` takes
    /// only these.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.since.lists"))]
    pub(super) fn lists(&mut self, engine: EngineType, a: EdAddr) -> bool {
        if !a.at().reachable(engine) {
            return false;
        }
        match Section::of(a.at()) {
            Section::Part => described_in(&mut self.part.described, Schema::Engine(engine)).has(a),
            Section::Mixer => described_in(&mut self.mixer.described, Schema::Mixer).has(a),
            Section::Orbit => {
                let c = OrbitCopy::made(&mut self.orbit);
                Described::kept(Schema::Orbit, &mut Some(c.listed)).has(a)
            }
            Section::Settings => {
                Described::kept(Schema::Settings, &mut self.settings.listed).has(a)
            }
            // No address is a route's or a map row's: those are cells
            // (`ed route`) and rows (`ed map`).
            Section::Routes | Section::Map => false,
        }
    }

    /// The whole answer, `OK <m>` included.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.since.answer"))]
    pub(super) fn answer(
        &mut self,
        held: Option<Gen>,
        ui: &UiState,
        refused: &mut [Refusals; CLIENTS],
        w: &mut dyn Write,
    ) -> fmt::Result {
        self.answer_within(held, ui, refused, w, ANSWER_BYTES_MAX)
    }

    /// The answer, at most `max` bytes: each section measured first
    /// (writing nothing, keeping nothing), then taken in order while the
    /// answer fits, the rest owed (`OK <m> more`). A section past `max` by
    /// itself is `ERR ed since too large`, and nothing is kept.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_ed.since.answer_within")
    )]
    pub(super) fn answer_within(
        &mut self,
        held: Option<Gen>,
        ui: &UiState,
        refused: &mut [Refusals; CLIENTS],
        w: &mut dyn Write,
        max: usize,
    ) -> fmt::Result {
        let clients = self.clients.get_or_insert_with(Clients::new);
        let (who, asker) = clients.asking(held);
        let owed = match asker {
            Asker::Current => clients.owed(who),
            Asker::LostOne | Asker::New => Sections::ALL,
        };
        let [first, second] = refused;
        let (refused, others) = match who {
            Client::First => (first, &*second),
            Client::Second => (second, &*first),
        };
        // What the client answered last wasn't told, as it may be that one
        // (a reloaded page): never what it was (ADR 0337).
        if asker == Asker::New {
            *refused = *others;
        }
        let own = ui.cell_own();
        let clock = ClockSeen::now(ui, &own);
        let m = clients.next();
        // The empty line and the longest `OK` line, always room for both.
        let tail = "\nOK 999999999 more\n".len();
        let room = max.saturating_sub(tail);
        let (mut take, mut total, mut whole) = (Sections::NONE, 0, false);
        for s in Section::ALL {
            let mut size = ByteCount(0);
            let at = Reading {
                ui,
                own: &own,
                refused,
                clock,
                who,
            };
            let w_s = self.section(s, owed.has(s), at, Pass::Measure, &mut size)?;
            if size.0 > room {
                return w.write_str(TOO_LARGE.get());
            }
            if total + size.0 <= room {
                take = take.with(s);
                total += size.0;
                whole |= w_s;
            }
        }
        // What isn't taken is owed: whole next time.
        let left = Sections(Sections::ALL.0 & !take.0);
        if let Some(clients) = &mut self.clients {
            clients.issue(who, m, left);
        }
        if whole {
            // The editor ignores an empty line. It ends a fragment a cut-off
            // answer left, so a header is never glued onto it.
            w.write_char('\n')?;
        }
        for s in Section::ALL {
            if take.has(s) {
                let at = Reading {
                    ui,
                    own: &own,
                    refused,
                    clock,
                    who,
                };
                self.tell_other(s, at)?;
                self.section(s, owed.has(s), at, Pass::Commit, w)?;
            }
        }
        // Said, stale or not the followed Part's: none kept past an answer
        // to the client's own number, but one that owed it PART whole.
        if asker == Asker::Current && !owed.has(Section::Part) {
            refused.clear();
        }
        w.write_str(OK.get())?;
        super::lit::uint(w, m.get())?;
        if left != Sections::NONE {
            w.write_str(MORE.get())?;
        }
        w.write_char('\n')
    }

    /// Before `section` brings the copy up to date: what moved in it beside the
    /// values is the other client's whole.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_ed.since.tell_other")
    )]
    fn tell_other(&mut self, section: Section, at: Reading<'_>) -> fmt::Result {
        if self
            .clients
            .as_ref()
            .is_some_and(|clients| clients.other_listens(at.who))
        {
            let mut beside = ByteCount(0);
            let moved = self.section(section, false, at, Pass::Beside, &mut beside)?;
            if (moved || beside.0 > 0)
                && let Some(clients) = &mut self.clients
            {
                clients.owe_other(at.who, section);
            }
        }
        Ok(())
    }

    /// PART: the followed Part's panels, values and TAPE's source.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_ed.since.part_section")
    )]
    fn part_section(
        &mut self,
        owed: bool,
        at: Reading<'_>,
        pass: Pass,
        w: &mut dyn Write,
    ) -> Result<bool, fmt::Error> {
        let Reading {
            ui,
            own,
            refused,
            clock,
            who,
        } = at;
        let delay = clock.delay;
        let known = if owed { None } else { self.part.seen };
        let part = ui.active_part;
        let engine = engine_of(ui);
        // Another Part or engine is a new Sound: all of it.
        let same = known.is_some_and(|k| k.part == part && k.engine == engine);
        let ctx = text_ctx(ui, own);
        let closed = ui.bank2().is_some_and(|b| !b.is_open());
        let now = panels(engine, &ctx, ui.project().kit(part));
        let seen = PartCtx::of(ctx);
        let was = match known {
            Some(k) if same => k.panels,
            _ => [""; PANELS],
        };
        // The texts too: whole again if the cells' context moved, or a
        // panel did (a pad's machine labels its knobs).
        let texts = known.is_some_and(|k| {
            same && k.ctx == seen && k.closed == closed && same_panels(&now, &was)
        });
        if let Pass::Commit = pass {
            self.part.seen = Some(Seen {
                part,
                engine,
                panels: now,
                ctx: seen,
                closed,
            });
        }
        if !same {
            w.write_str(PART_HEAD.get())?;
            super::lit::uint(w, u32::from(part.number()))?;
            w.write_char(' ')?;
            w.write_str(engine.disk_ident())?;
            w.write_char('\n')?;
        }
        let mut i = 0;
        while let Some(s) = shown_at(engine, i) {
            if let (Some(n), Some(v)) = (now.get(i), was.get(i))
                && n != v
            {
                s.name().line(n, w)?;
            }
            i += 1;
        }
        let Some(clients) = &mut self.clients else {
            return Ok(false);
        };
        let d = described_in(&mut self.part.described, Schema::Engine(engine));
        values(
            ui,
            own,
            delay,
            Copy {
                schema: Schema::Engine(engine),
                last: &mut self.part.last,
                unsaid: clients.part.split(who),
                described: d,
            },
            Say::texts(texts),
            pass,
            w,
        )?;
        if !texts && let Some(t) = source_text(ui, own) {
            w.write_str(SOURCE.get())?;
            super::lit::text(w, t.as_str())?;
            w.write_str(UNQUOTE.get())?;
        }
        if let Pass::Beside = pass {
            return Ok(!texts);
        }
        // A whole PART is a new start: the refusals before it are stale.
        if same {
            refused.write(part, w)?;
        }
        Ok(!same)
    }
}

impl EdSince {
    /// ORBIT: the song's line when it moved, each slot whose line moved,
    /// the values from `live` (the playing scene with its drift, ADR
    /// 0083), and each chord, the CUSTOM set, step and pool that moved;
    /// all of it whole when owed or when the clock that leads changed.
    /// Without `orbit`, none.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_ed.since.orbit_section")
    )]
    fn orbit_section(
        &mut self,
        owed: bool,
        at: Reading<'_>,
        pass: Pass,
        w: &mut dyn Write,
    ) -> Result<bool, fmt::Error> {
        let Reading {
            ui,
            own,
            clock,
            who,
            ..
        } = at;
        if !cfg!(feature = "orbit") {
            return Ok(false);
        }
        let Some(clients) = &mut self.clients else {
            return Ok(false);
        };
        let c = OrbitCopy::made(&mut self.orbit);
        let now = OrbitSeen {
            clock: ui.orbit().status.source,
            closed: ui.bank2().is_some_and(|b| !b.is_open()),
        };
        let whole = owed || c.seen != Some(now);
        let song = ui.project().orbit();
        let d = Described::kept(Schema::Orbit, &mut Some(c.listed));
        let kept = c.kept.get_or_insert(OrbitKept {
            song: LineSeen::NONE,
            slots: [super::orbit::SlotLine::NONE; SCENES],
            last: [Bits(0); ORBIT_SLOTS],
            notes: super::orbit::Notes::of(song.live()),
        });
        if whole {
            w.write_str(ORBIT.get())?;
        }
        let line = LineSeen::of(|w| super::orbit::song_line(ui, w))?;
        if whole || line != kept.song {
            super::orbit::song_line(ui, w)?;
        }
        let mut slots = kept.slots;
        let mut i = 0;
        while let (Some(&n), Some(was)) = (SceneIdx::ALL.get(i), slots.get_mut(i)) {
            let at = super::orbit::SlotLine::now(song, n);
            if whole || at != *was {
                at.write(n, w)?;
            }
            *was = at;
            i += 1;
        }
        let copy = Copy {
            schema: Schema::Orbit,
            last: &mut kept.last,
            unsaid: clients.orbit.split(who),
            described: &d,
        };
        values(ui, own, clock.delay, copy, Say::texts(!whole), pass, w)?;
        let notes = super::orbit::Notes::of(song.live());
        notes.write((!whole).then_some(&kept.notes), w)?;
        if let Pass::Commit = pass {
            c.seen = Some(now);
            kept.song = line;
            kept.slots = slots;
            kept.notes = notes;
        }
        Ok(whole)
    }
}

impl Default for EdSince {
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.since.default"))]
    fn default() -> Self {
        Self::new()
    }
}

/// A section's copy of values, with what `describe` lists in it.
struct Copy<'a> {
    schema: Schema,
    last: &'a mut [Bits],
    unsaid: clients::Split<'a>,
    described: &'a Described,
}

#[cfg(test)]
mod tests;

lit!(TOO_LARGE = "ERR ed since too large\n");
lit!(
    /// PART's header's head, before the Part's number and engine.
    PART_HEAD = "part "
);
