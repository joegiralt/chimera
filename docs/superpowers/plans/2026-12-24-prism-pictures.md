<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<!-- Copyright (C) 2026 Joe Giralt -->

# PRISM Pictures, ALL and Tone Copy Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** PRISM's tone pages look the way the owner chose in the mockups: HOME draws the tones "in time", WAVE has FAMILY and a picture of the wave, ALL edits every tone at once, a MIX hold copies a tone, and a PRISM Part reads its voices as `N OF M TONES`. All of it goes on branch `prism-firmware` (PR #136) before it merges.

**Architecture:** Every picture, cell word, turn and gesture is bank 2's code, in a new `chimera-core/src/ui/prism/` module that `bank2.x` links in an S6 group of its own. Bank 1 reaches it through one new `notes::Ask::Prism` variant of the existing UI door. Bank 1 gains only generic stubs: one outer variant each in `View`, `SlotBinding` and `VizType`, each with one door arm. Task 1 pays for those stubs by moving the previous plan's tone-select arms (+368 B) behind the same door. Nothing in the audio path changes, except that `formant_views_into` publishes a sounding-tone count and Task 8 adds ALL's matrix offsets.

**Tech Stack:** Rust no_std (chimera-core, chimera-engine), embedded-graphics through `tape_strip::Paint`, the screen-golden harness, `chimera-utils annotate-shots`.

**Spec:** `docs/superpowers/specs/2026-12-17-prism-design.md` ("### UI (owner picks from the mockups, 2026-12-17)"). The approved mockups are the visual authority: `.superpowers/brainstorm/282413-1797520691/content/prism-overview.html` (card C "In time"), `prism-wave.html` (card A "FAMILY + WAVE knobs") and `prism-palette.html` (card A "ALL on every tone page"). Previous plan: `docs/superpowers/plans/2026-12-22-prism-firmware.md`, with its rulings in the fix pass's `ledger-final.md` (the reviews folder beside the clone, not committed).

**Ledger:** `prism-pictures/ledger.md` in the reviews folder beside the clone (durable, not committed; never under /tmp).

## Global Constraints

- **Bank 1 is frozen (ADR 0198).** Drawing code and page logic go to bank 2 behind PRISM's door. Bank 1 gains only door stubs. The baseline is bank 1 at 6848f3d8 on every set, measured with `CHIMERA_STAMP_CLEAN=1 just bank-measure`. Each task records its delta and the running total against that baseline. **If the running total is above 0 B on any set at the end of a task, STOP** and ask the owner, giving exact bytes per set and per symbol. Lines in `tools/bank1-budget.txt` are not raised without that OK.
- **Bank 2 grows only inside its lines, or with a ruling under ADR 0415's mechanism.** Any growth needs its own raise and its own ADR (Task 10). S4–S5 has 576 B on `orbit`, so new groups go to S6 (`chimera-stm32/build.rs`). `check-door-placed` must cover every new module.
- **Closed door:** with bank 2 closed, a PRISM Part stays on `PRISM_CLOSED_CHAIN`, its header reads UPDATE, and it never faults. Every `bank2::prism` stub returns its closed answer (`None`, `false` or nothing drawn).
- **Lint ratchets (ADR 0348):** new files get 0 casts, 0 panics, 0 wildcards and 0 same-bodied arms in `tools/*-baseline.txt`, and no total may rise. `just clippy` runs them. Ident ratchet: no single-letter names except `x`/`y`.
- **Files:** a GPL SPDX header on every new file. Soft limit 1,000 lines, hard limit 2,000. No `unsafe` without `// SAFETY:`. No heap, no blocking, no allocation in the audio path.
- **Glides:** every parameter change is lerped in the UI and never snaps. Pictures draw from the page's animated slot values, as `strip_params` does.
- **Screen goldens** are re-recorded deliberately, one named case at a time (`GOLDEN_RECORD=1`). Compare each new screen's PNG to its mockup card and record what differs in the ledger. Task 11 shows every pair to the owner in an Artifact.
- **Hints:** every MIX combo or hold shows its hint when its cell is touched (memory "hidden gestures need hints"). Each hint's width is pinned to `theme::CONTENT_W` by a test.
- **Codes:** disk codes and NRPN addresses are append-only (ADR 0216). `disk_codes_v1.txt` and `nrpn_v1.txt` only grow. The mod matrix reaches whole-Sound targets and ALL, never single tones (spec, "MIDI map and storage").
- **Words:** the docs say "layered tones", never LA, Linear Arithmetic or S+S. Use full-word labels where they fit.
- **Builds:** every cargo, just or script run goes under `systemd-run --user --scope -q -p MemoryMax=4G … -j10` (or less), with at most four heavy builds at once. No new Python; quick scripts are Ruby. Never `git stash`.
- **Commits:** terse, plain, with no type prefixes and no attribution. Author: the GitHub noreply identity (check `git config user.email` first).
- **Out of scope:** stereo pan into the chain. The voice keeps its mono `(L+R)·0.5` mix (previous plan, Task 6 ruling). PAN still sits on HOME and is drawn nowhere.

## Review Focus

