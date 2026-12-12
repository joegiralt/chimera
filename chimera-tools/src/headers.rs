// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Copyright and licence headers on every published source file (ADR
//! 0330): Rust, Python, shell, linker scripts, build scripts and the
//! Justfile. Files derived from others' work carry their authors' lines
//! above ours. The name line and the licence ID are one constant each:
//! change one, run `just headers`, and every header follows. A generated
//! file is exempt if its first lines say `@generated`.

use crate::private::private;
use crate::repo::{self, RepoPath};
use std::path::Path;
use std::process::ExitCode;

pub const OWNER: &str = "Copyright (C) 2026 Joe Giralt";
pub const LICENCE: &str = "GPL-3.0-or-later";

pub const GILLET_RINGS: &str =
    "Copyright 2014-2015 Emilie Gillet (Mutable Instruments Rings, MIT; notice below)";
const GILLET_BEADS: &str =
    "Copyright 2017 Emilie Gillet (Mutable Instruments Beads, MIT; notice below)";
const GILLET_PLAITS: &str =
    "Copyright 2014-2016 Emilie Gillet (Mutable Instruments Plaits and stmlib, MIT; notice below)";
const SCIPY: &str = "Copyright (c) 2001-2002 Enthought, Inc., 2003 SciPy Developers (SciPy, BSD-3-Clause; notice below)";
const REVERB: &[&str] = &[
    "ROOM, BLOOM and LOOP start from delay and coefficient values derived from",
    "thement/midiverb_emulator (GPL-3.0). The parameterizable engine built",
    "around them is original to Chimera.",
];
const SEM: &str = "After L. Köper, M. Holters, F. Esqueda, J. D. Parker, DAFx20in22 (CC BY 4.0; see THIRD_PARTY.md)";
const LPG_PAPER: &str =
    "After J. Najnudel, R. Müller, T. Hélie, D. Roze, DAFx-23 (CC BY 4.0; see THIRD_PARTY.md)";

/// Upstream lines, above ours, by path (THIRD_PARTY.md has the full credits).
pub const UPSTREAM: &[(&str, &[&str])] = &[
    ("chimera-engine/src/dsp/modal/mod.rs", &[GILLET_RINGS]),
    (
        "chimera-engine/src/dsp/modal/bank.rs",
        &[
            "Copyright 2014-2015 Emilie Gillet (Mutable Instruments Rings, MIT; notice: see dsp/modal/mod.rs)",
        ],
    ),
    ("chimera-engine/src/dsp/modal/rings.rs", &[GILLET_RINGS]),
    (
        "chimera-engine/src/dsp/modal/dispersion.rs",
        &[GILLET_RINGS],
    ),
    (
        "chimera-engine/src/dsp/modal/chords.rs",
        &["Copyright 2015 Emilie Gillet (Mutable Instruments Rings, MIT; notice below)"],
    ),
    ("chimera-engine/src/dsp/grain/core.rs", &[GILLET_BEADS]),
    (
        "chimera-engine/src/dsp/delay/grain.rs",
        &["Copyright 2017 Emilie Gillet (Mutable Instruments Beads, MIT; see dsp/grain/core.rs)"],
    ),
    (
        "chimera-engine/src/dsp/mod.rs",
        &[
            "Copyright 2012 Emilie Gillet (stmlib's SoftClip in fast_tanh, MIT; notice: see dsp/modal/mod.rs)",
        ],
    ),
    (
        "chimera-engine/src/dsp/filter/coef.rs",
        &[
            "Copyright 2014 Emilie Gillet (stmlib's FREQUENCY_ACCURATE, MIT; notice: see dsp/modal/mod.rs)",
        ],
    ),
    ("chimera-engine/src/dsp/lpg.rs", &[GILLET_PLAITS]),
    ("chimera-circuits/src/plaits_lpg/mod.rs", &[GILLET_PLAITS]),
    (
        "chimera-engine/src/dsp/delay/tape.rs",
        &[
            "Copyright (C) 1993 Sun Microsystems, Inc.; Copyright (c) 2005-2020 Rich Felker, et al.;",
            "Copyright (c) 2018 Jorge Aparicio (tanhf, expm1f via musl and libm; notices below)",
        ],
    ),
    ("chimera-utils/src/sig.rs", &[SCIPY]),
    ("chimera-circuits/src/util/sig.rs", &[SCIPY]),
    (
        "chimera-utils/src/stim.rs",
        &[
            "Copyright (c) 2005-2024 NumPy Developers; Copyright (c) 2019 Kevin Sheppard (NumPy, BSD-3-Clause)",
            "Copyright 2014 Melissa O'Neill (PCG64, Apache-2.0 or MIT; notices below)",
        ],
    ),
    ("chimera-engine/src/dsp/rev/room.rs", REVERB),
    ("chimera-engine/src/dsp/rev/room/tables.rs", REVERB),
    ("chimera-engine/src/dsp/rev/bloom.rs", REVERB),
    ("chimera-engine/src/dsp/rev/loop_engine.rs", REVERB),
    (
        "chimera-hal/src/panel.rs",
        &[
            "Copyright (c) 2017 martnak (the ILI9341 init list, martnak/STM32-ILI9341, MIT, via PreenFM3; notice below)",
        ],
    ),
    (
        "chimera-engine/src/dsp/va/lbfm.rs",
        &[
            "After Tamara Smyth, Loopback Frequency Modulation, DAFx-26 (CC BY 4.0; see THIRD_PARTY.md)",
        ],
    ),
    ("chimera-engine/src/dsp/filter/sem.rs", &[SEM]),
    ("chimera-circuits/src/sem1a/mod.rs", &[SEM]),
    ("chimera-circuits/src/vtl5c3/mod.rs", &[LPG_PAPER]),
    ("chimera-circuits/src/buchla292b/mod.rs", &[LPG_PAPER]),
];

