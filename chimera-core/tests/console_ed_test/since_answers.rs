// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// `ed get`'s `val` line for `addr`.
fn get_line(f: &mut Fake, addr: &str) -> String {
    ask(f, &format!("ed get {addr}\n"))
        .lines()
        .next()
        .unwrap()
        .to_string()
}

#[test]
fn since_zero_answers_everything() {
    let mut f = Fake::new();
    let (lines, m) = since(&mut f, 0);
    assert_ne!(m, 0);
    assert_eq!(lines[0], "part 1 ALGO");
    let panels: Vec<&String> = lines.iter().filter(|l| l.starts_with("panel ")).collect();
    assert_eq!(panels.len(), 14, "{panels:?}");
    assert!(panels.iter().any(|l| l.starts_with("panel FILTER ")));
    assert!(panels.iter().any(|l| l.starts_with("panel OP6 ")));
    // Every address `describe` lists once, in `get`'s own words, and no other.
    let mut want = 0;
    for name in addrs(&all_pages(&mut f)) {
        let line = get_line(&mut f, &name);
        assert_eq!(
            lines.iter().filter(|l| **l == line).count(),
            1,
            "{name}: {line}"
        );
        want += 1;
    }
    // ADR 0292: AMP's BASE, OUT.VCA, on its page; ADR 0294: AMP ›
    // STEREO's PAN and WIDTH.
    assert_eq!(want, 221, "the schema's addresses");
    assert_eq!(vals(&lines).len(), want);
    assert_eq!(lines.len(), 1 + 14 + want);
}

#[test]
fn a_full_answer_starts_with_an_empty_line() {
    let mut f = Fake::new();
    let got = ask(&mut f, "ed since 0\n");
    assert!(got.starts_with("\npart 1 ALGO\n"), "{got:?}");
    // A stale number is a full answer again; a current one is a diff, with none.
    let again = ask(&mut f, "ed since 7\n");
    assert!(again.starts_with("\npart 1 ALGO\n"), "{again:?}");
    let m: u32 = again.lines().last().unwrap()[3..].parse().unwrap();
    let diff = ask(&mut f, &format!("ed since {m}\n"));
    assert!(!diff.starts_with('\n'), "{diff:?}");
}

#[test]
fn since_current_with_no_change_is_just_ok() {
    let mut f = Fake::new();
    let (_, m) = since(&mut f, 0);
    let (lines, m2) = since(&mut f, m);
    assert!(lines.is_empty(), "{lines:?}");
    assert_ne!(m2, 0);
    assert_ne!(m2, m, "advances on every answer");
    assert!(since(&mut f, m2).0.is_empty());
}

#[test]
fn since_reports_knob_cc_load_and_set() {
    use chimera_core::project::{PartFrom, PartSource, ReplaceGuard};
    let mut f = Fake::new();
    let (_, mut m) = since(&mut f, 0);
    // A knob turn.
    assert!(f.ui.edit_addr(P1, cutoff(), -1, false));
    let (lines, m2) = since(&mut f, m);
    m = m2;
    assert_eq!(lines, [get_line(&mut f, "FILTER.CUTOFF")]);
    // A set: through the queue, applied as a knob turn.
    assert_eq!(ask(&mut f, "ed set FILTER.CUTOFF 1234\n"), "OK queued\n");
    apply(&mut f);
    let (lines, m2) = since(&mut f, m);
    m = m2;
    assert_eq!(lines, [get_line(&mut f, "FILTER.CUTOFF")]);
    // A CC, learned onto the cutoff (the since() after it only takes in the learn's own write).
    f.ui.project_mut()
        .edit_part(P1)
        .sound
        .map
        .learn(MapInput::cc(74).unwrap(), Mappable::new(cutoff()).unwrap())
        .unwrap();
    since(&mut f, m);
    let (_, m2) = since(&mut f, 0);
    m = m2;
    let ev = CcEvent {
        channel: f.ui.project().part(P1).mix.channel,
        cc: Cc::new(74).unwrap(),
        value: 0,
    };
    if cfg!(feature = "midi-map") {
        f.ui.hear_ccs(vec![ev].into_iter(), Ms(1000), true);
        for i in 1..=40 {
            f.ui.hear_ccs(std::iter::empty::<CcEvent>(), Ms(1000 + 4 * i), true);
        }
        let (lines, m2) = since(&mut f, m);
        m = m2;
        assert_eq!(lines, [get_line(&mut f, "FILTER.CUTOFF")], "the CC");
    }
    // A Sound load: only the values it changed.
    let before = get_line(&mut f, "FILTER.CUTOFF");
    let src = PartSource {
        part: P1,
        from: PartFrom::Init(EngineType::Algo),
    };
    let proj = f.ui.project();
    let c = match ReplaceGuard::check(proj, f.ui.template(), src) {
        Ok(c) => c,
        Err(n) => n.into_pending().anyway(proj),
    };
    f.ui.project_mut().replace_part(c).unwrap();
    let (lines, _) = since(&mut f, m);
    assert!(!lines.is_empty());
    // SETTINGS' marks may say the Part's Sound moved (ADR 0289).
    assert!(
        lines
            .iter()
            .all(|l| l.starts_with("val ") || l.starts_with("sound ") || l.starts_with("project ")),
        "{lines:?}"
    );
    let after = get_line(&mut f, "FILTER.CUTOFF");
    assert_ne!(before, after);
    assert!(lines.contains(&after), "{lines:?}");
}

