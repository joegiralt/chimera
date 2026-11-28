// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! `ed` on every engine (ADR 0285): addresses with pads, describe, get,
//! set and since on MODAL, VA, TAPE and DRUM, and protocol 3's scale and
//! `#n`.
#[path = "../common/mod.rs"]
mod common;
#[path = "../screen/mod.rs"]
mod screen;
use common::console_fake::{Fake, ask};

use std::collections::BTreeSet;

use chimera_core::console::{
    BusBlock, ED_PANELS, ED_REFUSED, ED_SLOTS, EdAddr, EdBlock, GlobalBlock, MODELS, OrbitBlock,
    PadBlock, PartBlock, Round, Schema, SoundBlock, ed_pages, ed_panels_used, ed_slots_used,
    filter_variant, machine_variant, modal_variant, tape_variant,
};
use chimera_core::project::PartId;
use chimera_core::ui::block_def::slot_addr;
use chimera_core::ui::nav::{Location, PartChain};
use chimera_engine::addr::{BlockRead, BlockRef};
use chimera_engine::block::Scale;
use chimera_engine::dsp::drum::sound::RouteId;
use chimera_engine::dsp::drum::types::{Machine, PadId, PadMachine};
use chimera_engine::dsp::filter::FilterKind;
use chimera_engine::dsp::tape_engine::params::TapeMachine;
use chimera_engine::dsp::voice_fx::params::FxType;
use chimera_engine::midi_map::Mappable;
use chimera_engine::params::EngineType;

const P1: PartId = PartId::ALL[0];
use chimera_core::console::ANSWER_BYTES_MAX;

fn fake(e: EngineType) -> Fake {
    let mut f = Fake::new();
    if e != EngineType::Algo {
        screen::init_part_engine(&mut f.ui, P1, e);
    }
    assert_eq!(f.ui.project().part(P1).sound.engine(), e);
    f
}

fn pad(n: u8) -> PadId {
    PadId::new(n - 1).unwrap()
}

fn page_texts(f: &mut Fake, e: EngineType) -> Vec<String> {
    (0..ed_pages(e))
        .map(|n| ask(f, &format!("ed describe {} {n}\n", e.disk_ident_for_test())))
        .collect()
}

trait Ident {
    fn disk_ident_for_test(self) -> &'static str;
}

impl Ident for EngineType {
    fn disk_ident_for_test(self) -> &'static str {
        use chimera_engine::block::DiskCode;
        self.disk_ident()
    }
}

/// Every `param` line's fields.
fn params(texts: &[String]) -> Vec<Vec<String>> {
    texts
        .iter()
        .flat_map(|t| t.lines())
        .filter(|l| l.starts_with("param "))
        .map(|l| {
            let (head, rest) = l.split_once(" \"").unwrap();
            let (label, tail) = rest.split_once("\" ").unwrap();
            let mut v: Vec<String> = head.split(' ').map(str::to_string).collect();
            v.push(label.to_string());
            v.extend(tail.split(' ').map(str::to_string));
            v
        })
        .collect()
}

fn listed(texts: &[String]) -> BTreeSet<String> {
    params(texts).into_iter().map(|p| p[1].clone()).collect()
}

fn apply(f: &mut Fake) {
    chimera_core::bank2::DOOR_CELL.open_host_if_linked();
    let q = f.ed.as_mut().unwrap();
    chimera_core::bank2::ed_apply(q, &mut f.ui);
}

fn set(f: &mut Fake, addr: &str, v: &str) {
    assert_eq!(
        ask(f, &format!("ed set {addr} {v}\n")),
        "OK queued\n",
        "{addr} {v}"
    );
    apply(f);
}

/// `ed get`'s stored value and text.
fn get(f: &mut Fake, addr: &str) -> (f32, String) {
    let got = ask(f, &format!("ed get {addr}\n"));
    let line = got.lines().next().unwrap();
    let rest = line
        .strip_prefix("val ")
        .unwrap_or_else(|| panic!("{addr}: {got}"));
    let mut w = rest.splitn(4, ' ');
    w.next();
    w.next();
    let stored = w.next().unwrap().parse().unwrap();
    let text = w.next().unwrap();
    (stored, text.trim_matches('"').to_string())
}

const OTHERS: [EngineType; 4] = [
    EngineType::Modal,
    EngineType::Va,
    EngineType::Tape,
    EngineType::Drum,
];

// ---- addresses ----

/// The block a box's block is, named by its own token: `None` for the
/// active Part's (`PART`, reserved), the mirror and a pad's.
fn named(b: BlockRef) -> Option<EdBlock> {
    if let Some(s) = SoundBlock::new(b) {
        return Some(EdBlock::Sound(s));
    }
    Some(match b {
        BlockRef::Chorus => EdBlock::Bus(BusBlock::Chorus),
        BlockRef::Delay => EdBlock::Bus(BusBlock::Delay),
        BlockRef::Reverb => EdBlock::Bus(BusBlock::Reverb),
        BlockRef::Tape => EdBlock::Bus(BusBlock::Tape),
        BlockRef::Comp => EdBlock::Bus(BusBlock::Comp),
        BlockRef::Theme => EdBlock::Global(GlobalBlock::Theme),
        BlockRef::Midi => EdBlock::Global(GlobalBlock::Midi),
        BlockRef::Random => EdBlock::Global(GlobalBlock::Random),
        BlockRef::OrbitChords => EdBlock::Orbit(OrbitBlock::Chords),
        BlockRef::OrbitRing(r) => EdBlock::Orbit(OrbitBlock::Ring(r)),
        BlockRef::Tempo => EdBlock::Orbit(OrbitBlock::Tempo),
        _ => return None,
    })
}

