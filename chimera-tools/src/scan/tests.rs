// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The scan fails on each kind of leak and on private paths, and this repo
//! scans clean. Every planted secret is built at run time, so this file
//! scans clean itself (tools/test_oss_export.py's cases).

use super::*;
use crate::testdir::TestDir;
use std::process::Command;

const AT: &str = "@";

fn rules_with(path: &str, data: &[u8], words: &Words) -> BTreeSet<&'static str> {
    scan_file(path, data, words)
        .into_iter()
        .map(|hit| hit.rule.name())
        .collect()
}

fn rules(path: &str, data: &[u8]) -> BTreeSet<&'static str> {
    rules_with(path, data, &Words::new())
}

fn set(rules: &[&'static str]) -> BTreeSet<&'static str> {
    rules.iter().copied().collect()
}

fn words(list: &[&str]) -> Words {
    list.iter().map(|word| (*word).to_owned()).collect()
}

#[test]
fn clean_text() {
    assert_eq!(
        rules("a.rs", b"fn main() {}\n// emilie.o.gillet@gmail.com\n"),
        set(&[]),
        "clean"
    );
}

#[test]
fn each_leak() {
    let cases = [
        ("email", format!("mail me{AT}example.org\n")),
        ("home path", "/".to_owned() + "home/someone/x\n"),
        (
            "private key",
            "-".repeat(5) + "BEGIN OPENSSH PRIVATE KEY" + &"-".repeat(5) + "\n",
        ),
        (
            "GitHub token",
            "gh".to_owned() + "p_" + &"a1".repeat(18) + "\n",
        ),
        ("AWS key", "AK".to_owned() + "IA" + "ABCDEFGHIJKLMNOP\n"),
        ("Slack token", "xo".to_owned() + "xb-" + "1234567890abc\n"),
        (
            "API key",
            "sk-".to_owned() + "ant-" + &"x".repeat(30) + "\n",
        ),
        (
            "secret assignment",
            "pass".to_owned() + "word = \"" + "hunter2hunter2" + "\"\n",
        ),
        ("private address", "192.".to_owned() + "168.1.20\n"),
        ("local hostname", format!("ssh pi{AT}studio") + ".local\n"),
        ("agent path", "see /tmp/".to_owned() + "claude-1000/x\n"),
        (
            "flattened home path",
            "projects/".to_owned() + "-home-" + "someone-dev-x\n",
        ),
    ];
    for (rule, text) in cases {
        assert!(rules("f.txt", text.as_bytes()).contains(rule), "{rule}");
    }
}

#[test]
fn private_paths() {
    assert!(
        rules("reports/a.md", b"x\n").contains("private path"),
        "reports"
    );
    assert_eq!(rules("docs/a.md", b"x\n"), set(&[]), "docs");
}

#[test]
fn a_docs_private_pages_and_paths() {
    for note in [
        "~".to_owned() + "/dev/designs/key.md\n",
        ".superpowers/".to_owned() + "ledgers/a.txt\n",
    ] {
        assert_eq!(
            rules("a.md", note.as_bytes()),
            set(&["private note path"]),
            "{note}"
        );
        assert_eq!(rules("a.rs", note.as_bytes()), set(&[]), "{note}");
    }
    for folder in ["artifact/", "code/artifact/"] {
        let page = "https://claude.ai/".to_owned() + folder + "B1ydzBo2\n";
        assert_eq!(
            rules("a.md", page.as_bytes()),
            set(&["private page"]),
            "{page}"
        );
        assert_eq!(rules("a.rs", page.as_bytes()), set(&[]), "{page}");
    }
}

#[test]
fn file_names_are_scanned() {
    assert_eq!(
        rules(&format!("notes/me{AT}example.org.txt"), b"x\n"),
        set(&["email"]),
        "email"
    );
    assert_eq!(
        rules(&("a/".to_owned() + "-home-" + "someone-x.txt"), b"x\n"),
        set(&["flattened home path"]),
        "home"
    );
    assert_eq!(
        rules_with("a/zorblax.txt", b"x\n", &words(&["zorblax"])),
        set(&["denied word"]),
        "word"
    );
}

#[test]
fn denied_words_from_the_deny_file() {
    let dir = TestDir::new("scan-deny");
    let file = dir.write("deny.txt", "# a comment\nZorblax\nsome-host\n");
    let found = deny_words(Path::new(&file)).expect("the list reads");
    assert_eq!(found, words(&["zorblax", "some-host"]), "read");
    assert!(denied("met at some-host today", &found), "a token");
    assert!(denied("x.zorblax.com", &found), "a piece");
    assert!(!denied("some host", &found), "two words");
    assert!(
        rules_with("f.txt", b"ZORBLAX\n", &found).contains("denied word"),
        "any case"
    );
    assert_eq!(
        deny_words(&dir.path().join("absent.txt")),
        Ok(Words::new()),
        "absent"
    );
}

#[test]
fn a_missing_deny_list_fails_loudly() {
    let dir = TestDir::new("scan-deny-missing");
    let absent = dir.path().join("absent.txt");
    let named = absent.to_string_lossy().into_owned();
    let error = require_deny_words(Some(&named), &absent, false).expect_err("missing");
    assert!(error.contains(&named), "{error}");
    // $OSS_DENY_FILE set but missing fails even with --no-deny.
    assert!(
        require_deny_words(Some(&named), &absent, true).is_err(),
        "set but missing"
    );
    // No list anywhere: only an explicit --no-deny passes.
    assert!(require_deny_words(None, &absent, false).is_err(), "no list");
    assert_eq!(
        require_deny_words(None, &absent, true),
        Ok(Words::new()),
        "--no-deny"
    );
    let file = dir.write("deny.txt", "zorblax\n");
    assert_eq!(
        require_deny_words(Some(&file), &absent, false),
        Ok(words(&["zorblax"])),
        "env"
    );
    assert_eq!(
        require_deny_words(None, Path::new(&file), false),
        Ok(words(&["zorblax"])),
        "default"
    );
}

#[test]
fn the_real_deny_list_when_present() {
    let found = deny_words(&deny_file()).expect("the real list reads");
    // No deny file: the rule is skipped.
    if let Some(word) = found.iter().next() {
        assert!(
            rules_with("f.txt", format!("x {word} y\n").as_bytes(), &found).contains("denied word"),
            "the first word"
        );
    }
}

#[test]
fn binary_strings_are_scanned() {
    let mut blob = b"\x00\x01\xff/".to_vec();
    blob.extend_from_slice(b"home/someone/x\x00\x02");
    blob.extend_from_slice(format!("a{AT}example.org\x00").as_bytes());
    let found = rules("blob.bin", &blob);
    assert!(
        found.contains("home path") && found.contains("email"),
        "{found:?}"
    );
}

#[test]
fn data_files() {
    assert!(
        rules("bank.syx", b"x").contains("audio or bank data"),
        "syx"
    );
    assert!(rules("song.wav", b"RIFF").contains("audio"), "wav");
    assert!(
        rules("a/fuzz/seeds/w/big.wav", &[b'R'; 5000]).contains("audio"),
        "a big seed"
    );
    assert_eq!(
        rules("a/fuzz/seeds/w/tiny.wav", b"RIFF"),
        set(&[]),
        "a tiny seed"
    );
    assert!(
        rules("dump.bin", b"\xf0\x43\x00\x01\xf7").contains("sysex dump"),
        "sysex"
    );
}

#[test]
fn python_line_breaks() {
    assert_eq!(
        splitlines("a\nb\r\nc\rd\u{2028}e\n"),
        ["a", "b", "c", "d", "e"],
        "every break"
    );
    assert_eq!(splitlines("a\n\nb"), ["a", "", "b"], "an empty line");
}

const NAME: &str = "docs/leak.txt";

fn key() -> String {
    "AK".to_owned() + "IA" + "ABCDEFGHIJKLMNOP\n"
}

/// A repo of its own: `kept.txt` and `docs/`.
struct Checkout {
    dir: TestDir,
    root: PathBuf,
}

/// git in the test's own repo, never one the caller's GIT_* names.
fn run_git(root: &Path, args: &[&str]) {
    let config = [
        "-c",
        "user.name=x",
        "-c",
        &format!("user.email=x{AT}example.org"),
        "-c",
        "commit.gpgsign=false",
    ]
    .map(str::to_owned);
    let env: Vec<(String, String)> = std::env::vars()
        .filter(|(name, _)| !name.starts_with("GIT_"))
        .collect();
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(config)
        .args(args)
        .env_clear()
        .envs(env)
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

impl Checkout {
    fn new(name: &str) -> Self {
        let dir = TestDir::new(name);
        let root = dir.path().join("repo");
        std::fs::create_dir_all(root.join("docs")).expect("a folder");
        std::fs::write(root.join("kept.txt"), "x\n").expect("a file");
        run_git(&root, &["init", "-q"]);
        Self { dir, root }
    }

    fn leak(&self) -> PathBuf {
        self.root.join(NAME)
    }

    fn commit(&self, text: &str) {
        std::fs::write(self.leak(), text).expect("the leak");
        run_git(&self.root, &["add", "-A"]);
        run_git(&self.root, &["commit", "-qm", "x"]);
    }

    fn found_in(root: &Path, git: &Git) -> Result<BTreeSet<&'static str>, String> {
        Ok(scan(root, &Words::new(), git)?
            .into_iter()
            .map(|hit| hit.rule.name())
            .collect())
    }

    fn found(&self) -> BTreeSet<&'static str> {
        Self::found_in(&self.root, &Git::system()).expect("the scan runs")
    }

    fn refused(&self, why: &str) {
        let error = Self::found_in(&self.root, &Git::system()).expect_err("refused");
        assert!(error.contains(why), "{error}");
    }
}

#[test]
fn committed() {
    let repo = Checkout::new("scan-committed");
    repo.commit(&key());
    assert_eq!(repo.found(), set(&["AWS key"]), "committed");
}

#[test]
fn untracked_and_staged_before_any_commit() {
    let repo = Checkout::new("scan-unborn");
    std::fs::write(repo.leak(), key()).expect("the leak");
    assert_eq!(repo.found(), set(&["AWS key"]), "untracked");
    run_git(&repo.root, &["add", "-A"]);
    std::fs::remove_file(repo.leak()).expect("removed");
    assert_eq!(repo.found(), set(&["AWS key"]), "staged");
}

#[test]
fn deleted_in_the_worktree() {
    let repo = Checkout::new("scan-deleted");
    repo.commit(&key());
    std::fs::remove_file(repo.leak()).expect("removed");
    assert_eq!(repo.found(), set(&["AWS key"]), "deleted");
}

#[test]
fn deleted_from_the_index() {
    let repo = Checkout::new("scan-rm");
    repo.commit(&key());
    run_git(&repo.root, &["rm", "-q", NAME]);
    assert_eq!(repo.found(), set(&["AWS key"]), "rm");
}

#[test]
fn edited_clean() {
    let repo = Checkout::new("scan-edited-clean");
    repo.commit(&key());
    std::fs::write(repo.leak(), "clean\n").expect("clean");
    assert_eq!(repo.found(), set(&["AWS key"]), "HEAD's");
    run_git(&repo.root, &["add", "-A"]);
    assert_eq!(repo.found(), set(&["AWS key"]), "still HEAD's");
    run_git(&repo.root, &["commit", "-qm", "y"]);
    assert_eq!(repo.found(), set(&[]), "gone");
}

#[test]
fn edited_dirty() {
    let repo = Checkout::new("scan-edited-dirty");
    repo.commit("clean\n");
    assert_eq!(repo.found(), set(&[]), "clean");
    std::fs::write(repo.leak(), key()).expect("the leak");
    assert_eq!(repo.found(), set(&["AWS key"]), "dirty");
}

#[test]
fn skip_worktree() {
    let repo = Checkout::new("scan-skip");
    repo.commit(&key());
    run_git(&repo.root, &["update-index", "--skip-worktree", NAME]);
    std::fs::remove_file(repo.leak()).expect("removed");
    assert_eq!(repo.found(), set(&["AWS key"]), "skipped");
}

#[test]
fn sparse() {
    let repo = Checkout::new("scan-sparse");
    repo.commit(&key());
    run_git(&repo.root, &["sparse-checkout", "set", "--cone", "other"]);
    assert!(!repo.leak().exists(), "not checked out");
    assert_eq!(repo.found(), set(&["AWS key"]), "sparse");
}

#[test]
fn no_checkout_and_worktree() {
    let repo = Checkout::new("scan-clone");
    repo.commit(&key());
    let clone = repo.dir.path().join("clone");
    run_git(
        repo.dir.path(),
        &[
            "clone",
            "-q",
            "--no-checkout",
            &repo.root.to_string_lossy(),
            &clone.to_string_lossy(),
        ],
    );
    assert!(!clone.join(NAME).exists(), "not checked out");
    assert_eq!(
        Checkout::found_in(&clone, &Git::system()),
        Ok(set(&["AWS key"])),
        "clone"
    );
    let linked = repo.dir.path().join("linked");
    run_git(
        &repo.root,
        &["worktree", "add", "-q", &linked.to_string_lossy()],
    );
    assert_eq!(
        Checkout::found_in(&linked, &Git::system()),
        Ok(set(&["AWS key"])),
        "worktree"
    );
}

#[test]
fn symlinks_are_their_targets_text() {
    let repo = Checkout::new("scan-symlink");
    std::os::unix::fs::symlink("/".to_owned() + "home/someone/proj", repo.leak()).expect("a link");
    assert_eq!(repo.found(), set(&["home path"]), "untracked");
    run_git(&repo.root, &["add", "-A"]);
    run_git(&repo.root, &["commit", "-qm", "x"]);
    std::fs::remove_file(repo.leak()).expect("removed");
    assert_eq!(repo.found(), set(&["home path"]), "committed");
}

#[test]
fn a_symlink_is_never_followed() {
    let repo = Checkout::new("scan-follow");
    std::fs::write(repo.dir.path().join("outside.txt"), key()).expect("outside");
    std::os::unix::fs::symlink("../../outside.txt", repo.leak()).expect("a link");
    assert_eq!(repo.found(), set(&[]), "not followed");
}

#[test]
fn a_submodule_is_not_read() {
    let repo = Checkout::new("scan-submodule");
    repo.commit("clean\n");
    run_git(
        &repo.root,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{},sub", "1".repeat(40)),
        ],
    );
    assert_eq!(repo.found(), set(&[]), "a submodule");
}

