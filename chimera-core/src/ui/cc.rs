// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Mapped controls move the Sound (spec §§ 5-7): bank 1's side of
//! `MidiUiDoor` (ADR 0198, 0217). Bindings resolve in bank 2 (`ui::midi`),
//! its table at its own slot after the door (`MIDI_UI_DOOR_ADDR`); here
//! are the state's home and the stubs. Closed, what MIDI in heard is
//! drained and dropped (spec § 13): nothing moves.

use core::mem::MaybeUninit;

use chimera_hal::Ms;
use chimera_midi::ctl::Dir;

use super::UiState;
use super::fmt::FmtBuf;
use super::hint::{Gesture, Hint};
use super::learn::{LearnNote, Line, Sensed};
#[cfg(feature = "midi-map")]
use super::learn::{PointAct, Pointed, Took};
use super::midi::MidiUi;
#[cfg(feature = "midi-map")]
use super::midi::layer::MapPool;
#[cfg(feature = "midi-map")]
use super::midi::program::Recalls;
#[cfg(feature = "midi-map")]
use super::settings::midi_map::MapText;
use crate::addr::ParamAddr;
#[cfg(feature = "midi-map")]
use crate::dsp::voice_fx::params::FxType;
use crate::hw::MAX_PARTS;
#[cfg(feature = "midi-map")]
use crate::midi_in::Port;
use crate::midi_in::{HeardCc, HeardEv};
#[cfg(feature = "midi-map")]
use crate::midi_map::Binding;
#[cfg(feature = "midi-map")]
use crate::out_ring::{OutPorts, OutRing};
use crate::project::PartId;
#[cfg(feature = "midi-map")]
use crate::storage::{Card, Ready};
#[cfg(feature = "midi-map")]
use chimera_hal::store::{Store, StoreError};

/// The MIDI UI's state: with `midi-map` in D2 beside `UiState` (ADR 0226:
/// its controller layers would put AXI under its margin), else in AXI
/// `.bss` (the bench builds' D2 is full). Bank 1 keeps the hand's moves, the moves in flight
/// to the audio, this pass's room and the clock; bank 2 builds the rest
/// (`MidiUi`, ~5.7 KB) the first time the door runs, so bank 1 carries no
/// image of it.
pub struct MidiSlot {
    pub(super) built: bool,
    /// The Parts whose map changed since the door last ran.
    pub(super) stale: u8,
    /// The hand's knob moves this pass.
    pub(super) hand: u8,
    /// Knob moves published since the audio last took a publish.
    pub(super) flight: [u8; MAX_PARTS],
    /// The knob writes left this pass.
    pub(super) room: [u8; MAX_PARTS],
    pub(super) last: Ms,
    /// Program changes (ADR 0224): the bank each port's channel last
    /// selected, which stands till changed; each channel's latest change
    /// waiting (`midi::program`, 0 none); the channels applied, whose
    /// notes go free once nothing new waits on them.
    /// Here, not in `MidiUi`, so a project load keeps them. Only with the
    /// map, which alone hears a program change (the bench's AXI has no
    /// room).
    #[cfg(feature = "midi-map")]
    pub(super) banks: [[u8; 16]; Port::COUNT],
    #[cfg(feature = "midi-map")]
    pub(super) wait: [u16; 16],
    #[cfg(feature = "midi-map")]
    pub(super) done: u16,
    /// The channels a program change was heard on this pass.
    #[cfg(feature = "midi-map")]
    pub(super) heard: u16,
    /// Each Part's program-change recall copy (`midi::program`), 8.8 KB:
    /// D2 on the unit, which AXI's margin can't spare. Set by `take`.
    #[cfg(feature = "midi-map")]
    pub(super) recall: *mut Recalls,
    /// The controller maps the Parts play (ADR 0323), about 6 KB: AXI,
    /// D2 being full. Set by `take`, built by bank 2.
    #[cfg(feature = "midi-map")]
    pub(super) maps: *mut MapPool,
    pub(super) ui: MaybeUninit<MidiUi>,
}

const _: () = assert!(MAX_PARTS <= 8, "`stale` holds a bit a Part");

