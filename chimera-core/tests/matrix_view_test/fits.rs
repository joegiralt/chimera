// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// `fmt_route_dest` (`TAG NAME`) never truncates. Every source with every
/// modulatable destination fits the readout: the full block name where it
/// fits (`ENV 3 → FILTER CUTOFF`), else the tag, the param name whole.
#[test]
fn every_route_readout_fits_its_line() {
    use chimera_core::addr::{BlockRef, ParamAddr};
    use chimera_core::modulation::ModSource;
    use chimera_core::ui::fmt::FmtBuf;
    use chimera_core::ui::mod_grid::{
        DestCtx, MatrixState, ModDest, block_tag, dest_name, draw_readout, fmt_readout_dest,
        fmt_route_dest,
    };
    let mut full = FmtBuf::new();
    let cutoff = ModDest {
        addr: ParamAddr::new(BlockRef::Filter, chimera_core::params::FilterParams::CUTOFF),
        label: [0; 8],
    };
    fmt_readout_dest(&mut full, "ENV 3", &cutoff, DestCtx::DEFAULT);
    assert_eq!(full.as_str(), "FILTER CUTOFF");
    let mut widest = 0;
    for b in BlockRef::ALL {
        // TAPE's columns read each machine's labels, FX's each type's.
        let tapes: Vec<DestCtx> = match b {
            BlockRef::TapeEngine => TapeMachine::ALL
                .iter()
                .map(|&tape| DestCtx {
                    tape,
                    ..DestCtx::DEFAULT
                })
                .collect(),
            BlockRef::VoiceFx => chimera_core::dsp::voice_fx::params::FxType::LIST
                .iter()
                .map(|&fx| DestCtx {
                    fx,
                    ..DestCtx::DEFAULT
                })
                .collect(),
            _ => vec![DestCtx::DEFAULT],
        };
        for (spec, &t) in b
            .specs()
            .iter()
            .flat_map(|s| tapes.iter().map(move |t| (s, t)))
        {
            let label = dest_name(
                &ModDest {
                    addr: ParamAddr::new(b, spec.id),
                    label: [0; 8],
                },
                t,
            );
            let dest = ModDest {
                addr: ParamAddr::new(b, spec.id),
                label: [0; 8],
            };
            let mut buf = FmtBuf::new();
            fmt_route_dest(&mut buf, &dest, t);
            assert_eq!(buf.as_str(), format!("{} {}", block_tag(b), label));
            if !dest.addr.modulatable() {
                continue;
            }
            for src in ModSource::ALL.iter() {
                let mut name = FmtBuf::new();
                fmt_readout_dest(&mut name, src.name(), &dest, t);
                assert!(name.as_str().ends_with(label), "{}", name.as_str());
                let mut m = MatrixState::new();
                m.set_tape(t.tape);
                m.set_fx(t.fx);
                m.rebuild_sources(&chimera_core::ui::block_registry::PART_MOD_SOURCES);
                m.dests[0] = Some(dest);
                m.num_dests = 1;
                m.set(src.index(), 0, -127);
                m.sel_row = (0..11)
                    .find(|&r| m.row_source(r).index() == src.index())
                    .unwrap();
                let mut fb = Fb::new();
                draw_readout(&mut fb, &m, -127, 0, m.hint());
                assert_eq!(fb.oob, 0);
                let right = (0..theme::SCREEN_W)
                    .rev()
                    .find(|&x| (READOUT_Y - 9..=AMOUNT_Y).any(|y| fb.at(x, y) != fb.at(0, 0)))
                    .unwrap();
                assert!(
                    right < theme::SCREEN_W - theme::MARGIN_X,
                    "{} -> {} ends at x={right}",
                    src.name(),
                    name.as_str()
                );
                widest = widest.max(right);
            }
        }
    }
    assert!(widest > 0);
}

