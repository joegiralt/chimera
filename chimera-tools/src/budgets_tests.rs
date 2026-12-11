// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The bank budgets and their files (tools/test_bank1_budget.py's and
//! tools/test_bank2_budget.py's cases).

use super::*;
use crate::testdir::TestDir;

fn budgets(rows: &[(&str, u64)]) -> Budgets {
    rows.iter()
        .map(|(set, bytes)| ((*set).to_owned(), *bytes))
        .collect()
}

fn why(verdict: Bank1) -> String {
    match verdict {
        Bank1::Breaks { why, .. } => why,
        Bank1::Fits { budget } => format!("fits {budget}"),
    }
}

#[test]
fn reads_sets_and_comments() {
    let loaded = load(
        "# head\n\ndefault 900000  # ADR 0198: frozen\nbench-algo,bank2 880000 # ADR 0201: x\n",
    );
    assert_eq!(
        loaded,
        Ok(budgets(&[
            ("default", 900_000),
            ("bench-algo,bank2", 880_000)
        ])),
        "two sets"
    );
}

#[test]
fn a_line_without_an_adr_is_refused() {
    for text in ["default 900000  # raised for NOISE\n", "default 900000\n"] {
        assert!(
            load(text).is_err_and(|error| error.contains("names no ADR")),
            "{text}"
        );
    }
}

#[test]
fn malformed_and_twice() {
    assert!(load("default 9e5  # ADR 0198\n").is_err(), "malformed");
    assert!(
        load("orbit 1  # ADR 0198\norbit 2  # ADR 0198\n")
            .is_err_and(|error| error.contains("twice")),
        "twice"
    );
}

#[test]
fn within_slack_passes() {
    let lines = budgets(&[("orbit", 900_000)]);
    for size in [900_000 - GIVE_BACK, 900_000, 900_000 + SLACK] {
        assert_eq!(
            judge_bank1("orbit", size, &lines),
            Bank1::Fits { budget: 900_000 },
            "{size}"
        );
    }
}

#[test]
fn growth_past_slack_says_move_it_behind_a_door() {
    let found = why(judge_bank1(
        "orbit",
        900_000 + SLACK + 1,
        &budgets(&[("orbit", 900_000)]),
    ));
    for part in ["65 B over", "behind a bank-2 door", "ADR 0198"] {
        assert!(found.contains(part), "{found}");
    }
}

#[test]
fn freed_room_must_be_given_back() {
    let found = why(judge_bank1(
        "orbit",
        900_000 - GIVE_BACK - 1,
        &budgets(&[("orbit", 900_000)]),
    ));
    assert!(found.contains("lower its line"), "{found}");
}

#[test]
fn an_unknown_set_fails() {
    assert!(
        why(judge_bank1("bench-x", 1, &budgets(&[("orbit", 900_000)]))).contains("no budget"),
        "unknown"
    );
}

#[test]
fn main_reads_the_bin() {
    let folder = TestDir::new("bank1-main");
    let budget = folder.write("b.txt", "default 100  # ADR 0198\n");
    let bin = folder.write_bytes("a.bin", &[0; 100]);
    let args = ["default".to_owned(), bin, budget];
    assert_eq!(bank1(&args, false), Ok(ExitCode::SUCCESS), "at its line");
    folder.write_bytes("a.bin", &[0; 200]);
    assert_eq!(bank1(&args, false), Ok(ExitCode::FAILURE), "over it");
}

#[test]
fn bank1_lower_only_ever_lowers() {
    let folder = TestDir::new("bank1-lower");
    let text =
        "bench-algo,bank2 5000  # ADR 0198: a\nbench-algo,master-tape,bank2 5000  # ADR 0198: b\n";
    let budget = folder.write("b.txt", text);
    let bin = folder.write_bytes("a.bin", &[0; 6000]);
    let args = ["bench-algo,bank2".to_owned(), bin, budget];
    assert_eq!(
        bank1(&args, true),
        Ok(ExitCode::FAILURE),
        "growth is never lowered away"
    );
    assert_eq!(folder.read("b.txt"), text, "the file untouched");
    folder.write_bytes("a.bin", &[0; 3000]);
    assert_eq!(bank1(&args, true), Ok(ExitCode::SUCCESS), "lowered");
    let after = folder.read("b.txt");
    assert_eq!(
        load(&after),
        Ok(budgets(&[
            ("bench-algo,bank2", 3000),
            ("bench-algo,master-tape,bank2", 5000)
        ])),
        "one line lowered"
    );
    assert!(after.contains("# ADR 0198: a"), "its comment kept");
}