#[test]
fn what_git_ignores_is_not_read() {
    let repo = Checkout::new("scan-ignored");
    std::fs::write(repo.root.join(".gitignore"), "docs/\n").expect("ignore");
    std::fs::write(repo.leak(), key()).expect("the leak");
    assert_eq!(repo.found(), set(&[]), "ignored");
    run_git(&repo.root, &["add", "-f", NAME]);
    assert_eq!(repo.found(), set(&["AWS key"]), "forced");
}

#[test]
fn git_variables_name_no_other_repo() {
    let repo = Checkout::new("scan-git-vars");
    let other = repo.dir.path().join("other");
    std::fs::create_dir(&other).expect("a folder");
    std::fs::write(other.join("theirs.txt"), "x\n").expect("a file");
    run_git(&other, &["init", "-q"]);
    run_git(&other, &["add", "-A"]);
    run_git(&other, &["commit", "-qm", "theirs"]);
    repo.commit(&key());
    std::fs::remove_file(repo.leak()).expect("removed");
    let git_dir = other.join(".git");
    let names = [
        ("GIT_DIR", git_dir.clone()),
        ("GIT_WORK_TREE", other.clone()),
        ("GIT_INDEX_FILE", git_dir.join("index")),
        ("GIT_OBJECT_DIRECTORY", git_dir.join("objects")),
        ("GIT_COMMON_DIR", git_dir),
    ];
    let env =
        std::env::vars_os().chain(names.map(|(name, path)| (name.into(), path.into_os_string())));
    // The scan reads the tree it was given, not GIT_DIR's clean one.
    assert_eq!(
        Checkout::found_in(&repo.root, &Git::new("git", env)),
        Ok(set(&["AWS key"])),
        "its own tree"
    );
}

