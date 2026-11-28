// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_core::dsp::tape_engine::TapeModel;

/// A source's row on the page.
#[derive(Clone, Debug)]
pub struct Src {
    /// The file names' middle: `<model>-<slug>-{dry,wet}.wav`.
    pub slug: String,
    pub title: String,
    pub author: String,
    pub licence: String,
    pub url: Option<String>,
}

/// A table's `key = "value"` lines, in order.
pub type Table = Vec<(String, String)>;

/// A `[[kind]]` table with the 1-based line of its header and of each entry.
pub struct Lined {
    pub kind: String,
    pub line: usize,
    pub entries: Vec<(usize, String, String)>,
}

/// `l` (trimmed) as `key = "value"` with an optional trailing `# comment`:
/// the key, the value and the comment. A key is letters, digits, `_` and
/// `.` (a dotted TOML key); a value holds no `"`.
pub fn value_line(l: &str) -> Option<(&str, &str, Option<&str>)> {
    let (k, v) = l.split_once('=')?;
    let (v, rest) = v.trim_start().strip_prefix('"')?.split_once('"')?;
    let rest = rest.trim();
    let comment = match rest {
        "" => None,
        r => Some(r.strip_prefix('#')?),
    };
    let k = k.trim();
    is_key(k).then_some((k, v, comment))
}

fn is_key(k: &str) -> bool {
    !k.is_empty()
        && !k.starts_with('.')
        && !k.ends_with('.')
        && k.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
}

/// `file`'s `[[kind]]` tables of `key = "value"` lines, `#` comments and
/// blank lines, each with its kind; anything else is an error, so a
/// malformed file fails loudly.
pub fn tables(toml: &str, file: &str) -> Result<Vec<(String, Table)>, String> {
    Ok(lined_tables(toml, file)?
        .into_iter()
        .map(|t| {
            let e = t.entries.into_iter().map(|(_, k, v)| (k, v)).collect();
            (t.kind, e)
        })
        .collect())
}

/// `tables`, with line numbers.
pub fn lined_tables(toml: &str, file: &str) -> Result<Vec<Lined>, String> {
    let mut tables: Vec<Lined> = Vec::new();
    for (n, line) in toml.lines().enumerate() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let bad = || format!("{file}:{}: not key = \"value\": {l}", n + 1);
        if let Some(kind) = l.strip_prefix("[[").and_then(|l| l.strip_suffix("]]")) {
            if kind.is_empty() || !kind.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                return Err(bad());
            }
            tables.push(Lined {
                kind: kind.into(),
                line: n + 1,
                entries: Vec::new(),
            });
            continue;
        }
        let (k, v, _) = value_line(l).ok_or_else(bad)?;
        tables
            .last_mut()
            .ok_or_else(bad)?
            .entries
            .push((n + 1, k.into(), v.into()));
    }
    Ok(tables)
}

/// `listen.toml`: `[[source]]` tables (`tables`). Each needs `file`;
/// `slug` defaults to the file's stem.
pub fn credits(toml: &str) -> Result<Vec<(String, Src)>, String> {
    let tables = tables(toml, "listen.toml")?;
    if let Some((k, _)) = tables.iter().find(|t| t.0 != "source") {
        return Err(format!("listen.toml: [[{k}]], not [[source]]"));
    }
    tables
        .into_iter()
        .map(|(_, t)| {
            let get = |k: &str| t.iter().find(|e| e.0 == k).map(|e| e.1.clone());
            let file = get("file").ok_or("listen.toml: a [[source]] without file")?;
            let stem = file.trim_end_matches(".wav").to_lowercase();
            let src = Src {
                slug: get("slug").unwrap_or(stem),
                title: get("title").unwrap_or_else(|| file.clone()),
                author: get("author").unwrap_or_default(),
                licence: get("licence").unwrap_or_default(),
                url: get("url"),
            };
            Ok((file, src))
        })
        .collect()
}

/// `model`'s name in file names and on the command line: `walk`,
/// `transwave`….
pub fn model_slug(model: TapeModel) -> String {
    crate::factory_tapes::model_word(model).to_lowercase()
}

pub fn file_name(model: TapeModel, src: &Src, kind: &str) -> String {
    format!("{}-{}-{kind}.wav", model_slug(model), src.slug)
}
