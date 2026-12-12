// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! What the scan reads: a checkout's blobs and worktree, or a plain tree.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

/// A file's path (repo-relative, `/`-separated, as shown) and bytes.
pub type File = (String, Vec<u8>);

/// A path as git lists it and the file system names it: bytes, UTF-8 or not.
type RawPath = Vec<u8>;

/// A raw path as a hit shows it.
fn display(path: &[u8]) -> String {
    String::from_utf8_lossy(path).into_owned()
}

const SUBMODULE: &str = "160000";

/// How git is run: the program and an environment without git's own
/// variables (a hook's or a rebase's GIT_DIR or GIT_INDEX_FILE would point
/// git at another tree).
pub struct Git {
    program: OsString,
    env: Vec<(OsString, OsString)>,
}

impl Git {
    /// `program` with `env` less every `GIT_*` variable.
    pub fn new(
        program: impl Into<OsString>,
        env: impl IntoIterator<Item = (OsString, OsString)>,
    ) -> Self {
        Self {
            program: program.into(),
            env: env
                .into_iter()
                .filter(|(name, _)| !name.to_string_lossy().starts_with("GIT_"))
                .collect(),
        }
    }

    /// git from PATH, in this process's environment.
    pub fn system() -> Self {
        Self::new("git", std::env::vars_os())
    }

