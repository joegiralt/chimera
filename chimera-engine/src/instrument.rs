// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The playable instrument (instrument-core spec § Audio path, § Threading):
//! what the audio thread reads from the UI, and the voice pool that renders
//! every Part into the three DAC pairs.

use crate::dsp::drum::sound::PartBill;
use crate::dsp::drum::types::SampleRate;
use core::mem::size_of;

use chimera_hal::BLOCK_SIZE;

use crate::dsp::ease::Ease;
use crate::dsp::engines::SlotKind;
use crate::dsp::fx_bus::FX_SENDS;
use crate::dsp::knobs::{Knobs, Pace};
use crate::dsp::lfo::LfoClock;
use crate::dsp::modal::{ResonatorMode, SYM_NOTE_ON_CLEAR_MAX, SymPool};
use crate::dsp::rev::RevBill;
use crate::dsp::rev::sync::Tempo;
use crate::dsp::voice::Voice;
use crate::hw::{Cost, DAC_PAIRS, MAX_PARTS, MAX_VOICES, VOICE_RAM_BUDGET};
use crate::orbit::RingIdx;
use crate::orbit::ring::Harmony;
use crate::project::{Loads, PartId, SourceId};
use crate::source_table::GateView;
use crate::stream::admit::{Age, Bill, ReadRatio};
use crate::voice_alloc::Allocator;
use crate::{MidiChannel, MidiNote, Velocity};

mod admission;
mod bus;
mod part_sound;
mod part_terms;
mod room;
mod sym_admit;
pub use admission::AdmitDoor;

mod channel;
mod handle;
mod keys;
mod mix;
mod onsets;
mod render;
mod shared;
mod start;
mod state;
mod steal;
mod views;
pub(crate) use keys::{HeldKeys, NoteSet};
use mix::mix_sided;
pub use mix::{MixState, Sides, mix_parts, pan_gains};
pub use onsets::Onsets;
/// ADR 0366's model's terms: for the tests, which fit them to the unit.
#[cfg(any(test, feature = "test-support"))]
pub use onsets::{
    CHECK, DRUM_START, FIRST_START, LONGEST_LINE, ONSET_PERCENT, PAD_READ, PLUCK_LINE, PLUCK_START,
    START, VA_START, VARIED_START, WAIT_CAP, drum_start,
};
pub use shared::{AudioShared, PartAudio, RESNAP_GLIDE_MS};
use shared::{new_sound, shares_of};
pub use views::{HEADS, LFO_VIEW, LfoAt, LfoView, PartHeads};

/// One block for each DAC pair, interleaved L, R.
pub type DacOut = [[f32; BLOCK_SIZE * 2]; DAC_PAIRS];
pub use crate::dsp::limiter::DacBlocks;

/// No pool behind a call: every TAPE note-on is refused. The tests'
/// `handle` and `render` play through it; the shells through the block's
/// view (`run_block`).
const NO_SOURCES: GateView<'static> = GateView::empty();

/// A note waiting for its voice's fade to end (private #33 M7), and the source it
/// latched at its note-on (TAPE).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Waiting {
    vel: Velocity,
    source: Option<SourceId>,
    plays: Plays,
}

/// What a waiting note plays: a key on its Part's Sound, or a DRUM pad's
/// hit (ADR 0265). One whose Part's engine crossed DRUM while it waited
/// is dropped unheard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Plays {
    Note,
    Hit,
    /// A Sympathetic note on its sounding voice (a re-strike, a glide
    /// steal, a CUT): struck at the block's render, after every note-on of
    /// the block has booked, so its clear is judged against the bookings
    /// as they stand (private #306, ADR 0311). One that can't is faded and waits.
    Strike,
}

/// What admission paid for a streamed note (slice 1 § 5.5): its bill,
/// and the read ratio that covers, its cap (`StreamPort::ratio_max`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Paid {
    bill: Bill,
    ratio: ReadRatio,
}

/// A voice's card stream, as admission sees it.
#[derive(Clone, Copy, Debug)]
struct Streaming {
    /// Its note's; `None` off the card, or not admitted yet (its source
    /// moving at note-on). What the card is booked for, not whether the
    /// voice streams: that is its deck's (`TapeDeck::streams`).
    paid: Option<Paid>,
    /// The note it took fades out first on the same ring: billed until
    /// the fade ends.
    fading: Option<Bill>,
    age: Age,
    /// Its reach rose past what the card admits: it holds at its cap,
    /// counted once (`StreamStats::held_at_cap`).
    capped: bool,
    /// Its loop's bill over its TAPE model's, at note-on (ADR 0211): held
    /// in every block's re-bill.
    looped: Cost,
}

