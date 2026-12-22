// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::T;
use super::View;
use super::ctx::SlotCtx;
use super::source::SourceState;
use crate::addr::{BlockRef, ParamAddr};
use crate::dsp::algo::kinds::{self};
use crate::dsp::algo::params::AlgoParams;
use crate::dsp::delay::{DELAY_SPECS, DelayParams};
use crate::dsp::drum::laws::name;
use crate::dsp::drum::params::PadParams;
use crate::dsp::drum::types::PadMachine;
use crate::dsp::filter::FilterKind;
use crate::dsp::modal::{self};
use crate::dsp::tape_engine;
use crate::dsp::voice_fx::params::{FxType, VoiceFxParams};
use crate::modulation::VCA;
use crate::orbit::clock::ClockSource;
use crate::params::{FilterParams, OutParams};
use crate::preset::Sound;

/// WOW shapes TAPE's wow: at rest (TAPE 0, unrouted) there is none.
pub const WOW_AT_REST: &str = "TAPE AT 0 · NO WOW TO SHAPE";
/// LOOP's and PING's FADE under a VCA route: AMP's release ends the note.
pub const FADE_ASIDE: &str = "AMP RELEASE ENDS THE NOTE";
/// ONE's FADE under a VCA route: only HOLD, its last step, is heard.
pub const FADE_HOLD_ONLY: &str = "BELOW HOLD AMP RELEASE ENDS IT";
/// WALK's XFADE once through with TRON off: only LOOP and TRON come
/// round to a seam.
pub const XFADE_LOOP_ONLY: &str = "ONLY LOOP AND TRON CROSSFADE";
/// WALK's XFADE on PING-PONG, TRON on or off: it turns, it has no seam.
pub const XFADE_NO_SEAM: &str = "PING-PONG TURNS · NO SEAM";
/// WALK's RETRIG on LOOP and PING-PONG.
pub const RETRIG_ONCE_ONLY: &str = "CUTS ONLY ONCE THROUGH";
/// WALK's RETRIG once through with TRON on: TRON's notes stack.
pub const RETRIG_TRON_OFF: &str = "CUTS ONLY WITH TRON OFF";
/// The delay's TAPE cells (DLY › CHAR) under TYPE GRAIN, and GRAIN's
/// (DLY › GRAIN) under TAPE (ADR 0202).
pub const DELAY_TAPE_ONLY: &str = "TAPE TYPE ONLY";
pub const DELAY_GRAIN_ONLY: &str = "GRAIN TYPE ONLY";
/// A streamed loop's XFADE past what its loop head holds (spec § 2.3).
pub const XFADE_CAPPED: &str = "STREAMED · XFADE CAPPED AT 100 MS";

/// Why a TAPE cell is dimmed though its machine reads it: WOW with TAPE
/// at rest, LOOP's or PING's FADE while a VCA route holds the voice (one
/// release a note: AMP's). ONE keeps FADE live, its HOLD step the gate.
pub fn tape_note(addr: ParamAddr, sound: &Sound) -> Option<&'static str> {
    // Bank 2's (`ui::walk`): closed, no TAPE cell says why.
    crate::bank2::ui_door(|u| u.tape_note(addr, sound)).flatten()
}

/// Why `v`'s cell is dimmed, if it is a CONTROL channel another takes
/// (ADR 0254): bank 2's (`control::clash_note`); closed, nothing.
pub fn clash_note(v: &View, ctx: &SlotCtx) -> Option<&'static str> {
    if ctx.clash == 0 {
        return None;
    }
    crate::ui::cc::clash_note(v.addr()?, ctx.clash)
}

/// SETTINGS › TUNING's TUNING cell.
pub const TUNING: ParamAddr = ParamAddr::new(BlockRef::Part, crate::part::PartParams::TUNING);

/// What the focus band says on a cell of Part `p`'s own: SETTINGS ›
/// TUNING's TUNING or MAPPING (ADR 0240, 0259: a file's description, that
/// MTS follows MIDI in, how MAPPING lays the keys), and MIXER › PRT's
/// LEVEL under an expression (private #945). Bank 2's
/// (`notes::silent::part_note`): closed, nothing.
pub fn part_note(
    addr: ParamAddr,
    t: &crate::ui::tuning::Tuned,
    p: crate::project::PartId,
    part: &crate::preset::Part,
) -> Option<crate::project::Line> {
    if addr.block != BlockRef::Part {
        return None;
    }
    crate::bank2::ui_door(|u| u.part_note(t, addr.param, p, part)).flatten()
}

/// What TONAL's focus band says when its pad's machine has no PITCH:
/// every note plays the same hit (ADR 0270); on a NONE pad, that none
/// plays (bank 2's `notes`, ADR 0318; closed, nothing).
pub fn tonal_note(addr: ParamAddr, ctx: &SlotCtx) -> Option<crate::project::Line> {
    use core::fmt::Write;
    if addr != ParamAddr::new(BlockRef::Kit, crate::dsp::drum::params::KitParams::TONAL) {
        return None;
    }
    let m = match ctx.tonal? {
        PadMachine::Machine(m) => m,
        PadMachine::None => {
            let mut out = None;
            crate::bank2::ui_door(|u| u.notes(crate::ui::notes::Ask::NonePlays(&mut out)));
            return out;
        }
    };
    let m = Some(m).filter(|m| !m.pitched())?;
    let name = name(m);
    let mut l = crate::project::Line::new("NO PITCH ON ");
    let _ = l.write_str(name.rsplit(' ').next().unwrap_or(name));
    Some(l)
}

