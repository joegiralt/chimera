// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The release recipe's checks: the version it names is everywhere the
//! same, and its demo list comes from projects.toml.

use crate::repo;
use std::process::ExitCode;
use toml_edit::DocumentMut;

fn toml(path: &str) -> Result<DocumentMut, String> {
    let text = std::fs::read_to_string(repo::root().join(path))
        .map_err(|error| format!("{path}: {error}"))?;
    text.parse().map_err(|error| format!("{path}: {error}"))
}

/// Why `version` is not both `workspace`'s and `firmware`'s, if it isn't.
pub fn version_mismatch(version: &str, workspace: &str, firmware: &str) -> Option<String> {
    (workspace != version || firmware != version).then(|| {
        format!("releasing {version}, but Cargo.toml's version is {workspace} and NRPN.json's firmware {firmware}: bump the workspace version, then just nrpn-guide")
    })
}

/// `release-version VERSION NRPN.json`: the release, the workspace and the
/// NRPN chart name one version.
pub fn version_main(args: &[String]) -> Result<ExitCode, String> {
    let [version, chart] = args else {
        return Err("usage: chimera-tools release-version VERSION NRPN.json".to_owned());
    };
    let cargo = toml("Cargo.toml")?;
    let workspace = cargo
        .get("workspace")
        .and_then(|table| table.get("package"))
        .and_then(|table| table.get("version"))
        .and_then(|item| item.as_str())
        .unwrap_or_default();
    let text = std::fs::read_to_string(chart).map_err(|error| format!("{chart}: {error}"))?;
    let found: serde_json::Value =
        serde_json::from_str(&text).map_err(|error| format!("{chart}: {error}"))?;
    let firmware = found
        .get("firmware")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    version_mismatch(version, workspace, firmware).map_or(Ok(ExitCode::SUCCESS), Err)
}

/// The release notes' demo lines: each project not held, its name and
/// what to try.
pub fn demo_lines(projects: &DocumentMut) -> Vec<String> {
    let Some(list) = projects
        .get("project")
        .and_then(|item| item.as_array_of_tables())
    else {
        return Vec::new();
    };
    list.iter()
        .filter(|project| !project.contains_key("held"))
        .map(|project| {
            let field = |key: &str| {
                project
                    .get(key)
                    .and_then(|item| item.as_str())
                    .unwrap_or_default()
            };
            format!(
                "- **{}**: {}.",
                field("name"),
                field("try").trim_end_matches('.')
            )
        })
        .collect()
}

/// `demos`: the demo list, from tools/factory-sounds/projects.toml.
pub fn demos_main() -> Result<ExitCode, String> {
    for line in demo_lines(&toml("tools/factory-sounds/projects.toml")?) {
        println!("{line}");
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_version_everywhere() {
        assert_eq!(version_mismatch("0.4.1", "0.4.1", "0.4.1"), None, "alike");
        let why = version_mismatch("0.4.1", "0.4.0", "0.4.1").expect("the workspace lags");
        assert!(why.contains("Cargo.toml's version is 0.4.0"), "{why}");
        assert!(
            version_mismatch("0.4.1", "0.4.1", "0.4.0").is_some(),
            "the chart lags"
        );
    }

    #[test]
    fn held_demos_are_left_out() {
        let projects: DocumentMut = "[[project]]\nname = \"A\"\ntry = \"Turn it..\"\n\n[[project]]\nname = \"B\"\ntry = \"x\"\nheld = \"why\"\n\n[[project]]\nname = \"C\"\ntry = \"Play\"\nfx.REVERB.TYPE = \"ROOM\"\n"
            .parse()
            .expect("toml");
        assert_eq!(
            demo_lines(&projects),
            ["- **A**: Turn it.", "- **C**: Play."],
            "A and C"
        );
    }

    /// What the release recipe's old Python heredoc printed on this tree,
    /// read off projects.toml (no project is held, none ends in a dot).
    #[test]
    fn the_real_projects_read() {
        let lines = demo_lines(&toml("tools/factory-sounds/projects.toml").expect("projects.toml"));
        assert_eq!(
            lines,
            [
                "- **REVERB ROOMS**: Turn TYPE through QUAD, ROOM and HALL.",
                "- **REVERB BLOOM**: Hold slow chords, then turn TYPE from BLOOM to REVERSE.",
                "- **REVERB GATE**: Play short, sharp notes: the gate cuts every tail, the echoes too.",
                "- **CHORUS DELAY**: Turn CHORUS through I, II and I+II.",
            ],
            "the demo list"
        );
    }

    /// The old heredoc on this tree: Cargo.toml and docs/guide/NRPN.json
    /// both say 0.4.0, so releasing 0.4.0 passes silently and any other
    /// version fails naming both.
    #[test]
    fn the_real_versions() {
        let chart = repo::root()
            .join("docs/guide/NRPN.json")
            .to_string_lossy()
            .into_owned();
        let run = |version: &str| version_main(&[version.to_owned(), chart.clone()]);
        assert_eq!(run("0.4.0"), Ok(ExitCode::SUCCESS), "this release");
        assert_eq!(
            run("0.4.1"),
            Err("releasing 0.4.1, but Cargo.toml's version is 0.4.0 and NRPN.json's firmware 0.4.0: bump the workspace version, then just nrpn-guide".to_owned()),
            "a bump not made"
        );
        assert!(
            run("0.4.0").is_ok() && version_main(&["0.4.0".to_owned()]).is_err(),
            "usage"
        );
    }
}
