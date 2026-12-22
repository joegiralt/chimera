// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Bindings move the Sound (spec §§ 5-7, ADR 0217): each Part's map heard
//! on its channel, an absolute place ramped over the gap between messages
//! (or binned, for a stepped target), a relative turn through the
//! encoder's edit path, an NRPN no binding names moving its canonical
//! param, and RPN 0 setting BEND. Only as many knob writes a Part as the
//! moves in flight to the audio leave room for, so the audio never takes
//! more than `MOVES` at once (ADR 0139).
//!
//! Bank 2's, behind `MidiUiDoor` (`ui::cc`, ADR 0198): `bank2.x` links
//! this module there whole. Bank 1 keeps the state's home and the stubs.

// Without `midi-map` the door's `hear` is `ui::cc::deaf`: none of this runs.
#![cfg_attr(
    not(feature = "midi-map"),
    expect(dead_code, reason = "the MIDI MAP page builds only with midi-map")
)]

pub mod control;
pub mod echo;
pub mod layer;
pub mod learn;
pub mod out;
#[cfg(feature = "midi-map")]
pub mod page;
#[cfg(feature = "midi-map")]
pub mod program;
pub mod ramp;
pub mod resolve;

use chimera_hal::Ms;
use chimera_midi::ctl::{Ctl, FreeCc, Sel};
use chimera_midi::learn::Seen;
use chimera_midi::take::Place;
use chimera_midi::value::{U7, U14};

use super::UiState;
use super::cc::MidiSlot;
use crate::addr::{BlockRef, ParamAddr};
use crate::block::Block;
use crate::dsp::clampf;
use crate::dsp::knobs::MOVES;
use crate::hw::MAX_PARTS;
use crate::midi_in::{CtrlEvent, HeardEv, PART_CHANNELS, Port, SX_LEN, SYSEX_IN};
use crate::midi_map::{Binding, MAP_LEN, Mappable, MidiMap, Span};
use crate::part::{MAX_BEND, PartParams};
use crate::project::{Line, Loads, PartId, Project};
use ramp::Ramp;
use resolve::BindRuntime;

mod dispatch;
mod keep;
mod part_midi;
mod place;

pub(crate) use part_midi::fill;
use part_midi::rest_at;

/// Canonical NRPN targets a Part moves at once. The rest wait in line, each
/// with its latest place, till a slot comes to rest (spec § 5: delayed as a
/// CC is, not lost); past `WAIT` addresses waiting, the oldest gives way.
/// Without `midi-map` (the bench builds, deaf) one each: nothing moves
/// them, and their AXI margin holds no room (ADR 0252).
const CANON: usize = if cfg!(feature = "midi-map") { 8 } else { 1 };
/// Canonical targets that wait for a slot, first come first moved.
const WAIT: usize = if cfg!(feature = "midi-map") { 16 } else { 1 };
/// A Part's bindings: its Sound's rows, then its controller layer's (ADR
/// 0226). Without `midi-map` (the bench builds, deaf) none of the layer's:
/// their AXI holds no room for it.
pub const BINDS: usize = if cfg!(feature = "midi-map") {
    2 * MAP_LEN
} else {
    MAP_LEN
};
/// A Part's slots: its bindings, then its canonical NRPN targets.
const SLOTS: usize = BINDS + CANON;
const _: () = assert!(SLOTS <= 64, "`handed` holds a bit a slot");
/// No bin heard since a load or the hand: the stored value's.
const NO_BIN: u8 = u8::MAX;
/// RPN 0, pitch-bend sensitivity.
const RPN0: Sel = Sel::Rpn(U14::from_parts(U7::ZERO, U7::ZERO));
/// RPN 6, MPE's Configuration Message (ADR 0252).
const RPN6: Sel = Sel::Rpn(match U14::new(6) {
    Some(n) => n,
    None => panic!(),
});
const BEND: ParamAddr = ParamAddr::new(crate::addr::BlockRef::Part, PartParams::BEND);

