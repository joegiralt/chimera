# 0341. The voice pool is twelve; the rings, DRUM groups and SYMP stay at their own numbers; D2 gives it room

- **Status:** Proposed (2026-11-25), accepted at merge
- **Deciders:** firmware (Phase 1 of the 12-voices plan, private #1036), for the owner's review

## Context
private #1036's plan (`12-voices-plan.md`, Phase 0 re-baseline on `a92c06116`) wants 12 voices for the Sounds that bill 523 or less. Memory came first: 4 more `Voice` are 26,784 B on the target and D2 had 3,360 B free (floor 1,024). Every change here is sound-identical: goldens bit-identical, no bill and no audio share moved.

## Decision
- **`MAX_VOICES` is 12.** `VoiceSet` is a `u16` (`VoiceBits`), asserted wide enough for the pool. MAX VOICES and RESERVE list 0 to 12, the new codes appended (disk codes 9 to 12: `disk_codes_v1.txt`, ADR 0216), and the six reserves may sum to 12. `Voicing`, the one value MODE, MAX VOICES and RESERVE share, is a `u16` (2 x 13 x 13 = 338 values no longer fit a byte); it takes the byte of padding `PartParams` had, still 20 B.
- **Three numbers are typed apart, never `MAX_VOICES`:** `STREAM_VOICES` 8 (the stream rings, SRAM4 and D2), `DRUM_GROUPS` 8 (ADR 0280), `SYM_SLOTS` 4. A streamed TAPE note may only take voices 0 to 7: `Allocator::pick_where` takes a `within: VoiceSet`, a streamed pick passes `VoiceSet::STREAMING`, as does the "behind a fade" search; a voice without a ring never gets a port.
- **Voices 8 to 11 are used only where 0.4 would have stolen or refused.** A pick takes a free voice 0 to 7 (round-robin, a `RoundRobin` that can only rest on one of them), then the dying voice nearest the end of its fade, as 0.4 had it, then a free voice 8 to 11, and only then the steal and refuse paths. What is proven: while at most eight voices are live or dying, the allocator's picks, slots, counts and costs equal 0.4's, under random notes, DRUM hits, releases, sheds, kills, re-costs, fades, caps and RESERVEs (`voice_alloc_differential_test` against 0.4's `voice_alloc.rs` and `voice_limit.rs` at a pool of eight, kept in `tests/baseline/v0_4`; the older pre-limits fixture runs the same walk). Past eight live voices the sound is new by design. Goldens (ORBIT's songs among them) hold bit for bit.
- **Beside a streamed source, plain notes prefer 8 to 11.** While any Part is set to a streamed TAPE source (`AdmitDoor::streams`, bank 2), a plain note, and a DRUM hit (`Allocator::pick_hit_at`), takes a free voice 8 to 11 first, then 0 to 7, leaving the rings' voices to streams; with no stream the order above applies unchanged. A streamed note may only take 0 to 7 (`VoiceSet::STREAMING`), and every ring, third slot and cursor is indexed by a `StreamVoice` (`TryFrom<VoiceIdx>`, 0 to 7), so a voice 8 to 11 cannot reach them by construction; `admit_stream`, `admit_mid` and `refresh_in` iterate stream voices only.
- **RAM:** `RECALL` and the tuning `BUF` move to AXI; the non-cacheable DMA window shrinks from 16 KB to 8 KB (the MPU region's size, the linker's `.ram_d2_dma` and its asserts; it holds the SAI rings 3,072 B and the card's staging 4,768 B, 7,840 B); `KNOBS`, `REGISTRY` and `FORMANT` move to ITCM, listed in `tools/itcm-residents.txt` (ITCM's new residents, as ADR 0286 asks) with `take_formant` and `zero_rings` taking `ItcmZeroed`.
- **Guards stay where they were** (D2 floor 1 KiB, AXI margin 32 KiB, ITCM margin 8 KiB; benches 4 KiB and 8 KiB): the move fits inside them, so no line moved.
- **Benches link at 12.** ALGO's kernel tables (kept at 8 kernels, `KERNEL_VOICES`) move to AXI; REPORT moves to AXI in every bench but ALGO's. The TAPE and STREAM rows keep their eight sources (`BENCH_SOURCES`).
- **Bank 1 and 2 do not grow.** The loops over 12 voices grew them; `#[optimize(size)]` on cold bank-1 and bank-2 admission and allocator functions (as ADR 0198's precedent) brought both back under their lines: bank 1 default 897,248 B and ORBIT 912,288 B, equal to 0.4's.

## Alternatives considered
- **A leased MODAL line (private #1089)**: costs 12 KB more than embedding at 12 voices with eight lines (plan section 3).
- **M5, moving `SLOT` to AXI**: AXI cannot hold it beside `RECALL` and `BUF` without superseding ADR 0087's margin.
- **Round-robin over all twelve**: moves note 9 onto voice 8's chip, so goldens change.

## Consequences
- Free after, release: D2 4,064 B (was 3,360), AXI above margin 4,208 B (17,768), ITCM above margin 2,048 B (8,256); ORBIT AXI 2,400 B above margin (15,960). Nothing is left for a feature in AXI or ITCM; D2 has 3,040 B above its floor.
- The editor's `ed describe` schema changes (the two lists); the kit's fixtures follow.
- Which Sounds reach 12 is the bill's: unchanged here.
- The bench screens' per-voice cells are narrower at 13 columns; the report text is exact. A per-voice cycle count is a `u16` there (the rows' arrays stay small on `algo_pages`' frame); one that overflows reads OVER, never 65,535.
- **Streams are eight, so are a TAPE Part's voices that stream.** MAX VOICES above 8 on a TAPE Part promises nothing more: its MAX VOICES focus band (shown for a TAPE Part with a source and a cap over 8, AUTO included; the UI cannot tell a streamed source from a RAM one) says `STREAMED NOTES MAX 8`. A chord of plain notes beside a streamed Part (and a RESERVE on it) no longer steals the streamed Part's voices while 8 to 11 are free; a plain note beside a stream may therefore sit on voices 8 to 11 whose filter chips are new.
- **Loudness.** The output trim is 1/sqrt(8) and unchanged, as changing it would change the sound: twelve voices of one Sound can sum about 1.8 dB hotter than eight, which the limiter catches.
- **The edge no order can close:** plain notes already held on 0 to 7 before a stream is set leave the streamed note nothing free there, so it can still steal one of them (or be refused under a RESERVE). 8 to 11 only help notes played after the source is set.

## Sources
`12-voices-plan.md` and `12-voices-phase0.md` (chimera-tester-designs); ADR 0025, 0087, 0198, 0251, 0262, 0266, 0280, 0286, 0306.