// ---- since ----

/// `ed since <n>` as a client asks it: each answer's lines but for its
/// `OK`, the last answer's number and the largest answer's bytes. An
/// answer that owes sections (`OK <m> more`: a whole DRUM answer with
/// 0.4's mixer is within 200 B of the bound) is asked again at once. The
/// one place these tests read `OK`.
fn answers(f: &mut Fake, mut n: u32) -> (Vec<Vec<String>>, u32, usize) {
    let (mut all, mut bytes) = (vec![], 0);
    loop {
        let got = ask(f, &format!("ed since {n}\n"));
        bytes = bytes.max(got.len());
        let mut lines: Vec<String> = got.lines().map(str::to_string).collect();
        let last = lines.pop().unwrap();
        let end = last.strip_prefix("OK ").unwrap_or_else(|| panic!("{got}"));
        let (m, more) = match end.strip_suffix(" more") {
            Some(m) => (m, true),
            None => (end, false),
        };
        n = m.parse().unwrap_or_else(|_| panic!("{got}"));
        all.push(lines);
        if !more {
            return (all, n, bytes);
        }
    }
}

/// `ed since <n>`'s PART section (the first answer's lines before any
/// other section's header; a paged follow-up's from its `part` header
/// only, as PART leads every answer it is in: private #1059), its number and its
/// largest answer's bytes.
fn since(f: &mut Fake, n: u32) -> (Vec<String>, u32, usize) {
    let (all, m, bytes) = answers(f, n);
    (
        all.into_iter()
            .enumerate()
            .flat_map(|(i, lines)| {
                lines
                    .into_iter()
                    .filter(|l| !l.is_empty())
                    .skip_while(|l| i > 0 && !l.starts_with("part "))
                    .take_while(|l| !matches!(l.as_str(), "mixer" | "orbit" | "settings"))
                    .collect::<Vec<_>>()
            })
            .filter(|l| {
                !l.starts_with("routes ") && !l.starts_with("route ") && !l.starts_with("unroute ")
            })
            .collect(),
        m,
        bytes,
    )
}

/// `addr` left on the candidate whose `ed get` line is longest; a
/// candidate the box refuses or clamps counts as what it reads back.
fn longest(f: &mut Fake, addr: &str, candidates: &[String]) {
    let mut best: Option<(usize, &String)> = None;
    for c in candidates {
        let _ = ask(f, &format!("ed set {addr} {c}\n"));
        apply(f);
        let n = ask(f, &format!("ed get {addr}\n"))
            .lines()
            .next()
            .map_or(0, str::len);
        if best.is_none_or(|(b, _)| n > b) {
            best = Some((n, c));
        }
    }
    if let Some((_, c)) = best {
        let _ = ask(f, &format!("ed set {addr} {c}\n"));
        apply(f);
    }
}

// ---- refusals: what the box's turn refuses, `ed set` writes nothing of ----

use chimera_core::dsp::algo::algorithms::AlgoId;
use chimera_core::dsp::algo::kinds::OpKind;
use chimera_core::ui::held::{self, AlgSide, Pick, Source, TapeTurn};
use chimera_engine::addr::Op;
use chimera_engine::addr::ParamAddr;

fn ed(a: ParamAddr) -> String {
    EdAddr::sound(a).unwrap().to_string()
}

// ---- the box's cue for an ed set: a held choice ends, a refusal says why ----

use chimera_core::ui::busy::ToastStep;

mod addresses;
mod describe;
mod gets;
mod protocol;
mod refusals;
mod sets;
mod since_answers;

/// TAPE on a streamed source at DECK, as tape_musical_ui_test's `ui_on`.
fn streamed_at_deck() -> Fake {
    use chimera_core::storage::{SourceRef, TapeSource};
    use chimera_core::stream::ring::{Rings, ThirdSlots};
    use chimera_core::stream::test_card::TestCard;
    use common::tape::{held_plain, sine};
    let whole = held_plain(&sine(24_000, 100.7, 720_000), 24_000);
    let rings: &'static Rings = Box::leak(Box::new(Rings::new()));
    let third: &'static ThirdSlots = Box::leak(Box::new(ThirdSlots::new()));
    let (_, card) = rings.sides(third).unwrap();
    let bytes = TestCard::new(card, &whole, 0).held(&[0, 0], 4_800);
    let r = SourceRef {
        crc: 0x5EED,
        frames: 720_000,
        rate: 24_000,
    };
    let mut f = Fake::new();
    screen::load_init(&mut f.ui, EngineType::Tape);
    f.ui.project_mut().source_store(r, &bytes).unwrap();
    f.ui.project_mut().edit_part(P1).sound.source = Some(TapeSource { r, tune: None });
    screen::plus(&mut f.ui, 1);
    f
}

fn toast(f: &mut Fake) -> Option<String> {
    match f.ui.step_toast(0) {
        ToastStep::Show(l) => Some(l.as_str().to_string()),
        _ => None,
    }
}