/// A Part's slots' ramps, last bins and waiting bins, its entries'
/// takeover state and detents not yet turned, its canonical targets, its
/// budget cursor, the Sound loads they were heard on and the slots the
/// hand turned this pass.
#[derive(Clone, Copy)]
pub struct PartMidi {
    ramps: [Ramp; SLOTS],
    bins: [u8; SLOTS],
    /// A stepped slot's bin that found no room: it goes first next pass.
    pend: [u8; SLOTS],
    rt: [BindRuntime; BINDS],
    /// Detents heard and not yet turned: one edit an entry a pass.
    turns: [i16; BINDS],
    canon: [Option<Mappable>; CANON],
    /// Canonical targets no slot was free for, and their latest places, in
    /// the order they came: the `None`s after.
    wait: [Option<(Mappable, Place)>; WAIT],
    cursor: u8,
    loads: Loads,
    /// Slots the hand turned this pass: nothing heard moves them till the next.
    handed: u64,
    /// KEEP MAP (ADR 0253): the Part's own rows, as last seen, written back
    /// over each load's. `kept` is written whenever `keep` is set, and read
    /// only while it is: a rest leaves it as it was.
    #[cfg(feature = "midi-map")]
    keep: bool,
    #[cfg(feature = "midi-map")]
    kept: core::mem::MaybeUninit<MidiMap>,
}

/// Each Part's, whether a stepped or relative move edited the active Part
/// this pass, what learn has heard of the control it senses, DIN OUT's
/// echo plan, the identity reply among it, and whether the recall copies
/// (`program`, in D2) are written. ~6.6 KB, AXI (`MidiSlot`).
pub struct MidiUi {
    parts: [PartMidi; MAX_PARTS],
    stepped: bool,
    seen: Seen,
    echo: echo::EchoPlan,
    /// The hand's turns waiting to go out as NRPNs (ADR 0258).
    param_out: super::param_out::ParamOut,
    /// The parameter dumps asked for (ADR 0301).
    dump: super::param_dump::ParamDump,
    /// Each Part's controller layer (ADR 0226).
    pub(in crate::ui) ctl: layer::Layers,
    /// Learn's first SysEx message, its length 0 for none (private #846).
    sx_first: ([u8; SX_LEN], u8),
    /// A carry sensing heard, waiting for a second to confirm a pair.
    sx_carry: Option<chimera_midi::sxmap::Carry>,
    /// SEQUENCER's toggles last above 63: PLAY/STOP, then each ring
    /// (`control::SeqAct`).
    seq_high: u8,
    /// The recall copies are written (`program::recalls`, on first use, so
    /// a bank-1 caller of `MidiSlot::ui` never calls bank 2); a project
    /// load rebuilds this, so they start afresh.
    #[cfg(feature = "midi-map")]
    recall_ready: bool,
}

/// Nothing sensed: a named static, so its image is bank 2's.
static NO_SEEN: Seen = Seen::new();

impl MidiSlot {
    /// The state, built on first use at rest: bank 1 never writes it.
    #[inline(always)]
    pub(in crate::ui) fn ui(&mut self) -> &mut MidiUi {
        if !self.built {
            super::cc::build(self);
        }
        // SAFETY: written by `build`, which set `built`; only `clear`
        // unsets it, and the next call builds it again.
        unsafe { self.ui.assume_init_mut() }
    }

