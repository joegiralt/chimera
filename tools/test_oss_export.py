# Copyright (C) 2026 Joe Giralt
# SPDX-License-Identifier: GPL-3.0-or-later

"""oss_export's scan fails on each kind of leak and on private paths, and this
repo scans clean (standard library only). Every planted secret is built at
run time, so this file scans clean itself."""

import importlib.util
import os
import pathlib
import subprocess
import tempfile
import unittest
from unittest import mock

spec = importlib.util.spec_from_file_location(
    "oss_export", pathlib.Path(__file__).with_name("oss_export.py")
)
oss = importlib.util.module_from_spec(spec)
spec.loader.exec_module(oss)

ROOT = pathlib.Path(__file__).resolve().parent.parent
AT = "@"


def rules(path, data, words=frozenset()):
    return {rule for rule, _ in oss.scan_file(path, data, words)}


class Private(unittest.TestCase):
    def test_private_paths_stay_out(self):
        for p in (
            "reports/a.md",
            "research_notes/n.md",
            ".claude/projects/m/MEMORY.md",
            ".claude/settings.json",
            "a/.superpowers/ledgers/x.txt",
            "chimera.bin",
            "target/chimera.bk2",
            "tools/factory-sounds/private/p.toml",
            "docs/parity.md",
        ):
            self.assertTrue(oss.private(p), p)

    def test_public_paths_go_out(self):
        for p in (
            "README.md",
            "LICENSE",
            "chimera-engine/src/lib.rs",
            "docs/adr/0330-open-the-source-under-gplv3-with-0-4.md",
            "docs/superpowers/specs/2026-10-02-usb-console-design.md",
            "docs/superpowers/plans/2026-10-02-usb-console.md",
            "chimera-desktop/fuzz/seeds/read_wav/float32.wav",
        ):
            self.assertFalse(oss.private(p), p)