const MIT: &str = "MIT";
const BSD: &str = "BSD-3-Clause";
/// Files holding others' permissive code carry their licence too, REUSE-style.
pub const EXTRA_LICENCE: &[(&str, &str)] = &[
    ("chimera-engine/src/dsp/modal/mod.rs", MIT),
    ("chimera-engine/src/dsp/modal/bank.rs", MIT),
    ("chimera-engine/src/dsp/modal/rings.rs", MIT),
    ("chimera-engine/src/dsp/modal/dispersion.rs", MIT),
    ("chimera-engine/src/dsp/modal/chords.rs", MIT),
    ("chimera-engine/src/dsp/grain/core.rs", MIT),
    ("chimera-engine/src/dsp/delay/grain.rs", MIT),
    ("chimera-engine/src/dsp/mod.rs", MIT),
    ("chimera-engine/src/dsp/filter/coef.rs", MIT),
    ("chimera-engine/src/dsp/lpg.rs", MIT),
    ("chimera-circuits/src/plaits_lpg/mod.rs", MIT),
    ("chimera-engine/src/dsp/delay/tape.rs", "MIT AND SunPro"),
    ("chimera-utils/src/sig.rs", BSD),
    ("chimera-circuits/src/util/sig.rs", BSD),
    (
        "chimera-utils/src/stim.rs",
        "BSD-3-Clause AND (Apache-2.0 OR MIT)",
    ),
    ("chimera-hal/src/panel.rs", MIT),
];

/// Third-party crates kept under their own notices (ADR 0345): never ours.
const VENDORED: &str = "vendor/";

fn lookup<T: Copy>(table: &[(&str, T)], path: &str) -> Option<T> {
    table
        .iter()
        .find(|(key, _)| *key == path)
        .map(|(_, value)| *value)
}

fn spdx(path: &str) -> String {
    lookup(EXTRA_LICENCE, path).map_or_else(
        || LICENCE.to_owned(),
        |extra| format!("{LICENCE} AND {extra}"),
    )
}

/// A file kind's comment form: a line's prefix and suffix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    prefix: &'static str,
    suffix: &'static str,
}

/// The comment form for `path`, or None if it carries no header.
pub fn style(path: &str) -> Option<Style> {
    let name = path.rsplit('/').next().unwrap_or(path);
    if path.ends_with(".rs") {
        Some(Style {
            prefix: "// ",
            suffix: "",
        })
    } else if path.ends_with(".py") || path.ends_with(".sh") || name == "Justfile" {
        Some(Style {
            prefix: "# ",
            suffix: "",
        })
    } else if path.ends_with(".x") {
        Some(Style {
            prefix: "/* ",
            suffix: " */",
        })
    } else {
        None
    }
}

fn block(owner: &str, path: &str, style: Style) -> Vec<String> {
    let licence = format!("SPDX-License-Identifier: {}", spdx(path));
    lookup(UPSTREAM, path)
        .unwrap_or_default()
        .iter()
        .copied()
        .chain([owner, licence.as_str()])
        .map(|line| format!("{}{line}{}", style.prefix, style.suffix))
        .collect()
}

