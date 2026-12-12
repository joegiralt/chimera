<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0393. A dump request on a busy port queues; the same Part asked again runs on

- **Status:** Proposed (2026-12-11)
- **Deciders:** firmware (private #1042 items 3 and 4)
- **Applies to:** `chimera-core/src/ui/param_dump.rs` (`ParamDump::ask`, `pump`)
- **Would supersede in part:** [0301](0301-small-0-4-tickets-the-page-kept-the-parameter-dump-eds-text-both-ways.md), the dump's "A new request on a port replaces that port's walk."

## Context
ADR 0301's parameter dump keeps one walk a port, and a new request replaced it. Two controller habits lose answers:

- After a project load a controller asks for Parts 1 to 6 in one burst. Each request replaced the last, so only Part 6 was answered.
- A controller that asks again before the end message (a timeout shorter than DIN's 300–550 ms for a Sound) restarted the walk each time, and never heard the end.

## Decision
1. A request for the Part whose walk runs on that port MUST NOT restart it: the walk goes on to its end message. A load or an engine change still restarts it (ADR 0301).
2. A request for another Part while a walk runs MUST queue that Part on the port (`ParamDump::queued`, a `PartSet` a port). Each queued Part is answered once, after the walk under way, in Part order, each with its own end message.
3. ECHO off clears the walks and the queues (`ParamDump::silence`).

## Check
`midi_dump_test`: `a_burst_of_asks_answers_each_part` (the Part under way, then the rest in Part order, three ends) and `asking_again_still_gets_the_end`. Both fail on the replacing walk.

## Alternatives considered
- **A FIFO of requests:** keeps the asking order, but needs a length and a full rule; a set holds each Part once, in 1 B a port.
- **Restart on a repeat ask, rate-limited:** a timer for a case the walk already answers.
- **Document it:** the controller would still lose Parts 1 to 5 after a load.

## Consequences
- `MidiUi` grows by 8 B, 16,184 to 16,192 B measured on the host (`size_of`): one `PartSet` a port, each port's entry padded to its walk's alignment; in the AXI slot bank 2 builds.
- A controller asking for six Sounds on DIN waits about six walks (ADR 0301's 300–550 ms each).
- A Part asked again after its end message is answered again in full.

## Sources
ADR 0301; private #984, private #1042.