class Scan(unittest.TestCase):
    def test_clean_text(self):
        self.assertEqual(rules("a.rs", b"fn main() {}\n// emilie.o.gillet@gmail.com\n"), set())

    def test_each_leak(self):
        cases = {
            "email": f"mail me{AT}example.org\n",
            "home path": "/" + "home/someone/x\n",
            "private key": "-" * 5 + "BEGIN OPENSSH PRIVATE KEY" + "-" * 5 + "\n",
            "GitHub token": "gh" + "p_" + "a1" * 18 + "\n",
            "AWS key": "AK" + "IA" + "ABCDEFGHIJKLMNOP\n",
            "Slack token": "xo" + "xb-" + "1234567890abc\n",
            "API key": "sk-" + "ant-" + "x" * 30 + "\n",
            "secret assignment": "pass" + 'word = "' + "hunter2hunter2" + '"\n',
            "private address": "192." + "168.1.20\n",
            "local hostname": "ssh pi" + AT + "studio" + ".local\n",
            "agent path": "see /tmp/" + "claude-1000/x\n",
            "flattened home path": "projects/" + "-home-" + "someone-dev-x\n",
        }
        for rule, text in cases.items():
            self.assertIn(rule, rules("f.txt", text.encode()), rule)

    def test_private_paths(self):
        self.assertIn("private path", rules("reports/a.md", b"x\n"))
        self.assertEqual(rules("docs/a.md", b"x\n"), set())

    def test_a_docs_private_pages_and_paths(self):
        for note in ("~" + "/dev/designs/key.md\n", ".superpowers/" + "ledgers/a.txt\n"):
            self.assertEqual(rules("a.md", note.encode()), {"private note path"})
            self.assertEqual(rules("a.rs", note.encode()), set())
        for folder in ("artifact/", "code/" + "artifact/"):
            page = "https://claude.ai/" + folder + "B1ydzBo2\n"
            self.assertEqual(rules("a.md", page.encode()), {"private page"})
            self.assertEqual(rules("a.rs", page.encode()), set())

    def test_file_names_are_scanned(self):
        self.assertEqual(rules(f"notes/me{AT}example.org.txt", b"x\n"), {"email"})
        self.assertEqual(rules("a/" + "-home-" + "someone-x.txt", b"x\n"), {"flattened home path"})
        self.assertEqual(rules("a/zorblax.txt", b"x\n", {"zorblax"}), {"denied word"})

    def test_denied_words_from_the_deny_file(self):
        with tempfile.TemporaryDirectory() as d:
            f = pathlib.Path(d) / "deny.txt"
            f.write_text("# a comment\nZorblax\nsome-host\n")
            words = oss.deny_words(f)
            self.assertEqual(words, {"zorblax", "some-host"})
            self.assertTrue(oss.denied("met at some-host today", words))
            self.assertTrue(oss.denied("x.zorblax.com", words))
            self.assertFalse(oss.denied("some host", words))
            self.assertIn("denied word", rules("f.txt", b"ZORBLAX\n", words))
            self.assertEqual(oss.deny_words(pathlib.Path(d) / "absent.txt"), frozenset())

    def test_a_missing_deny_list_fails_loudly(self):
        with tempfile.TemporaryDirectory() as d:
            absent = pathlib.Path(d) / "absent.txt"
            with self.assertRaises(SystemExit) as e:
                oss.require_deny_words(env=str(absent), default=absent, allow_none=False)
            self.assertIn(str(absent), str(e.exception.code))
            # $OSS_DENY_FILE set but missing fails even with --no-deny.
            with self.assertRaises(SystemExit):
                oss.require_deny_words(env=str(absent), default=absent, allow_none=True)
            # No list anywhere: only an explicit --no-deny passes.
            with self.assertRaises(SystemExit):
                oss.require_deny_words(env=None, default=absent, allow_none=False)
            self.assertEqual(oss.require_deny_words(env=None, default=absent, allow_none=True), frozenset())
            f = pathlib.Path(d) / "deny.txt"
            f.write_text("zorblax\n")
            self.assertEqual(oss.require_deny_words(env=str(f), default=absent, allow_none=False), {"zorblax"})
            self.assertEqual(oss.require_deny_words(env=None, default=f, allow_none=False), {"zorblax"})

    def test_the_real_deny_list_when_present(self):
        words = oss.deny_words(oss.DENY_FILE)
        if not words:
            self.skipTest("no deny file: the rule is skipped")
        w = sorted(words)[0]
        self.assertIn("denied word", rules("f.txt", f"x {w} y\n".encode(), words))

    def test_binary_strings_are_scanned(self):
        blob = b"\x00\x01\xff" + b"/" + b"home/someone/x" + b"\x00\x02" + f"a{AT}example.org".encode() + b"\x00"
        got = rules("blob.bin", blob)
        self.assertIn("home path", got)
        self.assertIn("email", got)

    def test_data_files(self):
        self.assertIn("audio or bank data", rules("bank.syx", b"x"))
        self.assertIn("audio", rules("song.wav", b"RIFF"))
        self.assertIn("audio", rules("a/fuzz/seeds/w/big.wav", b"R" * 5000))
        self.assertEqual(rules("a/fuzz/seeds/w/tiny.wav", b"RIFF"), set())
        self.assertIn("sysex dump", rules("dump.bin", b"\xf0\x43\x00\x01\xf7"))


KEY = "AK" + "IA" + "ABCDEFGHIJKLMNOP\n"
NAME = "docs/leak.txt"


def run_git(root, *args):
    """git in the test's own repo, never one the caller's GIT_* names."""
    config = ["-c", "user.name=x", "-c", f"user.email=x{AT}example.org", "-c", "commit.gpgsign=false"]
    command = ["git", "-C", str(root), *config, *args]
    subprocess.run(command, env=oss.own_env(), check=True, capture_output=True)


