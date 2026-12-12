// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! idents and its baseline (tools/test_idents.py's cases).

use super::scan::{bypasses, one_line_closure_param};
use super::*;
use crate::ratchet::CharColumn;
use crate::repo::RepoPath;
use crate::testdir::TestDir;

/// One `--message-format=json` record flagging `text`'s name at `column`.
fn clippy_line(path: &str, line_number: u64, column: u64, text: &str, code: &str) -> String {
    serde_json::json!({
        "reason": "compiler-message",
        "message": {"code": {"code": code}, "spans": [{
            "file_name": path, "line_start": line_number, "column_start": column, "is_primary": true,
            "text": [{"text": text, "highlight_start": column, "highlight_end": column + 1}],
        }]},
    })
    .to_string()
}

/// Whether `|name` in `line` is a one-line closure's parameter.
fn param(line: &str, name: &str) -> bool {
    let at = line
        .find(&format!("|{name}"))
        .expect("the head is in the line");
    one_line_closure_param(line, CharColumn::new(at as u64 + 2))
}

/// The 1-based column of `needle`'s first char in `line`, plus `offset`.
fn column(line: &str, needle: &str, offset: u64) -> u64 {
    line.find(needle).expect("the needle is in the line") as u64 + offset
}

fn sources(rows: &[(&str, &str)]) -> BTreeMap<RepoPath, String> {
    rows.iter()
        .map(|(path, text)| (RepoPath::new(*path), (*text).to_owned()))
        .collect()
}

fn list(rows: &[(&str, u64)]) -> Baseline {
    rows.iter()
        .map(|(path, count)| (RepoPath::new(*path), *count))
        .collect()
}

#[test]
fn a_one_line_closure_param_is_allowed() {
    assert!(
        param("    let total = values.iter().map(|v| v * 2).sum();", "v"),
        "map"
    );
}

#[test]
fn patterns_and_move_are_heads_too() {
    let line = "    .filter(move |&(k, _)| k > 0)";
    assert!(
        one_line_closure_param(line, CharColumn::new(column(line, "k,", 1))),
        "a pattern after move"
    );
}

#[test]
fn a_block_body_is_not() {
    assert!(!param("        .map(|v| {", "v"), "a block runs on");
}

#[test]
fn a_let_or_an_or_pattern_is_not() {
    let binding = "    let x = 3;";
    assert!(
        !one_line_closure_param(binding, CharColumn::new(column(binding, "x", 1))),
        "a let"
    );
    let arm = "        Some(a) | None => 0,";
    assert!(
        !one_line_closure_param(arm, CharColumn::new(column(arm, "a", 1))),
        "an or-pattern"
    );
}

#[test]
fn a_closure_in_a_condition_or_loop_head_is_exempt() {
    assert!(param("    if xs.iter().any(|v| *v > 0) {", "v"), "if");
    assert!(
        param("    for s in xs.iter().filter(|s| s.ok()) {", "s"),
        "for"
    );
}

#[test]
fn after_an_arrow_or_a_field_colon_is_a_head() {
    assert!(param("        Kind::A => |v| v + 1,", "v"), "arrow");
    assert!(param("    let foo = Foo { cb: |v| v * 2 };", "v"), "field");
}

#[test]
fn a_body_on_the_next_line_is_flagged() {
    assert!(!param("    let total = xs.iter().map(|v|", "v"), "map");
    let line = "        .fold(0, |acc, s|";
    assert!(
        !one_line_closure_param(line, CharColumn::new(column(line, " s|", 2))),
        "fold"
    );
}

#[test]
fn a_block_closed_on_the_line_is_exempt() {
    assert!(
        param("    xs.iter().for_each(|v| { total += v });", "v"),
        "closed block"
    );
}

#[test]
fn multi_line_bodies_are_flagged() {
    for (line, name) in [
        ("    let f = |v| -> u32 {", "v"),
        ("    errors.iter().map(|e| match e {", "e"),
        ("    words.for_each(|w| unsafe {", "w"),
        ("    let g = |v| // the gain", "v"),
        ("    let g = |v|   ", "v"),
        ("    xs.iter().map(|v| { out.push(\"}\");", "v"),
    ] {
        assert!(!param(line, name), "{line}");
    }
}

#[test]
fn the_outer_of_two_heads_runs_on() {
    let line = "    xs.iter().map(|a| ys.iter().map(|b| {";
    assert!(!param(line, "a"), "outer");
    assert!(!param(line, "b"), "inner");
}