/// Private issue #15 fix round 1: the `>` scroll-more hint moved from the name row
/// (`GRID_NAME_Y`) to the block-tag row (`GRID_TAG_Y`), since a destination
/// name can be as wide as `INHARM` (Modal's inharmonicity, the widest label
/// in the whole spec table) but every `block_tag()` is <= 3 characters for
/// every `BlockRef` -- so the hint can never be reached by a tag, unlike a
/// name. Renders the two halves separately so each bound comes from real
/// pixels, not an estimate:
/// - the widest tag alone: five destinations (the hint stays hidden --
///   `num_dests` fits exactly in `visible_cols()`), so only the tag's own
///   pixels land on screen;
/// - the hint alone: six destinations (one more than fits, so the hint
///   shows) with every destination empty, so the header loop draws no
///   column at all and only the hint's own pixels land on screen.
#[test]
fn scroll_hint_does_not_overlap_the_fifth_columns_tag() {
    use chimera_core::addr::{BlockRef, ParamAddr};
    use chimera_core::ui::mod_grid::{GRID_TAG_Y, MatrixState, ModDest, block_tag, draw_grid};

    // Widest block tag anywhere in the spec table -- the worst case for how
    // far a column-4 tag can reach towards the hint, now that both live on
    // the same (tag) row.
    let widest_tag_block = BlockRef::ALL
        .iter()
        .copied()
        .max_by_key(|&b| chimera_core::ui::draw::text_width(&theme::FONT_LABEL, block_tag(b), 0))
        .unwrap();
    let widest_tag_addr = ParamAddr::new(widest_tag_block, widest_tag_block.specs()[0].id);

    let ink_at = |fb: &Fb, x: i32| {
        (GRID_TAG_Y - 9..=GRID_TAG_Y).any(|y| fb.px[y as usize * W + x as usize] != 0)
    };

    // The fifth column is the first registry column, after the fixed four.
    let mut m_tag = MatrixState::new();
    m_tag.rebuild_sources(&["ENV"]);
    m_tag.dests[0] = Some(ModDest {
        addr: widest_tag_addr,
        label: [0; 8],
    });
    m_tag.num_dests = 1;
    let mut tag_fb = Fb::new();
    draw_grid(&mut tag_fb, &m_tag, 0, 0);
    let tag_right = (0..theme::SCREEN_W)
        .rev()
        .find(|&x| ink_at(&tag_fb, x))
        .expect("the tag must draw something");

    let mut m_hint = MatrixState::new();
    m_hint.rebuild_sources(&["ENV"]);
    m_hint.num_dests = 6; // more than visible_cols(): the hint shows
    let mut hint_fb = Fb::new();
    draw_grid(&mut hint_fb, &m_hint, 0, 0);
    // The fixed four's tags draw too: the hint is what they don't.
    let mut m_base = MatrixState::new();
    m_base.rebuild_sources(&["ENV"]);
    let mut base_fb = Fb::new();
    draw_grid(&mut base_fb, &m_base, 0, 0);
    let hint_left = (0..theme::SCREEN_W)
        .find(|&x| ink_at(&hint_fb, x) && !ink_at(&base_fb, x))
        .expect("the hint must draw something");

    assert!(
        tag_right < hint_left,
        "column 4's widest tag (right edge x={tag_right}) reaches the scroll hint (left edge x={hint_left})"
    );
}

/// Neighbouring column headers never touch (private #22): every real spec label, as
/// the header draws it (`fit_header`), keeps at least a 2px gap to any other
/// in the next column. `CUTOFF` (41px) and `INHARM` (42px) are wider than the
/// 40px column pitch, so without clipping they touched.
#[test]
fn adjacent_column_headers_never_touch() {
    use chimera_core::addr::BlockRef;
    use chimera_core::ui::mod_grid::{GRID_NAME_Y, cell_center, fit_header};

    let mut labels: Vec<&str> = BlockRef::ALL
        .iter()
        .flat_map(|&b| b.specs().iter().map(fit_header))
        .collect();
    labels.sort_unstable();
    labels.dedup();

    // Rendered (min_x, max_x) of `label` centred at `cx`, from real pixels.
    let extent = |label: &str, cx: i32| -> (i32, i32) {
        let mut fb = Fb::new();
        chimera_core::ui::draw::text_center(
            &mut fb,
            &theme::FONT_LABEL,
            label,
            cx,
            GRID_NAME_Y,
            theme::MID,
            0,
        );
        let mut span: Option<(i32, i32)> = None;
        for y in (GRID_NAME_Y - 9)..=GRID_NAME_Y {
            for x in 0..theme::SCREEN_W {
                if fb.px[y as usize * W + x as usize] != 0 {
                    span = Some(span.map_or((x, x), |(l, r)| (l.min(x), r.max(x))));
                }
            }
        }
        span.expect("every real label must draw something")
    };

    // Extents at every visible column's x, computed once per label.
    let xs: Vec<i32> = (0..5).map(|ci| cell_center(ci, 0, R).0).collect();
    let extents: Vec<Vec<(i32, i32)>> = labels
        .iter()
        .map(|&label| xs.iter().map(|&cx| extent(label, cx)).collect())
        .collect();

    for ci in 0..4 {
        for (ai, &a) in labels.iter().enumerate() {
            let (_, ra) = extents[ai][ci];
            for (bi, &b) in labels.iter().enumerate() {
                let (lb, _) = extents[bi][ci + 1];
                assert!(
                    lb - ra > 2,
                    "columns {ci}/{}: {a:?} (right={ra}) touches {b:?} (left={lb})",
                    ci + 1
                );
            }
        }
    }
}

