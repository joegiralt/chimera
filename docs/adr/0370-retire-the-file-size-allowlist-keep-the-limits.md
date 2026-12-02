<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0370. Retire the file-size allowlist, keep the limits

- **Status:** Accepted (2026-12-02)
- **Deciders:** owner
- **Applies to:** `tools/file_size.py`, `tools/test_file_size.py`, the Justfile's `file-size`, `CONTRIBUTING.md` (Code rules), `CLAUDE.md`
- **Supersedes in part:** [0342](0342-short-files-full-names-and-move-only-refactors.md) decision 1, its allowlist and ratchet (`tools/file-size-allowlist.txt`, `FILE_SIZE_LOWER`)

## Context
ADR 0342 held the 15 `.rs` files then over 2,000 lines to an allowlist that could only go down, with a ratchet against the merge base. The big-file breakup emptied it: its last line went in ff9a9cb3 (2026-11-28), and on main 53a32629 the file holds only its header. An empty ratchet can only refuse a file the hard limit already refuses, yet `file_size.py` still carried its load, dump, lowering, five-way judge, merge-base check and rename follow. The owner approved retiring it with the 0.4.1 tooling batch on 2026-12-02.

## Decision
1. `tools/file_size.py` MUST warn for every tracked `.rs` file over 1,000 lines and fail for one over 2,000, with no list of exceptions: a file past 2,000 is split, never listed.
2. `tools/file-size-allowlist.txt` and `FILE_SIZE_LOWER` are gone and MUST NOT come back; a new exception needs a new ADR.
3. The rest of ADR 0342 stands: the two limits, test files under the same limits, the names ratchet and move-only refactors.

## Check
`just check-tools` runs `just file-size` (`python3 -I tools/file_size.py`) and `tools/test_file_size.py`, which asserts that 1,000 is silent, 1,001 warns and 2,001 fails.

## Alternatives considered
- Keep the ratchet with an empty list: about 100 lines of tooling and tests that can only say what the limit already says.
- Delete the check: the limits would drift back, the reason ADR 0342 gave for having one.

## Consequences
No firmware or bank change. ADR 0342's text and its index row still describe the allowlist; they stay as written, and the row is marked superseded in part. `tools/ratchet.py` stays for the names and lint baselines.

## Sources
ADR 0342; ff9a9cb3 (the allowlist's last line); chimera#46 (this change).