#[test]
fn strings_chars_and_comments_do_not_count() {
    assert!(
        param("    xs.iter().for_each(|v| { out.push(\"}\"); });", "v"),
        "a string"
    );
    assert!(
        param("    xs.iter().filter(|c| **c != '{').count()", "c"),
        "a char"
    );
    assert!(
        param("    let f = |s| s == r#\"{\"#; // {", "s"),
        "a raw string"
    );
    assert!(param("    let f = |v| v + 1; // {", "v"), "a comment");
}

#[test]
fn lifetimes_are_not_chars() {
    assert!(
        param("    let f = |v: &'static str| v.len();", "v"),
        "a lifetime"
    );
}

#[test]
fn a_top_level_comma_or_semicolon_ends_the_body() {
    let line = "    foo(|v| v, |w| {";
    assert!(param(line, "v"), "comma");
    assert!(!param(line, "w"), "the next runs on");
    assert!(
        param("    let f = |v| v + 1; let g = 2 * {", "v"),
        "semicolon"
    );
}

#[test]
fn async_and_return_heads() {
    assert!(param("    spawn(async |v| v + 1);", "v"), "async");
    assert!(param("    return |v| v * 2;", "v"), "return");
    assert!(param("    spawn(async move |v| v + 1);", "v"), "async move");
}

#[test]
fn allow_and_expect_are_found_with_their_lines() {
    let found = bypasses(
        &sources(&[
            (
                "a.rs",
                "fn ok() {}\n#[allow(clippy::min_ident_chars)]\nfn f() {}\n",
            ),
            (
                "b.rs",
                "#![expect(\n    dead_code,\n    clippy::min_ident_chars,\n)]\n",
            ),
            (
                "c.rs",
                "#[cfg_attr(test, allow(clippy::min_ident_chars))]\n",
            ),
            (
                "d.rs",
                "// clippy::min_ident_chars is on in `just idents`\n#[allow(dead_code)]\n",
            ),
            (
                "e.rs",
                "#[expect(reason = \"(a) and (b), allow(x)\", clippy :: min_ident_chars)]\n",
            ),
            ("f.rs", "#![allow(clippy::restriction)]\n"),
            ("g.rs", "#[allow(warnings)]\n"),
            (
                "h.rs",
                "#[allow(clippy::many_single_char_names, reason = \"clippy::min_ident_chars\")]\n",
            ),
        ]),
        &BTreeSet::from(SILENCES),
    );
    assert_eq!(
        found,
        ["a.rs:2", "b.rs:1", "c.rs:1", "e.rs:1", "f.rs:1", "g.rs:1"],
        "each bypass at its line"
    );
}

#[test]
fn comments_and_strings_never_count() {
    let found = bypasses(
        &sources(&[
            (
                "doc.rs",
                "/// Never `#[allow(clippy::min_ident_chars)]`.\nfn f() {}\n",
            ),
            ("block.rs", "/* #[allow(warnings)] */\nfn f() {}\n"),
            (
                "text.rs",
                "const HINT: &str = \"#[expect(clippy::restriction)]\";\n",
            ),
            (
                "real.rs",
                "// a note\nconst C: char = '\"';\n#[allow(clippy::min_ident_chars)]\nfn f() {}\n",
            ),
        ]),
        &BTreeSet::from(SILENCES),
    );
    assert_eq!(found, ["real.rs:3"], "only the real attribute");
}

#[test]
fn clippy_toml_allows_x_and_y_only() {
    let config =
        std::fs::read_to_string(repo::root().join("clippy.toml")).expect("clippy.toml reads");
    let allowed: Vec<&str> = config
        .lines()
        .filter(|line| line.starts_with("allowed-idents-below-min-chars"))
        .collect();
    assert_eq!(
        allowed,
        ["allowed-idents-below-min-chars = [\"x\", \"y\"]"],
        "x and y only"
    );
    assert!(
        config
            .lines()
            .all(|line| !line.starts_with("min-ident-chars-threshold") || line.ends_with("= 1")),
        "the threshold stays at 1"
    );
}

#[test]
fn the_repo_has_none() {
    let found = bypasses(
        &repo::tracked_sources().expect("the tree reads"),
        &BTreeSet::from(SILENCES),
    );
    assert_eq!(found, Vec::<String>::new(), "no bypass in the tree");
}

#[test]
fn counts_each_place_once_and_skips_the_rest() {
    let flagged = clippy_line("chimera-core/src/a.rs", 3, 9, "    let x = 3;", LINT);
    let closure = "    let total = it.map(|v| v + 1);";
    let lines = [
        flagged.clone(),
        flagged, // a lib and its test target report it twice
        clippy_line("chimera-core/src/a.rs", 4, 5, "    let y = 4;", LINT),
        clippy_line(
            "chimera-core/src/a.rs",
            5,
            column(closure, "|v", 2),
            closure,
            LINT,
        ),
        clippy_line(
            "chimera-core/src/a.rs",
            6,
            9,
            "    let z = 3;",
            "clippy::other",
        ),
        clippy_line(
            "/usr/local/cargo/registry/x.rs",
            1,
            9,
            "    let q = 1;",
            LINT,
        ),
        "{\"reason\":\"build-finished\",\"success\":true}".to_owned(),
        "not json".to_owned(),
    ];
    let places = findings(lines.iter().map(String::as_str), "test").expect("the records parse");
    assert_eq!(
        ratchet::per_file(&places),
        list(&[("chimera-core/src/a.rs", 2)]),
        "two places in a.rs"
    );
}

