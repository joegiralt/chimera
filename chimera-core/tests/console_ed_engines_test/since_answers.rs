// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

fn vals(lines: &[String]) -> usize {
    lines.iter().filter(|l| l.starts_with("val ")).count()
}

#[test]
fn since_answers_every_engine_whole_and_fits_the_clock() {
    for e in EngineType::ALL {
        let mut f = fake(e);
        let (lines, m, bytes) = since(&mut f, 0);
        assert_eq!(lines[0], format!("part 1 {}", e.disk_ident_for_test()));
        assert!(bytes < ANSWER_BYTES_MAX, "{e:?}: {bytes} B");
        assert!(vals(&lines) > 40, "{e:?}: {}", vals(&lines));
        // Every val is a described address.
        let listed = listed(&page_texts(&mut f, e));
        for l in lines.iter().filter(|l| l.starts_with("val ")) {
            let a = l.split(' ').nth(1).unwrap();
            assert!(listed.contains(a), "{e:?}: {a}");
        }
        assert_eq!(
            lines.iter().any(|l| l.starts_with("source \"")),
            e == EngineType::Tape,
            "{e:?}"
        );
        assert!(since(&mut f, m).0.is_empty(), "{e:?}");
        println!("{e:?}: a full answer is {bytes} B");
    }
}

/// The delay's SYNC is the mixer's: its flip answers MIXER whole and
/// nothing of PART, whose texts never read it (25 kB on DRUM otherwise).
/// SYNC's: without ORBIT there is none (private #367).
#[cfg(feature = "orbit")]
#[test]
fn a_delay_sync_flip_says_nothing_of_the_part() {
    let mut f = fake(EngineType::Drum);
    let (_, m, _) = since(&mut f, 0);
    set(&mut f, "DELAY.SYNC", "SYNC");
    let (part, _, bytes) = since(&mut f, m);
    println!("DRUM: a SYNC flip's answer is {bytes} B");
    assert!(part.is_empty(), "{} PART lines, {bytes} B", part.len());
}

/// PART's texts read a `SlotCtx` with the delay's SYNC held at FREE
/// (`since::PartCtx`): every engine's whole PART answer is the same under
/// FREE and SYNC, so no PART text reads SYNC (private #1059).
/// SYNC's: without ORBIT there is none (private #367).
#[cfg(feature = "orbit")]
#[test]
fn every_engine_part_reads_the_same_under_free_and_sync() {
    for e in EngineType::ALL {
        let mut f = fake(e);
        let (free, _, _) = since(&mut f, 0);
        set(&mut f, "DELAY.SYNC", "SYNC");
        let (sync, _, _) = since(&mut f, 0);
        assert!(vals(&free) > 40, "{e:?}");
        assert_eq!(free, sync, "{e:?}");
    }
}

/// PART's bytes in a whole answer: its lines, each with its newline, up
/// to the next section's.
fn part_bytes(f: &mut Fake) -> usize {
    let (all, _, _) = answers(f, 0);
    let part = all
        .iter()
        .find(|a| a.iter().any(|l| l.starts_with("part ")))
        .expect("a whole answer holds PART");
    part.iter()
        .take_while(|l| {
            !(l.starts_with("routes ")
                || l.starts_with("map ")
                || matches!(l.as_str(), "mixer" | "orbit" | "settings"))
        })
        .map(|l| l.len() + 1)
        .sum()
}

/// The DRUM kit with every value where its `val` line is longest, each
/// pad on `machine`: every choice on its longest option's line, then
/// every continuous value on the longest of its ends and two off-grid
/// places between (a long stored number). Greedy, a param at a time.
fn longest_drum(machine: usize) -> Fake {
    let mut f = fake(EngineType::Drum);
    let texts = page_texts(&mut f, EngineType::Drum);
    let all = texts.join("");
    let mut seen = BTreeSet::new();
    let ps: Vec<Vec<String>> = params(&texts)
        .into_iter()
        .filter(|p| seen.insert(p[1].clone()))
        .collect();
    for p in ps.iter().filter(|p| p[1].ends_with(".MACHINE")) {
        set(&mut f, &p[1], &format!("#{machine}"));
    }
    for cont in [false, true] {
        for p in ps.iter().filter(|p| !p[1].ends_with(".MACHINE")) {
            let (addr, kind) = (&p[1], p[3].as_str());
            if (kind == "cont") != cont {
                continue;
            }
            let candidates: Vec<String> = match cont {
                true => {
                    let (lo, hi): (f32, f32) = (p[5].parse().unwrap(), p[6].parse().unwrap());
                    let at = |k: f32| (lo + (hi - lo) * k).to_string();
                    vec![p[5].clone(), p[6].clone(), at(0.333_71), at(0.987_13)]
                }
                false => all
                    .lines()
                    .filter_map(|l| l.strip_prefix(&format!("opt {addr} ")))
                    .map(|rest| format!("#{}", rest.split(' ').next().unwrap()))
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect(),
            };
            longest(&mut f, addr, &candidates);
        }
    }
    f
}

