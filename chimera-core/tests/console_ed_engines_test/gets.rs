// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

// get: every cell the box shows, read as the box reads it

/// Every page of the Part's chain, every pad and route the box can select:
/// each cell's address is described and `ed get` reads the box's text.
fn check_box_cells(f: &mut Fake, e: EngineType, listed: &BTreeSet<String>) -> usize {
    let chain = PartChain::of(&f.ui.project().part(P1).sound).def();
    let drum = e == EngineType::Drum;
    let pads: Vec<Option<PadId>> = if drum {
        PadId::ALL.iter().map(|&p| Some(p)).collect()
    } else {
        vec![None]
    };
    let was = f.ui.project().selected_pad(P1);
    let mut n = 0;
    for node in 0..chain.blocks.len() {
        let mut sub = 0;
        while let Some(at) = chain.page(node, sub) {
            sub += 1;
            for &p in &pads {
                if let Some(p) = p {
                    f.ui.project_mut().select_pad(P1, p);
                }
                f.ui.go_for_test(Location::pages(P1, at));
                let routes: &[RouteId] = if f.ui.page_def().short == "ROUTE" {
                    &RouteId::ALL
                } else {
                    &RouteId::ALL[..1]
                };
                for &r in routes {
                    f.ui.select_route(r);
                    let (def, ctx) = (f.ui.page_def(), f.ui.slot_ctx_for_test());
                    for i in 0..6 {
                        let Some(a) = slot_addr(def, i, &ctx) else {
                            continue;
                        };
                        let ed = EdAddr::shown(a, p.map_or(Round::Shared, Round::Pad))
                            .unwrap()
                            .to_string();
                        assert!(listed.contains(&ed), "{e:?} {ed} on {}", def.short);
                        let want = f.ui.cell_text_for_test(i);
                        let (_, text) = get(f, &ed);
                        assert_eq!(text, want.as_str(), "{e:?} {ed} on {}", def.short);
                        n += 1;
                    }
                }
            }
        }
    }
    f.ui.project_mut().select_pad(P1, was);
    f.ui.select_route(RouteId::ALL[0]);
    n
}

/// The variant edits that move what a page shows on `e`: each axis
/// through every value, by option number; on DRUM every pad at once.
fn variant_edits(e: EngineType) -> Vec<(Vec<String>, usize)> {
    let every_pad = |suffix: &str, ident: &str| -> Vec<String> {
        (1..=12)
            .map(|n| format!("PAD{n}{suffix}.{ident}"))
            .collect()
    };
    let mut v = vec![(vec!["VOICEFX.TYPE".to_string()], FxType::LIST.len())];
    match e {
        EngineType::Drum => {
            v.push((every_pad("", "MACHINE"), Machine::ALL.len()));
            v.push((every_pad("_FLT", "KIND"), FilterKind::BUILT.len()));
        }
        EngineType::Algo
        | EngineType::Modal
        | EngineType::Tape
        | EngineType::Va
        | EngineType::Prism => {
            v.push((vec!["FILTER.KIND".to_string()], FilterKind::BUILT.len()));
        }
    }
    match e {
        EngineType::Modal => v.push((vec!["MODAL.MODE".to_string()], MODELS.len())),
        EngineType::Tape => v.push((vec!["TAPE_ENG.MODEL".to_string()], TapeMachine::ALL.len())),
        EngineType::Algo | EngineType::Va | EngineType::Drum | EngineType::Prism => {}
    }
    v
}

/// Every continuous param `describe` lists at an untidy value: a third of
/// the way, plus a little, so readouts carry their longest decimals.
fn mess(f: &mut Fake, texts: &[String]) {
    for p in params(texts) {
        if p[3] != "cont" {
            continue;
        }
        let a = EdAddr::parse(p[1].as_bytes()).unwrap();
        let spec = a.param().spec().unwrap();
        if !spec.stored || spec.patching {
            continue;
        }
        let (min, max): (f32, f32) = (p[5].parse().unwrap(), p[6].parse().unwrap());
        let at = min + (max - min) * 0.371;
        assert_eq!(
            ask(f, &format!("ed set {} {at:.6}\n", p[1])),
            "OK queued\n",
            "{}",
            p[1]
        );
        apply(f);
    }
}