#[test]
fn a_replaced_blob_is_still_read() {
    let repo = Checkout::new("scan-replace");
    repo.commit(&key());
    run_git(
        &repo.root,
        &["replace", &format!("HEAD:{NAME}"), "HEAD:kept.txt"],
    );
    std::fs::remove_file(repo.leak()).expect("removed");
    assert_eq!(repo.found(), set(&["AWS key"]), "replaced");
}

#[test]
fn a_blob_cut_short_fails() {
    let objects = ["a1".to_owned()];
    for (out, why) in [
        (&b""[..], "cannot be read"),
        (b"a1 blob 9", "cannot be read"),
        (b"a1 blob 9\nshort", "cut short"),
    ] {
        let error = walk::parse_blobs(out, &objects).expect_err("refused");
        assert!(error.contains(why), "{error}");
    }
}

#[test]
fn a_missing_blob_fails() {
    let repo = Checkout::new("scan-missing-blob");
    repo.commit("clean\n");
    run_git(
        &repo.root,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("100644,{},gone.txt", "1".repeat(40)),
        ],
    );
    repo.refused("cannot be read");
}

#[test]
fn an_unreadable_file_fails() {
    use std::os::unix::fs::PermissionsExt;
    let repo = Checkout::new("scan-unreadable");
    repo.commit("clean\n");
    std::fs::write(repo.leak(), "dirty\n").expect("edited");
    std::fs::set_permissions(repo.leak(), std::fs::Permissions::from_mode(0o000))
        .expect("unreadable");
    // Root reads anything: the case holds only for a user.
    if std::fs::read(repo.leak()).is_err() {
        repo.refused("cannot be read");
    }
    std::fs::set_permissions(repo.leak(), std::fs::Permissions::from_mode(0o644))
        .expect("readable");
}

