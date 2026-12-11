// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! lint-ratchet and its baselines (tools/test_lint_ratchet.py's cases).

use super::*;
use crate::repo::RepoPath;
use crate::testdir::TestDir;

fn clippy_line(path: &str, line_number: u64, column: u64, code: &str) -> String {
    serde_json::json!({
        "reason": "compiler-message",
        "message": {"code": {"code": code}, "spans": [
            {"file_name": path, "line_start": line_number, "column_start": column, "is_primary": true},
        ]},
    })
    .to_string()
}

fn spec(name: &str) -> &'static Ratchet {
    RATCHETS
        .iter()
        .find(|spec| spec.name == name)
        .expect("a named ratchet")
}

fn count(lines: &[String], name: &str) -> BTreeSet<ratchet::Place> {
    ratchet::findings(
        lines.iter().map(String::as_str),
        "test",
        &spec(name).codes(),
        None,
    )
    .expect("the records parse")
}

fn list(rows: &[(&str, u64)]) -> Baseline {
    rows.iter()
        .map(|(path, count)| (RepoPath::new(*path), *count))
        .collect()
}

#[test]
fn a_cast_two_lints_flag_counts_once() {
    let lines = [
        clippy_line("chimera-board/src/usb.rs", 3, 9, "clippy::as_conversions"),
        clippy_line(
            "chimera-board/src/usb.rs",
            3,
            9,
            "clippy::cast_possible_truncation",
        ),
        clippy_line("chimera-board/src/usb.rs", 4, 9, "clippy::cast_lossless"),
    ];
    assert_eq!(
        ratchet::per_file(&count(&lines, "casts")),
        list(&[("chimera-board/src/usb.rs", 2)]),
        "two places"
    );
}

#[test]
fn each_ratchet_counts_its_own_lints_only() {
    let lines = [
        clippy_line("chimera-core/src/a.rs", 1, 1, "clippy::unwrap_used"),
        clippy_line("chimera-core/src/a.rs", 2, 1, "clippy::as_conversions"),
        clippy_line("chimera-core/src/a.rs", 3, 1, "clippy::min_ident_chars"),
    ];
    assert_eq!(count(&lines, "panics").len(), 1, "panics");
    assert_eq!(count(&lines, "casts").len(), 1, "casts");
}

#[test]
fn files_outside_the_workspace_never_count() {
    let lines = [
        clippy_line("/opt/cargo/registry/src/x.rs", 1, 1, "clippy::panic"),
        "not json".to_owned(),
        String::new(),
    ];
    assert!(count(&lines, "panics").is_empty(), "outside");
}

#[test]
fn a_rise_a_new_file_and_an_unlowered_fall_fail() {
    let errors = ratchet::judge(
        &list(&[("a.rs", 3), ("new.rs", 1), ("b.rs", 1)]),
        &list(&[("a.rs", 2), ("b.rs", 2)]),
        "panics",
        "hint",
    );
    assert_eq!(errors.len(), 3, "{errors:?}");
    assert!(
        errors.iter().all(|error| ["a.rs", "new.rs", "b.rs"]
            .contains(&error.split(':').next().unwrap_or_default())),
        "{errors:?}"
    );
}

#[test]
fn counts_at_their_lines_pass() {
    assert_eq!(
        ratchet::judge(
            &list(&[("a.rs", 2)]),
            &list(&[("a.rs", 2)]),
            "casts",
            "hint"
        ),
        Vec::<String>::new(),
        "at its line"
    );
}

#[test]
fn each_ratchet_says_what_to_do() {
    let hints: BTreeSet<&str> = RATCHETS.iter().map(|spec| spec.hint).collect();
    assert_eq!(hints.len(), RATCHETS.len(), "one hint each");
}

#[test]
fn a_move_only_split_carries_its_counts() {
    let base = list(&[("big.rs", 5), ("other.rs", 2)]);
    let split = list(&[("big.rs", 3), ("big/part.rs", 2), ("other.rs", 2)]);
    let errors = ratchet::compare(
        &base,
        &split,
        &ratchet::Moves::new(),
        NewPaths::WithMatchingDrop,
        "panics baseline",
    );
    assert_eq!(errors, Vec::<String>::new(), "a split passes");
}