/// The text of `body`, the Justfile recipe whose header line starts
/// `name` and a space or colon, up to the next blank line.
fn recipe(just: &str, name: &str) -> String {
    let start = just
        .find(&format!("\n{name}"))
        .expect("the recipe is in the Justfile");
    just[start + 1..]
        .split("\n\n")
        .next()
        .unwrap_or_default()
        .to_owned()
}

/// The checked-in budgets cover exactly the bank-2 sets `just check`
/// builds: each bank-2 build is measured by the next `just check-bank1`,
/// under its own name, before another set is built.
#[test]
fn every_line_names_an_adr_and_check_measures_each_set() {
    let lines =
        load(&std::fs::read_to_string(repo::root().join("tools/bank1-budget.txt")).expect("reads"))
            .expect("loads");
    let just = std::fs::read_to_string(repo::root().join("Justfile")).expect("the Justfile reads");
    let bench: Vec<&str> = just
        .lines()
        .find_map(|line| line.strip_prefix("bench_sets := \""))
        .and_then(|rest| rest.strip_suffix('"'))
        .expect("bench_sets")
        .split_whitespace()
        .collect();
    let header = |name: &str| {
        let pattern = Regex::new(&format!(r"(?m)^{name}(?: [^\n]*)?:$")).expect("a pattern");
        pattern.find(&just).expect("the recipe").start()
    };
    let check = &just[header("check")..header("stack-check")];
    let features = Regex::new(r#"--features "?([^"\s]+)"?"#).expect("a pattern");
    let measure = Regex::new(r"just check-bank1 (\S+)").expect("a pattern");
    // Firmware sets with no bank 2: code moved behind a door lands in them.
    let no_bank2 = ["no-default"];
    let (mut measured, mut built, mut done) =
        (std::collections::BTreeSet::new(), String::new(), true);
    for line in check.lines() {
        if line.contains("{{fw_build}}") || line.contains("just _fw ") {
            let set = features
                .captures(line)
                .and_then(|found| found.get(1))
                .map_or_else(
                    || {
                        if line.contains("--no-default-features") {
                            "no-default".to_owned()
                        } else {
                            "default".to_owned()
                        }
                    },
                    |found| found.as_str().to_owned(),
                );
            if set == "$f" {
                assert!(line.contains("just check-bank1 \"$f\""), "{line}");
                measured.extend(bench.iter().map(|set| (*set).to_owned()));
            } else if set != built {
                assert!(done, "{built} is built but never held to its budget");
                done = no_bank2.contains(&set.as_str());
                built = set;
            }
            continue;
        }
        if let Some(found) = measure.captures(line).and_then(|found| found.get(1)) {
            assert_eq!(
                found.as_str(),
                built,
                "check-bank1 measures a set other than the one just built"
            );
            measured.insert(built.clone());
            done = true;
        }
    }
    assert!(done, "{built} is built but never held to its budget");
    assert_eq!(
        lines
            .keys()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>(),
        measured,
        "the file's sets are check's"
    );
}

#[test]
fn bank1_size_is_the_bin_without_bank2() {
    let just = std::fs::read_to_string(repo::root().join("Justfile")).expect("the Justfile reads");
    let body = recipe(&just, "check-bank1 ");
    assert!(body.contains("-R .bank2 -O binary"), "{body}");
    assert!(body.contains("bank1-budget"), "{body}");
}

/// rust-nm's lines for the three ends: S0-S3 holds 0x70000 B, S4-S5
/// 0x100, S6-S7 nothing.
const NM: &str = "08170000 T __bank2_lo_end
08100000 T __bank2_base
08180500 T __bank2_s4_end
081c0400 T __bank2_s6_end
08200000 T __bank2_end
";
const USED: u64 = 0x70000 + 0x100;

fn run(name: &str, nm: &str, budget: &str) -> (Bank2, String) {
    bank2_run(name, nm, budget).expect("the budget loads")
}

#[test]
fn the_four_lines() {
    let (verdict, out) = run("orbit", NM, &format!("orbit {USED}  # ADR 0272: test\n"));
    assert_eq!(verdict, Bank2::Fits, "{out}");
    let free = room() - USED;
    let expected = [
        "bank 2 S0-S3   free = 65536 B".to_owned(),
        "bank 2 S4-S5   free = 260832 B   (1 KB slot, 32 B marker)".to_owned(),
        "bank 2 S6-S7   free = 261088 B   (1 KB slot, 32 B marker)".to_owned(),
        format!("bank 2 total   free = {free} B, used {USED} B, budget {USED} B"),
    ];
    assert_eq!(out.lines().collect::<Vec<_>>(), expected, "{out}");
}

#[test]
fn a_missing_symbol_fails() {
    let (verdict, out) = run(
        "orbit",
        &NM.replace("__bank2_s6_end", "x"),
        &format!("orbit {USED}  # ADR 0272\n"),
    );
    assert_eq!(verdict, Bank2::Fails, "{out}");
    assert!(out.contains("__bank2_s6_end"), "{out}");
}

#[test]
fn under_8_kb_free_fails() {
    let nm = NM
        .replace("08170000 T __bank2_lo_end", "08180000 T __bank2_lo_end")
        .replace(
            "08180500 T __bank2_s4_end",
            &format!("{:08x} T __bank2_s4_end", 0x081B_FFE0 - 4096),
        )
        .replace(
            "081c0400 T __bank2_s6_end",
            &format!("{:08x} T __bank2_s6_end", 0x081F_FFE0 - 4095),
        );
    let (verdict, out) = run(
        "orbit",
        &nm,
        &format!("orbit {}  # ADR 0272\n", room() - 8191),
    );
    assert_eq!(verdict, Bank2::Fails, "{out}");
    assert!(out.contains("ADR 0251"), "{out}");
    assert!(out.contains("warning: bank 2 S0-S3 has 0 B free"), "{out}");
}

#[test]
fn a_region_under_8_kb_warns_but_passes() {
    let nm = NM.replace(
        "08170000 T __bank2_lo_end",
        &format!("{:08x} T __bank2_lo_end", 0x0818_0000 - 8191),
    );
    let (verdict, out) = run(
        "orbit",
        &nm,
        &format!("orbit {}  # ADR 0272\n", USED + 0x10000 - 8191),
    );
    assert_eq!(verdict, Bank2::Fits, "{out}");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 5, "{out}");
    assert!(
        lines[4].starts_with("warning: bank 2 S0-S3 has 8191 B free"),
        "{out}"
    );
}