- **ALL at a range end.** One on tone's CUTOFF sits at its maximum and ALL is turned up: nothing moves. Turned down, every on tone moves by the same number of steps. Turning up then back down restores every tone's value exactly. Pinned by Task 5's `all_stops_at_the_first_end_and_keeps_differences`.
- **ALL with zero or one tone on.** With no tone on, every ALL cell reads `—`, turns do nothing, no bars are drawn and nothing faults. With one tone on, ALL moves that tone as its own page would. Pinned by Task 5's `all_with_no_tone_on_is_inert` and `all_with_one_tone_is_that_tone`.
- **A carry cut short.** A page change, a Part change, a program change, another key, or MIX let go on the source tone all write nothing. Copying onto an off tone turns it on. Pinned by Task 6's `carry_cancels_cleanly` and `copy_onto_an_off_tone_turns_it_on`.
- **Pictures at extremes.** Every envelope time at 0 and at its maximum (A.REL 60 s), LEVEL 0, every tone off, every wave in turn: the drawing stays inside the band with finite coordinates, off tones are absent, and nothing panics. Pinned by Task 2's `in_time_is_bounded_at_extremes` and Task 3's `every_wave_draws_inside_the_band`.
- **Old firmware and a closed door.** A Sound with a TONE_ALL route loads on a build without code 45 as an unknown destination does today. A PRISM Part with ALL selected, or mid-carry, when the door is closed or the Part changes, is harmless. Pinned by Task 8's `tone_all_route_on_old_firmware` and Task 1's `closed_prism_part_is_on_the_closed_chain`.

---

### Task 1: PRISM's UI door, paid for by moving the tone arms

The previous plan's Task 7 put +368 B of tone-select arms in bank 1 (ledger ruling 96). Here they move behind one door entry, and the generic stubs that later tasks need go in, so that later tasks change bank 2 only.

