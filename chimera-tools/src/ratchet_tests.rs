// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The lists against their merge base (tools/test_ratchet.py's cases).

use super::*;
use crate::repo::switched_on;

fn list(rows: &[(&str, u64)]) -> Baseline {
    rows.iter()
        .map(|(path, count)| (RepoPath::new(*path), *count))
        .collect()
}

fn moves(rows: &[(&str, &str)]) -> Moves {
    rows.iter()
        .map(|(new, old)| (RepoPath::new(*new), RepoPath::new(*old)))
        .collect()
}

fn errors(head: &[(&str, u64)], moved: &[(&str, &str)], new_paths: NewPaths) -> Vec<String> {
    compare(
        &list(&[("a.rs", 10), ("b.rs", 5)]),
        &list(head),
        &moves(moved),
        new_paths,
        "list",
    )
}

fn any_says(errors: &[String], what: &str) -> bool {
    errors.iter().any(|error| error.contains(what))
}

#[test]
fn same_or_lower_passes() {
    assert_eq!(
        errors(
            &[("a.rs", 10), ("b.rs", 5)],
            &[],
            NewPaths::WithMatchingDrop
        ),
        Vec::<String>::new(),
        "same"
    );
    assert_eq!(
        errors(&[("a.rs", 7)], &[], NewPaths::WithMatchingDrop),
        Vec::<String>::new(),
        "lower"
    );
}

#[test]
fn a_rise_fails() {
    let found = errors(
        &[("a.rs", 10), ("b.rs", 6)],
        &[],
        NewPaths::WithMatchingDrop,
    );
    assert!(any_says(&found, "rose from 5 to 6"), "{found:?}");
}

#[test]
fn a_new_path_needs_a_matching_drop() {
    let split = errors(
        &[("a.rs", 6), ("b.rs", 5), ("a_split.rs", 4)],
        &[],
        NewPaths::WithMatchingDrop,
    );
    assert_eq!(split, Vec::<String>::new(), "a split carries its count");
    let found = errors(
        &[("a.rs", 10), ("b.rs", 5), ("c.rs", 1)],
        &[],
        NewPaths::WithMatchingDrop,
    );
    assert!(any_says(&found, "matching drop"), "{found:?}");
    assert!(any_says(&found, "total rose"), "{found:?}");
}

#[test]
fn a_rename_carries_its_line() {
    let same = errors(
        &[("z.rs", 10), ("b.rs", 5)],
        &[("z.rs", "a.rs")],
        NewPaths::Refused,
    );
    assert_eq!(same, Vec::<String>::new(), "renamed at its line");
    let risen = errors(
        &[("z.rs", 11), ("b.rs", 5)],
        &[("z.rs", "a.rs")],
        NewPaths::Refused,
    );
    assert!(!risen.is_empty(), "a renamed file's rise fails");
}

#[test]
fn without_new_paths_any_new_path_fails() {
    let found = errors(
        &[("a.rs", 5), ("b.rs", 5), ("c.rs", 2001)],
        &[],
        NewPaths::Refused,
    );
    assert!(any_says(&found, "new on the list"), "{found:?}");
}

#[test]
fn follow_carries_a_line() {
    let followed = follow(
        &list(&[("a.rs", 1), ("b.rs", 2)]),
        &moves(&[("z.rs", "a.rs")]),
    );
    assert_eq!(
        followed,
        list(&[("z.rs", 1), ("b.rs", 2)]),
        "z.rs takes a.rs's line"
    );
}

#[test]
fn only_one_or_true_is_on() {
    for (value, on) in [
        ("1", true),
        ("true", true),
        ("TRUE", true),
        ("0", false),
        ("no", false),
        ("", false),
        ("yes", false),
    ] {
        assert_eq!(switched_on(value), on, "{value:?}");
    }
    assert!(!switch("CHIMERA_TOOLS_NO_SUCH_SWITCH"), "unset is off");
}

#[test]
fn no_base_skips_with_a_note() {
    let found = against(
        &Base {
            commit: None,
            sought: "refs/heads/no-such-ref-here",
            runner: Runner::Local,
            root: &repo::root(),
        },
        "tools/idents-baseline.txt",
        &Baseline::new(),
        NewPaths::WithMatchingDrop,
        "list",
    );
    let found = found.expect("no base is no error");
    assert_eq!(found.errors, Vec::<String>::new(), "nothing compared");
    assert!(
        found.note.is_some_and(|note| note.contains("skipped")),
        "a note says why"
    );
}