impl MidiSlot {
    /// A host's slot, at rest (the firmware's is written in place, `take`).
    #[cfg(not(target_os = "none"))]
    const fn new() -> Self {
        Self {
            built: false,
            stale: 0,
            hand: 0,
            flight: [0; MAX_PARTS],
            room: [0; MAX_PARTS],
            last: Ms(0),
            #[cfg(feature = "midi-map")]
            banks: [[0; 16]; Port::COUNT],
            #[cfg(feature = "midi-map")]
            wait: [0; 16],
            #[cfg(feature = "midi-map")]
            done: 0,
            #[cfg(feature = "midi-map")]
            heard: 0,
            #[cfg(feature = "midi-map")]
            recall: core::ptr::null_mut(),
            #[cfg(feature = "midi-map")]
            maps: core::ptr::null_mut(),
            ui: MaybeUninit::uninit(),
        }
    }

    /// The firmware's one slot: with `midi-map` in D2 (NOLOAD, so its
    /// fields bar `ui` are written here, in place), else in AXI `.bss`.
    #[cfg(target_os = "none")]
    pub(super) fn take() -> &'static mut MidiSlot {
        use core::ptr::addr_of_mut;
        use core::sync::atomic::{AtomicBool, Ordering};
        #[cfg_attr(feature = "midi-map", unsafe(link_section = ".ram_d2"))]
        static mut SLOT: MaybeUninit<MidiSlot> = MaybeUninit::uninit();
        // AXI (ADR 0341: it left D2 for the 12-voice pool): `recall_ready`
        // says when it is written. Only with the map: without it
        // `midi::program` isn't built (the door's `hear` is `deaf`, so no
        // program change is heard).
        #[cfg(feature = "midi-map")]
        static mut RECALL: MaybeUninit<Recalls> = MaybeUninit::uninit();
        // AXI `.bss` (ADR 0323), zeroed: all zero is a pool at rest, read
        // before bank 2 first builds it.
        #[cfg(feature = "midi-map")]
        static mut MAPS: MaybeUninit<MapPool> = MaybeUninit::zeroed();
        static TAKEN: AtomicBool = AtomicBool::new(false);
        assert!(!TAKEN.swap(true, Ordering::AcqRel));
        // SAFETY: the flag lets exactly one caller past, so this is the
        // only reference to `SLOT` ever made. Every field but `ui` (a
        // `MaybeUninit`, built by `ui()` before `built` says so) is written
        // before the reference is made.
        unsafe {
            let m = addr_of_mut!(SLOT).cast::<MidiSlot>();
            addr_of_mut!((*m).built).write(false);
            addr_of_mut!((*m).stale).write(0);
            addr_of_mut!((*m).hand).write(0);
            addr_of_mut!((*m).flight).write([0; MAX_PARTS]);
            addr_of_mut!((*m).room).write([0; MAX_PARTS]);
            addr_of_mut!((*m).last).write(Ms(0));
            #[cfg(feature = "midi-map")]
            {
                addr_of_mut!((*m).banks).write([[0; 16]; Port::COUNT]);
                addr_of_mut!((*m).wait).write([0; 16]);
                addr_of_mut!((*m).done).write(0);
                addr_of_mut!((*m).heard).write(0);
                // `RECALL` is reached only through this pointer.
                addr_of_mut!((*m).recall).write(addr_of_mut!(RECALL).cast());
                addr_of_mut!((*m).maps).write(addr_of_mut!(MAPS).cast());
            }
            &mut *m
        }
    }

    /// A host's: one leaked per `UiState`, as its arena is.
    #[cfg(not(target_os = "none"))]
    pub(super) fn take() -> &'static mut MidiSlot {
        extern crate alloc;
        let slot = alloc::boxed::Box::leak(alloc::boxed::Box::new(MidiSlot::new()));
        // As the firmware's: recall copies only with the map.
        #[cfg(feature = "midi-map")]
        {
            let recall: alloc::boxed::Box<MaybeUninit<Recalls>> = alloc::boxed::Box::new_uninit();
            slot.recall = alloc::boxed::Box::leak(recall).as_mut_ptr();
            // Zeroed, as the firmware's `.bss`: read before it is built.
            let maps: alloc::boxed::Box<MaybeUninit<MapPool>> = alloc::boxed::Box::new_zeroed();
            slot.maps = alloc::boxed::Box::leak(maps).as_mut_ptr();
        }
        slot
    }

    /// A new project: no ramp or bin survives it.
    pub(super) fn clear(&mut self) {
        self.built = false;
        self.stale = 0;
    }

    /// Part `p`'s map changed (a learn, a page edit): its entries' state
    /// resets before the door next runs.
    #[inline]
    pub(super) fn reset_part(&mut self, p: PartId) {
        self.stale |= 1 << p.index();
    }

    /// The knob moves the hand made this pass, at most: its turns and the
    /// reel's (`handle_input`), which the moves heard after it leave room
    /// for.
    pub(super) fn hand(&mut self, moves: u8) {
        self.hand = moves;
    }
}

