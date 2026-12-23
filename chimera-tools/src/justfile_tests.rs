// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Justfile never makes a .bin of both banks, and `check` runs what
//! the guards need (tools/test_justfile.py's cases).

use crate::repo;
use regex::Regex;
use std::collections::BTreeMap;

fn read(path: &str) -> String {
    std::fs::read_to_string(repo::root().join(path))
        .unwrap_or_else(|error| panic!("{path}: {error}"))
}

fn justfile() -> String {
    read("Justfile")
}

/// Each recipe's name and body, by the Justfile's layout: a header at
/// column 0, its body indented.
fn recipes() -> BTreeMap<String, Vec<String>> {
    let header = Regex::new(r"^([a-z_][\w-]*)( [^:]*)?:( |$)").expect("a pattern");
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut name: Option<String> = None;
    for line in justfile().lines() {
        if let Some(found) = header.captures(line).and_then(|found| found.get(1)) {
            out.insert(found.as_str().to_owned(), Vec::new());
            name = Some(found.as_str().to_owned());
        } else if line.starts_with([' ', '\t']) {
            if let Some(body) = name.as_ref().and_then(|name| out.get_mut(name)) {
                body.push(line.to_owned());
            }
        } else if !line.trim().is_empty() && !line.starts_with('#') {
            name = None;
        }
    }
    out
}

fn body(name: &str) -> String {
    recipes()
        .get(name)
        .unwrap_or_else(|| panic!("no recipe {name}"))
        .join("\n")
}

/// `check`'s lines with each argument-free `just <recipe>` it runs
/// expanded in place, as it runs them.
fn check_body() -> Vec<String> {
    fn expand(all: &BTreeMap<String, Vec<String>>, call: &Regex, name: &str) -> Vec<String> {
        all.get(name)
            .into_iter()
            .flatten()
            .flat_map(
                |line| match call.captures(line).and_then(|found| found.get(1)) {
                    Some(inner) if all.contains_key(inner.as_str()) => {
                        expand(all, call, inner.as_str())
                    }
                    _ => vec![line.clone()],
                },
            )
            .collect()
    }
    expand(
        &recipes(),
        &Regex::new(r"^\s*just ([a-z][\w-]*)$").expect("a pattern"),
        "check",
    )
}

#[test]
fn release_bin_runs_the_guard() {
    let body = body("release-bin");
    assert!(body.contains("just check-no-gate "), "{body}");
}

#[test]
fn the_guard_greps_both() {
    let body = body("check-no-gate");
    for want in [
        "BANK2-GATE-BUILD",
        "PULL NOW",
        "SLOT-GATE-BUILD",
        "set -euo pipefail",
    ] {
        assert!(body.contains(want), "{want}");
    }
}

#[test]
fn the_slot_marker_is_in_the_gate_build() {
    assert!(
        read("chimera-board/src/bank2/gate.rs").contains("*b\"SLOT-GATE-BUILD\""),
        "the marker"
    );
}

#[test]
fn split_guards_all_but_the_gate() {
    assert!(
        body("bank2-split").contains("!= chimera-gate ]; then just check-no-gate"),
        "the guard"
    );
}

#[test]
fn no_release_or_flash_recipe_builds_the_gate() {
    let all = recipes();
    let shipping: Vec<&String> = all
        .keys()
        .filter(|name| {
            ["release", "flash", "firmware"]
                .iter()
                .any(|start| name.starts_with(start))
        })
        .collect();
    assert!(
        shipping.iter().any(|name| *name == "release-bin"),
        "{shipping:?}"
    );
    assert!(shipping.iter().any(|name| *name == "flash"), "{shipping:?}");
    for name in shipping.into_iter().filter(|name| *name != "firmware-gate") {
        for line in &all[name] {
            assert!(
                !line.contains("bank2-gate") && !line.contains("firmware-gate"),
                "{name}: {line}"
            );
        }
    }
}

#[test]
fn the_gate_recipe_never_flashes() {
    let body = body("firmware-gate");
    assert!(
        body.contains("--features bank2-gate") && body.contains("target/chimera-gate"),
        "{body}"
    );
    for word in ["dfu-util", "chimera-usb", "just flash", "probe-rs"] {
        assert!(!body.contains(word), "{word}");
    }
}

#[test]
fn every_binary_objcopy_drops_bank2() {
    let objcopy = Regex::new(r"rust-objcopy .*-O binary").expect("a pattern");
    let just = justfile();
    let bins: Vec<&str> = just.lines().filter(|line| objcopy.is_match(line)).collect();
    assert!(!bins.is_empty(), "no objcopy");
    for line in bins {
        assert!(
            line.contains("-R .bank2") || line.contains("-j .bank2"),
            "{line}"
        );
    }
}