impl Streaming {
    const IDLE: Streaming = Streaming {
        paid: None,
        fading: None,
        age: Age::FRESH,
        capped: false,
        looped: Cost::ZERO,
    };

    /// The ring serves one stream at a time: counted once, fading or not.
    fn billed(&self) -> Option<Bill> {
        self.paid.map(|p| p.bill).max(self.fading)
    }
}

// ADR 0013/0014: the voice pool (and its small bookkeeping) lives in D2.
const _: () = assert!(size_of::<Instrument>() <= VOICE_RAM_BUDGET);

/// A wheel's -8192..=8191 as -1..=1.
fn bend_unit(w: i16) -> f32 {
    if w > 0 {
        f32::from(w) / 8191.0
    } else {
        f32::from(w) / 8192.0
    }
}

/// The shared voice pool and the per-block mix. The FX bus is passed to
/// `render` rather than owned: on hardware the pool is placed in D2 and the
/// FX bus in AXI (ADR 0014).
///
/// Audio-thread contract:
/// - The Instrument is the note queue's only consumer: the audio thread pops
///   every `NoteEvent` and feeds it to `handle` (the queue is single-producer,
///   single-consumer; nothing else may pop it).
/// - The `&AudioShared` passed to `handle` and `render` is the reader's
///   current buffer.
pub struct Instrument {
    voices: [Voice; MAX_VOICES],
    /// Sympathetic's sets, lent to the voices playing it (ADR 0054).
    sym: SymPool,
    alloc: Allocator,
    /// The MIDI channel each voice's note-on arrived on, so its note-off
    /// releases it even if the Part's channel changed meanwhile.
    note_channel: [MidiChannel; MAX_VOICES],
    /// Who started each voice's note: a note-off releases only its own
    /// origin's voices, so ORBIT's rings and a played key never release
    /// one another.
    note_origin: [NoteOrigin; MAX_VOICES],
    /// The key that started each voice's note: what its note-off names.
    /// A snapped live note sounds another (the allocator's); a re-snap
    /// snaps this again, so repeated chord changes never drift.
    keys: [MidiNote; MAX_VOICES],
    /// The keys down on each voice, by MIDI note: two keys that snap to one
    /// pitch share a voice (a Poly re-strike), and it is let go when the
    /// last of them is up.
    held_keys: [HeldKeys; MAX_VOICES],
    /// ORBIT's key and chord now; `None` while it is stopped (spec § 5.2).
    harmony: Option<Harmony>,
    /// ORBIT's clock: what the reverb's synced times follow.
    tempo: Tempo,
    /// A re-snap's note waiting on the clear budget (a SYMP voice's rings
    /// grow for its glide), served at the next block's start.
    resnap_to: [Option<MidiNote>; MAX_VOICES],
    /// The Part whose Sound each voice renders: its slot's Part, except
    /// while another Part's sound fades out ahead of a waiting note; `None`
    /// for a voice that has never sounded.
    sounding: [Option<PartId>; MAX_VOICES],
    /// A note waiting for its voice's fade to end.
    waiting: [Option<Waiting>; MAX_VOICES],
    /// Each Part's mono bus from the last `render`: the sum of its voices.
    buses: [[f32; BLOCK_SIZE]; MAX_PARTS],
    sends: [[f32; BLOCK_SIZE]; FX_SENDS],
    mix: MixState,
    sample_rate: SampleRate,
    /// Each Part's kind at the last `render`: a Part that has just become
    /// Sympathetic restarts its held notes through the pool.
    last_kind: [SlotKind; MAX_PARTS],
    /// This block's Sympathetic clear budget left, in bytes.
    clear_left: usize,
    /// A note waits on the clear budget: later Sympathetic notes queue
    /// behind it, until render step 0 serves the queue oldest first.
    clear_backlog: bool,
    /// Each Part's `voice_cost` with its glide, worked out once a block
    /// (`recost`) from one read of its kit's bill.
    costs: [PartBill; MAX_PARTS],
    /// The snapshot `costs` were worked out from this block, by address;
    /// 0 when not yet (each `render` ends the block).
    costed: usize,
    /// `costs` worked out since start: for the tests.
    costings: u32,
    /// Each MIDI channel's pitch-bend wheel, -8192..=8191.
    wheel: [i16; 16],
    /// Each MIDI channel's mod wheel, channel pressure and timbre, 0..=127:
    /// the WHEEL, PRESSURE and TIMBRE sources' targets (`ease_bend` glides
    /// them), a member channel's its note's (ADR 0252).
    expr: [[u8; 3]; 16],
    /// The channel whose Parts each voice's note plays: its MPE zone's
    /// master for a live note on a member channel, else the note's own
    /// (ADR 0252). Set at note-on, so a zone change never strands a note
    /// the pedal holds.
    master: [MidiChannel; MAX_VOICES],
    /// Each voice's key's poly pressure, 0..=127: a struck key's only.
    poly: [u8; MAX_VOICES],
    /// The channels whose sustain pedal is down, a bit each.
    pedal: u16,
    /// A voice whose last key is up with its channel's pedal down: let go
    /// when the pedal is, or when a note takes the voice.
    sustained: [bool; MAX_VOICES],
    /// The KNOB glide's coefficient a block, for the bend (ADR 0112).
    bend_k: f32,
    /// Each Part's knobs, eased (ADR 0112), and the Part's loads they
    /// last saw.
    knobs: [(Knobs, Loads); MAX_PARTS],
    /// Each Part's FREE LFO phases (ADR 0135), stepped every block.
    lfo_clocks: [LfoClock; MAX_PARTS],
    /// How they move: glide, or land (`land_knobs`).
    knob_pace: Pace,
    /// The bus's reserve from the budget this block (`bus_bill`), and the
    /// reverb's tracker.
    bus_cost: Cost,
    rev_bill: RevBill,
    /// Each Part's terms past `PART_REST` while it sounds (`part_cost`),
    /// as `recost` last read them: `reserved`'s, never a voice's.
    part_bills: [Cost; MAX_PARTS],
    /// SETTINGS > TUNING in cents, eased a block at a time (never snap),
    /// and in semitones as the engines read it.
    tune_ease: Ease,
    tune: f32,
    /// Each voice's tuning offset (`tuning`, ADR 0240), eased at its
    /// glide's pace; nothing without `tuning`.
    tuned: crate::tuning::VoiceTunes,
    /// Each voice's stream: what admission counts.
    streaming: [Streaming; MAX_VOICES],
    /// Each Part's EQ state (ADR 0284): ITCM's on the unit, 0 B here.
    eq: crate::part_eq::EqHome,
    /// Each Part's WIDTH as its side last played it (ADR 0294).
    widths: crate::stereo::PartWidths,
    /// Each Part's `loads` when its voices were last faded for a new Sound
    /// (`fade_replaced_in`, private #14).
    faded: [Loads; MAX_PARTS],
    /// The Parts whose fast pitch routes ramp ALGO (`engines::pitch_ramps`,
    /// private #164), a bit each: taken with the bills, once a publish.
    ramps: u8,
}