#[test]
fn a_new_path_without_a_matching_drop_fails() {
    let errors = ratchet::compare(
        &list(&[("a.rs", 5)]),
        &list(&[("a.rs", 5), ("b.rs", 1)]),
        &ratchet::Moves::new(),
        NewPaths::WithMatchingDrop,
        "panics baseline",
    );
    assert!(
        errors
            .iter()
            .any(|error| error.contains("needs a matching drop")),
        "{errors:?}"
    );
    assert!(
        errors.iter().any(|error| error.contains("total rose")),
        "{errors:?}"
    );
}

#[test]
fn ratchet_records_are_kept_and_the_rest_shown() {
    let (mut kept, mut shown) = (Vec::new(), Vec::new());
    let ratchet_line = clippy_line("a.rs", 1, 1, "clippy::unwrap_used");
    let other = serde_json::json!({"reason": "compiler-message", "message": {"code": {"code": "clippy::needless_return"}, "rendered": "warning: return\n", "spans": []}}).to_string();
    tee(
        [
            ratchet_line.as_str(),
            other.as_str(),
            "{\"reason\":\"build-finished\"}",
        ]
        .map(|line| Ok(line.to_owned())),
        &mut kept,
        &mut shown,
    )
    .expect("tee writes");
    assert_eq!(
        String::from_utf8_lossy(&kept),
        format!("{ratchet_line}\n"),
        "kept"
    );
    assert_eq!(
        String::from_utf8_lossy(&shown),
        "warning: return\n",
        "shown"
    );
}

#[test]
fn flags_force_warn_each_side_its_lints() {
    let (firmware, host) = (flags(Side::Firmware), flags(Side::Host));
    assert!(
        firmware.contains("--force-warn clippy::unwrap_used"),
        "{firmware}"
    );
    assert!(
        !firmware.contains("clippy::missing_assert_message"),
        "{firmware}"
    );
    assert!(
        host.contains("--force-warn clippy::missing_assert_message"),
        "{host}"
    );
    assert!(
        firmware.contains("clippy::wildcard_enum_match_arm"),
        "{firmware}"
    );
    assert!(host.contains("clippy::wildcard_enum_match_arm"), "{host}");
}

#[test]
fn an_expect_of_a_ratchet_lint_or_its_group_is_a_bypass() {
    let silences: BTreeSet<&str> = spec("casts").codes().into_iter().chain(GROUPS).collect();
    let sources = [
        ("a.rs", "#[expect(clippy::cast_possible_truncation, reason = \"fits\")]\nfn f() {}\n"),
        ("b.rs", "#![allow(clippy::pedantic)]\n"),
        ("c.rs", "// #[allow(clippy::as_conversions)]\nconst S: &str = \"#[allow(clippy::as_conversions)]\";\n"),
        ("d.rs", "#[expect(clippy::too_many_lines, reason = \"a table\")]\nfn g() {}\n"),
    ]
    .iter()
    .map(|(path, text)| (RepoPath::new(*path), (*text).to_owned()))
    .collect();
    assert_eq!(
        scan::bypasses(&sources, &silences),
        ["a.rs:1", "b.rs:1"],
        "the two bypasses"
    );
}

/// `lists` over the baselines in `folder`, against firmware and host
/// records.
fn run_lists(folder: &TestDir, records: &[String], host: &[String], mode: Rewrite) -> ExitCode {
    let firmware = folder.write("fw.json", &format!("{}\n", records.join("\n")));
    let host = folder.write("host.json", &format!("{}\n", host.join("\n")));
    let args = [firmware, "--host".to_owned(), host];
    lists(folder.path(), BaseComparison::Skipped, &args, mode).expect("the run reads its files")
}

fn empty_lists(folder: &TestDir) {
    for spec in &RATCHETS {
        folder.write(&format!("{}-baseline.txt", spec.name), "");
    }
}

#[test]
fn lower_drops_a_fallen_count_and_never_raises() {
    let folder = TestDir::new("lint-lower");
    empty_lists(&folder);
    folder.write("panics-baseline.txt", "a.rs 3\nb.rs 1\n");
    let mut records = vec![clippy_line("a.rs", 1, 1, "clippy::unwrap_used")];
    assert_eq!(
        run_lists(&folder, &records, &[], Rewrite::Keep),
        ExitCode::FAILURE,
        "unlowered"
    );
    assert_eq!(
        run_lists(&folder, &records, &[], Rewrite::Lower),
        ExitCode::SUCCESS,
        "lowered"
    );
    let lowered = ratchet::load(&folder.read("panics-baseline.txt"), "panics")
        .expect("the lowered list loads");
    assert_eq!(lowered, list(&[("a.rs", 1)]), "a.rs lowered, b.rs dropped");
    records.push(clippy_line("a.rs", 2, 1, "clippy::panic"));
    assert_eq!(
        run_lists(&folder, &records, &[], Rewrite::Lower),
        ExitCode::FAILURE,
        "never raised"
    );
}