#[test]
fn no_warning_at_8_kb() {
    let nm = NM.replace(
        "08170000 T __bank2_lo_end",
        &format!("{:08x} T __bank2_lo_end", 0x0818_0000 - 8192),
    );
    let (verdict, out) = run(
        "orbit",
        &nm,
        &format!("orbit {}  # ADR 0272\n", USED + 0x10000 - 8192),
    );
    assert_eq!(verdict, Bank2::Fits, "{out}");
    assert!(!out.contains("warning"), "{out}");
}

#[test]
fn over_the_line_by_65_fails() {
    assert_eq!(
        run("orbit", NM, &format!("orbit {}  # ADR 0272\n", USED - 64)).0,
        Bank2::Fits,
        "64 over"
    );
    let (verdict, out) = run("orbit", NM, &format!("orbit {}  # ADR 0272\n", USED - 65));
    assert_eq!(verdict, Bank2::Fails, "{out}");
    assert!(out.contains("65 B over"), "{out}");
}

#[test]
fn a_kb_freed_must_lower_the_line() {
    assert_eq!(
        run("orbit", NM, &format!("orbit {}  # ADR 0272\n", USED + 1024)).0,
        Bank2::Fits,
        "1 KB under"
    );
    let (verdict, out) = run("orbit", NM, &format!("orbit {}  # ADR 0272\n", USED + 1025));
    assert_eq!(verdict, Bank2::Lower { used: USED }, "{out}");
    assert!(out.contains("lower its line"), "{out}");
}

#[test]
fn an_unknown_bank2_set_fails() {
    let (verdict, out) = run("bench-x", NM, &format!("orbit {USED}  # ADR 0272\n"));
    assert_eq!(verdict, Bank2::Fails, "{out}");
    assert!(out.contains("no budget"), "{out}");
}

#[test]
fn check_measures_each_bank2_set_in_the_file() {
    let text = std::fs::read_to_string(repo::root().join("tools/bank2-budget.txt")).expect("reads");
    let sets: Vec<String> = load(&text).expect("loads").into_keys().collect();
    assert_eq!(sets, ["bank2-gate", "default", "orbit"], "the three sets");
    assert!(text.contains("ADR 0272"), "names its ADR");
}