    /// git's output in `root`, or why there is none. Replace refs are
    /// ignored: a push sends the object replaced.
    pub fn run(&self, root: &Path, args: &[&str], stdin: Option<&[u8]>) -> Result<Vec<u8>, String> {
        let mut command = Command::new(&self.program);
        command
            .arg("--no-replace-objects")
            .arg("-C")
            .arg(root)
            .args(args)
            .env_clear()
            .envs(self.env.iter().map(|(name, value)| (name, value)));
        command
            .stdin(if stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command
            .spawn()
            .map_err(|_| "scan: git is not installed, and this is a checkout".to_owned())?;
        if let (Some(input), Some(mut pipe)) = (stdin, child.stdin.take()) {
            // Fed from a thread: git writes as it reads, and a full pipe
            // would wait on us.
            let input = input.to_vec();
            std::thread::spawn(move || pipe.write_all(&input));
        }
        let out = child
            .wait_with_output()
            .map_err(|error| format!("scan: git {} failed: {error}", args[0]))?;
        if !out.status.success() {
            return Err(format!(
                "scan: git {} failed: {}",
                args[0],
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        Ok(out.stdout)
    }
}

fn records(out: &[u8]) -> Vec<RawPath> {
    out.split(|byte| *byte == 0)
        .filter(|record| !record.is_empty())
        .map(<[u8]>::to_vec)
        .collect()
}

/// Whether HEAD is a branch with no commit yet.
fn unborn(root: &Path, git: &Git) -> Result<bool, String> {
    let status = git.run(
        root,
        &[
            "status",
            "--porcelain=v2",
            "--branch",
            "--untracked-files=no",
        ],
        None,
    )?;
    Ok(status
        .split(|byte| *byte == b'\n')
        .any(|line| line == b"# branch.oid (initial)"))
}

/// (path, object) of every blob in the index, and in HEAD if there is a
/// commit; submodules' commits are not blobs.
fn listed_blobs(root: &Path, git: &Git) -> Result<BTreeSet<(RawPath, String)>, String> {
    let mut listings = vec![git.run(root, &["ls-files", "-s", "-z"], None)?];
    if !unborn(root, git)? {
        listings.push(git.run(root, &["ls-tree", "-r", "-z", "HEAD"], None)?);
    }
    let mut found = BTreeSet::new();
    for record in listings.iter().flat_map(|listing| records(listing)) {
        let Some(tab) = record.iter().position(|byte| *byte == b'\t') else {
            continue;
        };
        let (fields, path) = (String::from_utf8_lossy(&record[..tab]), &record[tab + 1..]);
        let fields: Vec<&str> = fields.split(' ').collect();
        if fields[0] != SUBMODULE {
            // The index's `mode object stage`, the tree's `mode type object`.
            let object = if fields.get(1) == Some(&"blob") {
                fields.get(2)
            } else {
                fields.get(1)
            };
            found.insert((
                path.to_vec(),
                object.copied().unwrap_or_default().to_owned(),
            ));
        }
    }
    Ok(found)
}

/// Each object's bytes from `git cat-file --batch`'s `out`, in order; an
/// error for one that is not there whole.
pub fn parse_blobs(out: &[u8], objects: &[String]) -> Result<Vec<Vec<u8>>, String> {
    let mut blobs = Vec::new();
    let mut at = 0;
    for name in objects {
        let window = out.get(at..out.len().min(at + 200)).unwrap_or_default();
        let header = window
            .iter()
            .position(|byte| *byte == b'\n')
            .map(|end| &window[..end]);
        let fields: Vec<&[u8]> = header
            .unwrap_or_default()
            .split(u8::is_ascii_whitespace)
            .filter(|field| !field.is_empty())
            .collect();
        let size = fields
            .get(2)
            .and_then(|size| std::str::from_utf8(size).ok())
            .and_then(|size| size.parse::<usize>().ok());
        let (Some(header), Some(size), 3, Some(b"blob")) = (
            header,
            size,
            fields.len(),
            fields.get(1).map(|kind| &**kind),
        ) else {
            return Err(format!("scan: object {name} cannot be read"));
        };
        at += header.len() + 1;
        let blob = out.get(at..out.len().min(at + size)).unwrap_or_default();
        if blob.len() != size {
            return Err(format!("scan: object {name} is cut short"));
        }
        blobs.push(blob.to_vec());
        at += size + 1;
    }
    Ok(blobs)
}

/// A path as pathlib shows it: no `.` components.
fn shown(path: &Path) -> String {
    path.components()
        .filter(|part| *part != Component::CurDir)
        .collect::<PathBuf>()
        .display()
        .to_string()
}

/// An OS error's text without its number, as Python's `strerror`.
fn strerror(error: &std::io::Error) -> String {
    let text = error.to_string();
    text.split(" (os error").next().unwrap_or(&text).to_owned()
}

/// A file's bytes, a symlink's target; None for a directory or what is
/// not there.
fn read_file(file: &Path) -> Result<Option<Vec<u8>>, String> {
    let refuse = |error: std::io::Error| {
        format!("scan: {} cannot be read: {}", shown(file), strerror(&error))
    };
    let kind = match std::fs::symlink_metadata(file) {
        Ok(meta) => meta.file_type(),
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) =>
        {
            return Ok(None);
        }
        Err(error) => return Err(refuse(error)),
    };
    if kind.is_symlink() {
        return std::fs::read_link(file)
            .map(|target| Some(target.as_os_str().as_bytes().to_vec()))
            .map_err(refuse);
    }
    if kind.is_file() {
        std::fs::read(file).map(Some).map_err(refuse)
    } else {
        Ok(None)
    }
}

/// What HEAD and the index hold, then each worktree file that differs or
/// that git would add.
fn walk_checkout(root: &Path, git: &Git) -> Result<Vec<File>, String> {
    let blobs = listed_blobs(root, git)?;
    let objects: Vec<String> = blobs.iter().map(|(_, object)| object.clone()).collect();
    let stdin: String = objects.iter().map(|object| format!("{object}\n")).collect();
    let contents = parse_blobs(
        &git.run(root, &["cat-file", "--batch"], Some(stdin.as_bytes()))?,
        &objects,
    )?;
    // HEAD's and the index's, in (path, bytes) order, each pair once.
    let mut listed: Vec<(RawPath, Vec<u8>)> = blobs
        .iter()
        .map(|(path, _)| path.clone())
        .zip(contents)
        .collect();
    listed.sort();
    listed.dedup();
    let tracked: BTreeSet<RawPath> = blobs.into_iter().map(|(path, _)| path).collect();
    // A nested repo is listed as `dir/`: git publishes none of it.
    let others = records(&git.run(
        root,
        &["ls-files", "-z", "--others", "--exclude-standard"],
        None,
    )?);
    let every: BTreeSet<RawPath> = tracked
        .iter()
        .cloned()
        .chain(others.into_iter().filter(|path| !path.ends_with(b"/")))
        .collect();
    // Each tracked path's blob contents, borrowed: a worktree copy equal to
    // one of them is already read.
    let mut known: BTreeMap<&[u8], Vec<&[u8]>> = BTreeMap::new();
    for (path, data) in &listed {
        known.entry(path).or_default().push(data);
    }
    let mut changed = Vec::new();
    for path in every {
        let data = read_file(&root.join(OsStr::from_bytes(&path)))?;
        match data {
            None if !tracked.contains(&path) => {
                return Err(format!("scan: {} cannot be read", display(&path)));
            }
            Some(data)
                if !known
                    .get(path.as_slice())
                    .is_some_and(|blobs| blobs.contains(&data.as_slice())) =>
            {
                changed.push((path, data));
            }
            _ => {}
        }
    }
    Ok(listed
        .into_iter()
        .chain(changed)
        .map(|(path, data)| (display(&path), data))
        .collect())
}

/// Every file under `folder`, `os.walk`'s order: a folder's entries by
/// name, then its subfolders' (a symlink is read, never followed).
fn walk_plain(root: &Path, folder: &Path, read: &mut Vec<File>) -> Result<(), String> {
    let refuse = |error: std::io::Error| {
        format!(
            "scan: {} cannot be read: {}",
            shown(folder),
            strerror(&error)
        )
    };
    let mut entries: Vec<(OsString, std::fs::FileType)> = Vec::new();
    for entry in std::fs::read_dir(folder).map_err(refuse)? {
        let entry = entry.map_err(refuse)?;
        entries.push((entry.file_name(), entry.file_type().map_err(refuse)?));
    }
    entries.sort_by(|(left, _), (right, _)| left.as_bytes().cmp(right.as_bytes()));
    for (name, kind) in &entries {
        let file = folder.join(name);
        match read_file(&file)? {
            Some(data) => {
                let relative = file.strip_prefix(root).unwrap_or(&file);
                read.push((
                    relative
                        .components()
                        .map(|part| part.as_os_str().to_string_lossy())
                        .collect::<Vec<_>>()
                        .join("/"),
                    data,
                ));
            }
            None if !kind.is_dir() => return Err(format!("scan: {} cannot be read", shown(&file))),
            None => {}
        }
    }
    for (name, _) in entries.iter().filter(|(_, kind)| kind.is_dir()) {
        walk_plain(root, &folder.join(name), read)?;
    }
    Ok(())
}

/// (path, bytes) to scan under `root`; a path comes once for each content
/// it has.
pub fn walk(root: &Path, git: &Git) -> Result<Vec<File>, String> {
    if !root.is_dir() {
        return Err(format!("scan: {} is not a directory", shown(root)));
    }
    let read = if root.join(".git").exists() {
        walk_checkout(root, git)?
    } else {
        let mut read = Vec::new();
        walk_plain(root, root, &mut read)?;
        read
    };
    if read.is_empty() {
        return Err(format!("scan: no file read under {}", shown(root)));
    }
    Ok(read)
}