#[test]
fn every_box_cell_of_every_engine_is_described_and_reads_as_the_box() {
    for e in OTHERS {
        let mut f = fake(e);
        let texts = page_texts(&mut f, e);
        let listed = listed(&texts);
        let mut n = check_box_cells(&mut f, e, &listed);
        // Untidy values too: the longest readouts.
        mess(&mut f, &texts);
        n += check_box_cells(&mut f, e, &listed);
        for (addrs, count) in variant_edits(e) {
            for i in 0..count {
                for a in &addrs {
                    set(&mut f, a, &format!("#{i}"));
                }
                n += check_box_cells(&mut f, e, &listed);
            }
            for a in &addrs {
                set(&mut f, a, "#0");
            }
        }
        assert!(n > 100, "{e:?}: {n}");
    }
}

/// The longest `val` line address `p` (a describe `param` line's fields)
/// can make now: every option, or every step of a continuous range (257
/// points across a longer one), each read back by `ed get`, whose line is
/// `since`'s own. The value is put back afterwards.
fn longest_line(f: &mut Fake, p: &[String]) -> usize {
    let addr = &p[1];
    let (min, max, step): (f32, f32, f32) = (
        p[5].parse().unwrap(),
        p[6].parse().unwrap(),
        p[7].parse().unwrap(),
    );
    let a = EdAddr::parse(addr.as_bytes()).unwrap();
    let spec = a.param().spec().unwrap();
    let was = get(f, addr).0;
    let words: Vec<String> = if p[3] == "cont" {
        let n = ((max - min) / step.max(1e-6)).round() as usize;
        let k = n.clamp(1, 256);
        (0..=k)
            .map(|i| format!("{:.6}", min + (max - min) * i as f32 / k as f32))
            .collect()
    } else {
        (0..=(max - min).round() as usize)
            .map(|i| format!("#{i}"))
            .collect()
    };
    let mut longest = 0;
    for w in &words {
        if !spec.stored || spec.patching {
            break;
        }
        let got = ask(f, &format!("ed set {addr} {w}\n"));
        if got != "OK queued\n" {
            continue;
        }
        apply(f);
        let line = ask(f, &format!("ed get {addr}\n"));
        longest = longest.max(line.lines().next().unwrap().len() + 1);
    }
    let _ = ask(f, &format!("ed set {addr} {was}\n"));
    apply(f);
    // A param no set reaches (read only, or patched): its line now.
    longest.max(
        ask(f, &format!("ed get {addr}\n"))
            .lines()
            .next()
            .unwrap()
            .len()
            + 1,
    )
}

