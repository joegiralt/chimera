<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0395. An unsealed source that fails its check reads UNSEALED

- **Status:** Proposed (2026-12-11)
- **Deciders:** firmware (private #778, first point)
- **Applies to:** `chimera-engine/src/project/sources.rs` (`Absence::Unsealed`), `chimera-engine/src/project/streamed.rs` (`StreamFail::Unsealed`), `chimera-engine/src/project/streamed/load.rs` (`check`, `stream_sources`), `chimera-core/src/ui/source_cell.rs` (`UNSEALED`, `SourceNote::Unsealed`), `chimera-core/src/ui/view/source.rs`
- **Would supersede in part:** [0210](0210-a-hand-copied-source-is-checked-and-sealed-on-first-stream.md), "One that doesn't stays unsealed and refused (`READ FAILED`), as before."

## Context
A source too big for the pool streams from the card. A streamed load trusts the seal (the FAT read-only bit `put` sets once the file read back whole); an unsealed one, copied by hand, is hashed against its name first and sealed (ADR 0210). One whose samples don't hash stayed refused as a generic corrupt read: the SOURCE cell said `CARD READ FAILED` (cell `ERROR`), which reads as a card fault, not a bad copy.

The stream path is stricter than the RAM path in what it trusts: a whole load reads every byte and checks the file's CRC each time, so it never needs the seal; a stream reads only heads, so it needs the seal or the check.

## Decision
1. An unsealed source whose samples don't hash to its name MUST be absent as `Absence::Unsealed` (a project load) or noted `SourceNote::Unsealed` (the SOURCE cell's load), from `StreamFail::Unsealed`; never `ReadFailed`.
2. Its band MUST read `UNSEALED: RE-COPY` (`source_cell::UNSEALED`) and its cell `BAD FILE`. `put` over USB copies it again, checked and sealed.
3. It stays unsealed and unstreamed (ADR 0210): never sealed.

## Check
`tape_part_load_test` (`an_unsealed_damaged_file_doesnt_stream`) and `tape_source_cell_test` (`an_unsealed_damaged_file_doesnt_stream_from_the_cell`) assert the absence and the words.

## Alternatives considered
- **Read it as SOURCE MISSING (`Absence::Missing`, "damaged"):** true, but says nothing of the fix.
- **Read it whole, as RAM does:** too big for the pool, which is why it streams.

## Consequences
- Bank 1 may grow by the new arm and words (`view/source.rs`); measured with the batch's PR.
- Also in this change (private #617's leftover): a card error on a source's runs at pass 2 that is no fault now marks the source by its own reason (`NotFound` NOT ON CARD, `Corrupt` SOURCE MISSING, else READ FAILED), not the earlier pass's.

## Sources
ADR 0087, ADR 0106, ADR 0210; private #617, private #761, private #770, private #778.
