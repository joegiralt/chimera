// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The console recipes run by `just` against stubs: `put-factory-sounds`
//! with a shell stub for the console (CHIMERA_USB_CMD), `backup-bootloader`
//! with a fake dfu-util, and the flash recipes' order. Skipped without
//! `just`; never a real unit.

use crate::repo;
use crate::testdir::TestDir;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};

/// The stub console: `ls` answers $STUB_LS on stdout, or $STUB_ERR on
/// stderr with exit 1 (as the tool reports an ERR); `put` logs its words.
const STUB: &str = r#"#!/bin/sh
if [ "$1" = ls ]; then
    if [ -n "$STUB_ERR" ]; then echo "$STUB_ERR" >&2; exit 1; fi
    printf '%s\n' "$STUB_LS"
else
    echo "$*" >> "$STUB_LOG"
fi
"#;

fn has_just() -> bool {
    Command::new("just")
        .arg("--version")
        .output()
        .is_ok_and(|done| done.status.success())
}

fn executable(path: &Path, text: &str) {
    std::fs::write(path, text).expect("the script");
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).expect("chmod +x");
}

fn just(recipe: &[&str], env: &[(&str, &str)]) -> Output {
    let root = repo::root();
    let mut command = Command::new("just");
    command
        .arg("--justfile")
        .arg(root.join("Justfile"))
        .arg("--working-directory")
        .arg(&root)
        .args(recipe)
        .env_remove("CHIMERA_USB");
    for (key, value) in env {
        command.env(key, value);
    }
    command.output().expect("just runs")
}

/// A factory set (one Sound, one demo project) and the stub; the recipe
/// run with `flags`, `ls`'s answer and `err`; the puts it logged.
fn put_factory_sounds(
    test: &str,
    flags: &[&str],
    listing: &str,
    err: &str,
) -> (Output, Vec<String>) {
    let dir = TestDir::new(test);
    dir.write("set/CHIMERA/SOUNDS/S9100001.A", "x");
    dir.write("set/CHIMERA/PROJECTS/P0000001.A", "x");
    let stub = dir.path().join("stub.sh");
    executable(&stub, STUB);
    let log = dir.path().join("log");
    let set = dir.path().join("set");
    let mut recipe = vec!["put-factory-sounds", set.to_str().expect("a UTF-8 path")];
    recipe.extend(flags);
    let ran = just(
        &recipe,
        &[
            ("CHIMERA_USB_CMD", stub.to_str().expect("a UTF-8 path")),
            ("STUB_LS", listing),
            ("STUB_ERR", err),
            ("STUB_LOG", log.to_str().expect("a UTF-8 path")),
        ],
    );
    let puts = std::fs::read_to_string(&log)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect();
    (ran, puts)
}

#[test]
fn put_factory_sounds_refuses_over_user_projects() {
    if !has_just() {
        return;
    }
    let (ran, puts) = put_factory_sounds(
        "recipe-pfs-refuses",
        &[],
        "P0000001.A 1234\nS0000001.A 99",
        "",
    );
    assert!(!ran.status.success(), "refused");
    assert!(
        String::from_utf8_lossy(&ran.stderr).contains("P0000001"),
        "names the project"
    );
    assert!(puts.is_empty(), "nothing put");
}

#[test]
fn put_factory_sounds_replace_demos_overrides() {
    if !has_just() {
        return;
    }
    let (ran, puts) = put_factory_sounds(
        "recipe-pfs-replace",
        &["--replace-demos"],
        "P0000001.A 1234",
        "",
    );
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    assert_eq!(puts.len(), 2, "the Sound and the project");
    assert!(
        puts[0].ends_with("/CHIMERA/SOUNDS/S9100001.A --over"),
        "{puts:?}"
    );
}

