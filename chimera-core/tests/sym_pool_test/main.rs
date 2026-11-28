// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The sympathetic slot pool through the `Instrument` (exclusive-state
//! spec § 4): at most four Sympathetic notes ring a set; one with no slot
//! free plays bare and nothing is stolen (the rule, 2026-09-29),
//! every lease comes home, and a note on a pool slot sounds as it would
//! alone.
#[path = "../common/mod.rs"]
mod common;
use common::{SR, peak, scope_writer};

use chimera_core::dsp::engines::SlotKind;
use chimera_core::dsp::fx_bus::FxBus;
use chimera_core::dsp::modal::{ResonatorMode, take_cleared_bytes};
use chimera_core::dsp::voice::Voice;
use chimera_core::hw::{CPU_HZ_REV_V, MAX_VOICES, SampleBudget};
use chimera_core::instrument::{AudioShared, DacBlocks, Instrument, SYM_CLEAR_BUDGET};
use chimera_core::modulation::{MAX_MOD_SOURCES, ModSource, ModState, VCA};
use chimera_core::note_queue::{NoteEvent, NoteKind};
use chimera_core::params::{EngineType, ParamSnapshot, Steal};
use chimera_core::part::PartMode;
use chimera_core::project::PartId;
use chimera_core::scope::ScopeWriter;
use chimera_core::sym_alloc::{SYM_SLOTS, SymSlot};
use chimera_core::voice_alloc::VoiceIdx;
use chimera_core::{MidiChannel, MidiNote, Velocity};
use chimera_hal::BLOCK_SIZE;

mod bare;
mod chords;
mod floods;
mod leases;
mod paced;
mod restarts;
mod switches;

type Bits = [u32; BLOCK_SIZE];

const FADE_BLOCKS: usize = Voice::FADE as usize / BLOCK_SIZE;
const SYM: SlotKind = SlotKind::Modal(ResonatorMode::Sympathetic);

fn modal(mode: ResonatorMode) -> ParamSnapshot {
    let mut p = ParamSnapshot::for_engine(EngineType::Modal);
    p.modal.mode = mode;
    // The Parts carry INIT's wheel route: LFO 1 at its rest.
    p.lfos[0].depth = 0.0;
    p
}

/// Blocks a released Sympathetic note may ring: neither its main string
/// nor its halo gets a release (ADR 0054, 0062), about 40 s at the default
/// DAMP.
const HALO_RINGS: usize = 60 * chimera_hal::SAMPLE_RATE as usize / BLOCK_SIZE;

fn sym() -> ParamSnapshot {
    modal(ResonatorMode::Sympathetic)
}

fn bits(b: &[f32; BLOCK_SIZE]) -> Bits {
    b.map(f32::to_bits)
}

/// The largest |x[n] − x[n−1]|.
fn max_step(x: &[f32]) -> f32 {
    x.windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f32::max)
}

/// An `Instrument` whose Part `i` listens on channel `i`, with no CPU
/// ceiling: only the pool limits the notes.
struct Stage {
    inst: Box<Instrument>,
    fx: Box<FxBus>,
    dac: Box<DacBlocks>,
    scope: ScopeWriter,
    shared: AudioShared,
}

impl Stage {
    fn new(parts: &[(ParamSnapshot, PartMode)]) -> Self {
        Self::with_budget(parts, SampleBudget::for_cpu(u32::MAX))
    }

    fn with_budget(parts: &[(ParamSnapshot, PartMode)], budget: SampleBudget) -> Self {
        let mut shared = AudioShared::default();
        for (part, (p, mode)) in shared.parts.iter_mut().zip(parts) {
            *part.params = p.clone();
            part.mix.set_mode(*mode);
        }
        Self {
            inst: Box::new(Instrument::new(SR, budget)),
            fx: Box::new(FxBus::new()),
            dac: Box::new(DacBlocks::new()),
            scope: scope_writer(),
            shared,
        }
    }

    fn event(&mut self, part: usize, n: u8, kind: NoteKind) {
        let ev = NoteEvent {
            channel: MidiChannel::new(part as u8).unwrap(),
            note: MidiNote::new(n).unwrap(),
            kind,
        };
        self.inst.handle(ev, &self.shared);
    }