#[test]
fn asserts_count_from_the_host_runs_only() {
    let folder = TestDir::new("lint-asserts");
    empty_lists(&folder);
    let bare = clippy_line(
        "chimera-core/tests/a_test.rs",
        5,
        5,
        "clippy::missing_assert_message",
    );
    assert_eq!(
        run_lists(&folder, std::slice::from_ref(&bare), &[], Rewrite::Keep),
        ExitCode::SUCCESS,
        "firmware side"
    );
    assert_eq!(
        run_lists(&folder, &[], &[bare], Rewrite::Keep),
        ExitCode::FAILURE,
        "host side"
    );
}

#[test]
fn a_both_ratchet_counts_each_side() {
    let folder = TestDir::new("lint-both");
    empty_lists(&folder);
    folder.write("wildcards-baseline.txt", "a.rs 1\n");
    let arm = clippy_line("a.rs", 9, 9, "clippy::wildcard_enum_match_arm");
    let other = clippy_line("a.rs", 8, 9, "clippy::wildcard_enum_match_arm");
    assert_eq!(
        run_lists(&folder, std::slice::from_ref(&arm), &[], Rewrite::Keep),
        ExitCode::SUCCESS,
        "firmware"
    );
    assert_eq!(
        run_lists(&folder, &[], std::slice::from_ref(&arm), Rewrite::Keep),
        ExitCode::SUCCESS,
        "host"
    );
    assert_eq!(
        run_lists(&folder, &[arm], &[other], Rewrite::Keep),
        ExitCode::FAILURE,
        "both sides add up"
    );
}

#[test]
fn the_shipped_baselines_parse() {
    for spec in &RATCHETS {
        let path = list_path(&repo::root().join("tools"), spec.name);
        let text = read(&path).unwrap_or_else(|error| panic!("{}: {error}", spec.name));
        let loaded = ratchet::load(&text, spec.name).expect("the list loads");
        assert!(
            loaded.values().all(|count| *count > 0),
            "{} holds a zero",
            spec.name
        );
    }
}

#[test]
fn tee_names_the_bad_line_and_passes_read_errors_on() {
    let (mut kept, mut shown) = (Vec::new(), Vec::new());
    let bad = tee(
        [
            Ok("{\"reason\":\"build-finished\"}".to_owned()),
            Ok("{oops".to_owned()),
        ],
        &mut kept,
        &mut shown,
    )
    .expect_err("bad JSON");
    assert!(bad.starts_with("stdin:2: clippy JSON"), "{bad}");
    let read =
        tee([Err("stdin: gone".to_owned())], &mut kept, &mut shown).expect_err("a read error");
    assert_eq!(read, "stdin: gone", "passed on");
}

#[test]
fn main_dispatches_and_refuses_unknown_args() {
    let args = |list: &[&str]| list.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
    assert_eq!(
        main(&args(&["--flags", "both"])),
        Ok(ExitCode::SUCCESS),
        "--flags"
    );
    assert!(main(&args(&["--flags", "neither"])).is_err(), "a bad side");
    let folder = TestDir::new("lint-main");
    empty_lists(&folder);
    let baselines = folder.path().to_string_lossy().into_owned();
    assert_eq!(
        main(&args(&["--baselines", &baselines])),
        Ok(ExitCode::from(2)),
        "no records"
    );
    assert_eq!(
        main(&args(&["--baselines", &baselines, "--bogus"])),
        Ok(ExitCode::from(2)),
        "an unknown flag"
    );
    assert_eq!(
        main(&args(&["--baselines", &baselines, "--static"])),
        Ok(ExitCode::SUCCESS),
        "--static"
    );
    let records = folder.write(
        "fw.json",
        &format!("{}\n", clippy_line("a.rs", 1, 1, "clippy::unwrap_used")),
    );
    assert_eq!(
        main(&args(&["--baselines", &baselines, &records])),
        Ok(ExitCode::FAILURE),
        "an unwrap over an empty list"
    );
    let bad = folder.write("bad.json", "{oops\n");
    let error = main(&args(&["--baselines", &baselines, &bad])).expect_err("bad JSON");
    assert!(error.contains("bad.json:1: clippy JSON"), "{error}");
}