#[test]
fn git_missing_or_failing_fails() {
    let repo = Checkout::new("scan-no-git");
    repo.commit("clean\n");
    let error = Checkout::found_in(
        &repo.root,
        &Git::new("/nonexistent/git", std::env::vars_os()),
    )
    .expect_err("no git");
    assert!(error.contains("git is not installed"), "{error}");
    std::fs::write(repo.root.join(".git/HEAD"), "broken\n").expect("broken");
    repo.refused("git ls-files failed");
}

#[test]
fn a_plain_tree_is_read_whole() {
    let dir = TestDir::new("scan-plain");
    std::fs::create_dir(dir.path().join("docs")).expect("a folder");
    dir.write("docs/a.txt", &key());
    std::os::unix::fs::symlink("docs", dir.path().join("link")).expect("a link");
    let read = walk(dir.path(), &Git::system()).expect("read");
    assert_eq!(
        read,
        [
            ("link".to_owned(), b"docs".to_vec()),
            ("docs/a.txt".to_owned(), key().into_bytes())
        ],
        "in os.walk's order"
    );
}

#[test]
fn a_missing_or_empty_dir_fails() {
    let dir = TestDir::new("scan-empty");
    for folder in [dir.path().join("absent"), dir.path().to_path_buf()] {
        assert!(
            walk(&folder, &Git::system()).is_err(),
            "{}",
            folder.display()
        );
    }
    run_git(dir.path(), &["init", "-q"]);
    assert!(
        walk(dir.path(), &Git::system()).is_err(),
        "an empty checkout"
    );
}