    fn on(&mut self, part: usize, n: u8) {
        self.event(part, n, NoteKind::On(Velocity::new(100).unwrap()));
    }

    fn off(&mut self, part: usize, n: u8) {
        self.event(part, n, NoteKind::Off);
    }

    /// One block; then the pool's invariants: the voices ringing a set
    /// number exactly the leases out, at most four, and a voice the
    /// `Allocator` holds free holds nothing, lease or promise.
    fn block(&mut self) {
        self.inst
            .render(&mut self.fx, &mut self.dac, &self.shared, &mut self.scope);
        let rings = self.inst.rings();
        let ringing = rings.iter().filter(|&&r| r).count();
        let pool = self.inst.sym();
        assert!(ringing <= SYM_SLOTS, "{ringing} voices ring");
        assert_eq!(ringing, pool.lent(), "ringing voices vs leases");
        for (v, s) in self.inst.allocator().slots().iter().enumerate() {
            if s.is_free() {
                assert!(!rings[v], "free voice {v} holds a lease");
                assert!(
                    !pool.promised(VoiceIdx::ALL[v]),
                    "a slot promised to free voice {v}"
                );
            }
        }
    }

    /// The booked, non-dying voices of `part`.
    fn voices_of(&self, part: usize) -> usize {
        let slots = self.inst.allocator().slots();
        slots
            .iter()
            .filter(|s| s.part() == Some(PartId::ALL[part]) && !s.dying())
            .count()
    }

    fn bus(&self, part: usize) -> Bits {
        bits(self.inst.part_bus(part))
    }

    /// The voice holding `n` for `part`.
    fn voice_of(&self, part: usize, n: u8) -> usize {
        let slots = self.inst.allocator().slots();
        (0..MAX_VOICES)
            .find(|&v| {
                let s = &slots[v];
                s.held() && s.part() == Some(PartId::ALL[part]) && s.note() == MidiNote::new(n)
            })
            .unwrap_or_else(|| panic!("no voice plays {n} for part {part}"))
    }

    /// Renders until every voice is free, at most `limit` blocks.
    fn until_idle(&mut self, limit: usize) {
        for _ in 0..limit {
            if self.inst.allocator().slots().iter().all(|s| s.is_free()) {
                return;
            }
            self.block();
        }
        panic!(
            "voices still booked after {limit} blocks: {:?} {:?}",
            self.inst.active(),
            self.inst.allocator().slots()
        );
    }
}

/// `part`'s bus from its first non-zero block, `blocks` long.
fn from_first_sound(stage: &mut Stage, part: usize, blocks: usize) -> Vec<Bits> {
    for _ in 0..200 {
        if stage.inst.part_bus(part).iter().any(|&s| s != 0.0) {
            let mut out = vec![stage.bus(part)];
            for _ in 1..blocks {
                stage.block();
                out.push(stage.bus(part));
            }
            return out;
        }
        stage.block();
    }
    panic!("part {part} never sounds");
}

/// Note `n` alone on `part` of a fresh `Instrument` playing `p`.
fn alone(part: usize, p: &ParamSnapshot, n: u8, blocks: usize) -> Vec<Bits> {
    let mut parts = vec![(sym(), PartMode::Poly); part + 1];
    parts[part] = (p.clone(), PartMode::Poly);
    let mut s = Stage::new(&parts);
    s.on(part, n);
    s.block();
    from_first_sound(&mut s, part, blocks)
}

/// Sympathetic ended by ENV 1 on the VCA at RELEASE 0: a note released
/// goes idle within a block, however low (a low loop filters too seldom
/// to fall silent soon on its own).
fn short_sym(s: &mut Stage, parts: usize) {
    let mut ms = ModState::with_sources(MAX_MOD_SOURCES);
    assert!(ms.set_route_addr(ModSource::Env1.index(), VCA, 127));
    for part in &mut s.shared.parts[..parts] {
        part.params.envelopes[0].release = 0.0;
        *part.mod_state = ms.clone();
    }
}