#[test]
fn at_the_baseline_passes() {
    assert_eq!(
        judge(&list(&[("a.rs", 3)]), &list(&[("a.rs", 3)])),
        Vec::<String>::new(),
        "at its line"
    );
}

#[test]
fn a_gain_or_a_new_file_fails() {
    assert!(
        judge(&list(&[("a.rs", 4)]), &list(&[("a.rs", 3)]))[0].contains("3 allowed"),
        "a gain"
    );
    assert!(
        judge(&list(&[("new.rs", 1)]), &list(&[]))[0].contains("0 allowed"),
        "a new file"
    );
}

#[test]
fn a_drop_must_lower() {
    assert!(
        judge(&list(&[("a.rs", 2)]), &list(&[("a.rs", 3)]))[0].contains("lower it"),
        "a drop"
    );
    assert!(
        judge(&list(&[]), &list(&[("a.rs", 3)]))[0].contains("lower it"),
        "all gone"
    );
}

#[test]
fn lowered_follows_a_rename() {
    let moved = BTreeMap::from([(RepoPath::new("new.rs"), RepoPath::new("old.rs"))]);
    let found = ratchet::lowered(&list(&[("new.rs", 2)]), &list(&[("old.rs", 3)]), &moved);
    assert_eq!(found, list(&[("new.rs", 2)]), "carried and lowered");
}

#[test]
fn lowered_never_raises_or_adds() {
    let counts = list(&[("a.rs", 2), ("b.rs", 9), ("new.rs", 1)]);
    let found = ratchet::lowered(
        &counts,
        &list(&[("a.rs", 3), ("b.rs", 5), ("gone.rs", 4)]),
        &BTreeMap::new(),
    );
    assert_eq!(
        found,
        list(&[("a.rs", 2), ("b.rs", 5)]),
        "lowered, kept, dropped"
    );
}

#[test]
fn baseline_round_trips_and_loads() {
    let allowed = list(&[("chimera-core/src/a.rs", 3), ("chimera-hal/src/b.rs", 1)]);
    assert_eq!(
        ratchet::load(&dump(&allowed), "test"),
        Ok(allowed.clone()),
        "round trip"
    );
    let crates = BTreeMap::from([
        ("chimera-core".to_owned(), 3),
        ("chimera-hal".to_owned(), 1),
    ]);
    assert_eq!(by_crate(&allowed), crates, "by crate");
    let shipped = std::fs::read_to_string(repo::root().join(BASELINE)).expect("the baseline reads");
    assert!(
        ratchet::load(&shipped, BASELINE).is_ok(),
        "the shipped baseline loads"
    );
}

#[test]
fn main_dispatches_and_refuses_unknown_args() {
    let args = |list: &[&str]| list.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
    assert_eq!(main(&args(&[])), Ok(ExitCode::from(2)), "nothing");
    assert_eq!(
        main(&args(&["--baseline"])),
        Ok(ExitCode::from(2)),
        "--baseline without a file"
    );
    assert_eq!(
        main(&args(&["--baseline", "--static"])),
        Ok(ExitCode::from(2)),
        "--baseline before a flag"
    );
    assert_eq!(
        main(&args(&["--bogus"])),
        Ok(ExitCode::from(2)),
        "an unknown flag"
    );
    let dir = TestDir::new("idents-main");
    let baseline = dir.write("baseline.txt", "chimera-core/src/a.rs 1\n");
    let line = "    let k = 1;";
    let records = dir.write(
        "clippy.json",
        &format!(
            "{}\n",
            clippy_line("chimera-core/src/a.rs", 3, 9, line, LINT)
        ),
    );
    assert_eq!(
        main(&args(&["--baseline", &baseline, &records])),
        Ok(ExitCode::SUCCESS),
        "at its line"
    );
    let none = dir.write("none.json", "");
    assert_eq!(
        main(&args(&["--baseline", &baseline, &none])),
        Ok(ExitCode::FAILURE),
        "under its line"
    );
    assert_eq!(
        main(&args(&["--baseline", &baseline, "--static"])),
        Ok(ExitCode::SUCCESS),
        "--static"
    );
}