#[test]
fn this_repo_scans_clean() {
    let root = crate::repo::root();
    if !root.join(".git").exists() {
        return;
    }
    let read = walk(&root, &Git::system()).expect("read");
    for path in [
        "README.md",
        "CONTRIBUTING.md",
        "LICENSE",
        "THIRD_PARTY.md",
        ".github/workflows/ci.yml",
    ] {
        assert!(read.iter().any(|(found, _)| found == path), "{path}");
    }
    assert_eq!(
        scan(&root, &Words::new(), &Git::system()),
        Ok(Vec::new()),
        "clean"
    );
}

#[test]
fn unknown_args_are_refused() {
    for args in [&[][..], &["--no-deny"], &[".", "--deny"], &[".", "extra"]] {
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        assert_eq!(main(&args), Ok(ExitCode::from(2)), "{args:?}");
    }
}

/// A list that is there but unreadable fails closed, naming the file: a
/// Latin-1 list or one without read permission never scans clean.
#[test]
fn an_unreadable_deny_list_fails_closed() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TestDir::new("scan-deny-unreadable");
    let latin = dir.write_bytes("latin.txt", b"caf\xe9\n");
    let error = deny_words(Path::new(&latin)).expect_err("not UTF-8");
    assert!(error.contains(&latin), "{error}");
    let absent = dir.path().join("absent.txt");
    assert!(
        require_deny_words(Some(&latin), &absent, true).is_err(),
        "through OSS_DENY_FILE too"
    );
    let locked = dir.write("locked.txt", "zorblax\n");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).expect("chmod");
    // Root reads through 000: only a user that is refused can check it.
    if std::fs::read(&locked).is_err() {
        let error = deny_words(Path::new(&locked)).expect_err("no permission");
        assert!(error.contains(&locked), "{error}");
    }
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o600)).expect("chmod back");
}

/// A tracked name that is not UTF-8 is read under its own bytes: its
/// worktree copy is scanned, not skipped as missing.
#[test]
fn a_tracked_name_that_is_not_utf8() {
    use std::os::unix::ffi::OsStrExt;
    let repo = Checkout::new("scan-latin-name");
    let name = repo.root.join(std::ffi::OsStr::from_bytes(b"caf\xe9.txt"));
    std::fs::write(&name, "clean\n").expect("the file");
    run_git(&repo.root, &["add", "-A"]);
    run_git(&repo.root, &["commit", "-qm", "x"]);
    assert_eq!(repo.found(), BTreeSet::new(), "committed clean");
    std::fs::write(&name, key()).expect("a leak in the worktree");
    assert_eq!(repo.found(), set(&["AWS key"]), "the worktree copy");
    // A plain tree reads it too.
    std::fs::remove_dir_all(repo.root.join(".git")).expect("no repo");
    assert_eq!(repo.found(), set(&["AWS key"]), "a plain tree");
}
