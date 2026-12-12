// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The glyph region: the focused gauge alone, in the box the firmware lays
//! it out in. Every page's every cell, each of its page's values swept end
//! to end (every option of a choice), and the mixer's moving pictures over
//! their frames: the gauge's every pixel inside its box, nothing else
//! drawn, the box the same whatever the values, and none of it in the
//! focus hint's row.

use chimera_core::block::DiskCode;
use chimera_core::dsp::drum::types::PadId;
use chimera_core::params::EngineType;
use chimera_core::ui::glyph::Gauge;
use chimera_core::ui::theme;
use chimera_screen::abi::{self, Status};
use chimera_screen::glyph::{Glyph, gauge_box};
use chimera_screen::pages::{mixer_at, page_at};
use chimera_screen::{Addr, Board, Fb, Mirror, PageNo, Rect, Region, Shown, Slot};
use core::mem::discriminant;

/// One of a page's params as `ed describe` gives it: its address and the
/// stored values its sweep takes.
struct Swept {
    addr: Addr,
    values: Vec<f32>,
}

/// `page`'s params on `board`, each with its sweep: a choice's every
/// option, a number's ends, middle and quarters.
fn params(mirror: &mut Mirror, schema: &str, page: u16) -> Vec<Swept> {
    let text = mirror.ed_line(&format!("ed describe {schema} {page}"));
    text.lines()
        .filter(|line| line.starts_with("param "))
        .filter_map(|line| {
            let addr = Addr::parse(line.split(' ').nth(1)?)?;
            let tail: Vec<&str> = line.rsplit_once("\" ")?.1.split(' ').collect();
            let (min, max): (f32, f32) = (tail[2].parse().ok()?, tail[3].parse().ok()?);
            let values = if tail[0] == "choice" {
                (0..=max as u32).map(|option| option as f32).collect()
            } else {
                [0.0, 0.25, 0.5, 0.75, 1.0]
                    .iter()
                    .map(|share| min + share * (max - min))
                    .collect()
            };
            Some(Swept { addr, values })
        })
        .collect()
}

/// The focus hint's first row: no gauge draws from here down.
const HINT_TOP: usize = theme::FOCUS_CAP_TOP as usize;

/// The knobs' cells: one a knob.
const CELLS: u8 = chimera_hal::ALL_ENCODERS.len() as u8;

/// `engine`'s pages, the Sound's and pad 1's on DRUM (the other pads'
/// alike).
fn engine_pages(engine: EngineType) -> Vec<PageNo> {
    (0..)
        .map(PageNo)
        .map_while(|page| Some((page, page_at(engine, page)?.1)))
        .filter(|&(_, pad)| pad.is_none_or(|pad| pad == PadId::ALL[0]))
        .map(|(page, _)| page)
        .collect()
}

/// The lowest row of `fb` unlike its corner (the page's ground).
fn lowest_ink(fb: &Fb) -> Option<usize> {
    let ground = fb.0[0];
    let width = usize::from(chimera_hal::SCREEN_WIDTH);
    fb.0.iter()
        .rposition(|&px| px != ground)
        .map(|idx| idx / width)
}

/// The pixels of `fb` unlike its corner (the page's ground) outside `at`.
fn outside(fb: &Fb, at: Rect) -> usize {
    let ground = fb.0[0];
    let width = usize::from(chimera_hal::SCREEN_WIDTH);
    let inside = |idx: usize| {
        let (x, y) = (idx % width, idx / width);
        (usize::from(at.x)..usize::from(at.x + at.w)).contains(&x)
            && (usize::from(at.y)..usize::from(at.y + at.h)).contains(&y)
    };
    fb.0.iter()
        .enumerate()
        .filter(|&(idx, &px)| px != ground && !inside(idx))
        .count()
}

/// `page`'s every cell at the Sound's values now, at `frames`: each
/// gauge's ink inside its box, and the box kept per cell and kind of
/// gauge in `boxes`, where it must be the same every time.
fn check_page(
    mirror: &mut Mirror,
    page: PageNo,
    frames: &[u32],
    what: &str,
    boxes: &mut Vec<(u8, core::mem::Discriminant<Gauge>, Rect)>,
) -> usize {
    let mut fb = Fb::new();
    let mut seen = 0;
    for cell in 0..CELLS {
        for &frame in frames {
            let how = Shown {
                focus: Slot::new(cell),
                pad: None,
                frame,
            };
            let Some(gauge) = mirror.gauge(page, how) else {
                continue;
            };
            let Glyph::Drawn(at) = mirror.glyph(page, how, &mut fb) else {
                continue;
            };
            assert_eq!(
                gauge_box(&gauge),
                Some(at),
                "{what}: drawn box vs the layout's"
            );
            // The level bar's handle, a low STAFF note, a deep braid and a
            // bipolar arc's zero once sat in the hint's row.
            let low = lowest_ink(&fb).unwrap_or(0);
            assert!(
                low < HINT_TOP,
                "{what} page {} cell {cell} frame {frame}: ink down to row {low}, in the hint's from {HINT_TOP} ({gauge:?})",
                page.0
            );
            let lost = outside(&fb, at);
            assert_eq!(
                lost, 0,
                "{what} page {} cell {cell} frame {frame}: {lost} px outside {at:?} ({gauge:?})",
                page.0
            );
            let kind = discriminant(&gauge);
            match boxes.iter().find(|(c, k, _)| *c == cell && *k == kind) {
                Some(&(_, _, was)) => assert_eq!(
                    at, was,
                    "{what} page {} cell {cell}: the box moved ({gauge:?})",
                    page.0
                ),
                None => boxes.push((cell, kind, at)),
            }
            seen += 1;
        }
    }
    seen
}