#[test]
fn since_reports_load_part_and_engine() {
    use chimera_core::preset::Sound;
    let mut f = Fake::new();
    screen::init_part_engine(&mut f.ui, P2, EngineType::Va);
    let (_, m) = since(&mut f, 0);
    // Another Part is selected: its engine is told, never its values.
    feed(&mut f.ui, Input::press(ButtonId::B2));
    assert_eq!(f.ui.active_part, P2);
    let (lines, m) = since(&mut f, m);
    assert_eq!(lines[0], "part 2 VA");
    assert!(lines.iter().any(|l| l.starts_with("val VA.")), "{lines:?}");
    // Back: the editor reads the whole Sound again.
    feed(&mut f.ui, Input::press(ButtonId::B1));
    let (lines, m) = since(&mut f, m);
    assert_eq!(lines[0], "part 1 ALGO");
    assert!(vals(&lines).len() > 100, "{}", lines.len());
    // The engine of the selected Part changes under it.
    let was = chimera_core::ui::nav::PartChain::of(&f.ui.project().part(P1).sound);
    **f.ui.project_mut().edit_part(P1).sound = Sound::init(EngineType::Modal);
    f.ui.replaced_for_test(was);
    let (lines, m) = since(&mut f, m);
    assert_eq!(lines[0], "part 1 MODAL");
    assert!(
        lines.iter().any(|l| l.starts_with("panel RESONATOR ")),
        "{lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.starts_with("val MODAL.")),
        "{lines:?}"
    );
    assert!(!lines.iter().any(|l| l.starts_with("val OP_")), "{lines:?}");
    assert!(since(&mut f, m).0.is_empty());
}

#[test]
fn since_reports_variant_change() {
    let mut f = Fake::new();
    let (_, m) = since(&mut f, 0);
    assert_eq!(ask(&mut f, "ed set FILTER.KIND LADDER\n"), "OK queued\n");
    apply(&mut f);
    let (lines, m) = since(&mut f, m);
    assert_eq!(
        lines.iter().filter(|l| *l == "panel FILTER LADDER").count(),
        1,
        "{lines:?}"
    );
    assert!(lines.iter().any(|l| l.starts_with("val FILTER.KIND ")));
    // The panel comes before the values that read under it.
    let panel = lines.iter().position(|l| l.starts_with("panel")).unwrap();
    let val = lines.iter().position(|l| l.starts_with("val")).unwrap();
    assert!(panel < val, "{lines:?}");
    assert!(since(&mut f, m).0.is_empty());
}

#[test]
fn since_coalesces_a_fast_turn() {
    let mut f = Fake::new();
    let (_, m) = since(&mut f, 0);
    for _ in 0..20 {
        f.ui.edit_addr(P1, cutoff(), -1, false);
    }
    let (lines, _) = since(&mut f, m);
    assert_eq!(lines, [get_line(&mut f, "FILTER.CUTOFF")]);
}