fn generated(text: &str) -> bool {
    text.lines().take(5).any(|line| line.contains("@generated"))
}

/// `text` with `path`'s header on top: inserted, or the old one rewritten.
pub fn apply(path: &str, text: &str) -> String {
    apply_as(OWNER, path, text)
}

/// `apply` with `owner` as the name line.
pub fn apply_as(owner: &str, path: &str, text: &str) -> String {
    let Some(style) = style(path).filter(|_| !generated(text)) else {
        return text.to_owned();
    };
    let mut lines: Vec<&str> = text.split('\n').collect();
    let shebang = lines
        .first()
        .is_some_and(|first| first.starts_with("#!") && !first.starts_with("#!["));
    let head: Vec<&str> = if shebang {
        vec![lines.remove(0)]
    } else {
        Vec::new()
    };
    // The header this tool wrote: comment lines from the top through the
    // first SPDX line, then one blank line.
    let opener = style.prefix.trim_end();
    for (idx, line) in lines.iter().take(12).enumerate() {
        if !(line.starts_with(opener) && line.ends_with(style.suffix)) {
            break;
        }
        if line.contains("SPDX-License-Identifier:") {
            lines.drain(..=idx);
            if lines.first() == Some(&"") {
                lines.remove(0);
            }
            break;
        }
    }
    let header = block(owner, path, style);
    let mut out: Vec<&str> = head;
    out.extend(header.iter().map(String::as_str));
    out.push("");
    out.extend(lines);
    out.join("\n")
}

/// A file's text with Python's universal newlines: `\r\n` and `\r` read
/// as `\n`.
fn read_text(path: &Path) -> Result<String, String> {
    let text =
        std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(text.replace("\r\n", "\n").replace('\r', "\n"))
}

/// The published source files under `root`, repo-relative, sorted.
pub fn published(root: &Path) -> Result<Vec<RepoPath>, String> {
    let paths = if root.join(".git").exists() {
        repo::ls_files(root, &[])?
    } else {
        walk(root, root)?
    };
    let mut out: Vec<RepoPath> = paths
        .into_iter()
        .filter(|path| {
            let text = path.as_str();
            style(text).is_some()
                && !private(text)
                && !text.starts_with(VENDORED)
                && path.under(root).is_file()
        })
        .collect();
    out.sort();
    Ok(out)
}

/// Every file under `dir`, relative to `root`; a symlink, to a folder or
/// a file, is never followed.
fn walk(root: &Path, dir: &Path) -> Result<Vec<RepoPath>, String> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(|error| format!("{}: {error}", dir.display()))? {
        let entry = entry.map_err(|error| format!("{}: {error}", dir.display()))?;
        let (path, kind) = (
            entry.path(),
            entry
                .file_type()
                .map_err(|error| format!("{}: {error}", entry.path().display()))?,
        );
        if kind.is_dir() {
            found.extend(walk(root, &path)?);
        } else if kind.is_file() {
            let relative = path.strip_prefix(root).map_err(|error| error.to_string())?;
            found.push(RepoPath::new(relative.to_string_lossy().replace('\\', "/")));
        }
    }
    Ok(found)
}

/// Published source files whose header is absent or stale.
pub fn missing(root: &Path) -> Result<Vec<RepoPath>, String> {
    let mut bad = Vec::new();
    for path in published(root)? {
        let text = read_text(&path.under(root))?;
        if apply(path.as_str(), &text) != text {
            bad.push(path);
        }
    }
    Ok(bad)
}

pub fn main(args: &[String]) -> Result<ExitCode, String> {
    let root = repo::root();
    if !args.is_empty() && args != ["--check"] {
        eprintln!("usage: chimera-tools headers [--check]");
        return Ok(ExitCode::from(2));
    }
    if args == ["--check"] {
        let bad = missing(&root)?;
        for path in &bad {
            eprintln!("no header: {path} (just headers)");
        }
        return Ok(if bad.is_empty() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        });
    }
    let mut written = 0;
    for path in published(&root)? {
        let file = path.under(&root);
        let text = read_text(&file)?;
        let new = apply(path.as_str(), &text);
        if new != text {
            std::fs::write(&file, new).map_err(|error| format!("{path}: {error}"))?;
            written += 1;
        }
    }
    println!("headers: {written} files written");
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
#[path = "headers_tests.rs"]
mod tests;