/// The widest amount keeps a pixel clear of the cell's fill on each side.
#[test]
fn the_widest_amount_fits_its_cell() {
    for a in ["-127", "+127"] {
        let w = draw::text_width(&theme::FONT_LABEL_BOLD, a, 0);
        assert!(w <= CELL_W - 4, "{a} is {w}px in a {CELL_W}px cell");
    }
}

/// Rows read envelopes, then LFOs, VELO, NOTE (the mockup's grouping),
/// then the hand's WHEEL, PRESS and SLIDE;
/// the cursor walks them in that order; amounts stay by `ModSource` index.
#[test]
fn rows_read_envs_then_lfos_then_velo_and_note() {
    use chimera_core::modulation::ModSource;
    let mut ui = ui_for("mod_matrix");
    let m = &ui.matrix_state;
    let rows: Vec<_> = (0..m.num_sources)
        .map(|r| m.sources[m.row_source(r).index()].unwrap().name)
        .collect();
    assert_eq!(
        rows,
        [
            "ENV1", "ENV2", "ENV3", "LFO1", "LFO2", "LFO3", "VELO", "NOTE", "WHEEL", "PRESS",
            "SLIDE"
        ]
    );
    feed(&mut ui, Input::turn(EncoderId::A, -3)); // LFO1 → ENV1
    assert_eq!(ui.matrix_state.sel_source(), ModSource::Env1.index());
    feed(&mut ui, Input::turn(EncoderId::A, 1));
    assert_eq!(ui.matrix_state.sel_source(), ModSource::Env2.index());
    feed(&mut ui, Input::turn(EncoderId::E, 10));
    let sound = &ui.project().part(PartId::ALL[0]).sound;
    assert_eq!(
        sound.mod_state.fixed_amount(
            ModSource::Env2.index(),
            chimera_core::modulation::FixedCol::Freq
        ),
        10,
        "saved by source"
    );
}

/// Every row label ends at least 3 px left of the first cell.
#[test]
fn row_labels_fit_left_of_the_grid() {
    use chimera_core::ui::block_registry::PART_MOD_SOURCES;
    for s in PART_MOD_SOURCES {
        let right = theme::MARGIN_X + draw::text_width(&theme::FONT_LABEL_BOLD, s, 0);
        assert!(right + 3 <= cell_origin(0, 0, R).0, "{s} ends at {right}");
    }
}

/// Every modulatable destination's column header fits `HEADER_MAX_W`
/// without clipping (a `short` where the label is too wide) and reads apart
/// from the others in its block.
#[test]
fn every_destination_header_fits_and_is_unique_in_its_block() {
    use chimera_core::addr::{BlockRef, ParamAddr};
    use chimera_core::ui::mod_grid::{HEADER_MAX_W, fit_header};
    for block in BlockRef::ALL {
        let mut seen = Vec::new();
        for spec in block.specs() {
            if !ParamAddr::new(block, spec.id).modulatable() {
                continue;
            }
            let full = spec.short.unwrap_or(spec.label);
            let width = draw::text_width(&theme::FONT_LABEL, full, 0);
            assert!(width <= HEADER_MAX_W, "{block:?} {full} is {width}px");
            assert_eq!(fit_header(spec), full, "{block:?} {full}: not clipped");
            assert!(!seen.contains(&full), "{block:?}: two {full} columns");
            seen.push(full);
        }
    }
}
