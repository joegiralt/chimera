// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::dsp::drum::sound::PartBill;
use crate::dsp::drum::types::{PadSet, SampleRate};
use crate::dsp::drum::view::KIT_VIEW;
use core::mem::MaybeUninit;
use core::ptr::addr_of_mut;

use chimera_hal::BLOCK_SIZE;

use super::{AudioShared, HeldKeys, Instrument, MixState, NoteOrigin, SYM_CLEAR_BUDGET, Streaming};
use crate::dsp::ease::Ease;
use crate::dsp::engines::SlotKind;
use crate::dsp::fx_bus::{FX_SENDS, FxBus};
use crate::dsp::knobs::{Knobs, Pace};
use crate::dsp::lfo::LfoClock;
use crate::dsp::modal::SymPool;
use crate::dsp::rev::RevBill;
use crate::dsp::rev::sync::Tempo;
use crate::dsp::voice::Voice;
use crate::hw::{Cost, MAX_PARTS, MAX_VOICES, SampleBudget};
use crate::in_place::{by_value, uninit_at};
use crate::orbit::runner::OrbitRunner;
use crate::part_eq::bill::SmartBill;
use crate::project::Loads;
#[cfg(any(test, feature = "test-support"))]
use crate::project::PartId;
use crate::voice_alloc::{Allocator, VoiceIdx};
use crate::{MidiChannel, MidiNote};

impl Instrument {
    /// Reserved from the voice budget for a block's burst of note-ons
    /// while ORBIT plays (ADR 0091): five voice starts, its five rings
    /// striking in one block, the most it sends; each costs the pick and a
    /// voice start, and the first the block's `recost`. Layered Parts on
    /// one channel, or a live chord in the same block, start more and run
    /// into the headroom. With ORBIT stopped nothing is reserved: a DIN
    /// chord comes a note a millisecond, spread over blocks. Re-measured
    /// with `OrbitRunner::COST`: their sum must cover ORBIT's cold first
    /// block (65,387 at 785a028a).
    pub const BURST: Cost = Cost(859); // 5 note-ons in one block, 54,810 (ORBIT's first block, every voice cold; its own work 10,577, under `OrbitRunner::COST`, so the pair covers the 65,387 block), measured 2026-10-05, bench ORBIT PHASES, rev V at 480 MHz, 785a028a; + ALGO's retrigger floor (private #486), 3 instructions an operator, 90 × 1.46 × 1.1 = 145 by ADR 0056's count; / 64, rounded up

    pub fn new(sample_rate: u32, budget: SampleBudget) -> Self {
        // SAFETY: `init_in_place` writes every field of the slot.
        unsafe { by_value(|slot| Self::init_in_place(slot, sample_rate, budget)) }
    }

