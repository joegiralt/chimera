// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn get_text_matches_the_box_for_every_algo_param() {
    let mut f = Fake::new();
    let mut seen = BTreeSet::new();
    for n in [0.0_f32, 0.37, 1.0] {
        for b in algo_blocks() {
            let mut view = f.ui.params_mut().block_mut(b).unwrap();
            for spec in view.specs() {
                view.set(spec.id, spec.denormalize(n));
            }
        }
        for node in 0..ALGO_CHAIN.blocks.len() {
            let mut sub = 0;
            while let Some(at) = ALGO_CHAIN.page(node, sub) {
                sub += 1;
                f.ui.go_for_test(Location::pages(PartId::ALL[0], at));
                let (def, ctx) = (f.ui.page_def(), f.ui.slot_ctx_for_test());
                for i in 0..6 {
                    let Some(a) = slot_addr(def, i, &ctx) else {
                        continue;
                    };
                    let want = f.ui.cell_text_for_test(i);
                    let got = ask(&mut f, &format!("ed get {}\n", EdAddr::sound(a).unwrap()));
                    let (norm, stored, text) = parse_val(&got);
                    assert_eq!(text, want.as_str(), "{a:?} at {n} on {}", def.short);
                    let p = f.ui.params();
                    let blk = chimera_engine::addr::BlockRead::block(p, a.block).unwrap();
                    assert!((stored - blk.get(a.param)).abs() < 1e-5, "{a:?}");
                    assert!((norm - blk.normalized(a.param)).abs() < 1e-5, "{a:?}");
                    seen.insert(EdAddr::sound(a).unwrap().to_string());
                }
            }
        }
    }
    assert!(seen.len() > 60, "{}", seen.len());
}

/// The spec's format at the stored value, as the box reads it: LogHz and
/// Vowel take the stored value, every other format the 0..1 one.
fn spec_text(f: &Fake, a: ParamAddr) -> String {
    let blk = chimera_engine::addr::BlockRead::block(f.ui.params(), a.block).unwrap();
    let spec = a.spec().unwrap();
    let v = match spec.fmt {
        ValFmt::LogHz { .. } | ValFmt::Vowel => blk.get(a.param),
        _ => blk.normalized(a.param),
    };
    let mut b = FmtBuf::new();
    fmt_val(&mut b, v, spec.fmt);
    b.as_str().to_string()
}

fn shown_now(f: &mut Fake) -> Vec<ParamAddr> {
    let mut shown = Vec::new();
    for node in 0..ALGO_FORMANT_CHAIN.blocks.len() {
        let mut sub = 0;
        while let Some(at) = ALGO_FORMANT_CHAIN.page(node, sub) {
            sub += 1;
            f.ui.go_for_test(Location::pages(PartId::ALL[0], at));
            let (def, ctx) = (f.ui.page_def(), f.ui.slot_ctx_for_test());
            for i in 0..6 {
                shown.extend(slot_addr(def, i, &ctx));
            }
        }
    }
    shown
}

#[test]
fn get_reads_a_param_no_cell_shows_by_its_stored_value() {
    let mut f = Fake::new();
    for n in [0.0_f32, 0.33, 1.0] {
        for b in algo_blocks() {
            let mut view = f.ui.params_mut().block_mut(b).unwrap();
            for spec in view.specs() {
                view.set(spec.id, spec.denormalize(n));
            }
        }
        let shown = shown_now(&mut f);
        let mut hidden = 0;
        for b in algo_blocks() {
            for spec in b.specs() {
                let a = ParamAddr::new(b, spec.id);
                if shown.contains(&a) {
                    continue;
                }
                hidden += 1;
                let (_, _, text) = parse_val(&ask(
                    &mut f,
                    &format!("ed get {}\n", EdAddr::sound(a).unwrap()),
                ));
                assert_eq!(text, spec_text(&f, a), "{a:?} at {n}");
            }
        }
        assert!(hidden > 3, "{hidden}");
    }
}

#[test]
fn get_bw_and_vowel_read_right_in_every_ui_state() {
    use chimera_engine::dsp::algo::params::{AlgoOpParams, AlgoParams};
    let bw = ParamAddr::new(BlockRef::AlgoOp(Op::B), AlgoOpParams::BW);
    let vowel = ParamAddr::new(BlockRef::Algo, AlgoParams::VOWEL);
    let mut f = Fake::new();
    // Op B a table (BW hidden), then a formant (BW on its page), then the
    // sound edited with another op selected.
    for wave in [None, Some(16.0_f32)] {
        if let Some(w) = wave {
            let mut v =
                f.ui.params_mut()
                    .block_mut(BlockRef::AlgoOp(Op::B))
                    .unwrap();
            v.set(AlgoOpParams::WAVE, w);
            assert_eq!(
                f.ui.slot_ctx_for_test().op_kinds[1],
                chimera_engine::dsp::algo::kinds::OpKind::Formant
            );
        }
        for sel in [Op::A, Op::B, Op::F] {
            f.ui.select_op_for_test(sel);
            for a in [bw, vowel] {
                let (_, _, text) = parse_val(&ask(
                    &mut f,
                    &format!("ed get {}\n", EdAddr::sound(a).unwrap()),
                ));
                assert_eq!(text, spec_text(&f, a), "{a:?} wave {wave:?} sel {sel:?}");
            }
        }
    }
}

/// private #1039: a stored value that is no number reads `nan`, `inf` or `-inf`
/// in `val`'s stored word, never a number in its place; `since` the same.
#[test]
fn get_says_a_stored_value_that_is_no_number() {
    let mut f = Fake::new();
    let a = cutoff();
    let ed = EdAddr::sound(a).unwrap();
    for (v, word) in [
        (f32::NAN, "nan"),
        (f32::INFINITY, "inf"),
        (f32::NEG_INFINITY, "-inf"),
    ] {
        // No knob, CC or `set` stores one (`set` rests it at the least):
        // only a write past them.
        f.ui.project_mut().edit_part(P1).sound.params.filter.cutoff = v;
        let got = ask(&mut f, &format!("ed get {ed}\n"));
        let words: Vec<_> = got.lines().next().unwrap().split(' ').collect();
        assert_eq!(
            (words[0], words[1], words[3]),
            ("val", ed.to_string().as_str(), word),
            "{got}"
        );
        assert_eq!(got.lines().nth(1), Some("OK"), "{got}");
        let (lines, _) = since(&mut f, 0);
        assert!(
            lines
                .iter()
                .any(|l| l.starts_with(&format!("val {ed} ")) && l.split(' ').nth(3) == Some(word)),
            "since: {word}"
        );
    }
}

#[test]
fn get_unknown_addr_is_refused() {
    let mut f = Fake::new();
    for line in [
        "ed get NOPE.X\n",
        "ed get OP_C.NOPE\n",
        "ed get OP_C\n",
        "ed get\n",
    ] {
        let got = ask(&mut f, line);
        assert!(got.starts_with("ERR ed takes "), "{line}: {got}");
    }
    // A real address the ALGO Sound doesn't hold is another refusal.
    assert_eq!(
        ask(&mut f, "ed get MODAL.MODE\n"),
        "ERR ed get has no MODAL.MODE here\n"
    );
}
