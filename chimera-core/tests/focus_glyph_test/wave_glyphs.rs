// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

fn every_wave() -> impl Iterator<Item = WaveId> {
    (0..WAVE_COUNT as u8).map(|i| WaveId::from_index(i).unwrap())
}

/// The scope's trace is the wave's own mip-0 table, sampled across one
/// period: every wave, W1 to SSAW.
#[test]
fn wave_trace_is_the_table() {
    const N: usize = 55;
    let half = 19;
    for w in every_wave() {
        let t = w.table(0);
        let trace = wave_trace::<N>(w, half);
        for (i, &y) in trace.iter().enumerate() {
            let s = t[i * WAVE_LEN / (N - 1)] as i32;
            assert_eq!(y, (s * half + (1 << 14)) >> 15, "{}", w.name());
            assert!(y.abs() <= half, "{}", w.name());
        }
        assert_eq!(trace[0], trace[N - 1], "{}: one whole period", w.name());
    }
    // SQR: two levels, high then low, but at the jumps (ends and middle).
    let sqr = wave_trace::<N>(WaveId::SQR, half);
    let inner = |i: usize| i != 0 && i != N / 2 && i != N - 1;
    let (mut hi, mut lo) = (Vec::new(), Vec::new());
    for (i, &y) in sqr.iter().enumerate().filter(|&(i, _)| inner(i)) {
        if i < N / 2 { hi.push(y) } else { lo.push(y) }
    }
    let span = |v: &[i32]| v.iter().max().unwrap() - v.iter().min().unwrap();
    assert!(hi.iter().all(|&y| y > half / 2) && lo.iter().all(|&y| y < -half / 2));
    assert!(span(&hi) <= 3 && span(&lo) <= 3, "{hi:?} {lo:?}");
    // SAW: rises all the way but for one jump down (through the middle
    // sample, which sits on it).
    let saw = wave_trace::<N>(WaveId::SAW, half);
    let falls: Vec<usize> = (1..N).filter(|&i| saw[i] < saw[i - 1]).collect();
    assert!(falls.windows(2).all(|f| f[1] == f[0] + 1), "{saw:?}");
    let (first, last) = (falls[0] - 1, falls[falls.len() - 1]);
    assert!(saw[first] - saw[last] > half, "{saw:?}");
}

/// Every wave's name fits before the scope at the focus size.
#[test]
fn every_wave_name_fits_beside_the_scope() {
    let room = theme::WAVE_X - 4 - theme::FOCUS_VALUE_X;
    for w in every_wave() {
        let width = draw::text_width(&theme::FONT_FOCUS, w.name(), 0);
        assert!(width <= room, "{}: {width} > {room}", w.name());
    }
}

/// GLYPH: WAVE. each wave's scope on the demo page: the frame, and the
/// trace where the table puts it. `SCREEN_DUMP` writes `glyph_wave_<NAME>`.
#[test]
fn glyph_wave_page_traces_each_wave() {
    let mut ui = UiState::new();
    to_demo(&mut ui, &reg::DEMO_GLYPH_WAVE);
    let addr = ParamAddr::new(BlockRef::AlgoOp(Op::A), AlgoOpParams::WAVE);
    assert_eq!(addr.spec().unwrap().glyph, FocusGlyph::Wave);
    let ctx = SlotCtx::read(ui.params(), ui.selected_op());
    assert_eq!(view(ui.page_def(), 0, &ctx).addr(), Some(addr));
    const N: usize = (theme::WAVE_W - 2 * theme::WAVE_PAD) as usize + 1;
    let cy = theme::WAVE_Y + theme::WAVE_H / 2;
    let mut seen = Vec::new();
    for w in every_wave() {
        feed(&mut ui, Input::turn(EncoderId::A, -127));
        feed(&mut ui, Input::turn(EncoderId::A, w.get() as i8));
        settle(&mut ui);
        let fb = render_ui(&ui);
        fb.dump(&format!("glyph_wave_{}", w.name()));
        assert_eq!(fb.oob, 0);
        assert_eq!(arc_top(&fb), theme::BG, "no arc");
        assert_eq!(
            fb.at(theme::WAVE_X + theme::WAVE_W / 2, theme::WAVE_Y),
            theme::FAINT
        );
        let trace = wave_trace::<N>(w, theme::WAVE_H / 2 - theme::WAVE_PAD);
        let i = N / 4;
        let x = theme::WAVE_X + theme::WAVE_PAD + i as i32;
        assert_eq!(fb.at(x, cy - trace[i]), theme::ACCENT, "{}", w.name());
        let scope: Vec<_> = (theme::WAVE_Y..theme::WAVE_Y + theme::WAVE_H)
            .flat_map(|y| (theme::WAVE_X..theme::WAVE_X + theme::WAVE_W).map(move |x| (x, y)))
            .map(|(x, y)| fb.at(x, y))
            .collect();
        assert!(!seen.contains(&scope), "{}: a scope of its own", w.name());
        seen.push(scope);
    }
}