#[test]
fn bank2_x_asserts() {
    let src = read("chimera-stm32/build.rs");
    for want in [
        "0x08180000",
        "0x081C0000",
        "0x081BFFE0",
        "0x081FFFE0",
        "INSERT BEFORE .text",
    ] {
        assert!(src.contains(want), "{want}");
    }
    // lld reads a fill as a 32-bit big-endian value: `=0xFF` is 00 00 00 FF.
    assert!(src.contains("} > BANK2 =0xFFFFFFFF\n"), "the fill");
    assert!(
        read("chimera-stm32/memory.x").contains("LENGTH = 1M"),
        "the length"
    );
}

#[test]
fn bank2_split_runs_check_slots() {
    let body = body("bank2-split");
    let slots = body
        .find("just check-slots {{elf}} {{out}}.bk2")
        .expect("check-slots runs");
    assert!(
        body.find("bank2-seal {{elf}}")
            .is_some_and(|seal| seal < slots),
        "sealed first"
    );
}

#[test]
fn check_runs_check_bank2_for_each_budgeted_set() {
    let body = check_body();
    for set in ["default", "orbit", "bank2-gate"] {
        let at = |recipe: &str| {
            body.iter()
                .enumerate()
                .filter(|(_, line)| line.trim() == format!("just {recipe} {set}"))
                .map(|(idx, _)| idx)
                .collect::<Vec<_>>()
        };
        let (bank1, bank2) = (at("check-bank1"), at("check-bank2"));
        assert_eq!(bank1.len(), 1, "{set}");
        assert_eq!(bank2, [bank1[0] + 1], "{set}");
    }
}

#[test]
fn check_door_placed_bound() {
    let body = body("check-door-placed");
    assert!(
        body.contains("hex(\"08200000\")") && !body.contains("hex(\"08180000\")"),
        "{body}"
    );
}

#[test]
fn the_stack_check_reads_the_door_table() {
    let body = body("stack-check");
    let dump: Vec<&str> = body.lines().filter(|line| line.contains(" -s ")).collect();
    assert!(!dump.is_empty(), "no data dump");
    for line in dump {
        assert!(
            line.contains("-j .bank2"),
            "door targets would go uncharged: {line}"
        );
    }
}