    #[optimize(size)]
    pub fn init_in_place(
        slot: &mut MaybeUninit<Self>,
        sample_rate: u32,
        budget: SampleBudget,
    ) -> &mut Self {
        let p = slot.as_mut_ptr();
        // SAFETY: `p` is valid and unaliased; the voices and the pool are
        // built in place and the rest (the largest, `buses`, is 1.5 KB)
        // written once by value before `assume_init_mut`. `voices` and
        // `knobs` are arrays, so the `cast` to their element keeps their
        // layout and `add(i)` for `i` below their length (`MAX_VOICES`,
        // `MAX_PARTS`) stays inside the field; each element is written once.
        unsafe {
            let voices = addr_of_mut!((*p).voices).cast::<Voice>();
            for (v, id) in VoiceIdx::ALL.into_iter().enumerate() {
                Voice::init_in_place(uninit_at(voices.add(v)), sample_rate, id);
            }
            SymPool::init_in_place(uninit_at(addr_of_mut!((*p).sym)));
            addr_of_mut!((*p).alloc).write(Allocator::new(budget));
            addr_of_mut!((*p).note_channel).write([MidiChannel::clamped(0); MAX_VOICES]);
            addr_of_mut!((*p).note_origin).write([NoteOrigin::Live; MAX_VOICES]);
            addr_of_mut!((*p).keys).write([MidiNote::A4; MAX_VOICES]);
            addr_of_mut!((*p).held_keys).write([HeldKeys::EMPTY; MAX_VOICES]);
            addr_of_mut!((*p).harmony).write(None);
            addr_of_mut!((*p).tempo).write(Tempo::DEFAULT);
            addr_of_mut!((*p).resnap_to).write([None; MAX_VOICES]);
            addr_of_mut!((*p).sounding).write([None; MAX_VOICES]);
            addr_of_mut!((*p).waiting).write([None; MAX_VOICES]);
            addr_of_mut!((*p).buses).write([[0.0; BLOCK_SIZE]; MAX_PARTS]);
            addr_of_mut!((*p).sends).write([[0.0; BLOCK_SIZE]; FX_SENDS]);
            addr_of_mut!((*p).mix).write(MixState::default());
            addr_of_mut!((*p).sample_rate)
                .write(SampleRate::new(sample_rate).unwrap_or(SampleRate::HW));
            // The default Sound's (`Performance::new`: Algo).
            addr_of_mut!((*p).last_kind).write([SlotKind::Algo; MAX_PARTS]);
            addr_of_mut!((*p).clear_left).write(SYM_CLEAR_BUDGET);
            addr_of_mut!((*p).clear_backlog).write(false);
            addr_of_mut!((*p).costs).write([PartBill::ZERO; MAX_PARTS]);
            addr_of_mut!((*p).costed).write(0);
            addr_of_mut!((*p).costings).write(0);
            addr_of_mut!((*p).wheel).write([0; 16]);
            addr_of_mut!((*p).expr).write([[0; 3]; 16]);
            addr_of_mut!((*p).master).write([MidiChannel::clamped(0); MAX_VOICES]);
            addr_of_mut!((*p).poly).write([0; MAX_VOICES]);
            addr_of_mut!((*p).pedal).write(0);
            addr_of_mut!((*p).sustained).write([false; MAX_VOICES]);
            addr_of_mut!((*p).bend_k).write(crate::dsp::knobs::coeff(
                crate::block::GlideMs::KNOB,
                sample_rate,
            ));
            // A Part at a time: the whole array by value is 5 KB of stack.
            let knobs = addr_of_mut!((*p).knobs).cast::<(Knobs, Loads)>();
            for i in 0..MAX_PARTS {
                knobs.add(i).write((Knobs::UNPRIMED, Loads::NONE));
            }
            addr_of_mut!((*p).lfo_clocks).write([LfoClock::ZERO; MAX_PARTS]);
            addr_of_mut!((*p).knob_pace).write(Pace::Glide(sample_rate));
            addr_of_mut!((*p).bus_cost).write(FxBus::COST);
            addr_of_mut!((*p).rev_bill).write(RevBill::new());
            addr_of_mut!((*p).tune_ease).write(Ease::default());
            addr_of_mut!((*p).tune).write(0.0);
            addr_of_mut!((*p).tuned).write(crate::tuning::VoiceTunes::NEW);
            addr_of_mut!((*p).streaming).write([Streaming::IDLE; MAX_VOICES]);
            addr_of_mut!((*p).eq).write(crate::part_eq::EqHome::new());
            addr_of_mut!((*p).widths).write(crate::stereo::PartWidths::REST);
            addr_of_mut!((*p).faded).write([Loads::NONE; MAX_PARTS]);
            addr_of_mut!((*p).part_bills).write([Cost::ZERO; MAX_PARTS]);
            addr_of_mut!((*p).ramps).write(0);
            slot.assume_init_mut()
        }
    }

    pub fn allocator(&self) -> &Allocator {
        &self.alloc
    }