    /// The state at rest, written in place: one copy, bank 2's, called
    /// through the door's table (`cc::build`).
    #[inline(never)]
    pub(in crate::ui) fn build(&mut self) {
        let m = self.ui.as_mut_ptr();
        // SAFETY: `m` points at the slot's own, unaliased memory; each
        // field is written whole before `built` says it is.
        unsafe {
            for i in 0..MAX_PARTS {
                rest_at(core::ptr::addr_of_mut!((*m).parts[i]));
            }
            core::ptr::addr_of_mut!((*m).stepped).write(false);
            core::ptr::addr_of_mut!((*m).seen).write(NO_SEEN);
            echo::silent_at(core::ptr::addr_of_mut!((*m).echo));
            core::ptr::addr_of_mut!((*m).param_out).write(super::param_out::ParamOut::REST);
            core::ptr::addr_of_mut!((*m).dump).write(super::param_dump::ParamDump::REST);
            layer::rest_at(core::ptr::addr_of_mut!((*m).ctl));
            // All zero is no message kept (private #846).
            core::ptr::write_bytes(core::ptr::addr_of_mut!((*m).sx_first), 0, 1);
            core::ptr::addr_of_mut!((*m).sx_carry).write(None);
            core::ptr::addr_of_mut!((*m).seq_high).write(0);
            #[cfg(feature = "midi-map")]
            core::ptr::addr_of_mut!((*m).recall_ready).write(false);
            // The maps go with the state: a new project reads them again.
            #[cfg(feature = "midi-map")]
            layer::pool_at(self.maps);
        }
        self.built = true;
    }

    /// The state, if built: a read never builds it.
    #[inline(always)]
    pub(in crate::ui) fn built(&self) -> Option<&MidiUi> {
        // SAFETY: `built` says the slot was written (`ui`).
        self.built.then(|| unsafe { self.ui.assume_init_ref() })
    }

    /// The state and the controller maps (ADR 0323), built on first use.
    #[cfg(feature = "midi-map")]
    #[inline(always)]
    pub(in crate::ui) fn split(&mut self) -> (&mut MidiUi, &mut layer::MapPool) {
        let maps = self.maps;
        let ui = self.ui();
        // SAFETY: `take` points `maps` at the slot's own pool, built by
        // `build` (run by `ui` above), reached only through this slot.
        (ui, unsafe { &mut *maps })
    }

    /// The controller maps, if built: a read never builds them.
    #[cfg(feature = "midi-map")]
    #[inline(always)]
    pub(in crate::ui) fn pool(&self) -> Option<&layer::MapPool> {
        // SAFETY: as `split`; `built` says `build` wrote the pool.
        self.built.then(|| unsafe { &*self.maps })
    }

    #[inline(always)]
    fn part(&mut self, i: usize) -> &mut PartMidi {
        &mut self.ui().parts[i]
    }

    /// The Parts whose map changed since the door last ran, reset.
    fn fresh(&mut self) {
        let stale = core::mem::take(&mut self.stale);
        for i in 0..MAX_PARTS {
            if stale >> i & 1 != 0 {
                self.part(i).reset();
                self.ui().echo.burst(PartId::ALL[i]);
            }
        }
    }
}

