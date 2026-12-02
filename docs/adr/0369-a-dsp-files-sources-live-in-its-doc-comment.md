<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0369. A DSP file's sources live in its doc comment, not in typed consts

- **Status:** Accepted (2026-12-02)
- **Deciders:** owner
- **Applies to:** `chimera-engine/src/dsp/va/{blep,combine,lbfm,osc,stability}.rs`, `chimera-engine/src/dsp/provenance.rs` (removed), `chimera-core/tests/va_{blep,combine,osc}_test.rs`, `chimera-core/tests/va_modes_test/loopfm_mode.rs`, `THIRD_PARTY.md`
- **Supersedes in part:** [0114](0114-a-curated-dsp-library-under-the-products.md) decision 4 (provenance as a type, per file) and decision 5's `Provenance::tier()`; [0118](0118-build-va-as-two-variable-wave-oscillators-an-operator-a-sub-and-stability.md) decision 5's `PROVENANCE` and "`dsp/provenance.rs` moves with them"

## Context
ADR 0114 (Proposed since 2026-10-08) would have every DSP module declare `pub const PROVENANCE: &[Provenance]` and a `PATENT` list, walked by a test and turned into each product's third-party notices. Two months on (counted on main 53a32629):
- five files declare them, all VA's (`blep`, `combine`, `lbfm`, `osc`, `stability`), plus a `GPL_CHECK` string in three of them;
- nothing but four tests reads them, and those check only that the lists are non-empty or name a citation;
- `Patent::Checked` is never built, and the `Permissive`, `Measured` and `OwnerExempt` variants 0114 names were never added;
- the file walk and the notice generator were never written; `THIRD_PARTY.md` is the notice, kept by hand.

Every other DSP file (MODAL, ALGO, the filters, the reverb, TAPE, DRUM) states its sources in its doc comment and in `THIRD_PARTY.md`. The ponytail audit for 0.4.1 asked the owner to roll 0114's types out or retire them; the owner retired them (2026-12-02). The owner's choice; no further reason given.

## Decision
1. A DSP file's sources (papers, data sheets, its own design, what was read and what was not, a technique's patent status) MUST be written in its `//!` doc comment, as prose. `THIRD_PARTY.md` stays the record that ships.
2. The crate MUST NOT carry `Provenance`, `Patent` or `PatentLine` (`dsp/provenance.rs` is removed), nor per-file `PROVENANCE`, `PATENT` or `GPL_CHECK` consts.
3. A technique published in the last 20 years still names its patent status in that comment ("patent: not checked"), as 0114 decision 6 proposes; nothing enforces it.

## Check
None; review only. A doc comment's sources can't be checked by a test without the file walk this retires. `THIRD_PARTY.md` is read at review.

## Alternatives considered
- **Accept 0114 decision 4 and roll it out:** a const, a file walk and a generator over the 202 files under `dsp/`, for metadata nothing in the firmware reads; only worth it if a plugin's notices must be generated, and then the generator can parse doc comments as easily.
- **Keep the five as they are:** one engine typed, every other in prose; two conventions, and tests that guard only their own presence.

## Consequences
- About 220 lines of types, consts and tests go for about 50 of doc comment; no firmware byte changes (LTO already dropped the unused consts), so bank 1 and bank 2 and the goldens are unchanged.
- The five files' citations, authorship notes, patent lines and clean-room notes move into their doc comments as prose.
- 0114's other decisions (the `chimera-dsp` crate, the curation rule, the exemption list) stay as they were, Proposed; a plugin that needs generated notices revisits decision 1 here.

## Sources
- ADR 0114, ADR 0118 (VA's code home).
- Ponytail audit for 0.4.1 (2026-12-02), owner question Q2; owner's ruling 2026-12-02.