**Files:**
- Create: `chimera-core/src/ui/prism/mod.rs` (the door's `Ask`, `ask_in`, shared types), `chimera-core/src/ui/prism/select.rs`, `chimera-core/src/ui/prism/hints.rs`
- Modify:
  - `chimera-core/src/ui/notes.rs`: `Ask::Prism(crate::ui::prism::Ask<'a>)`, one arm.
  - `chimera-core/src/bank2.rs`: `pub(crate) mod prism` holds the stubs. One `#[inline(never)] fn ask`, as `bank2::feel` has.
  - `chimera-core/src/ui/block_def.rs`: `SlotBinding::Prism(PrismCell)` replaces `SlotBinding::SelectTone`, and `edits_tone()` stays.
  - `chimera-core/src/ui/view.rs` and `view/hints.rs`: `View::Prism(PrismCell)` replaces `View::SelectTone`, and `TONE_NAMES` and `TONE_HINT` move to `ui/prism/hints.rs`.
  - `chimera-core/src/ui/input.rs`: the TONE turn and MIX + −/+ arms become stub calls.
  - `chimera-core/src/ui/edits.rs` (`select_tone`), `chimera-core/src/ui/mod.rs` (`sel_tone` becomes `prism: PrismUi`), `chimera-core/src/ui/page_state.rs` (`ctx.tone` becomes `ToneSel`).
  - `chimera-engine/src/dsp/algo/engine.rs`: `FormantView` gains `pub tones: u8` in its padding byte, and the size assert stays 52.
  - `chimera-engine/src/instrument/render.rs`: `formant_views_into` adds each PRISM voice's `prism_tones` to its Part's view.
  - `chimera-core/src/ui/view/notes.rs`: `voices_note` passes the frame's `&FormantViews` to `part_voices::Ask::Streams`.
  - `chimera-stm32/build.rs`: a new S6 group `prism_ui`, text and rodata of `*12chimera_core2ui5prism*`.
  - `Justfile`: `check-door-placed` gains `'ui::prism::'`.
- Test: `chimera-core/tests/prism_ui_door_test.rs` (new), `prism_pages_test.rs`, `screen_golden_test.rs` (no case changes).

**Interfaces:**
- Produces:
  - `pub enum ToneSel { One(Tone), All }` with `next()` and `prev()` (wrapping A→B→C→D→ALL→A), `nudged(delta: i8)` (stops at the ends), `tone(self) -> Option<Tone>`, `letter(self) -> &'static str`.
  - `pub struct PrismUi { pub sel: ToneSel }`. Tasks 5 and 6 add fields.
  - `pub enum PrismCell { Tone, All(ParamId, Half) }`. Task 3 adds `Family` and `Wave`. Bank 1's resolve of `SelectedTone` is the only ALL arm: `Some(tone)` gives the tone's `Param`, and `ToneSel::All` gives `View::Prism(PrismCell::All(id, half))`. Until Task 5, an ALL cell reads `—` and ignores turns.
  - The door: `pub(crate) enum prism::Ask<'a>` with `Words { cell: PrismCell, ctx: &'a ViewCtx, sound: &'a ParamSnapshot, out: &'a mut Option<CellWords> }`, `Turn { ui: &'a mut UiState, cell: PrismCell, delta: i8, out: &'a mut bool }` and `Keys { ui: &'a mut UiState, keys: ToneKeys, out: &'a mut bool }`.
  - `pub struct ToneKeys { pub mix_down: bool, pub minus: Edge, pub plus: Edge, pub other: bool, pub now: Ms }`, where `Edge` is `Up`, `Pressed`, `Held` or `Released`, built from the presses `input.rs` already reads.
  - `pub struct CellWords { pub label: FmtBuf, pub value: FmtBuf, pub hint: Option<Hint> }`.
  - Bank-1 stubs: `bank2::prism::words(cell, ctx, sound) -> Option<CellWords>`, `bank2::prism::turn(ui, cell, delta) -> bool` and `bank2::prism::keys(ui, keys) -> bool` (true means bank 2 took it).
- The generic rule for later tasks: a new `PrismCell`, `PrismPicture` or `prism::Ask` variant adds no bank-1 arm, because bank 1 matches only the outer variant.

- [ ] **Step 1: Write the failing tests** in `prism_ui_door_test.rs`:
  - `tone_select_moves_behind_the_door`: with the door open, TONE's turn stops at A and at ALL, MIX + −/+ steps A→B→C→D→ALL→A (`mix_steps_tones_and_wraps` updated to match), and an ALL cell reads `—`.
  - `closed_stubs_answer_nothing`: `DOOR_CELL` closed under `bank2,test-support`. Each stub returns `None`/`false`, a press changes nothing, and nothing panics.
  - `closed_prism_part_is_on_the_closed_chain`: closed, a PRISM Part's chain is `PRISM_CLOSED_CHAIN` and `closed_part` names PRISM (header UPDATE). This closes the fix-pass gap.
  - `part_publishes_its_sounding_tones`: the bell-pad Sound from `prism_bill_test`, one held note. `formant_views()[0].tones` is 3 after 1 block and 2 after `BLOCKS_PER_S / 5`.
- [ ] **Step 2:** Run `cargo test -j10 -p chimera-core --features bank2,test-support --test prism_ui_door_test`. Expected: FAIL (it does not compile).
- [ ] **Step 3:** Implement. Move `TONE_NAMES`, `TONE_HINT`, `select_tone`'s body and both input arms into `ui/prism/`. Bank 1 keeps one stub call each.
- [ ] **Step 4:** Run the new test, `prism_pages_test` and `screen_golden_test`. Expected: PASS, with no golden re-recorded and `prism_home` still `0xa31300da2d6357ed`. Run `just check-door-placed` and `door-check`. Expected: clean.
- [ ] **Step 5:** `CHIMERA_STAMP_CLEAN=1 just bank-measure` on default, orbit, bank2-gate and orbit,usb-config-writer. **Expected bank-1 delta: ≤ 0 B on every set, about −100 B** (−368 B moved; about +200 B for the three stubs and the outer arms; about +48 B for the publish). Write it to the ledger. If any set is above 0, STOP (Global Constraints).
- [ ] **Step 6:** Commit `PRISM's tone select behind its UI door`.

### Task 2: The picture band and HOME "in time"

**Files:**
- Create: `chimera-core/src/ui/prism/colour.rs`, `chimera-core/src/ui/prism/picture/mod.rs`, `chimera-core/src/ui/prism/picture/in_time.rs`
- Modify:
  - `chimera-core/src/ui/block_def.rs`: `VizType::Prism(PrismPicture)`.
  - `chimera-core/src/ui/renderer/viz_draw.rs`: in `draw_band_viz`, one arm `VizType::Prism(picture) => bank2::prism::band(&mut On(display), f, &anim, picture)`.
  - `chimera-core/src/ui/block_registry/prism.rs`: `page()` takes a `VizType`. HOME and AMP use `Prism(InTime)`.
- Test: `chimera-core/tests/prism_picture_test.rs` (new), `screen_golden_test.rs`

**Interfaces:**
- Consumes: `ToneSel`, the door (Task 1).
- Produces:
  - `pub enum PrismPicture { InTime, Wave, Pitch, Filter, FilterEnv, Lfo(LfoPick) }` and `pub enum LfoPick { L1, L2 }`.
  - `prism::Ask::Band { on: &'a mut dyn Paint, frame: &'a Frame<'a>, anim: [f32; 6], picture: PrismPicture }`.
  - `pub fn ink(tone: Tone) -> Rgb565` and `pub fn fill(tone: Tone) -> Rgb565`. The mockup's colours: A teal `#6fd0c4` = Rgb565(13, 52, 24), B amber `#e8b04a` = (29, 44, 9), C rose `#e07a8f` = (28, 30, 17), D violet `#9a8fe0` = (19, 35, 28). `fill` is the ink at 20 % over `theme::BG`, the mockup's `33` alpha. These colours are fixed and do not follow the theme's ACCENT.
  - `pub(crate) fn tone_view(frame: &Frame, anim: &[f32; 6]) -> [ToneLook; 4]`: each tone's on flag, wave and settings, with this page's animated slots laid over the stored values. Every picture reads its values through this.
  - `pub fn in_time(on: &mut dyn Paint, looks: &[ToneLook; 4], sel: ToneSel)`.
- The in-time geometry, as the mockup card C draws it, inside the band's plot (`viz::BAND_PLOT_TOP` to the band's bottom, `theme::VIZ_LEFT`, `theme::CONTENT_W`):
  - Note-on is at the left edge. Note-off is at 85 % of the width, and the release takes the last 15 %.
  - The time before note-off is `clamp(1.25 × max(A.ATK + A.DEC) over on tones, 0.25 s, 10 s)`. After note-off, it is `clamp(max A.REL, 0.1 s, 60 s)`. Both scales are shared by every tone and are linear within their section. Each stage is floored at 0.02 s, as the Adsr viz does.
  - Each tone draws its linear ADSR (0 → 1 at ATK → SUS at ATK + DEC → hold → 0 over REL from its level at note-off), times its LEVEL as a fraction of its spec.
  - A strike tone's curve ends at its recipe's `len_s`, because it hands its tone back.
  - Off tones are not drawn. Unselected tones are drawn first as a 1 px outline. The selected tone is drawn last, filled (1 px columns in `fill`) with a 2 px outline in `ink`. With ALL selected, nothing is filled.
  - The caption `NOTE ON → OFF` is top-right in the theme's dim label colour.

