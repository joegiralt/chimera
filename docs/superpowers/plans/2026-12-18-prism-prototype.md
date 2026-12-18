<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<!-- Copyright (C) 2026 Joe Giralt -->

# PRISM host prototype Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Render the glassy bell pad, the brass stab and the breathy choir from PRISM-style lean tones into WAVs, for the owner's go/no-go by ear.

**Architecture:** A throwaway host module in chimera-utils (`prism/`), no firmware code. A tone is wave → 2-pole TPT SVF → amp envelope, with a pitch envelope and 2 LFOs; up to four tones a note are mixed, then sent through Chimera's real JunoChorus and reverb. Loops come from ALGO's tables or from harmonic recipes (vowels); attacks are generated from recipes, at most 150 ms.

**Tech Stack:** Rust, chimera-utils (host), `chimera_waves::render`, `chimera_core::dsp::chorus::JunoChorus`, `crate::devices::render_reverb`, `hound`.

**Spec:** `docs/superpowers/specs/2026-12-17-prism-design.md` (step 1 of its build order).

## Global Constraints

- Host only: nothing under chimera-engine, chimera-core or chimera-stm32 changes.
- Clean room: no code from the study clones (JDTools, gearmulator, mame, sound-carcass); our own TPT SVF and recipes.
- 48 kHz, f32. Never normalise a take; print each take's peak instead.
- Every run under `systemd-run --user --scope -p MemoryMax=4G`, cargo at `-j10` or less.
- No single-letter names except `x`/`y` for samples; files under 1,000 lines.
- Commits: terse, no type prefix, no attribution lines, author `4196348+joegiralt@users.noreply.github.com`.
- One-shot attacks at most 150 ms (7,200 samples).

## Review Focus

- High notes on a loop: no audible aliasing at C7 (loops band-limited to the note).
- Filter at its extremes (cutoff near 20 kHz, resonance at max): output stays finite, no NaN or runaway.
- Four tones on a loud chord: the take's peak is printed and a peak over 1.0 fails the run.
- The same key struck again while its attack still plays: both notes sound, the old one is not cut.
- A note released before a tone's envelope reaches sustain: it releases from where it is, with no jump.

---

### Task 1: The tone

**Files:**
- Create: `chimera-utils/src/prism/tone.rs`, `chimera-utils/src/prism/mod.rs`
- Modify: `chimera-utils/src/main.rs` (`mod prism;`)
- Test: `chimera-utils/src/prism/tone_test.rs` (`#[cfg(test)] mod tone_test;` in mod.rs)

**Interfaces:**
- Produces:
  - `pub enum Wave { Table(usize), Cycle(Vec<f32>), OneShot(std::sync::Arc<[f32]>) }` — `Table` is an index into `chimera_waves::RECIPES`; `Cycle` is one band-limited period of 256 samples rendered for the note; `OneShot` plays once at the rate it was rendered for its root note.
  - `pub enum FilterMode { Off, Lp, Bp, Hp }`
  - `pub struct Env { pub times_s: [f32; 4], pub levels: [f32; 4] }` — JD-style T1 L1 T2 L2 T3 SUSTAIN(levels[2]) T4 release to 0; `levels[3]` unused for amp.
  - `pub struct Lfo { pub rate_hz: f32, pub delay_s: f32, pub fade_s: f32, pub to_pitch_cents: f32, pub to_cutoff_oct: f32, pub to_amp: f32 }` (triangle only in the prototype)
  - `pub struct ToneParams { pub wave: Wave, pub coarse_st: f32, pub fine_cents: f32, pub level: f32, pub pan: f32, pub pitch_env: Env, pub pitch_env_cents: f32, pub filter: FilterMode, pub cutoff_hz: f32, pub reso: f32, pub filter_env: Env, pub filter_env_oct: f32, pub vel_to_cutoff_oct: f32, pub amp_env: Env, pub vel_to_amp: f32, pub lfos: [Lfo; 2] }`
  - `pub struct Tone` with `pub fn start(params: &ToneParams, note: u8, vel: f32) -> Tone`, `pub fn release(&mut self)`, `pub fn render(&mut self, out_l: &mut [f32], out_r: &mut [f32])` (adds into the buffers), `pub fn done(&self) -> bool` (amp env finished, or a one-shot played out).

- [ ] **Step 1: Write the failing tests** in `tone_test.rs`:
  - `table_sine_plays_at_pitch`: `Wave::Table(0)` (W1, a sine), note 69, filter Off, flat amp env; count rising zero crossings over 1 s → `(439..=441)`.
  - `low_lp_cuts_harmonics`: SAW table at note 45, Lp at 200 Hz reso 0 vs Off; energy above 2 kHz (difference of one-pole highpassed RMS) at least 24 dB lower with Lp.
  - `one_shot_gives_tone_back`: `OneShot` of 4,800 samples, sustain level 1; after rendering 4,800 + 64 samples `done()` is true while the key is still held.
  - `cutoff_sweep_is_smooth`: Lp on a sine at 110 Hz, filter env sweeping 6 octaves in 10 ms; the largest sample-to-sample step stays under 0.05.
  - `extremes_stay_finite`: cutoff 23 kHz and reso 1.0 on noise-like `Cycle` input for 2 s; every sample finite and below 8.0 in magnitude.
  - `early_release_has_no_jump`: release at 5 ms into a 50 ms T1; the largest step across the release sample is under 0.01.