/// What CHOKE's focus band says: the kit's voice groups, `GROUPS 6/8`
/// (ADR 0280). Bank 2's (`kit_groups`, `Ask::Note`): closed, nothing.
pub fn groups_note(
    addr: ParamAddr,
    kit: &crate::dsp::drum::types::Kit,
) -> Option<crate::project::Line> {
    if addr != crate::ui::held::CHOKE {
        return None;
    }
    match crate::bank2::groups(crate::ui::kit_groups::Ask::Note(kit))? {
        crate::ui::kit_groups::Said::Line(l) => Some(l),
        _ => None,
    }
}

/// What MAX VOICES' and RESERVE's focus band says (ADR 0281): on RESERVE
/// the reserves booked across the Parts, `RESERVES 3/12` (bank 2's,
/// `part_voices`); with the door closed, on either, that the rule is off.
#[inline(never)]
pub fn voices_note(
    addr: ParamAddr,
    parts: &[crate::preset::Part; crate::hw::MAX_PARTS],
    active: crate::project::PartId,
) -> Option<crate::project::Line> {
    let cell = crate::ui::held::VoiceCell::of(addr)?;
    let mut out = None;
    let open = match cell {
        crate::ui::held::VoiceCell::Reserve => {
            crate::bank2::voices(crate::ui::part_voices::Ask::Note(parts, &mut out))
        }
        crate::ui::held::VoiceCell::Max => crate::bank2::voices(
            crate::ui::part_voices::Ask::Streams(parts, active, &mut out),
        ),
    };
    match open {
        Some(()) => out,
        None => Some(crate::project::Line::new(RULE_OFF)),
    }
}

/// CHOKE's note (`groups_note`), else MAX VOICES' or RESERVE's
/// (`voices_note`): one out-of-line call for the renderer.
#[inline(never)]
pub fn kit_or_voices_note(
    addr: ParamAddr,
    kit: &crate::dsp::drum::types::Kit,
    parts: &[crate::preset::Part; crate::hw::MAX_PARTS],
    active: crate::project::PartId,
) -> Option<crate::project::Line> {
    groups_note(addr, kit).or_else(|| voices_note(addr, parts, active))
}

/// MAX VOICES' and RESERVE's band with bank 2 closed: nothing checks
/// them (ADR 0281).
pub const RULE_OFF: &str = "NO VOICE RULE \u{b7} NEEDS UPDATE";

/// What the focus band says on an operator's CRSE, FINE or DETUN: the
/// ratio they come to (private #986). Bank 2's (`notes::ratio`): closed, nothing.
pub fn ratio_note(addr: ParamAddr, sound: &Sound) -> Option<crate::project::Line> {
    let BlockRef::AlgoOp(op) = addr.block else {
        return None;
    };
    let mut out = None;
    crate::bank2::ui_door(|u| {
        u.notes(crate::ui::notes::Ask::Ratio {
            algo: sound.params.algo(),
            op,
            param: addr.param,
            out: &mut out,
        })
    });
    out
}

/// What the focus band says in its hint's place about a TAPE cell: why
/// it is dimmed (`tape_note`), a streamed LOOP's XFADE past the 100 ms
/// its loop head holds, or, for SOURCE (`addr` none), what to do about a
/// source the machine can't play (private #709). Bank 2's (`walk::band_note_in`):
/// closed, nothing.
pub fn band_note(addr: Option<ParamAddr>, sound: &Sound, src: SourceState) -> Option<&'static str> {
    crate::bank2::ui_door(|u| u.band_note(addr, sound, src)).flatten()
}

/// The matrix's hint on its cursor, `ui::notes`' over the grid's own
/// (ADR 0292): the VCA column's words, bank 2's.
pub fn matrix_hint(m: &crate::ui::mod_grid::MatrixState) -> crate::ui::hint::Hint {
    let mut out = None;
    crate::bank2::ui_door(|u| u.notes(crate::ui::notes::Ask::Matrix(m, &mut out)));
    out.unwrap_or_else(|| m.hint())
}

/// A route moves TAPE: its wow runs whatever TAPE stores (`tape_runs`).
pub fn tape_routed(sound: &Sound) -> bool {
    let a = ParamAddr::new(BlockRef::TapeEngine, T::TAPE);
    sound.mod_state.moves_addr(a)
}