class Checkout(unittest.TestCase):
    """A leak git would publish is found wherever the worktree hides it."""

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = pathlib.Path(folder.name) / "repo"
        (self.root / "docs").mkdir(parents=True)
        (self.root / "kept.txt").write_text("x\n")
        run_git(self.root, "init", "-q")
        self.leak = self.root / NAME

    def commit(self, text=KEY):
        self.leak.write_text(text)
        run_git(self.root, "add", "-A")
        run_git(self.root, "commit", "-qm", "x")

    def found(self, root=None):
        return {rule for rule, _ in oss.scan(root or self.root, frozenset())}

    def test_committed(self):
        self.commit()
        self.assertEqual(self.found(), {"AWS key"})

    def test_untracked_and_staged_before_any_commit(self):
        self.leak.write_text(KEY)
        self.assertEqual(self.found(), {"AWS key"})
        run_git(self.root, "add", "-A")
        self.leak.unlink()
        self.assertEqual(self.found(), {"AWS key"})

    def test_deleted_in_the_worktree(self):
        self.commit()
        self.leak.unlink()
        self.assertEqual(self.found(), {"AWS key"})

    def test_deleted_from_the_index(self):
        self.commit()
        run_git(self.root, "rm", "-q", NAME)
        self.assertEqual(self.found(), {"AWS key"})

    def test_edited_clean(self):
        self.commit()
        self.leak.write_text("clean\n")
        self.assertEqual(self.found(), {"AWS key"})
        run_git(self.root, "add", "-A")
        self.assertEqual(self.found(), {"AWS key"})
        run_git(self.root, "commit", "-qm", "y")
        self.assertEqual(self.found(), set())

    def test_edited_dirty(self):
        self.commit("clean\n")
        self.assertEqual(self.found(), set())
        self.leak.write_text(KEY)
        self.assertEqual(self.found(), {"AWS key"})

    def test_skip_worktree(self):
        self.commit()
        run_git(self.root, "update-index", "--skip-worktree", NAME)
        self.leak.unlink()
        self.assertEqual(self.found(), {"AWS key"})

    def test_sparse(self):
        self.commit()
        run_git(self.root, "sparse-checkout", "set", "--cone", "other")
        self.assertFalse(self.leak.exists())
        self.assertEqual(self.found(), {"AWS key"})

    def test_no_checkout_and_worktree(self):
        self.commit()
        clone = self.root.parent / "clone"
        run_git(self.root.parent, "clone", "-q", "--no-checkout", str(self.root), str(clone))
        self.assertFalse((clone / NAME).exists())
        self.assertEqual(self.found(clone), {"AWS key"})
        linked = self.root.parent / "linked"
        run_git(self.root, "worktree", "add", "-q", str(linked))
        self.assertEqual(self.found(linked), {"AWS key"})

    def test_symlinks_are_their_targets_text(self):
        target = "/" + "home/someone/proj"
        self.leak.symlink_to(target)
        self.assertEqual(self.found(), {"home path"})
        run_git(self.root, "add", "-A")
        run_git(self.root, "commit", "-qm", "x")
        self.leak.unlink()
        self.assertEqual(self.found(), {"home path"})

    def test_a_symlink_is_never_followed(self):
        outside = self.root.parent / "outside.txt"
        outside.write_text(KEY)
        self.leak.symlink_to("../../outside.txt")
        self.assertEqual(self.found(), set())

    def test_a_submodule_is_not_read(self):
        self.commit("clean\n")
        run_git(self.root, "update-index", "--add", "--cacheinfo", "160000," + "1" * 40 + ",sub")
        self.assertEqual(self.found(), set())

    def test_what_git_ignores_is_not_read(self):
        (self.root / ".gitignore").write_text("docs/\n")
        self.leak.write_text(KEY)
        self.assertEqual(self.found(), set())
        run_git(self.root, "add", "-f", NAME)
        self.assertEqual(self.found(), {"AWS key"})

    def test_git_variables_name_no_other_repo(self):
        other = self.root.parent / "other"
        other.mkdir()
        (other / "theirs.txt").write_text("x\n")
        run_git(other, "init", "-q")
        run_git(other, "add", "-A")
        run_git(other, "commit", "-qm", "theirs")

        def held():
            return {file: file.read_bytes() for file in other.rglob("*") if file.is_file()}

        before = held()
        names = {
            "GIT_DIR": other / ".git",
            "GIT_WORK_TREE": other,
            "GIT_INDEX_FILE": other / ".git/index",
            "GIT_OBJECT_DIRECTORY": other / ".git/objects",
            "GIT_COMMON_DIR": other / ".git",
        }
        with mock.patch.dict(os.environ, {name: str(path) for name, path in names.items()}):
            self.commit()
            self.leak.unlink()
            # The scan reads the tree it was given, not GIT_DIR's clean one.
            self.assertEqual(self.found(), {"AWS key"})
        self.assertEqual(held(), before)
        self.assertEqual(self.found(), {"AWS key"})

    def test_a_replaced_blob_is_still_read(self):
        self.commit()
        clean = self.root / "kept.txt"
        run_git(self.root, "replace", f"HEAD:{NAME}", f"HEAD:{clean.name}")
        self.leak.unlink()
        self.assertEqual(self.found(), {"AWS key"})

    def test_a_blob_cut_short_fails(self):
        for out, why in ((b"", "cannot be read"), (b"a1 blob 9", "cannot be read"), (b"a1 blob 9\nshort", "cut short")):
            with mock.patch.object(oss, "git", return_value=out), self.assertRaises(SystemExit) as refused:
                oss.read_blobs(self.root, ["a1"])
            self.assertIn(why, str(refused.exception.code))

    def test_a_missing_blob_fails(self):
        self.commit("clean\n")
        run_git(self.root, "update-index", "--add", "--cacheinfo", "100644," + "1" * 40 + ",gone.txt")
        self.assert_refused("cannot be read")

    def test_an_unreadable_file_fails(self):
        self.commit("clean\n")
        with mock.patch.object(pathlib.Path, "read_bytes", side_effect=PermissionError(13, "denied")):
            self.assert_refused("cannot be read")

    def test_git_missing_or_failing_fails(self):
        self.commit("clean\n")
        with mock.patch.object(oss.subprocess, "run", side_effect=FileNotFoundError):
            self.assert_refused("git is not installed")
        (self.root / ".git/HEAD").write_text("broken\n")
        self.assert_refused("git ls-files failed")

    def assert_refused(self, why):
        with self.assertRaises(SystemExit) as refused:
            self.found()
        self.assertIn(why, str(refused.exception.code))


class Walk(unittest.TestCase):
    def test_a_plain_tree_is_read_whole(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            (root / "docs").mkdir()
            (root / "docs/a.txt").write_text(KEY)
            (root / "link").symlink_to("docs")
            self.assertEqual(oss.walk(root), [("link", b"docs"), ("docs/a.txt", KEY.encode())])

    def test_a_missing_or_empty_dir_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            for folder in (pathlib.Path(tmp) / "absent", pathlib.Path(tmp)):
                with self.assertRaises(SystemExit):
                    oss.walk(folder)
            run_git(tmp, "init", "-q")
            with self.assertRaises(SystemExit):
                oss.walk(tmp)

    def test_this_repo_scans_clean(self):
        if not (ROOT / ".git").exists():
            self.skipTest("not a git checkout")
        files = {path for path, _ in oss.walk(ROOT)}
        for path in ("README.md", "CONTRIBUTING.md", "LICENSE", "THIRD_PARTY.md", ".github/workflows/ci.yml"):
            self.assertIn(path, files)
        self.assertEqual(oss.scan(ROOT), [])


if __name__ == "__main__":
    unittest.main()