- [ ] **Step 2: Run** `systemd-run --user --scope -p MemoryMax=4G cargo test -j10 -p chimera-utils prism::tone_test` — Expected: FAIL to compile (`Tone` not defined).
- [ ] **Step 3: Implement `tone.rs`.** Table read: linear interpolation in the mip `chimera_waves::render(&RECIPES[idx])` picks for the note (cache the 16 renders once in a `std::sync::OnceLock`). Filter: Zavalishin TPT SVF, `g = tan(π·fc/fs)`, `k = 2 − 2·reso·0.98`, cutoff clamped to `fs·0.45`, coefficients per sample (host prototype: no cost limit). Envelopes: linear segments in level, per sample. Pan: equal-power.
- [ ] **Step 4: Run** the same command — Expected: 6 passed.
- [ ] **Step 5: Commit** `git commit -m "PRISM prototype: the tone" -- chimera-utils/src/prism chimera-utils/src/main.rs`

### Task 2: Recipes: attacks and vowels

**Files:**
- Create: `chimera-utils/src/prism/recipe.rs`
- Test: `chimera-utils/src/prism/recipe_test.rs`

**Interfaces:**
- Consumes: `Wave` (Task 1).
- Produces:
  - `pub struct Partial { pub ratio: f32, pub level: f32, pub decay_s: f32 }`
  - `pub struct AttackRecipe { pub name: &'static str, pub partials: &'static [Partial], pub noise_level: f32, pub noise_bp_hz: f32, pub noise_q: f32, pub noise_decay_s: f32, pub len_s: f32 }`
  - `pub fn render_attack(recipe: &AttackRecipe, root_hz: f32) -> std::sync::Arc<[f32]>` — partials as decaying sines (partials above 20 kHz dropped), plus band-passed noise; peak scaled to 0.9 (recipes, not takes); a 2 ms cosine fade at the end.
  - `pub struct Formant { pub hz: f32, pub width_hz: f32, pub gain: f32 }`
  - `pub fn render_vowel(formants: &[Formant], note_hz: f32) -> Vec<f32>` — one 256-sample period: harmonic k's amplitude is the sum of Gaussians `gain·exp(−((k·f0 − hz)/width)²)`, only harmonics below 20 kHz; peak 0.9.
  - `pub fn render_breath(seed: u32) -> std::sync::Arc<[f32]>` — 2 s of white noise from `crate::stim::Rng`, peak 0.9; the tone's BP filter shapes it.
  - `pub fn render_harmonics(levels: &[(usize, f32)], note_hz: f32) -> Vec<f32>` — one 256-sample period from (harmonic, level) pairs, harmonics above 20 kHz dropped, peak 0.9; used for the bell's ring.
  - Constants: `pub const GLASS: AttackRecipe`, `pub const TINE: AttackRecipe` (bell strikes; partial ratios 1, 2.76, 5.40, 8.93 (a free bar's modes), retuned by ear); `pub const VOWEL_AH: [Formant; 3]` (730, 1090, 2440 Hz), `pub const VOWEL_OO: [Formant; 3]` (300, 870, 2240 Hz) — textbook averages for an adult voice, retuned by ear.
- [ ] **Step 1: Write the failing tests:** `attack_is_short` (`render_attack(&GLASS, 440.0).len() <= 7_200`), `attack_fades_to_silence` (last 64 samples' peak < 0.001), `vowel_peaks_at_first_formant` (`render_vowel(&VOWEL_AH, 110.0)`: of harmonics 1–12, the strongest is the 6th or 7th, nearest 730 Hz), `vowel_is_band_limited` (at note_hz 1,760 no harmonic above 20 kHz: the cycle's DFT bins above k = 11 are below −90 dB).
- [ ] **Step 2: Run** `... cargo test -j10 -p chimera-utils prism::recipe_test` — Expected: FAIL to compile.
- [ ] **Step 3: Implement `recipe.rs`.**
- [ ] **Step 4: Run** — Expected: 4 passed.
- [ ] **Step 5: Commit** `"PRISM prototype: attack and vowel recipes"`.

### Task 3: Notes, the three sounds and the phrases

**Files:**
- Create: `chimera-utils/src/prism/patch.rs`, `chimera-utils/src/prism/sounds.rs`
- Test: `chimera-utils/src/prism/patch_test.rs`

**Interfaces:**
- Consumes: `Tone`, `ToneParams` (Task 1); recipes (Task 2).
- Produces:
  - `pub struct Patch { pub name: &'static str, pub tones: Vec<ToneParams>, pub chorus: f32, pub reverb: f32 }` (sends 0..1)
  - `pub struct Phrase { pub name: &'static str, pub notes: Vec<(f64, u8, f32, f64)> }` (start s, note, velocity, length s), `pub len_s: f64` as a field too.
  - `pub struct Take { pub left: Vec<f32>, pub right: Vec<f32>, pub most_tones: usize, pub tones_per_block: Vec<usize> }` and `impl Take { pub fn tones_at(&self, at_s: f64) -> usize }` (live tones at the block holding `at_s`)
  - `pub fn play(patch: &Patch, phrase: &Phrase) -> Take` — each note starts every tone; each tone is dropped once `done()`; `most_tones` is the largest number of live tones at any block start (64-sample blocks). The dry sum goes to Chimera's `JunoChorus` (send `patch.chorus`) and to `crate::devices::render_reverb(ReverbType::Hall, …)` (send `patch.reverb`, its default knobs), returns added to the dry.
  - `pub fn bell_pad() -> Patch`, `pub fn brass() -> Patch`, `pub fn choir() -> Patch` and `pub fn phrases() -> Vec<(Patch, Phrase)>`, per the spec's table:
    - bell pad: A `OneShot(GLASS)` strike; B the ring: `Cycle(render_harmonics(&[(1, 1.0), (3, 0.5), (4, 0.35), (7, 0.2)], f0))` at +12 st, amp T1 5 ms then T3 1.2 s down to 0, so it gives its tone back; C and D SAW and SSAW ±7 cents, amp T1 1.5 s, Lp 800 Hz opening one octave over 3 s. Phrase: Cmaj9 held 3 s, then Amin9 3 s, velocity 0.8.
    - brass: A and B SAW ±6 cents; filter Lp 400 Hz, env +3.5 oct in 40 ms falling to +1.5 over 300 ms; pitch env −30 cents rising to 0 in 60 ms; vel_to_cutoff 1.5 oct. Phrase: eight stabs at 110 BPM on a C–Eb–F–G voicing, velocities 0.6–1.0.
    - choir: A `Cycle(VOWEL_AH)`, B `Cycle(VOWEL_OO)` −5 cents; LFO 1 5 Hz, delay 0.4 s, fade 0.8 s, 18 cents; C breath `OneShot` noise through Bp 1.8 kHz, q 0.5, amp T1 0.3 s. Phrase: Dm9 to G13 to Cmaj7, 2.5 s each.
- [ ] **Step 1: Write the failing tests:** `bell_hands_back_its_strike` (bell pad, one held note of 2 s: `take.tones_at(0.01) == 4` and `take.tones_at(0.2) == 3`: the strike has handed its tone back), `same_key_twice_keeps_both` (two strikes of note 60, 50 ms apart: energy in 50–100 ms is above the single strike's energy in 0–50 ms), `takes_stay_under_full_scale` (each of the three phrases: peak < 1.0).
- [ ] **Step 2: Run** `... cargo test -j10 -p chimera-utils prism::patch_test` — Expected: FAIL to compile.
- [ ] **Step 3: Implement `patch.rs` and `sounds.rs`.**
- [ ] **Step 4: Run** — Expected: 3 passed. If `takes_stay_under_full_scale` fails, lower the patch's tone levels (never normalise).
- [ ] **Step 5: Commit** `"PRISM prototype: the three sounds"`.

### Task 4: `prism-listen` and the listening page

**Files:**
- Modify: `chimera-utils/src/prism/mod.rs` (`pub fn run(args: &[String]) -> Result<(), String>`), `chimera-utils/src/main.rs` (`"prism-listen" => prism::run(rest).map(|_| true),`)

**Interfaces:**
- Consumes: `phrases()`, `play` (Task 3).
- Produces: `chimera-utils prism-listen OUTDIR` writes, per sound, `<sound>.wav` (stereo, 16-bit, 48 kHz) and `<sound>_<tone letter>.wav` for each tone soloed, then prints `<sound> peak <dBFS> most tones <n>` and one line `tone ns/sample <ns>` (host cost, best of five, informative only).

- [ ] **Step 1: Implement `run`** with `hound` as `beds.rs` does; fail with `Err` if any take's peak ≥ 1.0.
- [ ] **Step 2: Run** `systemd-run --user --scope -p MemoryMax=4G cargo run -j10 --release -p chimera-utils -- prism-listen ~/dev/reviews/prism-listen` — Expected: 3 full takes and their solo tones written; three peak lines below 0 dBFS; bell pad shows `most tones 4`.
- [ ] **Step 3: Listen** to the three takes and fix anything plainly broken (clicks, silence, aliasing) before the owner hears them.
- [ ] **Step 4: Commit** `"PRISM prototype: prism-listen"`.
- [ ] **Step 5: Publish a Listening Room artifact** (not code): one player per sound, and under each its solo tones, with one line per sound on what to listen for (thin sustains, the strike-to-ring seam, whether detune, LFOs and layering carry it). Ask the owner for go or no-go.