/// A fixed or inapplicable slot draws dimmed, and its encoder is ignored
/// (spec § UI "Dimmed").
pub fn dimmed(addr: ParamAddr, sound: &Sound) -> bool {
    match (addr.block, addr.param) {
        // AMP's VEL and BASE (ADR 0292) under the Algo/Modal pass-through
        // (spec § 5). A pad's VEL drives its own amp, routed or not (ADR 0269).
        (BlockRef::Out, OutParams::VCA_VEL | OutParams::VCA) => {
            sound.mod_state.routes_into(VCA) == 0
        }
        // MIX mixes nothing with TYPE OFF.
        (BlockRef::VoiceFx, VoiceFxParams::MIX) => sound.params.fx.ty() == FxType::Off,
        // KIND lists built kinds only; with one it is fixed.
        (BlockRef::Filter, FilterParams::KIND) => FilterKind::BUILT.len() == 1,
        // A single-mode kind shows its mode fixed (spec § 7).
        (BlockRef::Filter, FilterParams::MODE) => sound.params.filter.kind().modes().len() == 1,
        // MORPH blends ALG A into ALG B: one algorithm, nothing to blend (private #188).
        (BlockRef::Algo, AlgoParams::MORPH) => {
            let (a, b) = sound.params.algo().algs();
            a == b
        }
        // VOWEL moves formants and noise bands only.
        (BlockRef::Algo, AlgoParams::VOWEL) => !sound.params.algo().kinds().any_formant(),
        // What the operator's kind ignores (formant spec § 6).
        (BlockRef::AlgoOp(op), id) => {
            !kinds::reads(sound.params.algo().kinds().get(op.index()), id)
        }
        // What MODEL ignores (spec § 1 Dimming).
        (BlockRef::Modal, id) => !modal::reads(sound.params.modal().mode, id),
        // What the machine ignores (spec § 3), and what can't be heard:
        // WOW with TAPE at rest, WALK's FADE under an AMP route (`fade_aside`).
        (BlockRef::TapeEngine, id) => {
            !tape_engine::reads(sound.params.tape().machine(), id)
                || tape_note(addr, sound).is_some()
        }
        // CLASSIC FREE plays the Part's clock: PHASE is RETRIG's start
        // alone (ADR 0177).
        (BlockRef::Lfo(s), crate::dsp::lfo::LfoParams::PHASE) => {
            let l = &sound.params.lfos[s.index()];
            l.lfo_type == crate::dsp::modulator::LfoType::Classic && l.sync == 0
        }
        _ => false,
    }
}

/// The view is drawn dimmed and inert: a fixed readout, a param `dimmed`
/// rules inapplicable, or BPM while a MIDI clock leads (spec § Design
/// choices: F sets the internal BPM, dimmed under an external clock).
pub fn is_dimmed(v: &View, sound: &Sound, ctx: &SlotCtx) -> bool {
    // A NONE pad's cells but MACHINE: nothing plays them (ADR 0318).
    if ctx.pad == Some(PadMachine::None)
        && let View::Param { addr, .. } = *v
        && addr.block.is_pad()
        && addr != ParamAddr::new(BlockRef::Pad, PadParams::MACHINE)
    {
        return true;
    }
    match *v {
        View::Text { .. } => true,
        View::Param {
            addr:
                ParamAddr {
                    block: BlockRef::Tempo,
                    ..
                },
            ..
        } => ctx.clock == ClockSource::Midi,
        // A pad's KIND and MODE, by its own kind.
        View::Param {
            addr:
                ParamAddr {
                    block: BlockRef::PadFilter,
                    param: FilterParams::KIND,
                },
            ..
        } => FilterKind::BUILT.len() == 1,
        View::Param {
            addr:
                ParamAddr {
                    block: BlockRef::PadFilter,
                    param: FilterParams::MODE,
                },
            ..
        } => ctx.pad_kind.modes().len() == 1,
        // RANDOMIZE's TARGET picks a pad or the kit: DRUM's alone (ADR 0372).
        View::Param { addr, .. } if addr == super::RANDOM_TARGET => !ctx.drum,
        View::Param { addr, .. } => dimmed(addr, sound) || delay_note(addr, ctx).is_some(),
        _ => false,
    }
}

/// The focus readout's word for `addr` at display value `v` (or the held
/// choice `held`) where its cell abbreviates it: full words
/// (`walk::readout_word_in`, bank 2's: closed, none).
pub fn readout_word(addr: ParamAddr, v: f32, held: Option<u8>) -> Option<&'static str> {
    crate::bank2::ui_door(|u| u.readout_word(addr, v, held)).flatten()
}

/// The delay's TIME cell: the knob's ms, or under SYNC its note (ADR
/// 0302).
pub const DELAY_TIME: ParamAddr = ParamAddr::new(BlockRef::Delay, DelayParams::TIME_MS);
pub const DELAY_NOTE: ParamAddr = ParamAddr::new(BlockRef::Delay, DelayParams::NOTE);
const _: () = assert!(DELAY_SPECS[13].id.0 == DelayParams::NOTE.0);

/// Why a delay cell is dimmed: the other TYPE's (ADR 0202), bank 2's
/// (`walk::delay_note_in`; closed, none).
pub fn delay_note(addr: ParamAddr, ctx: &SlotCtx) -> Option<&'static str> {
    if addr.block != BlockRef::Delay {
        return None;
    }
    crate::bank2::ui_door(|u| u.delay_note(addr.param, ctx.delay)).flatten()
}
