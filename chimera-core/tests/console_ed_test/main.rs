// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

#[path = "../common/mod.rs"]
mod common;
#[path = "../screen/mod.rs"]
mod screen;
use common::console_fake::{Fake, ask};

use chimera_core::console::{EdAddr, Schema};
use chimera_engine::addr::{BlockRef, Op, ParamAddr};
use chimera_engine::dsp::modulator::{EnvSlot, LfoSlot};

fn algo_blocks() -> Vec<BlockRef> {
    let mut v = vec![BlockRef::Algo, BlockRef::Filter, BlockRef::VoiceFx];
    v.extend(
        [Op::A, Op::B, Op::C, Op::D, Op::E, Op::F]
            .into_iter()
            .map(BlockRef::AlgoOp),
    );
    v.extend(
        [EnvSlot::Env1, EnvSlot::Env2, EnvSlot::Env3]
            .into_iter()
            .map(BlockRef::Env),
    );
    v.extend(
        [LfoSlot::Lfo1, LfoSlot::Lfo2, LfoSlot::Lfo3]
            .into_iter()
            .map(BlockRef::Lfo),
    );
    v.extend([BlockRef::Out, BlockRef::Pitch]);
    v
}

#[test]
fn addr_round_trips_every_algo_param() {
    for b in algo_blocks() {
        for s in b.specs() {
            let a = EdAddr::sound(ParamAddr::new(b, s.id)).unwrap();
            let text = a.to_string();
            assert_eq!(EdAddr::parse(text.as_bytes()), Some(a), "{text}");
        }
    }
}

#[test]
fn addr_refuses_unknown_block_and_ident() {
    for bad in ["OP_G.CRSE", "OP_A.NOPE", "CRSE", "OP_A.", ".CRSE", ""] {
        assert_eq!(EdAddr::parse(bad.as_bytes()), None, "{bad}");
    }
}

#[test]
fn hello_reports_protocol_build_part_engine() {
    let mut f = Fake::new();
    let mut build = String::new();
    chimera_core::ui::about_page::write_build_rev(&mut build).unwrap();
    let build = build.replace(' ', "-");
    let got = ask(&mut f, "ed hello\n");
    assert_eq!(got, format!("ed hello 4 {build} part 1 ALGO\nOK\n"));
    // One word for the build: a fixed word count.
    assert_eq!(got.lines().next().unwrap().split(' ').count(), 7, "{got}");
}

#[test]
fn set_refuses_non_finite_and_long_names() {
    let mut f = Fake::new();
    for line in [
        "ed set OP_C.CRSE inf\n",
        "ed set OP_C.CRSE -INF\n",
        "ed set OP_C.CRSE NaN\n",
        "ed set OP_C.CRSE +infinity\n",
        "ed set OP_C.CRSE ABCDEFGHIJKLMNOPQ\n",
    ] {
        let got = ask(&mut f, line);
        assert!(got.starts_with("ERR ed takes "), "{line}: {got}");
    }
    // Sixteen characters is a name, a decimal a number: they parse, and
    // the answer is the value's own (a choice's name, a param's number).
    for line in [
        "ed set OP_C.CRSE ABCDEFGHIJKLMNOP\n",
        "ed set OP_C.CRSE -12.5\n",
        "ed set FILTER.CUTOFF ABCDEFGHIJKLMNOP\n",
    ] {
        let got = ask(&mut f, line);
        assert!(got.starts_with("ERR ed set "), "{line}: {got}");
    }
}

#[test]
fn ed_without_sub_is_refused() {
    let mut f = Fake::new();
    for line in ["ed\n", "ed bogus\n", "ed hello now\n", "ed get OP_G.CRSE\n"] {
        let got = ask(&mut f, line);
        assert!(got.starts_with("ERR ed takes "), "{line}: {got}");
    }
}

#[test]
fn ed_watch_is_unknown() {
    let mut f = Fake::new();
    for line in ["ed watch\n", "ed unwatch\n"] {
        let got = ask(&mut f, line);
        assert!(got.starts_with("ERR ed takes "), "{line}: {got}");
    }
}

// ---- describe ----

use chimera_core::console::{
    ed_pages, env_variant, filter_variant, fx_variant, lfo_variant, op_variant,
};
use chimera_core::ui::block_def::{ChainDef2, SlotBinding};
use chimera_core::ui::block_registry::{ALGO_CHAIN, ALGO_FORMANT_CHAIN};
use chimera_core::ui::view::{EnvKind, LfoKind};
use chimera_core::ui::{filter_panel, fx_panel, mod_panel, op_page};
use chimera_engine::addr::BlockRef as B;
use chimera_engine::dsp::algo::kinds::OpKind;
use chimera_engine::dsp::filter::FilterKind;
use chimera_engine::dsp::modulator::{EnvForm, EnvSpeed, Func, LfoForm};
use chimera_engine::dsp::voice_fx::params::FxType;
use chimera_engine::params::EngineType;
use std::collections::BTreeSet;