/// The worst DRUM `since 0` answer, bounded from above under these
/// assumptions, each this test's, not proven by it:
/// - a cell's text depends only on its own value, its pad's MACHINE and
///   filter KIND, and its panel's variant;
/// - a continuous param's longest text is among 257 evenly spaced values
///   (every step where it has fewer);
/// - pad 12's lines are each pad's longest: its address tokens are the
///   longest, and its texts are any pad's;
/// - the Part's own lines hold at most a cell's 32-byte text;
/// - each value sits on its param's steps, as a knob, the editor's
///   controls and INIT put it (the points `longest_line` measures). `ed
///   get` prints a stored value in the fewest decimals that read back
///   exactly (private #1035): on a step that is the step's own few, but a value
///   between steps (an NRPN place, a typed `ed set`) prints up to nine
///   significant digits, and one under 1e-7 more still (46 decimals at
///   the very most). An answer that outgrew the bound that way is refused
///   whole (`ERR ed since too large`, ADR 0285), never cut.
///
/// Each address's line is maximised over its values, each pad over its
/// machine and kind, each panel over its variants. A diff of every value
/// may carry `refused` lines as well: the four the unit keeps, each at the
/// longest address and reason, are counted in. DRUM shows no SOURCE
/// cell, so the answer has no `source` line (asserted below; TAPE's
/// answer has one, not bounded here).
#[test]
fn the_worst_drum_answer_fits_one_answer() {
    let mut f = fake(EngineType::Drum);
    let (lines, _, _) = since(&mut f, 0);
    assert!(
        !lines.iter().any(|l| l.starts_with("source ")),
        "DRUM writes no source line"
    );
    let texts = page_texts(&mut f, EngineType::Drum);
    let all = params(&texts);
    let pad12: Vec<&Vec<String>> = {
        let mut seen = BTreeSet::new();
        all.iter()
            .filter(|p| {
                (p[1].starts_with("PAD12.") || p[1].starts_with("PAD12_"))
                    && seen.insert(p[1].clone())
            })
            .collect()
    };
    let knob = |p: &Vec<String>| p[1].starts_with("PAD12.KNOB_");
    let flt = |p: &Vec<String>| p[1].starts_with("PAD12_FLT.") && p[1] != "PAD12_FLT.KIND";
    // A pad's lines on no machine or kind: measured once.
    let mut pad = 0;
    for p in pad12.iter().filter(|p| !knob(p) && !flt(p)) {
        pad += longest_line(&mut f, p);
    }
    // Its machine's knobs on the machine that makes them longest.
    let mut knobs = 0;
    for m in 0..Machine::ALL.len() {
        set(&mut f, "PAD12.MACHINE", &format!("#{m}"));
        let sum: usize = pad12
            .iter()
            .filter(|p| knob(p))
            .map(|p| longest_line(&mut f, p))
            .sum();
        knobs = knobs.max(sum);
    }
    // Its filter's cells on the kind that makes them longest.
    let mut filter = 0;
    for k in 0..FilterKind::BUILT.len() {
        set(&mut f, "PAD12_FLT.KIND", &format!("#{k}"));
        let sum: usize = pad12
            .iter()
            .filter(|p| flt(p))
            .map(|p| longest_line(&mut f, p))
            .sum();
        filter = filter.max(sum);
    }
    let per_pad = pad + knobs + filter;
    // The Part's own lines: `val <addr> <norm> <stored> "<text>"`, the
    // norm at most 9 characters, the stored value its spec's widest (a
    // sign, its whole digits, the point and nine decimals: its own nine
    // significant digits, more than any step's), the text at most a
    // cell's 32 bytes.
    let part: usize = {
        let mut seen = BTreeSet::new();
        all.iter()
            .filter(|p| !p[1].starts_with("PAD") && seen.insert(p[1].clone()))
            .map(|p| {
                let wide =
                    |v: &str| v.trim_start_matches('-').split('.').next().unwrap().len() + 1 + 10;
                let stored = wide(&p[5]).max(wide(&p[6]));
                "val ".len() + p[1].len() + 1 + 9 + 1 + stored + 2 + 32 + 2
            })
            .sum()
    };
    // Each panel at its longest variant, as `describe` lists them.
    let mut panels: std::collections::BTreeMap<String, usize> = Default::default();
    for l in texts
        .iter()
        .flat_map(|t| t.lines())
        .filter(|l| l.starts_with("panel "))
    {
        let name = l.split(' ').nth(1).unwrap().to_string();
        let e = panels.entry(name).or_default();
        *e = (*e).max(l.len() + 1);
    }
    let shown: usize = panels
        .iter()
        .filter(|(n, _)| {
            n.ends_with("_MCH")
                || n.ends_with("_FLT")
                || ["FX", "ENV1", "ENV2", "ENV3", "LFO1", "LFO2", "LFO3"].contains(&n.as_str())
        })
        .map(|(_, len)| len)
        .sum();
    let head = "\n".len() + "part 1 DRUM\n".len() + "OK 999999999\n".len();
    // A diff that moved every value says the turns refused too: the
    // newest four, each `refused <ADDR> "<reason>"`, the address the
    // longest listed, the reason a full `Line` (the toast's, cut there),
    // and `refused more <n>`.
    let longest_addr = all.iter().map(|p| p[1].len()).max().unwrap();
    let refused = ED_REFUSED
        * ("refused ".len()
            + longest_addr
            + " \"".len()
            + chimera_core::project::LINE_LEN
            + "\"\n".len())
        + "refused more 255\n".len();
    let worst = head + shown + part + 12 * per_pad + refused;
    println!(
        "the worst DRUM answer: at most {worst} B of {ANSWER_BYTES_MAX} (a pad {per_pad} B, the Part {part} B, the panels {shown} B, the refusals {refused} B)"
    );
    assert!(worst < ANSWER_BYTES_MAX, "{worst} B");
}