/// Who plays a note: the keys and MIDI, or one of ORBIT's rings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteOrigin {
    Live,
    Orbit(RingIdx),
}

/// The string-line bytes Sympathetic note-ons may clear in one block (spec
/// § 4.8): one worst-case note-on, so any one fits a fresh block. A
/// note-on past it waits a block, as a stolen note does: a chord of
/// worst-case slots starts a note a block, a typical one all at once.
pub const SYM_CLEAR_BUDGET: usize = SYM_NOTE_ON_CLEAR_MAX;

/// The unit's string clear, cycles a byte: SYM NOTE-ON LOW's 225,533
/// cycles for 31,392 B (DWT, rev V, 2026-10-02; 7.2), rounded up. Unit
/// re-read owed (private #1026, ADR 0311).
pub const SYM_CLEAR_CYCLES_PER_BYTE: u32 = 8;

/// ADR 0262's unbilled overhead, cycles a sample: a block's, and a Part's
/// with a voice booked.
pub const BLOCK_OVERHEAD: Cost = Cost(160);
pub const PART_OVERHEAD: Cost = Cost(230);

crate::in_place::field_list!(Instrument => Instrument { voices, sym, alloc, note_channel, note_origin, keys, held_keys, harmony, tempo, resnap_to, sounding, waiting, buses, sends, mix, sample_rate, last_kind, clear_left, clear_backlog, costs, costed, costings, wheel, expr, master, poly, pedal, sustained, bend_k, knobs, lfo_clocks, knob_pace, bus_cost, rev_bill, part_bills, tune_ease, tune, tuned, streaming, eq, widths, faded, ramps });

const SYMPATHETIC: SlotKind = SlotKind::Modal(ResonatorMode::Sympathetic);
