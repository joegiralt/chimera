<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<!-- Copyright (C) 2026 Joe Giralt -->

# PRISM Firmware (engine) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** PRISM, a playable 6th engine of up to four layered tones per Sound, in bank 2 behind a door, with its nine prototype sounds as factory Sounds, measured on the unit.

**Architecture:** A tone is a wave source (an ALGO table, a per-note loop period, or a live strike), a 2-pole SVF and block-rate envelopes and LFOs ramped per sample. `PrismEngine` holds four tones in the existing `EngineSlot` and bills each sounding tone; the allocator, stealing and chain are unchanged. Bank 1 gains only the engine and block variants, codes, specs and the door stub. The UI pictures (HOME "in time", WAVE picture), ALL editing, tone copy and the TONES readout are the next plan; this plan gives PRISM working pages in the standard frame so it is playable and testable.

**Tech Stack:** Rust (no_std in chimera-engine), the existing door, storage, map and factory-Sound machinery; host prototype in `chimera-utils/src/prism` as the sound reference.

**Spec:** `docs/superpowers/specs/2026-12-17-prism-design.md` (amended in Task 1). Sound reference: `chimera-utils prism-listen` (branch `prism-design`), approved by the owner's ear on 2026-12-21.

## Global Constraints

- Bank 1 is frozen: only the engine/block variants, disk codes, param specs and the door stub; its growth is measured and approved by the owner before merge (ADR 0198). `just check-bank1` must pass.
- Bank 2 keeps 8 KB free (`tools/bank2-budget.txt`); every PRISM function carries its own `.bank2_prism.*` link section, as NIMBLE's do.
- No sample data in flash and no reserved RAM: strikes play live from recipes; recipe loops are built per note into the voice (owner, 2026-12-22, replacing the 48 KB reservation).
- `Voice` does not grow: `PrismEngine` must not be larger than the largest engine today, and PRISM's settings live in the shared engine settings of Task 4b (`memory_budget_test.rs`, `snapshot_is_small`).
- No heap, no blocking, no allocation in the audio path; no `unsafe` without `// SAFETY:`.
- Every cutoff and level glides: coefficients and levels move per sample, never per block (owner rule, "filter never steppy").
- Clean room: no ported code; credit a known technique to its paper in a comment.
- Docs say "layered tones", never Roland's terms (LA, Linear Arithmetic, S+S) (owner, 2026-12-21).
- Disk codes and NRPN addresses are append-only and frozen once shipped (ADR 0216); goldens `disk_codes_v1.txt` and `nrpn_v1.txt` only grow.
- Files ≤ 1,000 lines (soft) / 2,000 (hard); no single-letter names except `x`/`y`; GPL SPDX header on every new file.
- Builds: `systemd-run --user --scope -q -p MemoryMax=4G … -j10`; at most four heavy builds at once.
- Commits: terse, no type prefixes, no Claude attribution, the GitHub noreply identity.

## Review Focus

- A held chord with a bell: once each strike plays out, the note's bill drops by one tone and a new note can take the room (no stuck bill, no early cut).
- A loop tone on the lowest and highest notes (MIDI 0 and 127) and with COARSE ±48: the per-note period stays finite and has no partial above 20 kHz.
- A Sound saved by this firmware loaded into one without PRISM: refused cleanly as needing newer firmware, never half-loaded; an old Sound loads unchanged.
- The filter swept by envelope, LFO and knob at full resonance: no zipper steps, no NaN, no runaway.
- The door closed (bank 2 missing or stale): a PRISM Part is silent and harmless, never a fault.

---

### Task 1: Amend the spec and record the decisions

**Files:**
- Modify: `docs/superpowers/specs/2026-12-17-prism-design.md`
- Create: `docs/adr/NNNN-prism-counts-voices-in-tones.md`, `docs/adr/NNNN-prism-attacks-play-live-from-recipes.md`
- Modify: `docs/adr/README.md`

- [ ] **Step 1:** Load the `adr` skill; take the next free numbers across every ref, PR and worktree.
- [ ] **Step 2:** In the spec, replace the 48 KB reservation and the AXI wave cache with: strikes play live from their recipe; recipe loops (harmonic sets, vowels) are built at note-on for the note's own pitch into the tone's period buffer in the voice; nothing is reserved. Correct "about 140 KB of AXI is free" to ADR 0341's figure (ORBIT 2,400 B above margin). Add the prototype finding: a loop rendered for another pitch moves its formants and can alias. Use "layered tones".
- [ ] **Step 3:** Write the ADRs, both `Accepted (2026-12-17)` / `Accepted (2026-12-22)` as the owner decided them:
  - Tone counting: a PRISM note bills its sounding tones; a strike hands its tone back when done; the allocator steals whole notes, released first; the allocator does not change.
  - Attacks: recipes played live, loops built per note, no sample data in flash or reserved RAM; recordings later from the card through TAPE's machinery.