/// The door's `sensed`: `UiState::sensed_in`.
type SensedFn = fn(&UiState) -> Option<Sensed>;
/// The door's `words`: `learn::words`, one of sensing's lines.
type Words = fn(Sensed, &str, Line, &mut FmtBuf);
/// The door's `note`: `learn::note_words`, learn's other words.
type Note = fn(Option<LearnNote>, &str, &mut FmtBuf);

/// The door's `map_in`: `UiState::map_in`, MIDI MAP's keys.
#[cfg(feature = "midi-map")]
type MapIn = fn(&mut UiState, [i8; 6], super::settings::midi_map::MapKeys);
/// The door's `map_text`: `page::text`, a binding's words on MIDI MAP.
#[cfg(feature = "midi-map")]
type MapTextFn = fn(&Binding, FxType, bool, &mut MapText);
/// The door's `focus_note`: `UiState::focus_note`, the pickup hint's way.
#[cfg(feature = "midi-map")]
type FocusNote = fn(&UiState) -> Option<Dir>;

/// The door's `out`: `UiState::out_in`, MIDI out's pass.
#[cfg(feature = "midi-map")]
type Out = fn(&mut UiState, &OutPorts);

/// The door's `map_rows` and `map_row`: MIDI MAP's rows (ADR 0226).
#[cfg(feature = "midi-map")]
type MapRows = fn(&UiState) -> usize;
#[cfg(feature = "midi-map")]
type MapRowFn = fn(&UiState, usize, &mut MapText);
/// The door's `ctl_due` and `ctl_work`: the controller layers' card work.
#[cfg(feature = "midi-map")]
type CtlDue = fn(&UiState) -> bool;
#[cfg(feature = "midi-map")]
type CtlWork = fn(&mut UiState, &mut dyn Store, Option<&Ready>);
/// The door's `ctl_ask`: MIDI MAP's card job, queued.
#[cfg(feature = "midi-map")]
type CtlAsk = fn(&mut UiState, super::midi::layer::CtlJob);

/// The door's `clashes`: `control::clashes`, the CONTROL channels a
/// Part's own takes (ADR 0254).
#[cfg(feature = "midi-map")]
type Clashes = fn(&crate::ui::midi_settings::MidiSettings, &crate::project::Project) -> u16;

