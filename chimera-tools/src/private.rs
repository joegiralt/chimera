// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! What is never published (ADR 0349): ledgers, reports, research notes,
//! agent memory, build output, private factory data. Keep in step with
//! tools/oss_export.py's `private` until the scan moves here too
//! (chimera#81): then it is one list.

const EXCLUDE_PREFIXES: [&str; 4] = [
    "reports/",
    "research_notes/",
    "target/",
    "tools/factory-sounds/private/",
];
const EXCLUDE_DIRS: [&str; 2] = [".claude", ".superpowers"];
/// Build output, and the private audit against stock (it grades someone
/// else's firmware).
const EXCLUDE_FILES: [&str; 4] = [
    "chimera.bin",
    "chimera.bk2",
    "chimera.map",
    "docs/parity.md",
];
const EXCLUDE_SUFFIXES: [&str; 2] = [".elf", ".bk2"];

/// Whether `path` (repo-relative, `/`-separated) stays out.
pub fn private(path: &str) -> bool {
    EXCLUDE_PREFIXES
        .iter()
        .any(|prefix| path.starts_with(prefix))
        || path.split('/').any(|part| EXCLUDE_DIRS.contains(&part))
        || EXCLUDE_FILES.contains(&path)
        || EXCLUDE_SUFFIXES.iter().any(|suffix| path.ends_with(suffix))
}

#[cfg(test)]
mod tests {
    use super::private;

    #[test]
    fn private_paths_stay_out() {
        for path in [
            "reports/a.md",
            "research_notes/n.md",
            ".claude/projects/m/MEMORY.md",
            ".claude/settings.json",
            "a/.superpowers/ledgers/x.txt",
            "chimera.bin",
            "target/chimera.bk2",
            "tools/factory-sounds/private/p.toml",
            "docs/parity.md",
        ] {
            assert!(private(path), "{path}");
        }
    }

    #[test]
    fn public_paths_go_out() {
        for path in [
            "README.md",
            "LICENSE",
            "chimera-engine/src/lib.rs",
            "docs/adr/0330-open-the-source-under-gplv3-with-0-4.md",
            "docs/superpowers/specs/2026-10-02-usb-console-design.md",
            "docs/superpowers/plans/2026-10-02-usb-console.md",
            "chimera-desktop/fuzz/seeds/read_wav/float32.wav",
        ] {
            assert!(!private(path), "{path}");
        }
    }
}