#[test]
fn put_factory_sounds_onto_a_card_without_projects() {
    if !has_just() {
        return;
    }
    let (ran, puts) = put_factory_sounds("recipe-pfs-empty", &[], "", "ERR ls: FILE NOT FOUND");
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    assert_eq!(puts.len(), 2, "both put");
}

#[test]
fn put_factory_sounds_stops_at_another_ls_error() {
    if !has_just() {
        return;
    }
    let (ran, puts) = put_factory_sounds("recipe-pfs-no-card", &[], "", "ERR ls: NO CARD");
    assert!(!ran.status.success(), "stopped");
    assert!(
        String::from_utf8_lossy(&ran.stderr).contains("NO CARD"),
        "says why"
    );
    assert!(puts.is_empty(), "nothing put");
}

#[test]
fn backup_bootloader_refuses_to_overwrite() {
    if !has_just() {
        return;
    }
    let home = TestDir::new("recipe-backup-bootloader");
    let bin = home.path().join("bin");
    std::fs::create_dir_all(&bin).expect("bin");
    let ran_marker = home.path().join("dfu-util-ran");
    // Never the real dfu-util, whatever happens.
    executable(
        &bin.join("dfu-util"),
        &format!("#!/bin/sh\ntouch {}\nexit 99\n", ran_marker.display()),
    );
    let today = Command::new("date")
        .arg("+%F")
        .output()
        .expect("date")
        .stdout;
    let old = home.write(
        &format!(
            "chimera-backups/preenfm3-bootloader-{}.bin",
            String::from_utf8_lossy(&today).trim()
        ),
        "keep me",
    );
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let sysfs = home.path().join("sysfs");
    std::fs::create_dir_all(sysfs.join("bus/usb/devices")).expect("an empty bus");
    let ran = just(
        &["backup-bootloader"],
        &[
            ("HOME", home.path().to_str().expect("a UTF-8 path")),
            ("CHIMERA_SYSFS", sysfs.to_str().expect("a UTF-8 path")),
            ("PATH", &path),
        ],
    );
    assert!(!ran.status.success(), "refused");
    assert!(
        String::from_utf8_lossy(&ran.stderr).contains("not overwriting"),
        "says why"
    );
    assert_eq!(
        std::fs::read_to_string(old).expect("kept"),
        "keep me",
        "the old backup kept"
    );
    assert!(!ran_marker.exists(), "dfu-util never ran");
}

fn recipe_body(justfile: &str, header: &str) -> String {
    let start = justfile
        .find(&format!("\n{header}"))
        .unwrap_or_else(|| panic!("no recipe {header}"));
    let body = &justfile[start + 1..];
    body[..body.find("\n\n").unwrap_or(body.len())].to_owned()
}

#[test]
fn flash_recipes_reach_dfu_through_the_tools() {
    let justfile = std::fs::read_to_string(repo::root().join("Justfile")).expect("the Justfile");
    // `flash` and `flash-fault` go through `update` (its DFU is the players' tool's).
    let bench = recipe_body(&justfile, "flash-bench area");
    let to_dfu = bench.find("usb to-dfu").expect("to-dfu");
    assert!(
        to_dfu < bench.find("dfu-util").expect("dfu-util"),
        "to-dfu first"
    );
    for want in [
        "-s 0x8020000:leave",
        "set -euo pipefail",
        r#""$rc" -eq 74"#,
        "File downloaded successfully",
    ] {
        assert!(bench.contains(want), "flash-bench: {want}");
    }
    let fault = recipe_body(&justfile, "flash-fault:");
    assert!(
        fault.contains("chimera-usb.py update target/chimera-fault.bin target/chimera-fault.bk2"),
        "{fault}"
    );
    let backup = recipe_body(&justfile, "backup-bootloader:");
    let backup_dfu = backup.find("usb to-dfu").expect("backup: to-dfu");
    assert!(
        backup_dfu < backup.find("dfu-util -a0").expect("backup: dfu-util"),
        "backup: to-dfu first"
    );
}