- [ ] **Step 4:** `cargo run -q -p chimera-tools -- scan .` → clean. Commit `PRISM: spec amended, tone counting and live attacks recorded`.

### Task 2: Strike: an attack played live from its recipe

**Files:**
- Create: `chimera-engine/src/dsp/prism/mod.rs`, `chimera-engine/src/dsp/prism/strike.rs`
- Modify: `chimera-engine/src/dsp/mod.rs` (`pub mod prism;`)
- Test: `chimera-engine/tests/prism_strike_test.rs`, `chimera-utils/src/prism/firmware_test.rs`

**Interfaces:**
- Produces: `pub struct Partial { pub ratio: f32, pub level: f32, pub decay_s: f32 }`; `pub struct StrikeRecipe { pub partials: &'static [Partial], pub noise_level: f32, pub noise_hz: f32, pub noise_q: f32, pub noise_decay_s: f32, pub len_s: f32, pub gain: f32 }`; consts `GLASS`, `TINE`, `CHIFF`, `WOOD` with the prototype's values (`chimera-utils/src/prism/recipe.rs`); `pub struct Strike`; `Strike::start(recipe: &'static StrikeRecipe, note_hz: f32, seed: u32) -> Strike`; `Strike::render(&mut self, out: &mut [f32; BLOCK_SIZE])` (adds); `Strike::done(&self) -> bool`.
- Partials are phase accumulators read through ALGO's sine (`dsp::algo::kernel::run::sine`, made `pub(crate)`), each with a per-sample decay multiplier; the noise is a xorshift through Task 4's `Svf`. `gain` replaces the prototype's peak normalisation and is computed on the host by the test below, then written into the const.
- The live strike keeps its length at every pitch (the prototype shortened it by resampling; ruling recorded in the ledger).

- [ ] **Step 1: Write the failing tests** (`prism_strike_test.rs`):
  - `strike_is_finished_by_its_length`: GLASS at C4 is `done()` after `ceil(0.15 · 48000 / 64)` blocks and silent in its last 8 samples.
  - `strike_tracks_pitch`: GLASS's strongest partial at C5 is 2.0 ± 0.02 × that at C4 (zero-crossing count of the fundamental over the first 20 ms).
  - `no_partial_above_top`: at C8 with GLASS, partials whose `ratio × note_hz > 20 kHz` are skipped (energy above 20 kHz in a 4,096-point spectrum < −80 dB of the total).
  - and in chimera-utils `firmware_test.rs`: `strike_matches_prototype`: for each recipe at C4, correlation between `Strike` and `recipe::render_attack` ≥ 0.98 and peak within ±0.5 dB.
- [ ] **Step 2:** Run `cargo test -j10 -p chimera-engine --test prism_strike_test` → FAIL (module missing).
- [ ] **Step 3:** Implement `strike.rs`; compute each recipe's `gain` from the chimera-utils test's printed peak and write it in.
- [ ] **Step 4:** Run both tests → PASS.
- [ ] **Step 5:** Commit `PRISM: strikes played live from their recipes`.

### Task 3: Per-note loop periods

**Files:**
- Create: `chimera-engine/src/dsp/prism/period.rs`, `chimera-engine/src/dsp/prism/ifft.rs`
- Test: `chimera-engine/tests/prism_period_test.rs`, add to `chimera-utils/src/prism/firmware_test.rs`

**Interfaces:**
- Produces: `pub const PERIOD_LEN: usize = 256;` `pub type Period = [i16; PERIOD_LEN + 1];` (guard sample, as ALGO's `Table`); `pub enum LoopRecipe { Harmonics(&'static [(u8, f32)]), Vowel(&'static [Formant]) }`; `pub struct Formant { pub hz: f32, pub width_hz: f32, pub gain: f32 }`; consts `RING` (`[(1,1.0),(3,0.5),(4,0.35),(7,0.2)]`), `KEYS` (`[(1,1.0),(2,0.25),(3,0.06)]`), `RING_HIGH` (`[(1,1.0),(3,0.3)]`), `VOWEL_AH`, `VOWEL_OO` (prototype values); `pub fn build(recipe: &LoopRecipe, sounding_hz: f32, out: &mut Period)`.
- `build` fills a half-spectrum (harmonic `k` gets the recipe's level at `k · sounding_hz`, zero for `k · sounding_hz > 20 kHz` or `k > 127`), runs a 256-point real inverse FFT (`ifft.rs`, radix-2, in place on `[f32; 256]`, twiddles from ALGO's sine; cite Cooley–Tukey 1965), scales to peak 32,767 and writes the guard sample.

- [ ] **Step 1: Write the failing tests** (`prism_period_test.rs`):
  - `ifft_inverts_a_single_harmonic`: bin 3 at level 1 gives a cosine of 3 cycles, max error < 1e-4 of peak.
  - `vowel_follows_its_envelope_at_every_note`: for notes 36..=84, the strongest harmonic of a built `VOWEL_AH` period is the one where the formant envelope at `k · f0` is largest (the prototype's `vowel_keeps_its_formant_on_every_note`).
  - `nothing_above_top`: for `RING` at MIDI 127 + 48 st, every harmonic above 20 kHz is below −90 dB.
  - `extremes_are_finite`: MIDI 0 and 127 with every recipe give finite samples and peak 32,767.
  - in chimera-utils: `period_matches_prototype`: `build` vs `render_vowel` / `render_harmonics` at C3, C4, C5: correlation ≥ 0.999.
- [ ] **Step 2:** Run → FAIL.
- [ ] **Step 3:** Implement `ifft.rs` and `period.rs`.
- [ ] **Step 4:** Run → PASS. Note the host time of one `build` (`--release`, ignored timing test `period_build_cost`) in the ledger.
- [ ] **Step 5:** Commit `PRISM: loops built for each note's own pitch`.