- [ ] **Step 1: Write the failing tests** in `prism_picture_test.rs`, drawing into a recording `Paint`:
  - `off_tone_is_not_drawn`: tone D off. No pixel in D's ink.
  - `selected_tone_is_filled`: A selected. Some 1 px rect in `fill(A)`, and none in `fill(B)`.
  - `strike_dies_before_the_pads`: the bell pad. A's last non-zero x is less than B's.
  - `in_time_is_bounded_at_extremes`: every A.* at 0, then every A.* at its maximum, then LEVEL 0, then every tone off. Every rect and line lies inside the band's plot and nothing panics.
  - `picture_glides`: an `anim` halfway between two A.ATK values draws between the two pictures (the peak's x strictly between them).
  - Golden: re-record `prism_home` (bell pad, A selected) and add `prism_amp`.
- [ ] **Step 2:** Run `cargo test -j10 -p chimera-core --test prism_picture_test`. Expected: FAIL.
- [ ] **Step 3:** Implement. Record each golden with `GOLDEN_RECORD=1`, render the screens with `just screens`, and compare `docs/screens/prism_home.png` to overview card C. Write what differs to the ledger.
- [ ] **Step 4:** Run the tests. Expected: PASS. Then run `just stack-check`.
- [ ] **Step 5:** Bank-measure. **Expected bank-1 delta: about +50 B for the `VizType` arm and the `band` stub; the running total must stay ≤ 0.** Bank 2: about +2–3 KB in `prism_ui`.
- [ ] **Step 6:** Commit `PRISM's HOME draws its tones in time`.

### Task 3: WAVE: FAMILY, the wave's picture and the one-shot tag

**Files:**
- Create: `chimera-core/src/ui/prism/family.rs`, `chimera-core/src/ui/prism/picture/wave.rs`, `chimera-core/src/ui/prism/cells.rs` (FAMILY's and WAVE's words and turns)
- Modify:
  - `chimera-core/src/ui/block_registry/prism.rs`: WAVE becomes `[FAMILY, WAVE, COARSE, FINE, KEYF, RAND]` with `Prism(Wave)`, and HOME's WAVE cell becomes `PrismCell::Wave`.
  - `chimera-engine/src/dsp/prism/strike.rs`: `Strike` and `start` become `pub` if they are not already.
  - `chimera-core/src/console/ed/schema.rs`: ON and WAVE stay editor cells.
- Test: `chimera-core/tests/prism_wave_test.rs` (new), `prism_pages_test.rs`, `screen_golden_test.rs`

**Interfaces:**
- Produces:
  - `pub enum Family { Basic, Algo, Vox, Bell, Keys, Pluck, Hit, Noise }`, with `name()` returning BASIC … NOISE.
  - `pub static ORDER: [Wave; WAVE_COUNT]`, the waves in family order. Ruling: families group waves by sound, as the mockup puts GLASS under BELL:
    - BASIC: TRI SAW SQR P25 P12
    - ALGO: W1–W8 TSAW RSQR SSAW
    - VOX: AH OO
    - BELL: RING RINGHI GLASS
    - KEYS: KEYS TINE
    - PLUCK: WOOD
    - HIT: CHIFF
    - NOISE: NOISE
  - `pub fn family(w: Wave) -> Family` and `pub fn place(w: Wave) -> (u8, u8)` (1-based index in its family, and the family's count).
  - `pub fn step_wave(w: Wave, delta: i8) -> Wave` moves through `ORDER` and stops at its ends.
  - `pub fn step_family(on: bool, w: Wave, delta: i8) -> (bool, Wave)`. FAMILY's positions are `OFF, BASIC … NOISE`:
    - Turning down from BASIC goes to OFF and sets ON = 0, keeping WAVE.
    - Turning up from OFF sets ON = 1 and lands on the stored wave's own family, keeping WAVE.
    - Between families, it lands on the next family's first wave.
  - Ruling: ON folds into FAMILY's OFF, so the six cells hold FAMILY, WAVE and the four pitch cells.
  - `PrismCell::{Family, Wave}`. Both cells' label is `WAVE · <FAMILY> <n> OF <count>` (for example `WAVE · BELL 3 OF 3`), or `WAVE · OFF`. The big value is the wave's ident (`GLASS`), or `OFF`. FAMILY's cell reads the family name and WAVE's reads the ident.
  - `pub fn wave(on: &mut dyn Paint, look: &ToneLook, tone: Tone)`:
    - A table wave draws one cycle of its top mip across the plot.
    - A loop draws one cycle of `period::build(recipe, 261.63, …)` (C4).
    - Both are centred, at 90 % of the half-height, in the tone's `ink`, over a dim midline.
    - A strike is rendered at C4 with seed `0x5EED` for its `len_s` and drawn as per-column min–max lines, with its peak outline symmetric in `#333`, as the mockup does.
    - NOISE draws seeded white noise at 50 % as per-column min–max.
    - Above a strike, the caption `ONE-SHOT · GIVES ITS TONE BACK WHEN DONE` goes top-left in the dim label colour.
- Ruling: the tag sits in the band's caption, not on the hint line where the mockup puts it, because the hint line must keep TONE's MIX hint on these cells (Global Constraints).

- [ ] **Step 1: Write the failing tests** in `prism_wave_test.rs`:
  - `order_holds_every_wave_once`: `ORDER` is a permutation of codes 0..26.
  - `glass_is_bell_three_of_three`.
  - `wave_stops_at_the_ends`: SAW −1 from TRI stays TRI, and NOISE +1 stays NOISE.
  - `family_off_turns_the_tone_off_and_back`: a turn of −1 from BASIC gives ON = 0 with WAVE unchanged, and +1 gives ON = 1 with WAVE unchanged.
  - `family_lands_on_its_first_wave`: BELL +1 gives KEYS.
  - `every_wave_draws_inside_the_band`: every code. Every primitive is inside the plot, nothing panics, and only strikes draw the caption.
  - `one_shot_tag_fits`: the caption's width is ≤ `theme::CONTENT_W`.
  - In `prism_pages_test`, `every_tone_param_is_on_a_page` counts FAMILY as covering ON and WAVE. `ed_keeps_on_and_wave` checks that `ed describe PRISM` still lists ON and WAVE.
  - Goldens: `prism_wave_loop` (tone B RING) and `prism_wave_strike` (tone A GLASS, as in the mockup).
- [ ] **Step 2:** Run. Expected: FAIL.
- [ ] **Step 3:** Implement. Record the goldens and compare them to wave card A, noting in the ledger that its LEVEL, START, LOOP and VELO cells do not exist on PRISM.
- [ ] **Step 4:** Run the tests. Expected: PASS. Run `just stack-check`: the UI stack takes a 514 B `Period` plus the inverse FFT's 1 KB scratch. If it fails, STOP and report the frame sizes.
- [ ] **Step 5:** Bank-measure. **Expected bank-1 delta: 0 B.** Commit `PRISM's WAVE page: FAMILY and a picture of the wave`.

### Task 4: Pictures on the other tone pages

The scope list names HOME and WAVE only. The previous plan left PITCH, FILTER, F.ENV, L1, L2 and FADE with an empty band "until then" (ledger ruling 87). The ALL mockup draws FILTER's curves, and the owner asked for pictures that "show what was happening". This task is cuttable on the owner's word.

**Files:**
- Create: `chimera-core/src/ui/prism/picture/curves.rs`
- Modify: `chimera-core/src/ui/block_registry/prism.rs`: PITCH `Prism(Pitch)`, FILTER `Prism(Filter)`, F.ENV `Prism(FilterEnv)`, L1 and FADE `Prism(Lfo(L1))`, L2 `Prism(Lfo(L2))`.
- Test: `chimera-core/tests/prism_picture_test.rs`, `screen_golden_test.rs`

**Interfaces:**
- Produces: `pub fn pitch(…)`, `filter(…)`, `filter_env(…)` and `lfo(…, pick: LfoPick)`, each with `in_time`'s signature. The language is in_time's: every on tone overlaid in its ink, the selected one on top and filled where it encloses an area, none filled on ALL, off tones absent.
  - PITCH: the pitch envelope's stages in `dsp::prism::env`'s order on one shared time axis. The midline is 0, and ±P.DEPTH fills the half-height.
  - FILTER: each tone's 2-pole SVF magnitude for its F.MODE, CUTOFF and RESO, on log frequency 20 Hz–20 kHz and −36…+18 dB. F.MODE OFF is a flat 0 dB line. Reuse the `FilterResponse` viz's response routine if its signature takes mode, cutoff and Q; otherwise use the analog prototype of `svf.rs`'s mapping.
  - F.ENV: the filter envelopes drawn like in_time, scaled by F.ENV's depth from the midline, up for a positive depth and down for a negative one.
  - L1/L2: 2 s of each tone's LFO at its RATE, flat through DELAY, ramping over FADE, at full height. S&H and RND use a fixed seed.

- [ ] **Step 1: Write the failing tests:** `curves_are_bounded` (every page with every param at its minimum and maximum: everything inside the plot), `filter_off_is_flat`, `lp_falls_above_cutoff` (the LP curve's y at 4 × cutoff is lower than at cutoff/4), `lfo_waits_its_delay` (flat before DELAY's x). Goldens: `prism_pitch`, `prism_filter`, `prism_fenv`, `prism_l1`.
- [ ] **Step 2:** Run. Expected: FAIL.
- [ ] **Step 3:** Implement and record the goldens.
- [ ] **Step 4:** Run. Expected: PASS. **Expected bank-1 delta: 0 B.** Commit `PRISM's tone pages draw every tone`.

### Task 5: ALL: one knob moves every tone, keeping their differences

**Files:**
- Create: `chimera-core/src/ui/prism/all.rs`, `docs/adr/0417-prism-all-edits-every-tone-keeping-their-differences.md` (take the next free number across every ref at execution time)
- Modify:
  - `ui/prism/select.rs`: `PrismUi` gains `all: AllShift`.
  - `ui/prism/cells.rs`: `PrismCell::All`'s words and turns (resolved since Task 1).
  - The cell grid's drawing (`chimera-core/src/ui/renderer` cell draw): a `View::Prism` cell asks `bank2::prism::foot`.
  - `ui/prism/hints.rs`.
  - `docs/adr/README.md`, and the spec's UI section, where each ruling of this plan is marked "(Claude's call, 2026-12-24)".
- Test: `chimera-core/tests/prism_all_test.rs` (new), `prism_pages_test.rs`, `screen_golden_test.rs`

**Interfaces:**
- Produces:
  - `pub struct AllShift { page: u16, steps: [i16; 6] }`. It resets when ALL is entered or the page changes, and lives in UI RAM (about 14 B; re-read `memory_budget_test`. If D2 falls under its floor, STOP).
  - `pub fn shiftable(spec: &ParamSpec) -> bool`: false for a discrete-choice spec (WAVE, FAMILY, F.MODE, L SHAPE, KEYTRIG).
  - `pub fn shift(sound: &mut ParamSnapshot, half: Half, id: ParamId, detents: i16) -> i16`, which returns the detents applied. This is the end-stop rule: `detents` is clamped so that no on tone passes its spec's minimum or maximum. The same number of steps then goes to every on tone, through the write the cell turns already use, so the Sound reads edited, the echo follows and the voices glide.
  - `prism::Ask::Foot { on: &'a mut dyn Paint, cell: PrismCell, rect: Rect, sound: &'a ParamSnapshot }`.
  - Stub `bank2::prism::foot(on, cell, rect, sound)`.
- The readouts, from palette card A:
  - The focus value is `ALL +12`, `ALL -3` or `ALL +0` in white, and the label is the param's own (`CUTOFF`).
  - A cell's value is `+12`.
  - A non-shiftable cell reads `—` and ignores turns.
  - The hint is `[Gesture("MIX + -/+", "TONE"), Gesture("", "ALL MOVES EVERY TONE")]`.
  - The foot holds one bar per on tone, in tone order: 3 px tall with 2 px gaps, `1 + round(norm × 14)` px wide, in the tone's ink, under the value.
  - The pictures outline every on tone and fill none. Each tone draws its stored value plus the focused ALL cell's animated remainder, so the pictures glide together.
  - HOME on ALL: TONE reads `ALL`, WAVE reads `—`, and LEVEL, LOW, HIGH and PAN shift.
- ADR 0417: Proposed. It cites the owner's pick of palette card A (2026-12-17) and records the end-stop rule, `—` for discrete settings, the readout as the shift since ALL was entered on this page, the four bars, and that the matrix's ALL (Task 8) adds one offset to every on tone. Load the `adr` skill first.

- [ ] **Step 1: Write the failing tests** in `prism_all_test.rs`:
  - `all_shifts_every_on_tone_alike`: A, B and C on with CUTOFFs at 3 spec steps apart. +5 detents moves each by 5 steps, D is unchanged, and the cell reads `+5`.
  - `all_stops_at_the_first_end_and_keeps_differences`: B's CUTOFF 2 steps from its maximum. +5 applies 2. Then −7 and +5 restore every value exactly.
  - `all_with_no_tone_on_is_inert`: every cell reads `—`, turns return 0, no bars are drawn and nothing panics.
  - `all_with_one_tone_is_that_tone`.
  - `wave_and_mode_read_a_dash`.
  - `shift_resets_on_a_page_change`.
  - `all_hint_fits` (≤ `CONTENT_W`).
  - `bars_follow_the_tones`: four tones with A on its minimum and D on its maximum give widths 1 and 15; with B off, three bars.
  - Golden: `prism_all_filter` (bell pad, FILTER, ALL, CUTOFF +12), compared to palette card A.
- [ ] **Step 2:** Run `cargo test -j10 -p chimera-core --test prism_all_test`. Expected: FAIL.
- [ ] **Step 3:** Implement. Write ADR 0417 and the spec notes. Run `cargo run -q -p chimera-tools -- scan .`. Expected: clean.
- [ ] **Step 4:** Run. Expected: PASS. **Expected bank-1 delta: about +40 B for the `foot` stub and the cell-grid arm; the running total must stay ≤ 0.** Commit `PRISM's ALL moves every tone, keeping their differences`.

### Task 6: Copying a tone on a MIX hold

DRUM has no pad copy to follow: `chimera-core/src/ui` has none, despite the spec's "as DRUM copies a pad". The gesture here is a carry, as a hardware sequencer drags a track: it acts on press as stepping does today and never fires a hold on MIX alone.

**Files:**
- Create: `chimera-core/src/ui/prism/copy.rs`
- Modify: `ui/prism/select.rs` (`PrismUi` gains `carry: Carry`), `ui/prism/mod.rs` (`Keys` handling), `ui/prism/hints.rs`
- Test: `chimera-core/tests/prism_copy_test.rs` (new), `screen_golden_test.rs`

**Interfaces:**
- Produces:
  - `pub enum Carry { Idle, Armed { from: Tone, pressed_at: Ms }, Carrying { from: Tone } }`.
  - `pub fn on_keys(ui: &mut PrismUi, keys: ToneKeys) -> CarryAct`, where `CarryAct` is `None`, `Step(ToneSel)`, `Copy { from: Tone, to: Tone }` or `Cancel`.
  - `pub fn copy_tone(sound: &mut ParamSnapshot, from: Tone, to: Tone)` copies both blocks verbatim, ON included, through the cell turns' write path.
- The gesture:
  1. MIX + PLUS or MINUS steps the tone at once, as today, and arms a carry from the tone it left.
  2. If that press stays down `hold::HOLD_MS` (500 ms), the carry starts. While MIX stays down, more PLUS/MINUS presses move the target, wrapping A–D and skipping ALL.
  3. Letting go of MIX copies the source onto the target and leaves the target selected.
  4. A target equal to the source, a page or Part change, a program change, or any other key cancels with no write.
  5. On ALL, nothing arms.
- Hints:
  - `TONE_HINT` becomes `[Gesture("MIX + -/+", "TONE"), Gesture("HOLD", "COPIES")]` on every tone cell when a single tone is selected.
  - While carrying, `COPY_HINTS[from][to]` is `[Gesture("LET GO OF MIX", "COPIES A TO C")]`: twelve statics in bank 2. On the source itself the hint is `[Gesture("LET GO OF MIX", "CANCELS")]`.
  - The carry's hint replaces every other band hint while it lasts.

- [ ] **Step 1: Write the failing tests** in `prism_copy_test.rs`, driving `ToneKeys` sequences with `now` advancing:
  - `short_press_only_steps`: release before 500 ms. B is selected and nothing is written.
  - `hold_then_release_copies`: A held to B, tap PLUS to C, let go of MIX. C's two blocks equal A's and C is selected.
  - `copy_onto_an_off_tone_turns_it_on`.
  - `carry_cancels_cleanly`: each cancel in turn leaves the Sound byte-equal to before.
  - `nothing_arms_on_all`.
  - `every_tone_cell_shows_the_copy_hint`.
  - `copy_hints_fit` (all 13 ≤ `CONTENT_W`).
  - Golden: `prism_copy_carry` (HOME, carrying A onto C).
- [ ] **Step 2:** Run. Expected: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run. Expected: PASS. In `just desktop` (headless console, as in the previous plan's Task 7 ruling), carry A onto C on a held note: the note glides into C's new values with no click. **Expected bank-1 delta: 0 B.** Commit `PRISM copies a tone on a MIX hold`.

### Task 7: `N OF M TONES`

The spec puts it on "the voices readout on a PRISM Part", and the mockups do not show it. Ruling: it goes in MAX VOICES' focus band (MIXER › PRT › VOICES), where TAPE's streams note already speaks.

**Files:**
- Create: `chimera-engine/src/dsp/prism/pool.rs` (bank 2: `.bank2_prism.*`)
- Modify: `chimera-core/src/ui/part_voices.rs` (the `Streams` arm on a PRISM Part), `chimera-engine/src/dsp/prism/mod.rs`
- Test: `chimera-core/tests/prism_bill_test.rs`, `chimera-core/tests/prism_ui_door_test.rs`, `screen_golden_test.rs`

**Interfaces:**
- Consumes: `FormantView::tones` (Task 1).
- Produces:
  - `pub fn tone_pool(p: &ParamSnapshot, budget: SampleBudget, max_voices: u8) -> u16` is `min(notes_fit, max_voices) × tones_on`. `notes_fit` comes from the allocator's own admission arithmetic (read it from `voice_limit` and `instrument/onsets.rs`), never a new model. `tones_on` is the tones that are on.
  - The band reads `{n} OF {m} TONES`, with `n` the Part's published tones.

- [ ] **Step 1: Write the failing tests:**
  - `tone_pool_matches_what_the_allocator_admits`: `tone_pool == capacity(…) × tones_on`, the existing helper. Four SAWs: rev V 28, rev Y 20. Bell pad: rev V 15, rev Y 12.
  - `tones_note_reads_live`: one bell-pad note gives `3 OF 15 TONES`, and 200 ms on, `2 OF 15 TONES`.
  - `tones_note_fits`: `12 OF 48 TONES` ≤ `CONTENT_W`.
  - Golden: `prism_voices_tones`.
- [ ] **Step 2:** Run. Expected: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run. Expected: PASS. **Expected bank-1 delta: 0 B** (the stub went in Task 1). Commit `PRISM's voices read in tones`.

### Task 8: ALL as a matrix destination

The spec says the matrix reaches ALL. The previous plan's Task 5 ruling 37 deferred it. This is the plan's one planned bank-1 growth.

**Files:**
- Modify:
  - `chimera-engine/src/addr.rs`: `BlockRef::PrismAll`, with `ALL`, `specs`, `in_sound` true, `voice_reads` true, and `is_tone`.
  - `chimera-engine/src/dsp/prism/params.rs`: `pub static PRISM_ALL_SPECS: [ParamSpec; 5]`, bipolar offsets with neutral 0 and the tone ids LEVEL, PAN, FINE, CUTOFF and RESO. `PrismParams` gains `all: AllOffsets`, and `settings()` adds them to each on tone in bank 2.
  - `chimera-engine/src/storage/codes.rs`: disk code 45 `TONE_ALL`.
  - The mod grid's PRISM destination list: `ALL LEVEL`, `ALL PAN`, `ALL FINE`, `ALL CUTOFF` and `ALL RESO`.
  - `disk_codes_v1.txt` (append).
- Test: `chimera-core/tests/prism_all_mod_test.rs` (new), `sound_codec_test.rs`, `disk_codes_test`, `nrpn_chart_test`, `block_test.rs` (`snapshot_is_small` ≤ 512)

- [ ] **Step 1: Write the failing tests:**
  - `all_route_moves_every_tone`: LFO → ALL CUTOFF. Every on tone's `settings().cutoff` is off its base by the same octaves, and an off tone is unaffected.
  - `all_cutoff_mod_is_smooth`: the largest sample-to-sample change is < 0.05, as `cutoff_sweep_is_smooth` pins. The offset is added after the tone's 30 ms knob glide, so the modulation is not lagged.
  - `a_sound_never_stores_all_offsets`: no code-45 block record in any encoded Sound.
  - `tone_all_route_on_old_firmware`: a route to code 45 decoded by a build without it behaves as the existing unknown-destination test pins.
  - `nrpn_unchanged`: `nrpn_v1.txt` gets no new line.
- [ ] **Step 2:** Run. Expected: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run. Expected: PASS. Bank-measure. **Expected bank-1 delta: about +500–700 B** (the specs table about 360 B; the rest in `BlockRef` arms). **STOP: report the exact bytes per set and per symbol to the owner before Task 9.** The commit stays on the branch for the owner to keep or drop. Commit `PRISM's matrix reaches ALL`.

### Task 9: The guide page

**Files:**
- Create: `docs/guide/PRISM.md`, `docs/guide/img/prism-home.png`, `prism-wave.png`, `prism-all.png`, `prism-copy.png`
- Modify: whatever the guide index or README links from (find RANDOMIZE.md's inbound links)

- [ ] **Step 1:** Dump the four screens (`SCREEN_DUMP=$(pwd)/target/prism-shots`, running the goldens `prism_home`, `prism_wave_strike`, `prism_all_filter` and `prism_copy_carry`). Write a jobs file at `prism-pictures/shots.json` in the reviews folder and run `just annotate-shots <that file> target/prism-shots-out`: yellow numbered markers, with lists on stdout.
- [ ] **Step 2:** Write `PRISM.md` in the 0.1.0 style (see `RANDOMIZE.md`): each screenshot followed by its numbered list. It covers:
  - what layered tones are;
  - HOME in time;
  - WAVE with the family table (Task 3) and the one-shot tag;
  - ALL and its `—`;
  - copying a tone;
  - `N OF M TONES`;
  - the TONES pages.

  It describes the instrument as it is. Say "layered tones" and nothing else.
- [ ] **Step 3:** Run `grep -n -i -E "linear arithmetic|\bLA\b|S\+S" docs/guide/PRISM.md`. Expected: no output. Run `cargo run -q -p chimera-tools -- scan .`. Expected: clean. Commit `PRISM's guide page`.

### Task 10: Bank 2's lines and the gates

**Files:**
- Create: `docs/adr/0418-raise-bank-2-s-lines-for-prism-s-pictures.md` (the next free number), following ADR 0415's form with a table of set, line, used, raise and the free bytes per region
- Modify: `docs/adr/README.md`, `tools/bank2-budget.txt` (only once the ADR states the measured figures), the ledger

- [ ] **Step 1:** `CHIMERA_STAMP_CLEAN=1 just bank-measure` on every set. Write ADR 0418 (Proposed) and set the lines to the measured use, each note naming the ADR, the raise and the old line. If S4–S5 changed, STOP: new groups must be S6's.
- [ ] **Step 2:** Run every gate, each under `systemd-run --user --scope -q -p MemoryMax=4G`, `-j10`:
  - `just check-firmware`
  - `just check-bench`
  - `just clippy` (the ratchets included)
  - `just stack-check`
  - `cargo test -j10 -p chimera-engine`
  - `cargo test -j10 -p chimera-core`
  - `cargo run -q -p chimera-tools -- scan .`

  Expected: each exits 0. Quote the last line of each in the ledger. `check-bank1` fails only by Task 8's bytes awaiting the owner, if those are not yet approved.
- [ ] **Step 3:** Commit `Bank 2's lines for PRISM's pictures`.

### Task 11: On the unit

- [ ] **Step 1:** Run `just firmware-orbit`. The size of `target/chimera-orbit.bin` must equal `orbit`'s bank-1 measurement and not pass its line in `tools/bank1-budget.txt`. Then `python3 tools/chimera-usb.py update target/chimera-orbit.bin target/chimera-orbit.bk2`. Never wrap it in a timeout, it writes 0x08020000 only, and never flash a `--no-default-features` image. Check that `status` shows `bank2 open` with this commit.
- [ ] **Step 2:** Check the Part's MIDI channel. Load BELL PAD on a PRISM Part by program change. Walk every TONES page by console (`just usb key …` / `turn …`):
  - step A, B, C, D and ALL;
  - turn every cell, FAMILY through OFF included;
  - carry A onto C and back;
  - read `N OF M TONES` with a chord held.
- [ ] **Step 3:** Run `just shot` for each new screen (`prism_home`, `prism_amp`, `prism_wave_loop`, `prism_wave_strike`, `prism_pitch`, `prism_filter`, `prism_fenv`, `prism_l1`, `prism_all_filter`, `prism_copy_carry`, `prism_voices_tones`) into `prism-pictures/unit/` in the reviews folder.
- [ ] **Step 4:** Run `just accept-scene`. Expected: PASS with overruns 0 and sheds 0. Quote it in the ledger.
- [ ] **Step 5:** Publish one Artifact for the owner. Each screen goes in a row: its mockup card, the host golden PNG and the unit shot side by side, with the ledger's differences under it. Ask the owner the questions listed in the ledger (Task 8's bytes, the rulings marked "Claude's call"). Commit nothing new unless a finding is fixed, and give each fix its failing test first.

## Not in this plan

Stereo pan into the chain. The mono voice mix stays; the previous plan's Task 6 ruling stands.