/// Four Parts on the short Sympathetic Sound, each having played `last`
/// once and gone idle, so each slot's lines are dirty to `last`'s loops.
fn after(last: u8) -> Stage {
    after_each([last; 4])
}

/// As `after`, Part `i` (and so slot `i`) having played `last[i]`.
fn after_each(last: [u8; 4]) -> Stage {
    let mut s = Stage::new(&vec![(sym(), PartMode::Poly); 4]);
    short_sym(&mut s, 4);
    for (part, &n) in last.iter().enumerate() {
        s.on(part, n);
    }
    s.block();
    for (part, &n) in last.iter().enumerate() {
        s.off(part, n);
    }
    s.until_idle(50);
    let _ = take_cleared_bytes();
    s
}

const CHORD: [u8; 4] = [40, 47, 52, 59];

// ── A low note's clear paced by the block's room (private #306, private #704, ADR 0311) ──

/// The host model of a block's cycles a sample: every booked voice, the
/// bus and the control reserve, ADR 0262's unbilled overhead (160 a block
/// and 230 a Part with a voice booked), and the strings cleared at the
/// unit's rate, 225,533 cycles for 31,392 B (SYM NOTE-ON LOW, rev V,
/// 2026-10-02), rounded up to 8 a byte.
fn model(s: &Stage, cleared: usize) -> u32 {
    let slots = s.inst.allocator().slots();
    let booked: u32 = slots.iter().map(|x| x.cost().0).sum::<u32>()
        + FxBus::COST.0
        + chimera_core::budget::CONTROL_RESERVE.0;
    let parts = PartId::ALL
        .iter()
        .filter(|&&p| slots.iter().any(|x| x.part() == Some(p)))
        .count() as u32;
    (booked + 160 + 230 * parts) * BLOCK_SIZE as u32 + cleared as u32 * 8
}

/// Rev V's deadline a block: its audio share over 75 %.
fn deadline() -> u32 {
    SampleBudget::for_cpu(CPU_HZ_REV_V).as_cost().0 * 100 / 75 * BLOCK_SIZE as u32
}

/// Part 5 (index 4) on the short Sympathetic Sound.
fn short_part(s: &mut Stage, part: usize) {
    let mut ms = ModState::with_sources(MAX_MOD_SOURCES);
    assert!(ms.set_route_addr(ModSource::Env1.index(), VCA, 127));
    s.shared.parts[part].params.envelopes[0].release = 0.0;
    *s.shared.parts[part].mod_state = ms;
}

/// Rev V's budget: Part 5's Sympathetic note at MIDI 0 played and gone
/// idle, so its slot's set and lines are dirty end to end; then Parts 1
/// to 4 hold ALGO notes up to the budget, room left for one SYMP voice.
fn loaded() -> Stage {
    let mut parts = vec![(ParamSnapshot::for_engine(EngineType::Algo), PartMode::Poly); 4];
    parts.push((sym(), PartMode::Poly));
    let mut s = Stage::with_budget(&parts, SampleBudget::for_cpu(CPU_HZ_REV_V));
    short_part(&mut s, 4);
    s.on(4, 0);
    for _ in 0..4 {
        s.block();
    }
    s.off(4, 0);
    s.until_idle(50);
    // As many ALGO voices as leave the Sympathetic note one (a Part's
    // first-voice terms and a margin in the spare one), at most seven.
    let bill = |p: &chimera_core::instrument::PartAudio| Voice::cost(&p.params, &p.mod_state).0;
    let room = SampleBudget::for_cpu(CPU_HZ_REV_V).as_cost().0
        - FxBus::COST.0
        - chimera_core::budget::CONTROL_RESERVE.0
        - bill(&s.shared.parts[4]);
    let n = (room / bill(&s.shared.parts[0])).saturating_sub(1).min(7) as u8;
    for k in 0..n {
        s.on(usize::from(k % 4), 60 + k);
        s.block();
    }
    assert_eq!(s.inst.allocator().refused(), 0, "the load fits");
    let _ = take_cleared_bytes();
    s
}