### Task 4: The tone

**Files:**
- Create: `chimera-engine/src/dsp/prism/tone.rs`, `chimera-engine/src/dsp/prism/svf.rs`, `chimera-engine/src/dsp/prism/env.rs`, `chimera-engine/src/dsp/prism/lfo.rs`
- Test: `chimera-engine/tests/prism_tone_test.rs`

**Interfaces:**
- Consumes: `Strike`, `Period`, `build` (Tasks 2–3); `WaveId::table`, `mip_position`, `read`/`read_one` (`dsp/algo/waves.rs`, `kernel/run.rs`, made `pub(crate)`).
- Produces: `pub enum WaveSource { Table(WaveId), Loop(&'static LoopRecipe), Strike(&'static StrikeRecipe), Noise }` (`Noise` is the breath: white noise, xorshift seeded per note, shaped by the tone's own filter); `pub struct ToneSettings` (plain values decoded from the param blocks of Task 5: wave, coarse, fine, key follow, random, level, pan, pitch env, filter mode/cutoff/reso/key follow/vel/env depth, filter env, amp env, amp vel, key bias, two `LfoSettings`); `pub struct Tone`; `Tone::start(&mut self, s: &ToneSettings, note: u8, vel: f32, seed: u32)`; `Tone::release(&mut self)`; `Tone::render(&mut self, s: &ToneSettings, l: &mut [f32; BLOCK_SIZE], r: &mut [f32; BLOCK_SIZE])` (adds, equal-power pan); `Tone::sounding(&self) -> bool`; `pub struct Svf` (TPT, Zavalishin 2012) with `set(cutoff_hz, reso, mode)` targets reached by a per-sample linear ramp of `g` and `k` across the block.
- Envelope: JD-style 3 times + release, start level, per-sample linear ramp between block-rate targets; release starts from the current level. LFO: TRI, SAW, SQR, S&H, RND; delay, fade, key trigger; block rate, ramped.
- A `Loop` tone builds its period at `start` into its own `Period` field; a `Strike` tone stops sounding when its strike is done.

- [ ] **Step 1: Write the failing tests**, ported from `chimera-utils/src/prism/tone_test.rs`: `table_sine_plays_at_pitch`, `low_lp_cuts_harmonics`, `strike_gives_tone_back`, `cutoff_sweep_is_smooth` (largest sample-to-sample change of a held SAW while cutoff sweeps 100 Hz → 10 kHz in one block < 0.05), `extremes_stay_finite` (cutoff 20 kHz, reso 1.0, every mode, notes 0 and 127), `early_release_has_no_jump`, `noise_tone_is_band_limited_by_its_filter` (Noise through BP 1.8 kHz: energy below 300 Hz and above 10 kHz each < −20 dB of the band), plus `loop_tone_matches_prototype` in chimera-utils (each of the nine sounds' tones, solo, note 60, 1 s: correlation ≥ 0.98 with `prism::tone::Tone`).
- [ ] **Step 2:** Run `cargo test -j10 -p chimera-engine --test prism_tone_test` → FAIL.
- [ ] **Step 3:** Implement the four files.
- [ ] **Step 4:** Run → PASS. Record host ns per tone-sample (ignored `tone_cost` test, `--release`) in the ledger.
- [ ] **Step 5:** Commit `PRISM: the tone`.

### Task 4b: Engine settings share their bytes (chimera#133)

Owner, 2026-12-22: PRISM's tone settings do not fit beside the other engines' in every `ParamSnapshot` copy (at its 688 B guard, ~20 copies); a Sound uses one engine, so the engines' settings become one enum. Sound-identical refactor, before Task 5.

**Files:**
- Modify: `chimera-engine/src/params.rs` (`pub enum EngineParams { Algo(AlgoParams), Modal(ModalParams), Tape(TapeEngineParams), Va(VaParams), Drum }`; `ParamSnapshot` loses `engine`, `algo`, `modal`, `tape`, `va` and gains `engine_params: EngineParams`; `engine()` derives from the variant; `for_engine` builds the variant), each engine params file (a `pub const DEFAULT` replacing its non-const `Default` body, so neutral statics exist), every reader and writer the compiler names
- Create: `docs/adr/0413-engine-settings-share-their-bytes.md`
- Test: `chimera-core/tests/block_test.rs` (`snapshot_is_small` bound lowered), `chimera-core/tests/engine_params_test.rs`

**Interfaces:**
- Produces: `ParamSnapshot::algo(&self) -> &AlgoParams` (another engine's Sound reads `&AlgoParams::DEFAULT`), `algo_mut(&mut self) -> Option<&mut AlgoParams>` (`None` for another engine), the same for `modal`, `tape`, `va`; `block`/`block_mut` return `None` for another engine's blocks, so a Sound that stores a foreign block loads it as lossy and skips it.

- [ ] **Step 1:** ADR 0413, `Accepted (2026-12-22)` (owner), applies to `params.rs` and the engine params; MUST: one engine's settings per snapshot; foreign reads neutral, foreign writes refused.
- [ ] **Step 2: Failing tests:** `engine_params_test.rs`: `foreign_block_is_refused` (`block_mut(BlockRef::TapeEngine)` on an ALGO snapshot is `None`), `foreign_read_is_neutral` (`for_engine(Va).algo() == &AlgoParams::DEFAULT`), `engine_follows_its_params` (every `EngineType::ALL`); `snapshot_is_small` bound `<= 512`. Run → FAIL.
- [ ] **Step 3:** Implement; replace every field access with the accessors, deciding each foreign access by what it does today (a read of another engine's defaults stays a read; a write outside a decode is a bug to report in the ledger).
- [ ] **Step 4:** `just test` (full: goldens, factory blob, codecs) → green with no golden re-recorded; `just check` → green; record bank-1/bank-2 deltas and the new `ParamSnapshot`, `Voice`, D2 and AXI figures in the ledger.
- [ ] **Step 5:** Commit `Engine settings share their bytes (#133)`.

### Task 5: Params, blocks and storage

**Files:**
- Modify: `chimera-engine/src/params.rs` (`EngineType::Prism = 5`, ident `"PRISM"`, `ALL`, `PLAYABLE`, `label`, `fx_scale`), `chimera-engine/src/addr.rs` (`pub enum Tone { A, B, C, D }` with `ALL`, `nudged`; `BlockRef::PrismTone(Tone)`, `BlockRef::PrismMod(Tone)`; `ALL` grows to 42; `specs`, `in_sound`, `voice_reads`), `chimera-engine/src/storage/codes.rs` (disk codes 37–40 `TONE_A`…`TONE_D`, 41–44 `TMOD_A`…`TMOD_D`), `chimera-engine/src/storage/sound.rs` (`MAX_SOUND_COST`)
- Create: `chimera-engine/src/dsp/prism/params.rs`
- Test: `chimera-core/tests/prism_params_test.rs`; update `disk_codes_v1.txt`, `nrpn_v1.txt`, `sound_codec_test.rs`, `engines_test.rs`

**Interfaces:**
- Produces: `pub static PRISM_TONE_SPECS: [ParamSpec; 22]` with ids in this order: ON, WAVE, LOW, HIGH, LEVEL, PAN, COARSE, FINE, KEYF, RAND, F.MODE, CUTOFF, RESO, F.KEYF, F.VEL, F.ENV, A.ATK, A.DEC, A.SUS, A.REL, A.VEL, A.KEYB; `pub static PRISM_MOD_SPECS: [ParamSpec; 26]`: P.START, P.T1, P.MID, P.T2, P.T3, P.DEPTH, F.ATK, F.DEC, F.SUS, F.REL, then for L1 and L2: SHAPE, RATE, DELAY, FADE, KEYTRIG, PITCH, FILTER, AMP. Every spec `.ident()`-ed (`"T_WAVE"`…); CUTOFF, RESO, LEVEL, PAN, FINE modulatable (they reach Sound/ALL targets only, per spec). `ToneView`/`ToneViewMut` and `ModView`/`ModViewMut` `impl Block` as ALGO's `OpView`; `pub fn settings(p: &ParamSnapshot, tone: Tone) -> ToneSettings`.
- Defaults make a neutral PRISM Sound one SAW tone A, others off, so `Sound::neutral(EngineType::Prism)` plays.

- [ ] **Step 1: Write the failing tests** (`prism_params_test.rs`): `prism_round_trips_on_disk` (every param of every tone set off-neutral, encode, decode, equal); `tone_blocks_load_safely` (a record with an unknown PRISM param id keeps the base value; a PRISM Sound read by a build without code 37 is `NeedsNewerFirmware`); `neutral_prism_plays_one_saw`. Update `sparse_bound`: the PRISM worst is the new `most`; `MAX_SOUND_COST` becomes `most.next_multiple_of(16)` (ruling: the cap bounds a record, not RAM; it sizes no buffer in `src`).
- [ ] **Step 2:** Run `cargo test -j10 -p chimera-core --test prism_params_test --test sound_codec_test --test disk_codes_test --test nrpn_chart_test --test engines_test` → FAIL.
- [ ] **Step 3:** Implement; append the goldens (never edit existing lines).
- [ ] **Step 4:** Run → PASS; `just nrpn-guide` regenerates the chart docs.
- [ ] **Step 5:** Commit `PRISM: params and storage`.

### Task 6: The engine, its door and its bill

**Files:**
- Create: `chimera-engine/src/dsp/prism/engine.rs`
- Modify: `chimera-engine/src/dsp/engines.rs` (`SlotKind::Prism`, `EngineSlot` variant `Prism(PrismEngine) => rebuild_prism, init_prism;`, every dispatch method), `chimera-engine/src/bank2.rs` (`#[cfg(feature="bank2")] pub prism: PrismDoor` in `Bank2Door`), `chimera-stm32/build.rs` (an S6 `prism` group), `Justfile` (`check-door-placed` list gains `'dsp::prism::'`), every exhaustive match the compiler names (`voice/cost.rs`, `filter/kind.rs`, `instrument/*`, `console/ed/*`, desktop `factory_sounds/*`)
- Test: `chimera-engine/tests/prism_door_test.rs`, `chimera-core/tests/prism_bill_test.rs`, `memory_budget_test.rs`

**Interfaces:**
- Produces: `pub struct PrismEngine { tones: [Tone; 4], … }`; `#[repr(C)] pub struct PrismDoor { pub render: fn(&mut PrismEngine, &mut [f32; BLOCK_SIZE], &ParamSnapshot) }` following `NimbleDoor` (each fn its own `.bank2_prism.*` section); bank-1 stub `PrismEngine::render` fills zeros and deactivates when the door is closed. `note_on` starts every tone that is on and whose LOW..=HIGH holds the note. `PrismEngine::cost(&self, p: &ParamSnapshot) -> Cost` = `PRISM_BASE + TONE_COST × sounding tones + STRIKE_COST × sounding strikes`, consts in `chimera-engine/src/budget.rs` from Task 4's host timing scaled by ALGO's host/unit ratio (ruling), replaced in Task 9.
- The voice's mono `out` is the tones' L+R mix ×0.5 into the chain (PRISM pan reaches the chain's stereo stage in the next plan; ruling: the chain is mono per voice today).

- [ ] **Step 1: Write the failing tests:** `prism_door_test.rs`: `closed_door_is_silent`, `open_door_plays_a_note`; `prism_bill_test.rs`: `bell_bill_drops_when_the_strike_ends` (bell-pad Sound, one held note: cost at block 1 minus cost after 200 ms = `TONE_COST + STRIKE_COST`), `out_of_range_tone_costs_nothing` (tone B HIGH = 59, note 60 → B not sounding, not billed), `chord_steals_whole_notes` (fill the pool with a four-tone Sound; the next note frees one whole voice, released first); `memory_budget_test.rs`: `size_of::<PrismEngine>() <= size_of::<ModalEngine>()` and `Voice` still 6,760.
- [ ] **Step 2:** Run `cargo test -j10 -p chimera-engine --features bank2,test-support --test prism_door_test` and `cargo test -j10 -p chimera-core --test prism_bill_test --test memory_budget_test` → FAIL.
- [ ] **Step 3:** Implement. If `PrismEngine` does not fit, stop and ask the owner (spec).
- [ ] **Step 4:** Run → PASS; `just check-firmware` and `just test-bank2` pass; write the bank-1 and bank-2 deltas into the ledger.
- [ ] **Step 5:** Commit `PRISM: the engine behind its door`.

### Task 7: Pages, tone select and map

**Files:**
- Create: `chimera-core/src/ui/block_registry/prism.rs`
- Modify: `chimera-core/src/ui/block_registry.rs` (`FIXED` gains `PRISM_CHAIN`), `chimera-core/src/ui/block_def.rs` (`SlotBinding::SelectedTone(ParamId, Half)`, `SelectTone`), `chimera-core/src/ui/input.rs` (MIX + −/+ steps A–D when the page edits a tone, wrapping, as pads do), `chimera-core/src/ui/view/hints.rs` (`TONE_HINT = &[Gesture("MIX + -/+", "TONE")]`), `chimera-core/src/ui/nav/part_chain.rs`, `chimera-core/src/console/ed/schema.rs`, `chimera-engine/src/midi_map/{mod,builtin}.rs` (`Mappable::live/engine` for the tone blocks; `ENV` grows to 6 engines), `chimera-utils/src/engine_maps.rs` (`ENGINES` 6, `own(Prism)`: per tone WAVE, LEVEL, PAN, COARSE, FINE, CUTOFF, RESO, F.ENV, A.ATK, A.REL = 40 rows, tone-major; plus the Sound rows the other maps share), `chimera-tools/src/factory_zip.rs` (`ENGINE_MAPS` 6), `docs/guide/MIDI.md`
- Test: `chimera-core/tests/prism_pages_test.rs`, the map tests in `engine_maps.rs`, `screen_golden_test.rs`

**Interfaces:**
- Chain bar `TONES · FLT · AMP · MOD`; TONES sub-pages `HOME · WAVE · PITCH · FILTER · AMP · LFO` with six cells each: HOME TONE, WAVE, LEVEL, LOW, HIGH, PAN; WAVE TONE, WAVE, COARSE, FINE, KEYF, RAND; PITCH P.START, P.T1, P.MID, P.T2, P.T3, P.DEPTH; FILTER F.MODE, CUTOFF, RESO, F.KEYF, F.VEL, F.ENV; AMP A.ATK, A.DEC, A.SUS, A.REL, A.VEL, A.KEYB; LFO (L1 then L2 via the page's second tab) SHAPE, RATE, DELAY/FADE, PITCH, FILTER, AMP. Pictures use the existing `Adsr`/`OpEnv` viz for now (the next plan replaces HOME's and WAVE's).

- [ ] **Step 1: Write the failing tests:** `prism_pages_test.rs`: `every_tone_param_is_on_a_page` (each spec id of both tables reachable from some cell), `mix_steps_tones_and_wraps` (A→B→C→D→A), `tone_hint_shows_on_tone_cells`; map: the existing `factory_ccs_are_free`, `each_map_loads_and_every_row_plays`, `guide_tables_are_current` over six engines; new golden `prism_home` in `screen_golden_test.rs`.
- [ ] **Step 2:** Run `cargo test -j10 -p chimera-core --test prism_pages_test` and `cargo test -j10 -p chimera-utils engine_maps` → FAIL.
- [ ] **Step 3:** Implement; `just engine-maps` regenerates the maps; record the golden with `GOLDEN_RECORD=1` and look at the PNG (`just screens`) before accepting it.
- [ ] **Step 4:** Run → PASS; `just desktop`: select PRISM on a Part, play, turn every cell, step tones.
- [ ] **Step 5:** Commit `PRISM: pages, tone select and map`.

### Task 8: The nine factory Sounds

**Files:**
- Create: `tools/factory-sounds/prism.toml`
- Modify: `chimera-desktop/src/factory_sounds/{build.rs,source.rs}` (`SOUND_FILES` gains `prism.toml`; the PRISM branch)
- Test: `chimera-desktop/tests/factory_sounds_test/*` (gates run over every file), `chimera-utils/src/prism/firmware_test.rs`

**Interfaces:**
- Nine Sounds from `chimera-utils/src/prism/{sounds,classics}.rs`, translated value for value into frozen idents: BELL PAD, BRASS, CHOIR, DIGI PIANO, PAN FLUTE, VOICE STAC, SOUNDTRACK, MALLET, PLUCK BASS; ids from S9100301. Each keeps its prototype chorus and reverb sends.

- [ ] **Step 1: Write the failing test** `factory_matches_prototype` (chimera-utils): each factory Sound rendered through the full instrument with its prototype phrase vs `prism-listen`'s take: correlation of the mono sums (L+R; the chain is mono per voice until the next plan) over the first 2 s ≥ 0.9, Noise tones excluded from the correlation and checked by RMS only, and RMS within ±1.5 dB (the chain's own filter and VCA sit in the firmware path; a larger gap is a finding for the ledger, not a retune).
- [ ] **Step 2:** Run → FAIL.
- [ ] **Step 3:** Write `prism.toml` and the PRISM branch; `just factory-sounds`.
- [ ] **Step 4:** Run the test and `cargo test -j10 -p chimera-desktop --test factory_sounds_test` (loudness, limiter, click, aliasing, tail gates) → PASS.
- [ ] **Step 5:** Commit `PRISM: nine factory Sounds`.

### Task 9: Measure on the unit

**Files:**
- Modify: `chimera-stm32/src/bench*.rs` (a PRISM row: 1 tone SAW+LP, 1 loop tone, 1 strike, 4-tone note), `chimera-engine/src/budget.rs` (`PRISM_BASE`, `TONE_COST`, `STRIKE_COST` measured), `tools/bank1-budget.txt`, `tools/bank2-budget.txt`
- Test: `chimera-core/tests/prism_bill_test.rs` (values), `just accept-scene`

- [ ] **Step 1:** `just flash-bench prism` (bench build, 0x08020000 only, never `--no-default-features`, no timeout around the update); read `bench` on the console; record cycles per tone kind.
- [ ] **Step 2:** Set the costs as ADR 0274 bills (ceil(1.1 × reading) − overhead); update `prism_bill_test` expectations; run it → PASS; `just accept-scene` → PASS. Record in the ledger how many four-tone notes rev V and rev Y afford (goal: 8–10 on rev V).
- [ ] **Step 3:** If a tone costs over 180 cycles, stop and report to the owner with the readings before any rewrite.
- [ ] **Step 4:** Bank-1 and bank-2 deltas from the shipping (ORBIT) build into the budget files with the ADR names; **stop and ask the owner to approve the bank-1 growth**.
- [ ] **Step 5:** Commit `PRISM: measured on the unit`.

### Task 10: Unit end-to-end

- [ ] **Step 1:** Flash the shipping build; check the Part's MIDI channel; set a Part to PRISM and load each factory Sound by program change.
- [ ] **Step 2:** Play each prototype phrase over MIDI, record from the MOTU (capture 6–7), check every page and knob over the console.
- [ ] **Step 3:** Put the nine unit takes beside the prototype takes in the listening artifact (not normalised) for the owner's ear.
- [ ] **Step 4:** Ledger: findings, voice counts, bank deltas. Commit nothing new unless a finding is fixed (each with its failing test first).

## Not in this plan (the next one)

HOME "in time" picture, WAVE page picture with FAMILY knob and `ONE-SHOT · GIVES ITS TONE BACK WHEN DONE` tag, ALL editing with four-bar cells, tone copy on a MIX hold with its hint, the `N OF M TONES` readout, stereo pan into the chain, the guide page with annotated screenshots, an ALL-edit ADR.