/// `pages` of `mirror`, its params swept one at a time from INIT, each
/// cell checked at `frames`.
fn sweep(mut mirror: Mirror, schema: &str, pages: &[PageNo], frames: &[u32]) -> usize {
    let mut seen = 0;
    for &page in pages {
        let swept = params(&mut mirror, schema, page.0);
        let mut boxes = Vec::new();
        seen += check_page(&mut mirror, page, frames, schema, &mut boxes);
        for param in &swept {
            let was = mirror.stored(param.addr);
            for &value in &param.values {
                if mirror.set(param.addr, value).is_err() {
                    continue;
                }
                let what = format!("{schema} {}={value}", param.addr);
                seen += check_page(&mut mirror, page, frames, &what, &mut boxes);
            }
            if let Some(held) = was {
                mirror
                    .set(param.addr, held)
                    .expect("the stored value goes back");
            }
        }
    }
    seen
}

#[test]
fn every_engines_glyphs_sit_inside_their_boxes_whatever_the_values() {
    for engine in EngineType::PLAYABLE {
        let mut mirror = Mirror::new();
        mirror.init(engine);
        let pages = engine_pages(engine);
        let seen = sweep(mirror, engine.disk_ident(), &pages, &[0]);
        assert!(seen > 50, "{engine:?}: {seen} glyphs");
    }
}

#[test]
fn the_mixers_moving_glyphs_sit_inside_their_boxes_every_frame() {
    let frames: Vec<u32> = (0..240).step_by(7).collect();
    let mirror = Mirror::mixer();
    assert_eq!(mirror.board(), Board::Mixer, "MIXER board");
    // The shared FX pages, where the moving pictures are.
    let pages: Vec<PageNo> = (0..)
        .map(PageNo)
        .take_while(|&page| mixer_at(page).is_some())
        .collect();
    let seen = sweep(mirror, "MIXER", &pages, &frames);
    assert!(seen > 100, "{seen} glyphs");
}

#[test]
fn a_drum_machines_glyph_keeps_its_box_whatever_its_knob_says() {
    let mut mirror = Mirror::new();
    mirror.init(EngineType::Drum);
    let machine = Addr::parse("PAD1.MACHINE").unwrap();
    let knob = Addr::parse("PAD1.KNOB_A").unwrap();
    // Pad 1's page with its MACHINE, focused there.
    let (page, cell) = engine_pages(EngineType::Drum)
        .into_iter()
        .find_map(|page| {
            let swept = params(&mut mirror, "DRUM", page.0);
            let cell = swept.iter().position(|param| param.addr == machine)?;
            Some((page, u8::try_from(cell).ok()?))
        })
        .expect("pad 1 has a MACHINE page");
    let how = Shown {
        focus: Slot::new(cell),
        pad: PadId::new(0),
        frame: 0,
    };
    let mut fb = Fb::new();
    let mut boxes = Vec::new();
    for option in 0..20 {
        if mirror.set(machine, option as f32).is_err() {
            continue;
        }
        for share in [0.0, 0.43, 1.0] {
            if mirror.set(knob, share).is_err() {
                continue;
            }
            let Glyph::Drawn(at) = mirror.glyph(page, how, &mut fb) else {
                panic!("machine {option}: no MACHINE glyph");
            };
            assert_eq!(outside(&fb, at), 0, "machine {option} knob {share}");
            boxes.push(at);
        }
    }
    assert!(boxes.len() > 30, "{} machines' glyphs", boxes.len());
    assert!(boxes.windows(2).all(|pair| pair[0] == pair[1]), "{boxes:?}");
}

#[test]
fn a_cell_without_a_gauge_draws_no_glyph() {
    let mut mirror = Mirror::new();
    mirror.init(EngineType::Algo);
    let mut fb = Fb::new();
    let unfocused = Shown {
        focus: None,
        pad: None,
        frame: 0,
    };
    assert_eq!(
        mirror.glyph(PageNo(0), unfocused, &mut fb),
        Glyph::NoGauge,
        "no focused cell: no gauge"
    );
    let past = PageNo(u16::try_from(engine_pages(EngineType::Algo).len()).expect("a few pages"));
    assert_eq!(
        mirror.glyph(past, unfocused, &mut fb),
        Glyph::NotShown,
        "a page past ALGO's"
    );
}

#[test]
fn the_abi_draws_a_glyph_and_names_its_box() {
    let index = |engine: EngineType| {
        let at = EngineType::PLAYABLE.iter().position(|&each| each == engine);
        u8::try_from(at.expect("a playable engine")).expect("a few engines")
    };
    let glyph = Region::Glyph as u8;
    // TAPE's SRC page, END's cell: an arc, in the arc's box.
    assert_eq!(
        abi::show(index(EngineType::Tape), 0, glyph, 1, 0, 0),
        Status::Ok as i32,
        "TAPE SRC END's glyph"
    );
    // SAFETY: rect_ptr is the shell's four u16s, valid while it lives.
    let rect = unsafe { core::slice::from_raw_parts(abi::rect_ptr(), 4) }.to_vec();
    let arc = gauge_box(&Gauge::Arc {
        value: 0.0,
        bipolar: false,
    })
    .expect("an arc has a box");
    assert_eq!(
        rect,
        [arc.x, arc.y, arc.w, arc.h],
        "TAPE SRC END's box: the arc's"
    );
    // No focused cell: no gauge, so no glyph.
    assert_eq!(
        abi::show(index(EngineType::Algo), 0, glyph, -1, 0, 0),
        Status::NoRegion as i32,
        "ALGO with no cell focused"
    );
}