/// What one answer can carry. The console has no measured bytes/s, so the
/// rate is its documented floor: the CDC bulk IN endpoint is 64 B and full
/// speed polls it once a 1 ms frame (`chimera-board/src/usb.rs`, `DRAIN_MS`),
/// so 64,000 B/s. An answer is cut at `ANSWER_MS` (`console::ANSWER_MS`),
/// and half that is the margin.
use chimera_core::console::ANSWER_BYTES_MAX;

fn page_text(f: &mut Fake, n: u8) -> String {
    ask(f, &format!("ed describe ALGO {n}\n"))
}

fn all_pages(f: &mut Fake) -> Vec<String> {
    (0..ed_pages(EngineType::Algo))
        .map(|n| page_text(f, n))
        .collect()
}

fn addrs(texts: &[String]) -> BTreeSet<String> {
    texts
        .iter()
        .flat_map(|t| t.lines())
        .filter_map(|l| l.strip_prefix("param "))
        .map(|l| l.split(' ').next().unwrap().to_string())
        .collect()
}

// ---- get ----

use chimera_core::project::PartId;
use chimera_core::ui::block_def::slot_addr;
use chimera_core::ui::nav::Location;
use chimera_engine::addr::Blocks;

/// `val <addr> <normalized> <stored> "<text>"` then `OK`.
fn parse_val(got: &str) -> (f32, f32, String) {
    let line = got.lines().next().unwrap();
    let rest = line.strip_prefix("val ").unwrap_or_else(|| panic!("{got}"));
    assert_eq!(got.lines().nth(1), Some("OK"), "{got}");
    let mut w = rest.splitn(4, ' ');
    w.next().unwrap();
    let n = w.next().unwrap().parse().unwrap();
    let s = w.next().unwrap().parse().unwrap();
    let t = w.next().unwrap();
    (
        n,
        s,
        t.strip_prefix('"')
            .unwrap()
            .strip_suffix('"')
            .unwrap()
            .to_string(),
    )
}

use chimera_core::ui::fmt::{FmtBuf, fmt_val};
use chimera_core::ui::page::ValFmt;

// ---- set ----

use chimera_core::console::EdState;
use chimera_engine::block::ParamKind;

fn apply(f: &mut Fake) {
    chimera_core::bank2::DOOR_CELL.open_host_if_linked();
    let q = f.ed.as_mut().unwrap();
    chimera_core::bank2::ed_apply(q, &mut f.ui);
}

/// `v` in a word the decimal parse reads back exactly enough.
fn word(v: f32) -> String {
    format!("{v:.6}")
}

// ---- since ----

use chimera_core::midi_in::{Cc, CcEvent};
use chimera_core::midi_map::{Input as MapInput, Mappable};
use chimera_hal::{ButtonId, Ms};
use screen::{Input, feed};

mod describe;
mod gets;
mod part;
mod sets;
mod since_answers;

const P1: PartId = PartId::ALL[0];
const P2: PartId = PartId::ALL[1];

fn cutoff() -> ParamAddr {
    ParamAddr::new(
        BlockRef::Filter,
        chimera_engine::params::FilterParams::CUTOFF,
    )
}

/// What `ed since <n>` answered for PART: its lines but the closing `OK
/// <m>`, and `m`.
fn since(f: &mut Fake, n: u32) -> (Vec<String>, u32) {
    let got = ask(f, &format!("ed since {n}\n"));
    assert!(got.ends_with('\n'), "{got}");
    let mut lines: Vec<String> = got.lines().map(str::to_string).collect();
    // A full answer opens with an empty line (its own test below).
    if lines.first().is_some_and(String::is_empty) {
        lines.remove(0);
    }
    let last = lines.pop().unwrap();
    let m = last
        .strip_prefix("OK ")
        .unwrap_or_else(|| panic!("{last}"))
        .parse()
        .unwrap();
    // PART's section alone: ROUTES, MAP and MIXER have their own tests.
    let lines = lines
        .into_iter()
        .take_while(|l| l != "mixer")
        .filter(|l| {
            ![
                "routes ", "route ", "unroute ", "map ", "row ", "learn ", "mapfile ",
            ]
            .iter()
            .any(|h| l.starts_with(h))
        })
        .collect();
    (lines, m)
}

fn vals(lines: &[String]) -> Vec<&String> {
    lines.iter().filter(|l| l.starts_with("val ")).collect()
}