    /// Who started each voice's note, by voice index: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn origins(&self) -> &[NoteOrigin; MAX_VOICES] {
        &self.note_origin
    }

    /// Each voice's slot rebuilds (`Voice::rebuilds`): for the tests and
    /// the bench.
    pub fn rebuilds(&self) -> [u16; MAX_VOICES] {
        core::array::from_fn(|v| self.voices[v].rebuilds())
    }

    /// Voices whose engine sounds: for the bench's per-voice figures.
    pub fn sounding(&self) -> usize {
        self.voices.iter().filter(|v| v.is_active()).count()
    }

    /// The Parts with a voice sounding (a released one counts until it
    /// ends).
    pub fn sounding_set(&self) -> crate::project::PartSet {
        (0..MAX_VOICES)
            .filter(|&v| self.voices[v].is_active())
            .filter_map(|v| self.sounding[v])
            .fold(crate::project::PartSet::EMPTY, |s, p| s.with(p))
    }

    /// Each Part's pads its DRUM voices sound, for KIT's lights (private #950):
    /// one pass over the voices.
    #[inline(never)]
    pub(super) fn publish_pads(&self) {
        let mut pads = [PadSet::EMPTY; MAX_PARTS];
        for (v, &p) in self.voices.iter().zip(&self.sounding) {
            if let (Some(h), Some(p)) = (v.drum_hit(), p) {
                let s = &mut pads[p.index()];
                *s = s.with(h.pad());
            }
        }
        KIT_VIEW.sounding(&pads);
    }

    /// The voice budget booked, FX bus and ORBIT included, in percent: for
    /// `stats`.
    pub fn cost_pct(&self) -> u8 {
        self.alloc.cost_pct(self.reserved())
    }

    /// What admission reserves beside the voices (`reserved`), saturated
    /// to a `u16`: for `stats`.
    pub fn reserve(&self) -> u16 {
        u16::try_from(self.reserved().0).unwrap_or(u16::MAX)
    }

    /// What the last block reserved for the FX bus (`bus_bill`): for the
    /// bench and the tests.
    pub fn bus_cost(&self) -> Cost {
        self.bus_cost
    }

    /// The sends held shut while an effect's room is made (ADR 0361): for
    /// the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn held_sends(&self) -> crate::dsp::fx_bus::awake::FxSet {
        self.mix.wake.held()
    }

    /// Whether SMART EQ's bands run, and whose still run cut: what is
    /// billed (`SmartBill`).
    pub(super) fn smart_load(&mut self, shared: &AudioShared) -> SmartBill {
        SmartBill::now(shared.fx.comp.smart, self.eq.get())
    }

    /// Spent outside the pool each block, so a new voice must fit beside
    /// it: the FX bus (`bus_cost`), the knobs' reads, the LFO
    /// clocks (ADR 0135), and while
    /// ORBIT plays its own block and a burst of note-ons (ADR 0091). It plays exactly while it hands a harmony.
    pub(super) fn reserved(&self) -> Cost {
        let orbit = match self.harmony {
            Some(_) => OrbitRunner::COST + Self::BURST,
            None => Cost::ZERO,
        };
        self.fixed_reserve() + orbit
    }

    /// Voices that ring a pool set, at most `SYM_SLOTS`: for the bench,
    /// whose Sympathetic figures bill a ringing voice, not a bare one.
    pub fn ringing(&self) -> usize {
        self.voices.iter().filter(|v| v.rings()).count()
    }

    /// The sympathetic pool's allocator: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn sym(&self) -> &crate::sym_alloc::SymAlloc {
        self.sym.alloc()
    }

    /// The kind each voice's slot holds: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn slot_kinds(&self) -> [SlotKind; MAX_VOICES] {
        core::array::from_fn(|v| self.voices[v].kind())
    }

    /// Voice `v`: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn voice(&self, v: usize) -> &Voice {
        &self.voices[v]
    }

    /// Whether each voice rings a pool set: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn rings(&self) -> [bool; MAX_VOICES] {
        core::array::from_fn(|v| self.voices[v].rings())
    }

    /// Each voice's last LEVEL clip (`Voice::filter_clip`): for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn filter_clips(&self) -> [crate::meter::Clip; MAX_VOICES] {
        core::array::from_fn(|v| self.voices[v].filter_clip())
    }

    /// Each voice's filter settings last block, routes applied: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn played_filters(&self) -> [crate::params::FilterParams; MAX_VOICES] {
        core::array::from_fn(|v| self.voices[v].played_filter())
    }

    /// Each voice's value of `addr` handed its engine last block, knobs and
    /// routes applied: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn played(&self, addr: crate::addr::ParamAddr) -> [f32; MAX_VOICES] {
        core::array::from_fn(|v| self.voices[v].played_value(addr))
    }

    /// No Part's knobs move: the bench times from here.
    pub fn knobs_settled(&self) -> bool {
        self.knobs.iter().all(|k| k.0.settled())
    }

    /// Part `part`'s knobs read so far, wrapping: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn knob_reads(&self, part: usize) -> u32 {
        self.knobs[part].0.reads()
    }

    /// Part `part`'s knob `addr` this block, its 0..1 place and whether
    /// it moves: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn knob(&self, part: usize, addr: crate::addr::ParamAddr) -> Option<(f32, bool)> {
        self.knobs[part].0.place(addr)
    }

    /// Each voice's MORPH last block, routes applied: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn played_morphs(&self) -> [f32; MAX_VOICES] {
        core::array::from_fn(|v| self.voices[v].played_morph())
    }

    /// Each voice's glide steal ratio, 1 at rest: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn slides(&self) -> [f32; MAX_VOICES] {
        core::array::from_fn(|v| self.voices[v].slide())
    }

    /// Times the Parts were costed (`recost`): for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn costings(&self) -> u32 {
        self.costings
    }

    /// The Part whose Sound each voice renders: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn sounding_parts(&self) -> [Option<PartId>; MAX_VOICES] {
        self.sounding
    }

    /// Whether each voice sounds: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn active(&self) -> [bool; MAX_VOICES] {
        core::array::from_fn(|v| self.voices[v].is_active())
    }

    /// No voice sounds.
    pub fn quiet(&self) -> bool {
        !self.voices.iter().any(Voice::is_active)
    }

    /// A project load (ADR 0046): every voice fades over `Voice::FADE` on
    /// the snapshot it plays, and every waiting note goes. Each slot is
    /// marked dying, so `render` step 5 frees it as it does a shed one: a
    /// later note-off finds nothing and a held key isn't retriggered.
    /// Nothing is counted unheard.
    pub fn kill_all(&mut self) {
        self.alloc.kill_all();
        for v in &mut self.voices {
            let _ = v.kill();
        }
        self.waiting = [None; MAX_VOICES];
        self.resnap_to = [None; MAX_VOICES];
        self.sustained = [false; MAX_VOICES];
        crate::played::clear_held();
    }

    /// Part `part`'s mono bus from the last `render` (before pan and level).
    pub fn part_bus(&self, part: usize) -> &[f32; BLOCK_SIZE] {
        &self.buses[part]
    }
}
