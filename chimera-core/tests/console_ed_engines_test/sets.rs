// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

// ---- set ----

/// The machine knobs each pad's machine shows now: the params under the
/// `PADn_MCH <variant>` panel `since` reports.
fn knobs_shown(f: &mut Fake, texts: &[String]) -> BTreeSet<String> {
    let got = ask(f, "ed since 0\n");
    let heads: BTreeSet<String> = got
        .lines()
        .filter(|l| l.starts_with("panel ") && l.contains("_MCH "))
        .map(str::to_string)
        .collect();
    let mut shown = BTreeSet::new();
    let mut on = false;
    for l in texts.iter().flat_map(|t| t.lines()) {
        if l.starts_with("panel ") {
            on = heads.contains(l);
        } else if on && let Some(rest) = l.strip_prefix("param ") {
            shown.insert(rest.split(' ').next().unwrap().to_string());
        }
    }
    shown
}

#[test]
fn set_round_trips_on_every_engine() {
    for e in OTHERS {
        let mut f = fake(e);
        let texts = page_texts(&mut f, e);
        let knobs = knobs_shown(&mut f, &texts);
        let mut done = 0;
        for p in params(&texts) {
            if p[3] != "cont" {
                continue;
            }
            // A machine's knob takes a set only on a pad of that machine.
            if p[1].contains(".KNOB_") && !knobs.contains(&p[1]) {
                continue;
            }
            let a = EdAddr::parse(p[1].as_bytes()).unwrap();
            let spec = a.param().spec().unwrap();
            if !spec.stored || spec.patching {
                continue;
            }
            let (min, max): (f32, f32) = (p[5].parse().unwrap(), p[6].parse().unwrap());
            let at = (min + max) / 2.0;
            set(&mut f, &p[1], &format!("{at:.6}"));
            let (stored, _) = get(&mut f, &p[1]);
            let want = spec.quantized(at);
            assert!(
                (stored - want).abs() <= 1e-3 * want.abs().max(1.0),
                "{e:?} {}: {at} -> {stored} not {want}",
                p[1]
            );
            done += 1;
        }
        assert!(done > 20, "{e:?}: {done}");
    }
}

#[test]
fn a_pad_set_lands_on_its_pad_and_leaves_the_selection() {
    let mut f = fake(EngineType::Drum);
    f.ui.project_mut().select_pad(P1, pad(2));
    let level = |f: &Fake, n: u8| f.ui.project().kit(P1).pad(pad(n)).level().get();
    let (two, five) = (level(&f, 2), level(&f, 5));
    let to = if five > 60 { 20 } else { 100 };
    set(&mut f, "PAD5.LEVEL", &format!("{to}"));
    assert_ne!(level(&f, 5), five);
    assert_eq!(level(&f, 2), two);
    assert_eq!(f.ui.project().selected_pad(P1), pad(2));
    // The kit's TONAL is the kit's, on no pad.
    let (_, text) = get(&mut f, "KIT.TONAL");
    assert!(!text.is_empty());
}

#[test]
fn a_choke_set_past_eight_groups_writes_nothing() {
    let mut f = fake(EngineType::Drum);
    // INIT has 8 groups; pad 3 out of A (with pad 4) makes a 9th.
    let choke = |f: &mut Fake| get(f, "PAD3.CHOKE").1;
    let was = choke(&mut f);
    assert_ne!(was, "OFF");
    set(&mut f, "PAD3.CHOKE", "OFF");
    assert_eq!(choke(&mut f), was);
    // One that keeps the kit within 8 lands.
    set(&mut f, "PAD1.CHOKE", &was);
    assert_eq!(get(&mut f, "PAD1.CHOKE").1, was);
}

#[test]
fn a_choice_is_set_by_its_number() {
    let mut f = Fake::new();
    let opts = page_texts(&mut f, EngineType::Algo).join("");
    assert!(
        opts.contains("opt ENV1.HOLD 2 \"GATE EXT\"\n"),
        "GATE EXT moved"
    );
    set(&mut f, "ENV1.HOLD", "#2");
    assert_eq!(get(&mut f, "ENV1.HOLD").0, 2.0);
    assert_eq!(
        ask(&mut f, "ed set ENV1.HOLD #99\n"),
        "ERR ed set ENV1.HOLD has no such option\n"
    );
    assert_eq!(
        ask(&mut f, "ed set FILTER.CUTOFF #1\n"),
        "ERR ed set FILTER.CUTOFF takes a number\n"
    );
    for bad in ["#", "#-1", "#x", "#256"] {
        let got = ask(&mut f, &format!("ed set ENV1.HOLD {bad}\n"));
        assert!(got.starts_with("ERR ed takes "), "{bad}: {got}");
    }
}
