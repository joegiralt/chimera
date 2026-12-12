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

/// The workspace's version in Cargo.toml's text, or why there is none.
pub fn workspace_version(cargo: &DocumentMut) -> Result<String, String> {
    cargo
        .get("workspace")
        .and_then(|table| table.get("package"))
        .and_then(|table| table.get("version"))
        .and_then(|item| item.as_str())
        .map(str::to_owned)
        .ok_or_else(|| "Cargo.toml: no [workspace.package] version".to_owned())
}

/// The firmware version an NRPN chart names, or why there is none.
pub fn chart_firmware(text: &str, chart: &str) -> Result<String, String> {
    let found: serde_json::Value =
        serde_json::from_str(text).map_err(|error| format!("{chart}: {error}"))?;
    found
        .get("firmware")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| format!("{chart}: no `firmware` text"))
}

/// `release-version VERSION NRPN.json`: the release, the workspace and the
/// NRPN chart name one version.
pub fn version_main(args: &[String]) -> Result<ExitCode, String> {
    let [version, chart] = args else {
        return Err("usage: chimera-tools release-version VERSION NRPN.json".to_owned());
    };
    let workspace = workspace_version(&toml("Cargo.toml")?)?;
    let text = std::fs::read_to_string(chart).map_err(|error| format!("{chart}: {error}"))?;
    let firmware = chart_firmware(&text, chart)?;
    version_mismatch(version, &workspace, &firmware).map_or(Ok(ExitCode::SUCCESS), Err)
}

/// A demo project as projects.toml lists it.
#[derive(Debug, PartialEq, Eq)]
pub struct Project {
    pub name: String,
    /// What to try, as the release notes say it.
    pub try_this: String,
    /// Held back from the release (its `held` says why).
    pub held: bool,
}

/// projects.toml's `[[project]]` tables, each with its name and what to
/// try, or an error naming the project that lacks one.
pub fn projects(found: &DocumentMut) -> Result<Vec<Project>, String> {
    let list = found
        .get("project")
        .and_then(|item| item.as_array_of_tables())
        .ok_or("projects.toml: no [[project]] tables")?;
    list.iter()
        .enumerate()
        .map(|(idx, project)| {
            let field = |key: &str| {
                project
                    .get(key)
                    .and_then(|item| item.as_str())
                    .filter(|text| !text.trim().is_empty())
                    .map(str::to_owned)
                    .ok_or_else(|| format!("projects.toml: project {} has no `{key}`", idx + 1))
            };
            Ok(Project {
                name: field("name")?,
                try_this: field("try")?,
                held: project.contains_key("held"),
            })
        })
        .collect()
}

/// The release notes' demo lines: each project not held, its name and
/// what to try.
pub fn demo_lines(projects: &[Project]) -> Vec<String> {
    projects
        .iter()
        .filter(|project| !project.held)
        .map(|project| {
            format!(
                "- **{}**: {}.",
                project.name,
                project.try_this.trim_end_matches('.')
            )
        })
        .collect()
}

/// `demos`: the demo list, from tools/factory-sounds/projects.toml.
pub fn demos_main() -> Result<ExitCode, String> {
    for line in demo_lines(&projects(&toml("tools/factory-sounds/projects.toml")?)?) {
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

    fn parsed(text: &str) -> Result<Vec<Project>, String> {
        projects(&text.parse().expect("toml"))
    }

    #[test]
    fn held_demos_are_left_out() {
        let found = parsed("[[project]]\nname = \"A\"\ntry = \"Turn it..\"\n\n[[project]]\nname = \"B\"\ntry = \"x\"\nheld = \"why\"\n\n[[project]]\nname = \"C\"\ntry = \"Play\"\nfx.REVERB.TYPE = \"ROOM\"\n")
            .expect("three projects");
        assert_eq!(
            demo_lines(&found),
            ["- **A**: Turn it.", "- **C**: Play."],
            "A and C"
        );
    }

    #[test]
    fn a_project_without_a_name_or_try_is_refused() {
        for (text, want) in [
            ("[[project]]\ntry = \"Play\"\n", "project 1 has no `name`"),
            (
                "[[project]]\nname = \"A\"\ntry = \"x\"\n[[project]]\nname = \"B\"\n",
                "project 2 has no `try`",
            ),
            ("[[project]]\nname = \" \"\ntry = \"x\"\n", "no `name`"),
            ("name = \"A\"\n", "no [[project]] tables"),
        ] {
            let error = parsed(text).expect_err(text);
            assert!(error.contains(want), "{error}");
        }
    }

    /// The real projects.toml parses whole, and the list is its projects
    /// not held, in order, each line filled.
    #[test]
    fn the_real_projects_read() {
        let found = projects(&toml("tools/factory-sounds/projects.toml").expect("projects.toml"))
            .expect("every project has a name and a try");
        let lines = demo_lines(&found);
        let shown: Vec<&String> = found
            .iter()
            .filter(|project| !project.held)
            .map(|project| &project.name)
            .collect();
        assert!(!lines.is_empty(), "some demo ships");
        assert_eq!(lines.len(), shown.len(), "one line a project not held");
        for (line, name) in lines.iter().zip(shown) {
            assert!(
                line.starts_with(&format!("- **{name}**: "))
                    && line.ends_with('.')
                    && !line.ends_with(".."),
                "{line}"
            );
        }
    }

    /// The checked-in versions agree, so releasing them passes, and a
    /// release past them fails naming both: read from the files, so a bump
    /// keeps it true.
    #[test]
    fn the_real_versions() {
        let chart = repo::root()
            .join("docs/guide/NRPN.json")
            .to_string_lossy()
            .into_owned();
        let workspace =
            workspace_version(&toml("Cargo.toml").expect("Cargo.toml")).expect("a version");
        let text = std::fs::read_to_string(&chart).expect("the chart");
        assert_eq!(
            chart_firmware(&text, &chart),
            Ok(workspace.clone()),
            "the chart is current"
        );
        let run = |version: &str| version_main(&[version.to_owned(), chart.clone()]);
        assert_eq!(run(&workspace), Ok(ExitCode::SUCCESS), "this release");
        let next = format!("{workspace}.1");
        assert_eq!(
            run(&next),
            Err(format!(
                "releasing {next}, but Cargo.toml's version is {workspace} and NRPN.json's firmware {workspace}: bump the workspace version, then just nrpn-guide"
            )),
            "a bump not made"
        );
        assert!(version_main(&[workspace]).is_err(), "usage");
    }

    #[test]
    fn a_chart_without_its_firmware_is_refused() {
        assert!(
            chart_firmware("{\"params\": []}", "NRPN.json")
                .is_err_and(|error| error.contains("no `firmware`")),
            "missing"
        );
        assert!(
            workspace_version(&"[workspace]\n".parse().expect("toml")).is_err(),
            "no version"
        );
    }
}