/// The door's `point_say`, `point` and `point_hint`: MIDI MAP's
/// pointing (ADR 0288).
#[cfg(feature = "midi-map")]
type PointSay = fn(&UiState) -> Option<Pointed>;
#[cfg(feature = "midi-map")]
type PointFn = fn(&mut UiState, PointAct<'_>) -> Took;
#[cfg(feature = "midi-map")]
type PointHint = fn(Pointed) -> Hint;

/// The door's `hear`: `UiState::hear_in`.
type Hear = fn(&mut UiState, &mut dyn Iterator<Item = HeardEv>, Ms, bool);

/// Without `midi-map` (the bench builds, private #507) nothing heard is applied:
/// the ring drained and dropped, as with the door closed.
#[cfg(not(feature = "midi-map"))]
fn deaf(_: &mut UiState, ev: &mut dyn Iterator<Item = HeardEv>, _: Ms, _: bool) {
    ev.for_each(drop);
}

/// The entries, private: called only through `through`, so no pointer
/// into bank 2 leaves it.
#[repr(C)]
pub struct MidiUiDoor {
    magic: Magic,
    build: fn(&mut MidiSlot),
    hear: Hear,
    hand: fn(&mut UiState, PartId, ParamAddr),
    sensed: SensedFn,
    words: Words,
    note: Note,
    #[cfg(feature = "midi-map")]
    map_in: MapIn,
    #[cfg(feature = "midi-map")]
    map_text: MapTextFn,
    #[cfg(feature = "midi-map")]
    focus_note: FocusNote,
    #[cfg(feature = "midi-map")]
    out: Out,
    #[cfg(feature = "midi-map")]
    map_rows: MapRows,
    #[cfg(feature = "midi-map")]
    map_row: MapRowFn,
    #[cfg(feature = "midi-map")]
    ctl_due: CtlDue,
    #[cfg(feature = "midi-map")]
    ctl_work: CtlWork,
    #[cfg(feature = "midi-map")]
    ctl_ask: CtlAsk,
    #[cfg(feature = "midi-map")]
    clashes: Clashes,
    #[cfg(feature = "midi-map")]
    clash_note: fn(ParamAddr, u16) -> Option<&'static str>,
    #[cfg(feature = "midi-map")]
    point_say: PointSay,
    #[cfg(feature = "midi-map")]
    point: PointFn,
    #[cfg(feature = "midi-map")]
    point_hint: PointHint,
}

/// `MidiUiDoor`'s mark: a table at the slot that isn't this one fails the
/// boot's door check (`door_ok`), and bank 2 reads corrupt.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
struct Magic(u32);

// ADR 0288: MIDI MAP's pointing, three entries at the end.
const MAGIC: Magic = Magic(0xB2C0_0288);

impl MidiUiDoor {
    pub const OWN: MidiUiDoor = MidiUiDoor {
        magic: MAGIC,
        build: MidiSlot::build,
        #[cfg(feature = "midi-map")]
        hear: UiState::hear_in,
        #[cfg(not(feature = "midi-map"))]
        hear: deaf,
        hand: UiState::hand_in,
        sensed: UiState::sensed_in,
        words: super::midi::learn::words,
        note: super::midi::learn::note_words,
        #[cfg(feature = "midi-map")]
        map_in: UiState::map_in,
        #[cfg(feature = "midi-map")]
        map_text: super::midi::page::text,
        #[cfg(feature = "midi-map")]
        focus_note: UiState::focus_note,
        #[cfg(feature = "midi-map")]
        out: UiState::out_in,
        #[cfg(feature = "midi-map")]
        map_rows: UiState::map_rows_in,
        #[cfg(feature = "midi-map")]
        map_row: UiState::map_row_in,
        #[cfg(feature = "midi-map")]
        // The editor's map listing rides the layers' card work (ADR 0289).
        ctl_due: super::ed_cue::ctl_due,
        #[cfg(feature = "midi-map")]
        ctl_work: super::ed_cue::ctl_work,
        #[cfg(feature = "midi-map")]
        ctl_ask: UiState::ctl_ask_in,
        #[cfg(feature = "midi-map")]
        clashes: super::midi::control::clashes,
        #[cfg(feature = "midi-map")]
        clash_note: super::midi::control::clash_note,
        #[cfg(feature = "midi-map")]
        point_say: UiState::point_say_in,
        #[cfg(feature = "midi-map")]
        point: UiState::point_in,
        #[cfg(feature = "midi-map")]
        point_hint: super::pointing::hint,
    };
}

#[cfg(feature = "bank2")]
// SAFETY: `bank2.x` links `MIDI_UI_DOOR`, a `MidiUiDoor`, at
// `MIDI_UI_DOOR_ADDR` in every firmware build with `bank2` (its assert,
// `__bank2_midi_ui_door`).
const SLOT: chimera_engine::bank2::DoorSlot<MidiUiDoor> =
    unsafe { chimera_engine::bank2::DoorSlot::new(chimera_engine::bank2::MIDI_UI_DOOR_ADDR) };

#[cfg(feature = "bank2")]
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2.door.midi_ui"))]
#[used]
static MIDI_UI_DOOR: MidiUiDoor = MidiUiDoor::OWN;

/// `MidiSlot::build`, for bank 2's own code: on the unit through this
/// table's field at its fixed address, never by name. A call by name at
/// each use of the state is what the machine outliner shares from a bank-1
/// outline, a reference into bank 2 that `door-check` fails (ADR 0175,
/// 0251).
#[inline(always)]
pub(super) fn build(slot: &mut MidiSlot) {
    #[cfg(all(feature = "bank2", target_os = "none"))]
    {
        let d = chimera_engine::bank2::MIDI_UI_DOOR_ADDR as *const MidiUiDoor;
        // SAFETY: bank 2's code runs only with its door open, and `bank2.x`
        // links `MIDI_UI_DOOR`, a `MidiUiDoor`, at that address.
        let f = unsafe { core::ptr::addr_of!((*d).build).read_volatile() };
        f(slot);
    }
    #[cfg(not(all(feature = "bank2", target_os = "none")))]
    MidiSlot::build(slot);
}

/// The MIDI UI's table in judged door `j` answers (the boot's door check,
/// run before the door opens).
#[cfg(feature = "bank2")]
pub fn door_ok(j: &chimera_engine::bank2::Judged) -> bool {
    j.with_slot(SLOT, |d| d.magic == MAGIC)
}

/// `f` on the table: bank 2's through the door on the unit, `None` closed;
/// this build's own elsewhere. A host test under `bank2` answers as the
/// unit does: only while the door cell is open.
#[inline(always)]
fn through<R>(f: impl FnOnce(&MidiUiDoor) -> R) -> Option<R> {
    #[cfg(all(feature = "bank2", target_os = "none"))]
    {
        crate::bank2::DOOR_CELL.with_slot(SLOT, f)
    }
    #[cfg(not(all(feature = "bank2", target_os = "none")))]
    {
        #[cfg(feature = "bank2")]
        if !crate::bank2::DOOR_CELL.is_open() {
            return None;
        }
        Some(f(&MidiUiDoor::OWN))
    }
}

impl UiState {
    /// This pass's control messages (spec §§ 5-7), through the door: both
    /// control rings' `CtrlEvent`s (`CtrlPorts::drain`), tagged with their
    /// `Port`, all in one pass and one budget, or a test's plain
    /// `CcEvent`s. After
    /// `handle_input`, before the publish. `taken`: the audio has taken
    /// the last publish (`Writer::taken`). Closed, drained and dropped.
    pub fn hear_ccs(&mut self, ev: impl Iterator<Item = impl HeardCc>, now: Ms, taken: bool) {
        let mut ev = ev.map(HeardCc::heard);
        if through(|d| (d.hear)(self, &mut ev, now, taken)).is_none() {
            ev.for_each(drop);
        }
    }

    /// What sensing has made of the control learn heard (`sensed_in`).
    /// Closed, nothing: learn never heard one.
    #[cfg(feature = "midi-map")]
    pub(super) fn sensed(&self) -> Option<Sensed> {
        through(|d| (d.sensed)(self)).flatten()
    }

    /// The hand wins: a turn of `a` on Part `p` stops what its bindings
    /// were moving (`hand_in`). Closed, nothing moves.
    pub(super) fn cc_hand(&mut self, p: PartId, a: ParamAddr) {
        if cfg!(feature = "midi-map") {
            through(|d| (d.hand)(self, p, a));
        }
    }
}

#[cfg(feature = "midi-map")]
impl UiState {
    /// MIDI MAP's keys this pass: A to F's detents, and MIX, MINUS and
    /// PLUS as `map_input`'s bits (`map_in`). Closed, nothing.
    pub(super) fn map_keys(&mut self, d: [i8; 6], keys: super::settings::midi_map::MapKeys) {
        through(|t| (t.map_in)(self, d, keys));
    }

    /// MIDI out's pass, after `hear_ccs`: what waits to be sent (an
    /// identity reply, the echo) out of `out`'s ports, each message whole
    /// (`out_in`). Closed, nothing is sent (spec § 7.3).
    pub fn send(&mut self, out: &OutPorts) {
        through(|d| (d.out)(self, out));
    }

    /// `send` to DIN's ring alone.
    pub fn send_out(&mut self, ring: &OutRing) {
        self.send(&OutPorts::din(ring));
    }

    /// MIDI MAP's rows: row 0, the controller layer's, the Sound's
    /// (`map_rows`). Closed, none.
    pub(super) fn map_rows(&self) -> usize {
        through(|d| (d.map_rows)(self)).unwrap_or(0)
    }

    /// The controller layers' card work, if any waits (`ctl_due`,
    /// `ctl_work`): the card mounted only then. Closed, none.
    #[inline(never)]
    pub(super) fn ctl_card(&mut self, card: &mut Card, s: &mut dyn Store) {
        if !through(|d| (d.ctl_due)(self)).unwrap_or(false) {
            return;
        }
        let ran = card.run(s, |s, r| {
            through(|d| (d.ctl_work)(self, s, Some(r)));
            Ok::<_, StoreError>(())
        });
        // No card: nothing is read till a pick, an engine or a save moves.
        if ran.is_err() {
            through(|d| (d.ctl_work)(self, s, None));
        }
    }

    /// What pointing says now (`point_say`). Closed, nothing: it never
    /// starts.
    pub(super) fn point_say(&self) -> Option<Pointed> {
        through(|d| (d.point_say)(self)).flatten()
    }

    /// What reaches pointing, `a` (`point`): the frame taken (a bind or
    /// the cancel), or a key that walks as ever. Closed, pointing ends: it
    /// never starts there.
    #[inline(never)]
    pub(super) fn point(&mut self, a: PointAct<'_>) -> Took {
        match through(|d| (d.point)(self, a)) {
            Some(t) => t,
            None => {
                self.learn = super::learn::Learn::Off;
                Took::Walk
            }
        }
    }

    /// MIDI MAP's card job `j` for the next card work (`ctl_ask`): NAMING's
    /// save or rename on row 0, DELETE's drop of a row or of the map.
    pub(super) fn ctl_ask(&mut self, j: super::midi::layer::CtlJob) {
        through(|d| (d.ctl_ask)(self, j));
    }
}

/// MIDI MAP's row `i` into `out` (`map_row`). Closed, none.
#[cfg(feature = "midi-map")]
pub(super) fn map_row(ui: &UiState, i: usize, out: &mut MapText) {
    through(|d| (d.map_row)(ui, i, out));
}

impl UiState {
    /// The focused cell's pickup, if one waits: the way the knob must go
    /// (spec § 8.3, `focus_note`). Closed, or without `midi-map`, none.
    pub fn pickup(&self) -> Option<Dir> {
        #[cfg(feature = "midi-map")]
        return through(|d| (d.focus_note)(self)).flatten();
        #[cfg(not(feature = "midi-map"))]
        None
    }
}

impl UiState {
    /// Who takes each CONTROL channel that loses it (`clashes`).
    /// Closed, or without `midi-map`, none.
    pub(super) fn clashes(&self) -> u16 {
        #[cfg(feature = "midi-map")]
        return through(|d| (d.clashes)(&self.midi, &self.project)).unwrap_or(0);
        #[cfg(not(feature = "midi-map"))]
        0
    }
}

/// Why `a`'s cell is dimmed under `clash`, if it is a CONTROL channel
/// another takes (`clash_note`). Closed, none.
pub(super) fn clash_note(a: ParamAddr, clash: u16) -> Option<&'static str> {
    #[cfg(feature = "midi-map")]
    return through(|d| (d.clash_note)(a, clash)).flatten();
    #[cfg(not(feature = "midi-map"))]
    {
        let _ = (a, clash);
        None
    }
}