/// Word number `want` of `table`, its words `|` between: the bytes
/// between its `|`s, none past the last. Checked, never failing. Bank 2's
/// word tables are named statics, so their bytes are bank 2's, not
/// anonymous string rodata left in bank 1. Inlined into one out-of-line
/// reader a table: a shared callee's argument set-up is what the machine
/// outliner pulls into bank 1 (ADR 0175).
#[inline(always)]
#[expect(
    clippy::manual_unwrap_or_default,
    reason = "matches, not unwrap_or_default: its generic instance would land in bank 1"
)]
pub(crate) fn pick(table: &'static [u8], want: u8) -> &'static str {
    let (mut n, mut start, mut k) = (0u8, 0usize, 0usize);
    while k <= table.len() {
        if k == table.len() || table[k] == b'|' {
            if n == want {
                // Matches, not `Option::map`: a core instance is bank 1's.
                return match table.get(start..k) {
                    Some(b) => match core::str::from_utf8(b) {
                        Ok(s) => s,
                        Err(_) => "",
                    },
                    None => "",
                };
            }
            n += 1;
            start = k + 1;
        }
        k += 1;
    }
    ""
}

/// Slot `j` of a Part whose Sound's map is `own` and controller layer
/// `layer`: the Sound's row `j`, or the layer's row `j - MAP_LEN` unless
/// a Sound row is on its control (ADR 0226).
#[inline(always)]
fn bind_at(own: &MidiMap, layer: &MidiMap, j: usize) -> Option<Binding> {
    match j.checked_sub(MAP_LEN) {
        None => own.entries().get(j).copied(),
        Some(k) => {
            let b = layer.entries().get(k)?;
            (!layer::shadowed(own, b)).then_some(*b)
        }
    }
}

/// `a`'s stored value on Part `p`; an ORBIT ring's on the playing scene.
#[inline(always)]
pub(in crate::ui) fn stored(project: &Project, p: PartId, a: ParamAddr) -> Option<f32> {
    if let BlockRef::OrbitRing(r) = a.block {
        let ring = project.orbit().live().rings.get(usize::from(r.get()))?;
        return Some(ring.get(a.param));
    }
    Some(project.read_part(p).block(a.block)?.get(a.param))
}

/// The bins a stepped target is cut into: one a unit of its spec, but a
/// ring's HITS (0 to STEPS) and ROTATE (0 to STEPS - 1) follow the ring's
/// STEPS, so a sweep covers the ring once (private #512).
#[inline(always)]
fn bins_of(project: &Project, a: ParamAddr, spec: &crate::block::ParamSpec) -> u16 {
    use crate::orbit::scene::SceneRing;
    let all = (spec.max - spec.min) as u16 + 1;
    let BlockRef::OrbitRing(r) = a.block else {
        return all;
    };
    let Some(ring) = project.orbit().live().rings.get(usize::from(r.get())) else {
        return all;
    };
    let n = ring.get(SceneRing::STEPS) as u16 + 1;
    match a.param {
        SceneRing::HITS => n + 1,
        SceneRing::ROTATE => n,
        _ => all,
    }
}

/// Glided by the Part's knobs: counted by the publish (`KNOBS`).
#[inline(always)]
fn knob(a: ParamAddr) -> bool {
    a.spec().and_then(|s| s.motion().knob()).is_some()
}

/// Place `p` of `s` as a place 0..1 of the param. For a 7-bit value `v`
/// (`v << 7 | v`) it is bit for bit ADR 0139's `v / 127` place.
#[inline(always)]
fn span_place(s: Span, p: Place) -> f32 {
    let (lo, hi) = (f32::from(s.min), f32::from(s.max));
    (lo + (hi - lo) * (f32::from(p.get()) / 16383.0)) / 255.0
}

/// A param's place 0..1 as a place of `s`, the controller's view of it.
#[inline(always)]
fn span_of(s: Span, place: f32) -> Place {
    let (lo, hi) = (f32::from(s.min), f32::from(s.max));
    if lo == hi {
        return Place::ZERO;
    }
    let x = clampf((place * 255.0 - lo) / (hi - lo), 0.0, 1.0);
    Place::new((x * 16383.0 + 0.5) as u16).unwrap_or(Place::MAX)
}

/// The control message in `e`, its learn heard first; `None` if learn
/// took it or it is no control a binding hears.
fn control(ui: &mut UiState, e: HeardEv) -> Option<(crate::MidiChannel, Ctl)> {
    let (ch, c) = match e {
        HeardEv::Cc(cc) => {
            let Some(free) = FreeCc::new(cc.cc.get()) else {
                ui.learn_reserved(cc);
                return None;
            };
            let value = U7::new(cc.value)?;
            (cc.channel, Ctl::Cc { cc: free, value })
        }
        HeardEv::Ctrl(_, CtrlEvent::Ctl(ch, c)) => (ch, c),
        HeardEv::Ctrl(..) => return None,
    };
    // An MPE member channel's controls are its note's (ADR 0252), and
    // MIXER's and SEQUENCER's own maps are fixed (ADR 0254): no learn.
    let fixed = control::control_on(&ui.midi, &ui.project, ch).is_some();
    if !fixed && ui.midi.mpe.member(ch).is_none() && ui.learn_in(ch, &c) {
        return None;
    }
    Some((ch, c))
}

impl UiState {
    /// Each Part's ramps `now` on, then this pass's control messages (spec
    /// §§ 5-7). After `handle_input`, before the publish: the hand's moves
    /// are in. `taken`: the audio has taken the last publish. A load
    /// waiting drops them (spec § 1): a write now would refuse it or adopt
    /// its witness confirmed. Saves and listings replace nothing (private #528).
    /// The door's `hear`.
    pub(super) fn hear_in(&mut self, ev: &mut dyn Iterator<Item = HeardEv>, now: Ms, taken: bool) {
        // USB's Part cables play on the Parts' channels as they are now
        // (private #840, ADR 0243).
        for p in PartId::ALL {
            PART_CHANNELS.set(p.index(), self.project.part(p).mix.channel);
        }
        self.control_routes();
        #[cfg(feature = "midi-map")]
        self.programs_published();
        self.cc.fresh();
        // Learn off: its kept SysEx message goes, so the next arming starts
        // clean (a pass runs between any two MIX + SEQ).
        if matches!(self.learn, super::learn::Learn::Off) {
            let ui = self.cc.ui();
            (ui.sx_first.1, ui.sx_carry) = (0, None);
        }
        let elapsed = now.since(self.cc.last);
        self.cc.last = now;
        use crate::ui::settings::job::Job;
        let busy = matches!(
            self.job,
            Some(Job::Load(_) | Job::ClearOwn(..) | Job::LibraryLoad(_))
        ) || self.lib.busy()
            || self.src.loading();
        let at = self.active_part;
        let chain = self.chain_of(at);
        let (before, rev) = (self.ctx(), self.project.rev());
        // The audio takes every move published since it last took one, over
        // however many passes: two can read the ms clock microseconds apart
        // (one a redraw held up). So the room is what the moves in flight,
        // the hand's this pass among them, leave.
        if taken {
            self.cc.flight = [0; MAX_PARTS];
        }
        // Waiting bins first, then ramps: one heard now starts now, not
        // `elapsed` ago.
        for p in PartId::ALL {
            let i = p.index();
            let hand = if p == at { self.cc.hand } else { 0 };
            self.cc.flight[i] = self.cc.flight[i].saturating_add(hand);
            // One kept for a key's edit (a route deleted or primed).
            self.cc.room[i] = (MOVES as u8 - 1).saturating_sub(self.cc.flight[i]);
            if busy {
                continue;
            }
            self.cc_reset_on_load(p);
            self.cc_pending(p);
            if elapsed > 0 {
                self.cc_step(p, elapsed);
            }
            self.cc_waiting(p, now);
        }
        for e in ev {
            // A Device Inquiry asks nothing of the Sound: answered busy or
            // not, two in a pass with one reply (`out`), out of the port
            // that asked.
            if let HeardEv::Ctrl(port, CtrlEvent::Identity { .. }) = e {
                self.cc.ui().echo.ask(port);
                continue;
            }
            // The notes already let go: say why, busy or not (private #818).
            if let HeardEv::Ctrl(port, CtrlEvent::SensingLost) = e {
                self.notice(Line::new(match port {
                    Port::Din => "DIN MIDI LOST",
                    Port::Usb => "USB MIDI LOST",
                }));
                continue;
            }
            // The port's SysEx bodies: learned, or heard by their bindings.
            if let HeardEv::Ctrl(port, CtrlEvent::SysEx) = e {
                let mut b = [0; SX_LEN];
                while let Some(n) = SYSEX_IN[port as usize].pop(&mut b) {
                    // A dump request (ADR 0301) asks only to read: taken
                    // busy or not, never a binding's, answered by `out`.
                    if let Some(who) = chimera_midi::sysex::dump_request(&b[..n]) {
                        let (ui, project) = (self.cc.ui(), &self.project);
                        ui.dump.ask(port, who, project, at);
                        continue;
                    }
                    if !busy && !self.learn_sysex(&b[..n]) {
                        self.cc_sysex(&b[..n], now);
                    }
                }
                continue;
            }
            // A program change waits for the pass's end, busy or not.
            #[cfg(feature = "midi-map")]
            if let HeardEv::Ctrl(port, CtrlEvent::Ctl(ch, Ctl::Program { bank, program })) = e {
                self.cc_program(port, ch, bank, program);
                continue;
            }
            if busy {
                continue;
            }
            if let HeardEv::Ctrl(_, CtrlEvent::Reset(ch)) = e {
                self.cc_reset(ch);
                continue;
            }
            if let HeardEv::Ctrl(_, CtrlEvent::Key(k)) = e {
                self.seq_key(k);
                continue;
            }
            if let Some((ch, c)) = control(self, e) {
                self.cc_control(ch, &c, now);
            }
        }
        if !busy {
            for p in PartId::ALL {
                self.cc_turns(p);
            }
        }
        #[cfg(feature = "midi-map")]
        self.programs(busy);
        for (f, r) in self.cc.flight.iter_mut().zip(self.cc.room) {
            *f = (*f).max(MOVES as u8 - 1) - r;
        }
        let m = self.cc.ui();
        for part in &mut m.parts {
            part.handed = 0;
        }
        // The page follows a stepped move on the active Part as a turn's.
        if core::mem::take(&mut m.stepped) && self.loc.page(&self.cx()).is_some() {
            self.after_edit(at, chain, before, self.page_def());
        }
        // A move on a browsed Part moves its cost and meter hints.
        self.browser_dirty |= self.loc.browse().is_some() && self.project.rev() != rev;
    }

    /// The knob writes moving `a` on Part `p` to step `to` costs (a MODEL's
    /// defaults too); `None` when a streamed source refuses it, as the
    /// hand's turn is (`turn_model`), so a key never plays into silence.
    fn cc_cost(&self, p: PartId, a: ParamAddr, to: f32) -> Option<u8> {
        let mut cost = u8::from(knob(a));
        if a == super::held::MODEL || a == super::held::DIRECTION {
            let turn = super::held::TapeTurn::of(a, to)?;
            let s = &self.project.part(p).sound;
            if super::held::Pick::Tape(turn)
                .why(s, self.streams(p))
                .is_some()
            {
                return None;
            }
            // Its machine's or DIRECTION's knob writes too (bank 2's,
            // `walk::tape_writes_in`).
            cost += crate::bank2::ui_door(|u| u.tape_writes(turn, s.params.tape())).unwrap_or(0);
        }
        Some(cost)
    }

    /// A new Sound (a load, NEW, Revert, CLEAR): every slot rests, its
    /// jitter forgotten. A ramp at rest takes the stored place when it
    /// next hears (`cc_place`), so where it rests doesn't matter. With
    /// KEEP MAP the Part's rows as last seen go back over the new Sound's,
    /// and the Part reads Clean while it holds no other edit (ADR 0253).
    fn cc_reset_on_load(&mut self, p: PartId) {
        let (i, loads) = (p.index(), self.project.part(p).loads());
        let m = self.cc.part(i);
        let moved = loads != m.loads;
        if moved {
            m.loads = loads;
            m.reset();
            // Pointing on this Part ends: the map it was started on went
            // (ADR 0288).
            if let super::learn::Learn::Pointing(pt) = self.learn
                && pt.part == p
                && pt.loads != loads
            {
                self.learn = super::learn::Learn::Off;
            }
        }
        #[cfg(feature = "midi-map")]
        self.cc_keep(p, moved);
    }
}

/// RPN 0's semitones: the MSB, clamped to `MAX_BEND`.
#[inline(always)]
fn semis(m: U7) -> f32 {
    f32::from(m.get().min(MAX_BEND))
}