#[test]
fn stale_number_answers_everything() {
    let mut f = Fake::new();
    let (all, m1) = since(&mut f, 0);
    f.ui.edit_addr(P1, cutoff(), -1, false);
    // The answer for `m1` never reached the editor: it asks with 0 again,
    // or with the number before: both are everything.
    let (_, m2) = since(&mut f, m1);
    f.ui.edit_addr(P1, cutoff(), -1, false);
    let (again, m3) = since(&mut f, m1);
    assert_eq!(again.len(), all.len());
    assert_ne!(m3, m2);
    // A number never issued is as stale.
    let (never, _) = since(&mut f, m3 + 5);
    assert_eq!(never.len(), all.len());
    // The editor's current number still gets a diff.
    let (_, m4) = since(&mut f, 0);
    assert!(since(&mut f, m4).0.is_empty());
}

#[test]
fn refused_set_reports_no_value() {
    let mut f = Fake::new();
    let (_, m) = since(&mut f, 0);
    // Every op a FRMT: the formant budget holds fewer, so the writer
    // refuses the last (`OK queued` all the same).
    let ops = ["OP_A", "OP_B", "OP_C", "OP_D", "OP_E", "OP_F"];
    for o in ops {
        assert_eq!(
            ask(&mut f, &format!("ed set {o}.WAVE FRMT\n")),
            "OK queued\n"
        );
        apply(&mut f);
    }
    let (lines, m) = since(&mut f, m);
    let refused: Vec<&str> = ops
        .iter()
        .copied()
        .filter(|o| !get_line(&mut f, &format!("{o}.WAVE")).contains("FRMT"))
        .collect();
    assert!(
        !refused.is_empty() && refused.len() < ops.len(),
        "{refused:?}"
    );
    // The landed formants moved the panels' context, so that answer is
    // whole (a refused op's line among them, as `get` has it).
    for o in &refused {
        let want = get_line(&mut f, &format!("{o}.WAVE"));
        assert!(lines.contains(&want), "{want}");
    }
    // Asked again, still refused: no value to report, only the refusal.
    assert_eq!(
        ask(&mut f, &format!("ed set {}.WAVE FRMT\n", refused[0])),
        "OK queued\n"
    );
    apply(&mut f);
    let (lines, _) = since(&mut f, m);
    assert_eq!(
        lines,
        [format!(
            "refused {}.WAVE \"FORMANT BUDGET FULL\"",
            refused[0]
        )]
    );
}

#[test]
fn full_answer_fits_the_answer_clock() {
    let mut f = Fake::new();
    let got = ask(&mut f, "ed since 0\n");
    assert!(got.len() < ANSWER_BYTES_MAX, "{} B", got.len());
    // A load changes everything: no more than the full answer.
    for b in algo_blocks() {
        if let Some(mut blk) = f.ui.params_mut().block_mut(b) {
            for s in b.specs() {
                blk.set(s.id, s.max);
            }
        }
    }
    let got = ask(&mut f, "ed since 0\n");
    assert!(got.len() < ANSWER_BYTES_MAX, "{} B", got.len());
}

#[test]
fn since_malformed_and_unbuilt_are_refused() {
    let mut f = Fake::new();
    for line in [
        "ed since\n",
        "ed since x\n",
        "ed since 1 2\n",
        "ed since -1\n",
    ] {
        let got = ask(&mut f, line);
        assert!(got.starts_with("ERR ed takes "), "{line}: {got}");
    }
    f.ed = None;
    assert_eq!(
        ask(&mut f, "ed since 0\n"),
        "ERR ed since is not in this build\n"
    );
}

#[test]
fn gen_is_never_zero_and_wraps_past_it() {
    use chimera_core::console::{ED_SLOTS, Gen, ed_slots_used};
    assert_eq!(Gen::new(0), None);
    assert_eq!(Gen::new(1_000_000_000), None);
    let last = Gen::new(999_999_999).unwrap();
    assert_eq!(last.next(), Gen::FIRST);
    assert_eq!(Gen::FIRST.next().get(), 2);
    // The copy holds every param of every block.
    let schema: usize = algo_blocks().iter().map(|b| b.specs().len()).sum();
    assert_eq!(ed_slots_used(Schema::Engine(EngineType::Algo)), schema);
    for e in EngineType::ALL {
        assert!(
            ed_slots_used(Schema::Engine(e)) <= ED_SLOTS,
            "{e:?}: {} of {ED_SLOTS}",
            ed_slots_used(Schema::Engine(e))
        );
    }
    // DRUM, the most, sets it: no slot held for nothing.
    assert_eq!(ed_slots_used(Schema::Engine(EngineType::Drum)), ED_SLOTS);
    // A number past nine digits is refused, not wrapped.
    let mut f = Fake::new();
    let got = ask(&mut f, "ed since 1000000000\n");
    assert!(got.starts_with("ERR ed takes "), "{got}");
}