#[test]
fn every_bench_area_is_built() {
    let just = justfile();
    let sets = Regex::new(r#"(?m)^bench_sets := "([^"]*)""#)
        .expect("a pattern")
        .captures(&just)
        .and_then(|found| found.get(1))
        .expect("bench_sets")
        .as_str()
        .to_owned();
    for area in [
        "bench-algo",
        "bench-routing",
        "bench-memory",
        "bench-stress",
        "bench-orbit",
        "bench-tape",
        "bench-prism",
    ] {
        assert!(
            sets.split_whitespace()
                .any(|set| set.split(',').any(|part| part == area)),
            "{area}"
        );
    }
}

/// ADR 0194: every firmware build links bank 2.
#[test]
fn bank_2_is_never_a_firmware_feature() {
    let toml = read("chimera-stm32/Cargo.toml");
    assert!(
        !Regex::new(r"(?m)^bank2 = ")
            .expect("a pattern")
            .is_match(&toml),
        "a bank2 feature"
    );
    for dep in ["chimera-board", "chimera-core", "chimera-engine"] {
        let linked =
            Regex::new(&format!(r#"(?m)^{dep} = \{{.*features = \["bank2"\]"#)).expect("a pattern");
        assert!(linked.is_match(&toml), "{dep}");
    }
    assert!(
        !read("chimera-stm32/build.rs").contains("CARGO_FEATURE_BANK2"),
        "build.rs"
    );
    let empty = Regex::new(r"else\n\s+echo .*no bank 2.*exit 1").expect("a pattern");
    assert!(
        empty.is_match(&body("bank2-split")),
        "an empty .bank2 must fail the split"
    );
}

#[test]
fn check_runs_the_proxies_with_their_door() {
    let body = check_body().join("\n");
    assert!(body.contains("--features bank2,test-support --test tape_proxy_test --test reverb_proxy_test --test va_proxy_test"), "the proxies");
}

#[test]
fn split_checks_the_va_door_is_in_bank_2() {
    assert!(
        body("bank2-split").contains("just check-door-placed {{elf}}"),
        "the door"
    );
}

/// private #983: the chart for scripts, from the generator, summed and uploaded.
#[test]
fn release_ships_nrpn_json_fresh_and_current() {
    let body = body("release");
    for want in [
        r#"{{utils}} nrpn-json > "$out/NRPN.json""#,
        r#"cmp -s "$out/NRPN.json" docs/guide/NRPN.json"#,
        "sha256sum CHIMERA.BIN CHIMERA.BK2 NRPN.json chimera-usb.py factory-v1.zip",
        // The version it names is the release's, and so is the workspace's.
        r#"{{tools}} release-version "$V" "$out/NRPN.json""#,
    ] {
        assert!(body.contains(want), "{want}");
    }
    let assets = body
        .split_once("assets=(")
        .and_then(|(_, rest)| rest.split_once(')'))
        .map_or("", |(assets, _)| assets);
    assert!(assets.contains(r#""$out/NRPN.json""#), "{assets}");
    assert!(
        self::body("nrpn-guide").contains("nrpn-json > docs/guide/NRPN.json"),
        "the guide"
    );
}

/// An update is one thing: `flash` installs through `chimera-usb.py
/// update`; a release ships one firmware, the ORBIT build's .bin and its
/// sealed .bk2, dropped on the card.
#[test]
fn flash_goes_through_update() {
    let body = body("flash");
    assert!(
        body.contains("chimera-usb.py update target/chimera.bin target/chimera.bk2"),
        "{body}"
    );
    assert!(
        !body.contains("dfu-util") && !body.contains("chimera-usb.py bank2"),
        "{body}"
    );
}

#[test]
fn release_ships_the_orbit_bin_and_its_bk2() {
    let body = body("release");
    for want in [
        "CHIMERA.BIN CHIMERA.BK2 NRPN.json SHA256SUMS chimera-usb.py factory-v1.zip ",
        r#"cp target/release-bin/chimera-orbit.bin "$out/CHIMERA.BIN""#,
        r#"cp target/release-bin/chimera-orbit.bk2 "$out/CHIMERA.BK2""#,
        r#"bank2-seal --check "$out/CHIMERA.BIN" "$out/CHIMERA.BK2""#,
        "check-bin-paths",
        // No .bk2 named .bin: a .bin never starts with the .bk2 magic.
        "CHIMERA2",
    ] {
        assert!(body.contains(want), "{want}");
    }
    assert!(
        read("docs/alpha/RELEASE-NOTES.md.tmpl").contains("`CHIMERA.BIN`"),
        "the notes"
    );
    // No zips a variant; the update tool ships as 0.4.0 shipped it.
    assert!(!body.contains("zip -qX"), "{body}");
    assert!(body.contains(r#""$out/chimera-usb.py""#), "{body}");
    assert!(body.contains(r#"VERSION = \"$V\""#), "{body}");
}

#[test]
fn every_split_checks_itcm() {
    assert!(
        body("bank2-split").contains("just check-itcm {{elf}}"),
        "the check"
    );
}

#[test]
fn check_itcm_runs_the_tool() {
    assert!(
        body("check-itcm").contains("check-itcm {{elf}}"),
        "the tool"
    );
}

/// #379: built firmware is read from CARGO_TARGET_DIR, not a fixed
/// target/, so a custom target dir checks the ELF it just built.
#[test]
fn built_artifacts_are_read_from_the_target_dir() {
    let rule =
        Regex::new(r#"(?m)^target_dir := env_var_or_default\("CARGO_TARGET_DIR", "target"\)$"#)
            .expect("a pattern");
    assert!(rule.is_match(&justfile()), "target_dir");
    for (name, body) in recipes() {
        for line in body {
            assert!(
                !line.contains("target/thumbv7em-none-eabihf"),
                "{name}: {line}"
            );
        }
    }
}

/// private #505: a target that no longer compiles fails `check`, not the
/// next fuzz run. Every `*/fuzz/` crate, so a new one is in without an
/// edit here.
#[test]
fn check_compiles_every_fuzz_crate() {
    let root = repo::root();
    let crates = std::fs::read_dir(&root)
        .expect("the root reads")
        .filter_map(Result::ok)
        .filter(|entry| entry.path().join("fuzz/Cargo.toml").is_file())
        .count();
    assert!(crates > 0, "no fuzz crate");
    let body = check_body().join("\n");
    assert!(body.contains(r#"for dir in */fuzz/; do cargo check --manifest-path "$dir/Cargo.toml" --bins || exit 1; done"#), "the fuzz loop");
}

/// Cargo's own output is read through `target_dir`, which honours
/// CARGO_TARGET_DIR; a bare `target/` there misses a moved target dir.
#[test]
fn cargo_output_is_read_through_target_dir() {
    let just = std::fs::read_to_string(repo::root().join("Justfile")).expect("the Justfile reads");
    let bare = Regex::new(r#"(^|[\s'"=/])target/(debug|release|\$T|thumbv7em-none-eabihf)/"#)
        .expect("a pattern");
    let found: Vec<&str> = just.lines().filter(|line| bare.is_match(line)).collect();
    assert!(found.is_empty(), "{found:#?}");
    for missed in [
        r#"    x "target/release/chimera-stm32""#,
        "    cp $PWD/target/thumbv7em-none-eabihf/release/x .",
        "    ./target/debug/chimera-import",
        "target/$T/release/chimera-stm32",
    ] {
        assert!(bare.is_match(missed), "{missed}");
    }
    assert!(
        !bare.is_match(r#"    "{{target_dir}}/$T/release/x" target/release-bin/out"#),
        "target_dir and an output folder pass"
    );
    assert!(
        body("release-bin").contains(r#""{{target_dir}}/$T/release/chimera-stm32""#),
        "release-bin's ELF"
    );
}
