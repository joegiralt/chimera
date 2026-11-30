<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0355. Fresh pairs' generations lie 65,536 apart

- **Status:** Accepted (2026-11-30)
- **Deciders:** firmware (private #287)
- **Supersedes in part:** ADR 0312 ("`Generation::fresh()`: one past the last
  fresh pair's"). Its boot seed and the rest stand.

## Context
A listing's witness is a file's id, name and generation (ADR 0066). ADR 0312 starts
each fresh A/B pair one past the last, from a boot seed, so a file deleted and made
again is another generation. But saves count on by 1 too: a pair made at G and saved
once is at G + 1, which is where the next fresh pair starts. Make a project, save it,
list it, delete it and make it again under its name: the stale confirmation passed.

## Decision
`Generation::fresh` steps by `FRESH_APART`, 65,536. A fresh generation is never one
an earlier pair's saves reached, until a pair is saved 65,536 times, or as many pairs
are made, in one run. No format change; a pair's own saves count on by 1 as before,
and older firmware reads and writes the files both ways.

## Alternatives considered
- A unique token a file in its header: a format change for the same end.
- A step by a large odd constant: no repeat until 2^32 pairs, but the distance to the
  nearest earlier pair shrinks as pairs are made; 65,536 is plain to reason about.

## Consequences
The witness can be fooled only past the counts above, or by two boots' seeds and
counts meeting, which no confirmation outlives.

## Sources
ADR 0066, 0312; `chimera-engine/src/storage/frame.rs`,
`chimera-core/tests/project_confirm_test.rs`.