/// MIDI MAP's words for `e`, its target `live`, into `out` (`map_text`).
/// Closed, none.
#[cfg(feature = "midi-map")]
pub(super) fn map_text(e: &Binding, fx: FxType, live: bool, out: &mut MapText) {
    through(|d| (d.map_text)(e, fx, live, out));
}

/// Pointing's hint line for `p` (`point_hint`): `EDIT BINDS  MENU
/// CANCELS`, `A-F POINT` in EDIT's place, or why it can't bind. Bank 2's
/// statics. Closed, none.
#[cfg(feature = "midi-map")]
pub(super) fn point_hint(p: Pointed) -> Option<Hint> {
    through(|d| (d.point_hint)(p))
}

/// Whether bank 2 answers: closed, MIDI MAP reads `NEEDS UPDATE`.
#[cfg(feature = "midi-map")]
pub(super) fn map_open() -> bool {
    through(|_| ()).is_some()
}

/// The pickup hint: which way the knob must turn till its binding takes
/// the param (spec § 8.3).
pub const PICKUP_UP: Hint = &[Gesture("MOVE THE KNOB UP", "TO PICK UP")];
pub const PICKUP_DOWN: Hint = &[Gesture("MOVE THE KNOB DOWN", "TO PICK UP")];

/// The pickup hint for `d`.
pub fn pickup_hint(d: Dir) -> Hint {
    match d {
        Dir::Up => PICKUP_UP,
        Dir::Down => PICKUP_DOWN,
    }
}

/// Learn's words for `n` on the cell labelled `label` (`note`): armed,
/// a refusal, sensing's guess. Closed, none.
pub(super) fn learn_note(n: Option<LearnNote>, label: &str, out: &mut FmtBuf) {
    through(|d| (d.note)(n, label, out));
}

/// Sensing's line `line` for `s` on the cell labelled `label`, into `out`
/// (`learn::words`). Closed, none.
#[cfg(feature = "midi-map")]
pub(super) fn learn_words(s: Sensed, label: &str, line: Line, out: &mut FmtBuf) {
    through(|d| (d.words)(s, label, line, out));
}