/// WAVE's gauge reads the kind: codes 16 and 17 are a grain and a band,
/// not SSAW; a table keeps `wave_trace`.
#[test]
fn wave_gauge_follows_the_kind() {
    let addr = ParamAddr::new(BlockRef::AlgoOp(Op::A), AlgoOpParams::WAVE);
    let fmt = addr.spec().unwrap().fmt;
    let at = |code: f32| {
        gauge(FocusGlyph::Wave, code / fmt.max_int() as f32, fmt, |_| {
            Gauge::None
        })
    };
    assert_eq!(at(15.0), Gauge::Wave(OpKind::Table(WaveId::SSAW)));
    assert_eq!(at(16.0), Gauge::Wave(OpKind::Formant));
    assert_eq!(at(17.0), Gauge::Wave(OpKind::Noise));
    const N: usize = 55;
    let half = 19;
    let (g, n) = (
        kind_trace::<N>(OpKind::Formant, half),
        kind_trace::<N>(OpKind::Noise, half),
    );
    assert_eq!(
        kind_trace::<N>(OpKind::Table(WaveId::SQR), half),
        wave_trace::<N>(WaveId::SQR, half)
    );
    assert_ne!(g, wave_trace::<N>(WaveId::SSAW, half));
    assert_ne!(g, n);
    for t in [g, n] {
        assert!(t.iter().all(|y| y.abs() <= half));
        assert!(t.iter().any(|y| y.abs() >= half - 2), "fills the scope");
    }
    assert_eq!((g[0], g[N - 1]), (0, 0), "a grain starts and ends closed");
    assert!(!at(16.0).animates() && !at(17.0).animates());
}

/// A level bar's ticks: one per step for a few steps, else 8.
#[test]
fn level_bar_ticks_follow_the_steps() {
    let ticks = |fmt| match gauge(FocusGlyph::LevelBar, 0.5, fmt, |_| Gauge::None) {
        Gauge::LevelBar { ticks, .. } => ticks,
        g => panic!("{g:?}"),
    };
    assert_eq!(ticks(ValFmt::Uni), 8);
    assert_eq!(ticks(ValFmt::Names(&["16", "24", "32", "48"])), 4);
    assert_eq!(ticks(ValFmt::Int(4)), 5);
    assert_eq!(ticks(ValFmt::Int(8)), 9);
    assert_eq!(ticks(ValFmt::Int(15)), 8);
    assert!(
        !Gauge::LevelBar {
            value: 1.0,
            ticks: 8
        }
        .animates()
    );
}

#[test]
fn a_view_reads_its_spec_glyph() {
    let addr = ParamAddr::new(BlockRef::Out, OutParams::PAN);
    let v = View::Param {
        addr,
        label: "PAN",
        fmt: ValFmt::Pan,
        short: None,
    };
    assert_eq!(v.glyph(), addr.spec().unwrap().glyph);
    let legacy = View::Legacy {
        label: "X",
        fmt: ValFmt::Uni,
    };
    assert_eq!(legacy.glyph(), FocusGlyph::Arc);
}