/// What DRUM's PART must leave of the bound: the empty line and `OK <m>
/// more`, and room for a Sound the greedy search doesn't find (it found
/// 25,298 B of 32,000 when written; INIT is 21,409).
const PART_MARGIN: usize = 4_000;

/// DRUM's PART, the largest section there is, fits one answer at its
/// worst: past the bound it is `ERR ed since too large` and the editor
/// has nothing. Every machine, each pad on it, every value on its
/// longest line.
#[test]
fn drums_longest_part_fits_one_answer() {
    let mut worst = (0, 0);
    for m in 0..Machine::ALL.len() {
        let mut f = longest_drum(m);
        let n = part_bytes(&mut f);
        println!("DRUM, every pad on machine {m}: PART is {n} B");
        worst = worst.max((n, m));
        assert!(
            !ask(&mut f, "ed since 0\n").starts_with("ERR"),
            "machine {m}"
        );
    }
    let init = part_bytes(&mut fake(EngineType::Drum));
    println!(
        "DRUM INIT: PART is {init} B; the longest found {} B (machine {})",
        worst.0, worst.1
    );
    assert!(worst.0 > init, "the search found nothing longer than INIT");
    assert!(
        worst.0 + PART_MARGIN <= ANSWER_BYTES_MAX,
        "DRUM's longest PART is {} B (machine {}): {} B of the bound's {ANSWER_BYTES_MAX} left",
        worst.0,
        worst.1,
        ANSWER_BYTES_MAX.saturating_sub(worst.0)
    );
}

#[test]
fn since_reports_every_pads_panels() {
    let mut f = fake(EngineType::Drum);
    let (lines, _, _) = since(&mut f, 0);
    for p in 1..=12 {
        assert!(
            lines
                .iter()
                .any(|l| l.starts_with(&format!("panel PAD{p}_MCH "))),
            "{p}"
        );
        assert!(
            lines
                .iter()
                .any(|l| l.starts_with(&format!("panel PAD{p}_FLT "))),
            "{p}"
        );
    }
    assert!(!lines.iter().any(|l| l.starts_with("panel FILTER ")));
}

#[test]
fn a_pad_edit_is_a_diff_and_choosing_a_pad_is_nothing() {
    let mut f = fake(EngineType::Drum);
    let (_, m, _) = since(&mut f, 0);
    set(&mut f, "PAD5.LEVEL", "33");
    assert_eq!(get(&mut f, "PAD5.LEVEL").0, 33.0);
    let (lines, m, _) = since(&mut f, m);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].starts_with("val PAD5.LEVEL "), "{lines:?}");
    // The box choosing a pad or a route moves no text the editor holds.
    f.ui.project_mut().select_pad(P1, pad(9));
    f.ui.select_route(RouteId::ALL[2]);
    let (lines, m, _) = since(&mut f, m);
    assert!(lines.is_empty(), "{lines:?}");
    // A pad's machine relabels its knobs: its panel, and the values whole.
    let to = (get(&mut f, "PAD4.MACHINE").0 as usize + 1) % Machine::ALL.len();
    set(&mut f, "PAD4.MACHINE", &format!("#{to}"));
    let (lines, _, _) = since(&mut f, m);
    let want = format!(
        "panel PAD4_MCH {}",
        machine_variant(Machine::ALL[to].into()).replace(' ', "-")
    );
    assert!(lines.contains(&want), "{lines:?}");
    assert!(vals(&lines) > 300, "{}", vals(&lines));
}

#[test]
fn the_copy_holds_every_engine() {
    for e in EngineType::ALL {
        assert!(ed_slots_used(Schema::Engine(e)) <= ED_SLOTS, "{e:?}");
        assert!(ed_panels_used(e) <= ED_PANELS, "{e:?}");
    }
    // DRUM, the most, sets both: nothing held for nothing.
    assert_eq!(ed_slots_used(Schema::Engine(EngineType::Drum)), ED_SLOTS);
    assert_eq!(ed_panels_used(EngineType::Drum), ED_PANELS);
}

#[test]
fn reads_follow_the_named_pad_not_the_selection() {
    let mut f = fake(EngineType::Drum);
    let blk = |f: &Fake, n: u8| f.ui.project().kit(P1).pad(pad(n)).level().get() as f32;
    for n in [1u8, 6, 12] {
        f.ui.project_mut().select_pad(P1, pad(13 - n));
        let (stored, _) = get(&mut f, &format!("PAD{n}.LEVEL"));
        assert_eq!(stored, blk(&f, n), "pad {n}");
    }
    // On a Part that isn't DRUM, a pad is no address.
    let mut a = fake(EngineType::Va);
    assert_eq!(
        ask(&mut a, "ed get PAD1.LEVEL\n"),
        "ERR ed get has no PAD1.LEVEL here\n"
    );
    let _ = BlockRead::block(a.ui.params(), BlockRef::Va).is_some();
}
