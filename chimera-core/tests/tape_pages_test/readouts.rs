// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

fn fresh() -> TapeEngine {
    let mut slot = MaybeUninit::uninit();
    TapeEngine::init_in_place(&mut slot);
    // SAFETY: `init_in_place` wrote it whole.
    unsafe { slot.assume_init() }
}

/// A param `reads` says a machine ignores, moved: the render is
/// bit-identical. Every path in play: TAPE on, a moving POSITION, a
/// note-off before the end.
#[test]
fn reads_matches_the_audio() {
    let held = held_plain(&saw_with_burst(48_000, 1.0), 48_000);
    let wave = held_transwave(512, 4, |f, h| if h <= 1 + f as u32 { 0.5 } else { 0.0 });
    let mut checked = 0;
    for w in Way::ALL {
        let m = w.machine();
        let src = if w == Way::Wave { &wave } else { &held };
        let v = SourceView::strict(src).unwrap();
        let base = P {
            start: 0.1,
            end: 0.9,
            position: 0.2,
            motion: 0.3,
            tape: 0.6,
            age: 0.3,
            size: 0.6,
            xfade: 0.2,
            drag: 0.4,
            period: 109.1,
            slice: chimera_core::dsp::tape_engine::SliceCode::OFF,
            ..P::default().with_way(w)
        };
        let render = |p: P| {
            let mut e = fresh();
            e.seed(1);
            e.note_on(60, &p, &v, common::SR);
            let mut out = Vec::new();
            let mut b = [0.0; BLOCK_SIZE];
            for n in 0..300 {
                let q = P {
                    position: if n < 150 { p.position } else { 0.7 },
                    ..p
                };
                e.render(&mut b, &q, &v, common::SR);
                out.extend_from_slice(&b);
                if n == 200 {
                    e.note_off();
                }
            }
            out
        };
        let plain = render(base);
        assert!(plain.iter().any(|&y| y != 0.0), "{m:?} is silent");
        for spec in &TAPE_ENGINE_SPECS {
            // SLICE is retired: a loaded Sound's only, ONE still plays it.
            if reads(m, spec.id) || spec.id == P::SLICE {
                continue;
            }
            let mut p = base;
            let moved = match spec.kind {
                ParamKind::Enum => (base.get(spec.id) + 2.0).min(spec.max),
                _ => spec.min + 0.83 * (spec.max - spec.min),
            };
            p.set(spec.id, moved);
            assert_ne!(p.get(spec.id), base.get(spec.id), "{m:?} {}", spec.label);
            assert!(
                render(p) == plain,
                "{m:?}: {} isn't read, yet moving it changes the render",
                spec.label
            );
            checked += 1;
        }
    }
    assert!(checked >= 18, "{checked}");
}

#[test]
fn reads_is_the_machine_table() {
    for k in &MACHINES {
        let cells: Vec<ParamId> = k.deck.iter().chain(k.cells).map(|c| c.id).collect();
        for id in [
            P::POSITION,
            P::MOTION,
            P::SIZE,
            P::XFADE,
            P::DRAG,
            P::TYPE,
            P::SLICE,
            P::MODE,
            P::TRON,
            P::DRIFT,
            P::RETRIG,
        ] {
            assert_eq!(
                reads(k.machine, id),
                cells.contains(&id),
                "{:?} {id:?}",
                k.machine
            );
        }
        for id in [P::MODEL, P::START, P::END, P::TAPE, P::AGE, P::WOW] {
            assert!(reads(k.machine, id), "{:?} {id:?}", k.machine);
        }
    }
}

#[test]
fn src_reads_states() {
    let text = |s: SourceState| {
        let (mut b, mut c) = (FmtBuf::new(), FmtBuf::new());
        s.text(&mut b);
        s.cell(&mut c);
        // The cell's short form fits its column.
        assert!(draw::text_width(&theme::FONT_VALUE, c.as_str(), 0) <= theme::CELL_COL_W - 4);
        format!("{} / {}", b.as_str(), c.as_str())
    };
    let mut ui = chimera_core::ui::UiState::new();
    let held = held_plain(&sine(24_000, 100.7, 36_000), 24_000);
    let r = SourceRef {
        crc: 0x5EED,
        frames: 36_000,
        rate: 24_000,
    };
    ui.project_mut().source_store(r, &held).unwrap();
    let pool = ui.project().pool();
    let state = |model, r| {
        let p = TapeEngineParams {
            machine: TapeMachine::of(model),
            ..TapeEngineParams::default()
        };
        SourceState::of(&p, r, pool)
    };
    assert_eq!(text(state(TapeModel::Walk, None)), "NONE / NONE");
    assert_eq!(
        text(state(TapeModel::Walk, Some(r))),
        "24K · 1.5 S · 53K / 1.5 S"
    );
    assert_eq!(
        text(state(TapeModel::Transwave, Some(r))),
        "NEEDS A WAVE TABLE / NO WAVE"
    );
    let gone = SourceRef { crc: 1, ..r };
    assert_eq!(
        text(state(TapeModel::Walk, Some(gone))),
        "SOURCE MISSING / MISSING"
    );

    // On SRC, cell A.
    let mut ui = chimera_core::ui::UiState::new();
    load_init(&mut ui, EngineType::Tape);
    assert_eq!(page_def_id(&ui), TAPE_SRC.id);
    let labels: Vec<_> = (0..6)
        .map(|i| {
            view::view(
                &TAPE_SRC,
                i,
                &SlotCtx::read(ui.params(), chimera_core::addr::Op::A),
            )
            .label()
        })
        .collect();
    assert_eq!(labels, ["SOURCE", "START", "END", "VOL", "--", "--"]);
}

#[test]
fn no_four_tapes() {
    for chain in ALL_CHAINS {
        for b in chain.blocks {
            for d in core::iter::once(b.def).chain(b.sub_pages.iter().copied()) {
                assert_ne!(d.short, "TAPE", "{}", d.name);
                assert_ne!(d.name.to_ascii_uppercase(), "TAPE", "{}", d.name);
            }
        }
    }
    for b in BlockRef::ALL {
        if b == BlockRef::TapeEngine {
            assert_eq!(block_name(b), "TAPE");
            continue;
        }
        assert_ne!(block_tag(b), "TAPE", "{b:?}");
        assert_ne!(block_name(b), "TAPE", "{b:?}");
        for s in b.specs() {
            assert!(s.label != "TAPE" && s.short != Some("TAPE"), "{b:?}");
        }
    }
    assert_eq!(block_tag(BlockRef::Tape), "REL");
    assert_eq!(block_name(BlockRef::Tape), "REEL");
    for k in &MACHINES {
        for c in k.deck.iter().chain(k.cells) {
            assert!(c.label != "TAPE" && c.short != "TAPE");
        }
    }
}
