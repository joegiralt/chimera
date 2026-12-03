<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0377. Run Miri over the unsafe code's host tests in the nightly CI

- **Status:** Accepted (2026-12-01, the owner's "yes to all, go with your recommendations" on chimera#10's Miri job)
- **Deciders:** owner (nightly CI), firmware (the parts)
- **Applies to:** `.github/workflows/ci.yml` (`heavy` matrix), `Justfile` (`miri`)

## Context
chimera#10 asked for Miri over the engine's unsafe code: ALGO's rows and the reverb's scratch are `MaybeUninit` invariants that audio goldens can't see. The audit on this branch ran it and found no UB (how it runs: ADR 0378). It took hours, not minutes. On the workstation:
- the engine lib took about 4 hours across four shards;
- `out_ring_test` took 91 minutes;
- the other stream tests took up to 10 minutes each;
- the rest took a few minutes.

Per-push jobs are capped at 45–120 minutes. The nightly `heavy` jobs are capped at 240 minutes (`timeout-minutes`), and a hosted job stops at 360 whatever that says.

## Decision
1. Miri MUST run in CI's nightly `heavy` matrix, not per push.
2. It MUST run as separate matrix parts (`just miri <part>`), each measured well under the job's 240 minutes. One job running everything would be cancelled every night.

## Check
The nightly matrix's six `miri …` jobs: a part that nears its cap shows in the job's time.

## Alternatives considered
- Per push. It lost: hours against 45–120 minute jobs, and the owner chose nightly.
- One nightly job. It lost: about 7 hours, past both the 240-minute timeout and the 360-minute hosted limit.
- A longer timeout. It lost: 360 is the ceiling, and the whole run doesn't fit it either.

## Consequences
The parts and their time on the workstation (this branch's Miri logs):

| part | runs | minutes |
|---|---|---|
| `modal-clears` | MODAL's two clear checks | ~66 |
| `modal` | the rest of `dsp::modal` | ~77 |
| `va` | `dsp::va` | ~64 |
| `dsp` | the rest of `dsp::`, DRUM aside | ~45 |
| `rest` | DRUM; the lib outside `dsp::`; `unsafe_paths_test`; the stream tests but `out_ring`; core's triple buffer, arena and scope | ~73 |
| `out-ring` | `out_ring_test` | ~91 |

- A hosted runner is slower per core than the workstation, which is why each part is kept under about 95 minutes rather than near 240. No runner timing exists yet; the first nights give it.
- A part that grows past about 150 minutes splits again.
- New tests join a part by its filter.

## Sources
chimera#10; ADR [0378](0378-miri-runs-on-riscv64-with-strict-provenance.md) (how Miri runs); ADR [0339](0339-the-code-gets-its-own-public-repo.md) (CI's jobs).