/// Every ALGO address's `get` line: its bits and its text.
fn all_lines(f: &mut Fake) -> Vec<(String, String)> {
    let mut v = Vec::new();
    for b in algo_blocks() {
        for s in b.specs() {
            let a = EdAddr::sound(ParamAddr::new(b, s.id)).unwrap().to_string();
            v.push((a.clone(), get_line(f, &a)));
        }
    }
    v
}

fn bits_of(line: &str) -> &str {
    // `val <addr> <norm> <stored> "<text>"`: the numbers.
    line.rsplit_once(" \"").unwrap().0
}

#[test]
fn a_variant_change_resends_text_that_changed_under_unchanged_bits() {
    let mut f = Fake::new();
    let mut vacuous = true;
    // Each switch the Sound has: its panel variant changes with the param's
    // own write, every other param's bits stay.
    let switches = [
        (BlockRef::Filter, chimera_engine::params::FilterParams::KIND),
        (BlockRef::VoiceFx, chimera_core::block::ParamId(0)),
        (
            BlockRef::AlgoOp(Op::A),
            chimera_engine::dsp::algo::params::AlgoOpParams::WAVE,
        ),
    ];
    for (block, id) in switches {
        let spec = ParamAddr::new(block, id).spec().unwrap();
        let (_, m0) = since(&mut f, 0);
        let mut m = m0;
        let mut v = spec.min;
        while v <= spec.max {
            let before = all_lines(&mut f);
            if let Some(mut blk) = f.ui.params_mut().block_mut(block) {
                blk.set(id, v);
            }
            let after = all_lines(&mut f);
            let (lines, m2) = since(&mut f, m);
            m = m2;
            for ((a, x), (_, y)) in before.iter().zip(&after) {
                if x != y && bits_of(x) == bits_of(y) {
                    vacuous = false;
                    assert!(lines.contains(y), "{a}: text {x} -> {y} not resent");
                }
            }
            v += 1.0;
        }
    }
    assert!(!vacuous, "no param's text moved under unchanged bits");
}

#[test]
fn no_algo_cell_reads_the_reverb_clock() {
    // A tempo or fold change moves a text only through a reverb panel cell
    // (`cell_text::param_text`); the ALGO pages have none, so `since` keeps
    // no clock in its copy.
    use chimera_core::ui::view::is_reverb_panel;
    for b in ALGO_FORMANT_CHAIN.blocks {
        for def in std::iter::once(b.def).chain(b.sub_pages.iter().copied()) {
            for i in 0..def.params.len() {
                assert!(!is_reverb_panel(def, i), "slot {i}");
            }
        }
    }
}

#[test]
fn a_bank2_status_change_resends_the_closed_text() {
    use chimera_core::bank2::Bank2Status;
    let kind = chimera_engine::params::FilterParams::KIND;
    let spec = ParamAddr::new(BlockRef::Filter, kind).spec().unwrap();
    // A KIND that plays from bank 2 reads NEEDS UPDATE while bank 2 is closed.
    let mut found = false;
    let mut v = spec.min;
    while v <= spec.max && !found {
        // A fresh unit each: a status, once set, stays.
        let mut f = Fake::new();
        f.ui.params_mut()
            .block_mut(BlockRef::Filter)
            .unwrap()
            .set(kind, v);
        let (_, m) = since(&mut f, 0);
        let open = get_line(&mut f, "FILTER.KIND");
        f.ui.set_bank2(Bank2Status::Empty);
        let closed = get_line(&mut f, "FILTER.KIND");
        if open != closed {
            found = true;
            assert!(closed.contains("NEEDS UPDATE"), "{closed}");
            let (lines, _) = since(&mut f, m);
            assert!(lines.contains(&closed), "{closed} not resent: {lines:?}");
        }
        v += 1.0;
    }
    assert!(found, "no bank 2 FILTER.KIND");
}