#[test]
fn no_base_fails_under_ci() {
    let found = against(
        &Base {
            commit: None,
            sought: "refs/heads/no-such-ref-here",
            runner: Runner::Ci,
            root: &repo::root(),
        },
        "tools/idents-baseline.txt",
        &Baseline::new(),
        NewPaths::WithMatchingDrop,
        "list",
    );
    let found = found.expect("no base is no error");
    assert!(
        found
            .errors
            .first()
            .is_some_and(|error| error.contains("CI must compare")),
        "{:?}",
        found.errors
    );
}

#[test]
fn the_env_wins_then_config_then_origin_head() {
    assert_eq!(
        base_ref_from(Some("origin/feature".into()), Some("origin/0.4\n".into())),
        "origin/feature",
        "env first"
    );
    assert_eq!(
        base_ref_from(None, Some("origin/0.4\n".into())),
        "origin/0.4",
        "then config"
    );
    assert_eq!(
        base_ref_from(Some(String::new()), None),
        "origin/HEAD",
        "then the remote's default"
    );
}

#[test]
fn normpath_folds_like_python() {
    assert_eq!(normpath("a/./b//c"), "a/b/c", "dots and doubles");
    assert_eq!(normpath("a/b/../c"), "a/c", "a parent");
    assert_eq!(normpath("../a"), "../a", "a leading parent stays");
}

#[test]
fn renames_read_git_z_output() {
    let listing = "M\0a.rs\0R087\0old/b.rs\0new/b.rs\0C100\0c.rs\0d.rs\0A\0e.rs\0";
    assert_eq!(
        parse_renames(listing),
        moves(&[("new/b.rs", "old/b.rs")]),
        "the rename only"
    );
}

#[test]
fn a_bad_line_names_its_file() {
    let error = load("a.rs 1\na.rs x\n", "tools/x-baseline.txt").expect_err("bad");
    assert!(error.starts_with("tools/x-baseline.txt:2: "), "{error}");
}

/// A list committed in a real repo: `against` reads it at that commit.
#[test]
fn against_a_real_base() {
    use std::process::Command;
    let dir = crate::testdir::TestDir::new("ratchet-base");
    let root = dir.path();
    let git = |args: &[&str]| {
        let done = Command::new("git")
            .arg("-C")
            .arg(root)
            .args([
                "-c",
                "user.name=x",
                "-c",
                &format!("user.email=x{}example.org", "@"),
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .env_remove("GIT_DIR")
            .env_remove("GIT_INDEX_FILE")
            .env_remove("GIT_WORK_TREE")
            .output()
            .expect("git runs");
        assert!(
            done.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&done.stderr)
        );
        String::from_utf8_lossy(&done.stdout).trim().to_owned()
    };
    git(&["init", "-q"]);
    dir.write("x-baseline.txt", "a.rs 2\nb.rs 1\n");
    git(&["add", "-A"]);
    git(&["commit", "-qm", "base"]);
    let base = git(&["rev-parse", "HEAD"]);
    let check = |head: &[(&str, u64)]| {
        against(
            &Base {
                commit: Some(&base),
                sought: "base",
                runner: Runner::Local,
                root,
            },
            "x-baseline.txt",
            &list(head),
            NewPaths::WithMatchingDrop,
            "list",
        )
        .expect("compared")
    };
    assert_eq!(
        check(&[("a.rs", 2), ("b.rs", 1)]).errors,
        Vec::<String>::new(),
        "as at the base"
    );
    let rose = check(&[("a.rs", 3), ("b.rs", 1)]).errors;
    assert!(
        rose.iter()
            .any(|error| error.contains("a.rs rose from 2 to 3")),
        "{rose:?}"
    );
    let absent = against(
        &Base {
            commit: Some(&base),
            sought: "base",
            runner: Runner::Local,
            root,
        },
        "y-baseline.txt",
        &list(&[]),
        NewPaths::WithMatchingDrop,
        "list",
    )
    .expect("compared");
    assert!(
        absent.note.is_some_and(|note| note.contains("a new list")),
        "a new list"
    );
    dir.write("x-baseline.txt", "a.rs two\n");
    git(&["commit", "-qam", "broken"]);
    let broken = git(&["rev-parse", "HEAD"]);
    let error = against(
        &Base {
            commit: Some(&broken),
            sought: "base",
            runner: Runner::Local,
            root,
        },
        "x-baseline.txt",
        &list(&[]),
        NewPaths::WithMatchingDrop,
        "list",
    )
    .expect_err("bad at the base");
    assert!(
        error.starts_with(&format!("x-baseline.txt at merge base {broken}:1: ")),
        "{error}"
    );
}
