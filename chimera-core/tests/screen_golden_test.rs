// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Screen goldens (UI refresh spec § Testing): one FNV-1a hash per screen.
//!
//! Every case must match bit-for-bit. Re-record ONLY for a change that is
//! meant to alter a screen, in the commit that makes it (`common::golden`).
//! To look at the screens:
//!
//!     SCREEN_DUMP=/tmp/screens cargo test -p chimera-core --test screen_golden_test

// The goldens and the atlas are recorded with ORBIT built: its pages,
// its SETTINGS list and the crumbs left of its beat dot.
#![cfg(feature = "orbit")]

mod common;
mod screen;

use screen::*;

// Re-recorded for ADR 0057: every Part and mixer header reads
// `PART n · SOUND` or `· MIX`; the mixer recipes open on SENDS. The Algo
// screens again for ADR 0063: INIT's VOL 45 and RR 5.
// amp_vel_*, modal_amp, mixer_sends, mixer_out_p2 again: send and SYM hints.
// SETTINGS crumbs again for ORBIT (plan Task 10): they always clear its
// beat dot, so three paths drop their first part.
// The pool, library and TAPE-source screens again for CHOIR, TALK BASS,
// BREATH and VOX in the bank: the pool bar counts their bytes.
// Re-recorded for ADR 0187: INIT TAPE joins the browser and NEW; the pool
// meter, cost and the factory TAPE row follow.
// Re-recorded for private #562: a Part's SOUND and MIX headers draw six Part dots.
// Re-recorded for private #614 (FX in the filter, Task 7: layout A), the map
// without DRV, FLT's and AMP's new cells: engine_algo, algo_alg,
// algo_alg_morph_dimmed, algo_formant_page, mod_matrix_morph_inert,
// algo_wave, algo_level, algo_osc_last, algo_op_page_3,
// algo_op_page_frmt, algo_op_page_nois, algo_op_page_3_turned, algo_ar,
// algo_d1l, algo_d2r, bigviz_filter, flt_mode, flt_clean,
// flt_mod_clean, flt_2040, flt_2040_env_amt, flt_clean_lfo,
// flt_mod_2040, flt_dirty, flt_mod_dirty, flt_ladder, flt_mod_ladder,
// flt_led_0, flt_led_half, flt_led_full, flt_mod_repatched, row_flt,
// row_mod, row_osc_mid, row_osc_last, env_a, env_b_env_ad,
// env_b_env_ahr, env_b_env_cycle, env_b_lfo_free, env_b_lfo_sync,
// env_b_lfo_lfv, env_b_burst_ad, env_b_burst_ahr, env_b_burst_cycle,
// spd, lfo_classic, lfo_func, amp_vel_dimmed, amp_vel_live, algo_pitch,
// tape_pitch_musical, modal_amp, algo_out_p3, mod_matrix,
// mod_matrix_wide, mod_matrix_algo_taps, tape_src, tape_src_missing,
// tape_deck_oneshot, tape_page_oneshot, tape_deck_loop,
// tape_deck_needs_update, tape_page_loop, tape_deck_tron,
// tape_page_tron, tape_deck_stretch, tape_page_stretch,
// tape_page_stretch_type, tape_deck_transwave, tape_page_transwave,
// tape_deck_scrub, tape_page_scrub, tape_deck_pingpong,
// tape_page_pingpong, tape_strip_oneshot, tape_strip_loop,
// tape_strip_tron, tape_strip_stretch, tape_strip_transwave,
// tape_strip_scrub, tape_strip_pingpong, tape_strip_loop_reversed,
// tape_strip_oneshot_slice, tape_strip_oneshot_slice_reversed,
// tape_strip_pingpong_reversed, tape_strip_tron_idle, tape_src_pool,
// tape_src_card, tape_src_wont_fit, tape_src_loaded,
// tape_src_read_failed.
// New: flt_2040_kind, flt_2040_exp, flt_fx_off, flt_fx_soft, flt_fx_fold,
// flt_front_fx, row_amp. Gone: row_drv, amp_sym, flt_mod_2040_exp.
// Re-recorded in Task 14: the curve viz draws SOFT and FOLD at their
// `MAKE_UP` 0.483 and 0.684 (flt_fx_soft, flt_fx_fold, _soft_pre, _fold_post).
// Again for the TAPE merge: every TAPE map drops DRV (private #614), and
// sound_browser_pool_full counts main's factory bytes.
// ADR 0413: a Sound holds one engine's settings, so the dense ALGO Sound is
// smaller and the full pool holds more (sound_browser_pool_full).
// private #698: WOW dims at TAPE 0 and LOOP's and PING's FADE under an AMP route
// (tape_page_*); START and END read time (tape_strip_oneshot*,
// tape_strip_loop_reversed, tape_src_pool, tape_src_loaded).
// Re-recorded for the FREQ MOD / RES MOD band naming its source: flt_mode, flt_mod_clean.
// Re-recorded for ADR 0167 (FLT's front reordered: KIND · FX · Q · MODE ·
// FX PLACE · FREQ): every FLT front page, row_flt, large_va_drive.
// The fourth TAPE merge: the browsers and POOL count 16 Sounds with STAB
// and FB (4 %).
// ADR 0203: WALK replaces ONE, LOOP, PING and TRON (its DECK, its page,
// its footsteps and strip, tape_deck_reverse and tape_deck_drift new);
// sound_browser_pool_full's bound moves with WALK's two params.
// ADR 0205: SCRUB's LENGTH 70 ms and KEY on its page (tape_deck_scrub,
// tape_page_scrub, tape_strip_scrub); a Sound's bound 2 672 B moves the
// pool's count (sound_browser_pool_full).
// Each case renders from rest, one at a time (`screen::render`): no held
// key or meter left by another case. mixer_part and mixer_part_voices
// back to their hashes before ADR 0293 (rested meters draw nothing;
// `part_meter_test` draws them).
// ADR 0294: AMP › STEREO before SENDS, on the map under AMP (STER);
// WIDTH in DRUM GATE's F; a dense Sound one param more. New: amp_stereo.
// Re-recorded: row_amp, amp_vel_dimmed, amp_gate, amp_sends (through
// STEREO), amp_vel_live, modal_amp, large_bigviz_filter (AMP's page),
// large_modal_amp, drum_gate, sound_browser_pool_full.
// ADR 0295: REV › DUCK before MORE 2, on the map under REV. New:
// mixer_fx_reverb_duck. Re-recorded: mixer_fx_reverb_hall_more2 (the map
// lists DUCK); gate_sync walks through DUCK back to REV.
// ADR 0293: PRT's band draws each Part's meter and key mark; the
// earlier hold_note leaves Part 1's key held. Re-recorded: mixer_part,
// mixer_part_voices.
// ADR 0292: AMP's E is BASE. Re-recorded: row_amp, amp_vel_dimmed,
// amp_gate, amp_vel_live, modal_amp, large_bigviz_filter, large_modal_amp.
// ADR 0195: AMP is VEL · LPG · DECAY · STRIKE, the sends on AMP › SENDS.
// New: amp_gate, amp_sends. Re-recorded: row_amp, amp_vel_dimmed,
// amp_vel_live, modal_amp, large_bigviz_filter (an AMP screen),
// large_modal_amp; sound_browser_pool_full (a dense Sound is 15 B larger).
// Review of private #761: TAPE cells read their engine laws' units (TRON's LENGTH
// in seconds, SCRUB's LENGTH, FADE and DRAG in ms, DRIFT in %, SPEED as a
// factor), the readout names MODEL and DIRECTION in full, and SLICE is
// never shown (tape_deck_*, tape_page_stretch*, tape_strip_*,
// tape_strip_oneshot_slice*: no slices); sound_browser_pool_full (a dense
// Sound's SLICE stores OFF, 5 B smaller).
// ADR 0209: WALK's glyph is STRAIGHT, runners on the home straight
// (tape_deck_* and tape_page_* of WALK's ways, tape_strip_* but stretch,
// transwave, scrub and loop_reversed).
// private #514 (ADR 0236): the matrix gains WHEEL and PRESS rows (mod_matrix,
// mod_matrix_wide, mod_matrix_algo_taps at 11 px rows, mod_matrix_modal,
// mod_matrix_morph_inert); sound_browser_pool_full: MAX_SOUND_COST 2928.
// ADR 0252: the matrix gains the SLIDE row (MPE's timbre, CC 74):
// mod_matrix, mod_matrix_wide, mod_matrix_algo_taps at 10 px rows,
// mod_matrix_modal, mod_matrix_morph_inert.
// Re-recorded for ADR 0279: a value cell that steps fine hints SEQ+TURN
// FINE (with MIX + SEQ LEARN where it maps, beside MIX + -/+ PAD on a
// pad's), the mixer's too at rest; a choice cell keeps its own hint.
// Re-recorded for the ALGO UI batch (ADRs 0298-0300): algo_ar, algo_d1l,
// algo_d2r, row_osc_mid, row_osc_last (the envelope pages' names in the
// header, the row and the band, private #956, private #987); algo_osc_last (FBK's hint
// for its two turns, private #990); algo_op_page_3, algo_op_page_3_turned (FDBK to a
// tenth, private #990); sound_browser_pool_full (the dense test Sound keeps a
// fractional FDBK, 0.1K more); large_settings_personal (ALGO PAGES' row,
// private #985). New: algo_alg_loops (the chart's loops, private #989), algo_fine_ratio (private #986),
// row_osc_ops, settings_personal_algo.
// ADR 0398: large_settings_personal (CAMERA's row). New: settings_personal_camera.
// env_a, row_mod: HOLD's bottom reads 0.001 ms (private #159). Every browser and
// library list: a row's cost stops clear of MODAL (private #640). mixer_master,
// mixer_master_key: OUT clear of KEY's hint (private #1066).
// mixer_fx_reverb_gate_sync: the TAIL at its synced LENGTH (private #366).
const GOLDENS: &[(&str, u64)] = &[
    ("engine_algo", 0xf68690304bba80fb),
    ("algo_alg", 0x6a6639f41cb3937f),
    ("algo_staff_0", 0xc5b14c7ee356e464),
    ("algo_staff_down_24", 0x90b697e0141fd3d8),
    ("algo_alg_morph_dimmed", 0x9454dfe70adee4e5),
    // VOWEL takes ALGO's sixth cell, dimmed with no formant; FRM page.
    // Re-recorded: a value's unit sits small beside its number (ADR 0146).
    ("algo_formant_page", 0x9a754f07cd0323c3),
    // Re-recorded: four fixed columns, FREQ Q VCA FOLD (filter-types § 7);
    // then ALGO's ten rows of 14, OP5 and OP6 with X cells (Task 17);
    // then FOLD's column named FX (private #614).
    ("mod_matrix_morph_inert", 0x944b388af88ae6a8),
    // Re-recorded: WAVE shows its scope (private #310).
    ("algo_wave", 0x7e339372006543ce),
    // Re-recorded: a knob that glides shows a bar (ADR 0112).
    ("algo_level", 0x499056f26b52f997),
    // Re-recorded: a knob that glides shows a bar (ADR 0112).
    ("algo_osc_last", 0x774d7b970253e0ca),
    ("algo_fine_ratio", 0x1fdba8c160443fdf),
    ("algo_alg_loops", 0x1fe9de510e3b77d0),
    // New: OP3's page (ADR 0130), the band's envelope and wave, and with
    // its LEVEL cell turned.
    ("algo_op_page_3", 0xdace174b396f04cc),
    ("algo_op_page_frmt", 0x5da1e716152e57f2),
    ("algo_op_page_nois", 0x2f69260b2cd74c4f),
    ("algo_op_page_3_turned", 0x41760867c376b26c),
    // The ENV stages' band draws the focused operator's envelope (private #311).
    // Re-recorded: a knob that glides shows a bar (ADR 0112).
    ("algo_ar", 0x43fea77e6f5fcc91),
    // Re-recorded: a knob that glides shows a bar (ADR 0112).
    ("algo_d1l", 0x1a8cebe1647b1b84),
    // Re-recorded: a knob that glides shows a bar (ADR 0112).
    ("algo_d2r", 0x24b38aed166d339e),
    // Re-recorded: MODE reads LP4, CLEAN's label for LP24 (ADR 0096); then
    // TYPE live with two kinds (Task 8); then CLEAN's Cascadia words FREQ,
    // Q, FM1, FM2 (Task 12): was 0x032b329ca06df69b.
    ("bigviz_filter", 0x78a8f269dbaa88cb),
    // Re-recorded: MODE reads HP4, CLEAN's label for HP24 (ADR 0096); then
    // LEVEL 64 in DRIVE's cell (Task 6); then FLT › MOD's six cells, FM3
    // turned, its delete hint showing (Task 12): was 0xf6e7d94448ca7888.
    ("flt_mode", 0x39f981d71a39b49b),
    // Each type's FLT and FLT › MOD (filter-types § 5, Task 17): CLEAN's
    // NOTCH1, the 2040's lowered pass band and KEYBD HALF, its fixed MODE
    // dimmed and VOICE EXP, DIRTY's NOTCH1 at FREQ (its own MODE names).
    // Layout A (private #614): VOICE EXPNDR on FLT (flt_2040_exp, was
    // flt_mod_2040_exp), KEYBD HALF on FLT › MOD, no MODE cell.
    ("flt_clean", 0x56110a2e1e38df2e),
    ("flt_mod_clean", 0xed08e904e809a166),
    ("flt_2040", 0x15653ec5210b6730),
    // KIND focused on the 2040: its readout names 4-POLE LP (private #614).
    ("flt_2040_kind", 0x1e8668949f243f60),
    // Modulation draws a ghost beside the set curve (private #575).
    ("flt_2040_env_amt", 0xdabadff9e26fed4f),
    ("flt_clean_lfo", 0xafe36ddde130ac9c),
    ("flt_mod_2040", 0x874d2be769536a3a),
    ("flt_2040_exp", 0x4cc08b535dd4156d),
    ("flt_dirty", 0x6c4b2e89b9de9bf7),
    ("flt_mod_dirty", 0xee8493802d548242),
    ("flt_ladder", 0xce6acb4caebff20a),
    ("flt_mod_ladder", 0x96def7f072a03866),
    ("flt_sem", 0x75e5ccb533d0012e),
    ("flt_mod_sem", 0x2fb7e90b0c31855c),
    ("flt_sem_bp", 0x0a6d2faa61b68b67),
    // New (private #574): the peak at its real height, 2040 RES 0.3, CLEAN BP2 and
    // LADDER RES 0.
    // Re-recorded on the merge of main (private #614): the filter picture and the
    // private #574 rows in layout A (also flt_clean, flt_2040, flt_dirty, flt_ladder,
    // flt_2040_kind, flt_2040_exp, flt_led_full, flt_front_fx, row_flt,
    // bigviz_filter above).
    ("flt_2040_res_30", 0xec0d1a26aabe229b),
    ("flt_clean_bp2", 0x09dd5feef072a997),
    ("flt_ladder_res_0", 0xb120396d7760b858),
    // The LEVEL LED at 0 (dark), ½ and 1: beside LEVEL, beside the 2040's
    // DRIVE and in FLT's viz corner (Task 17); then beside FLT › FX's INPUT
    // (private #614).
    ("flt_led_0", 0x2a0c2d8f445b3bcb),
    ("flt_led_half", 0xd993efce284a52a2),
    ("flt_led_full", 0xc679e27959a0f747),
    // FM3 IN on LFO 2, QM IN on OP 6 (Task 17).
    // FB on FLT › MOD (ADR 0190).
    ("flt_mod_fb", 0x7a70ad43f0467c9f),
    ("flt_mod_repatched", 0xafec0f75419629ad),
    // FLT › FX (private #614): OFF's dashes, SOFT's and FOLD's pots; FX and PLACE
    // on FLT's front.
    ("flt_fx_off", 0x704e7f99ed415872),
    ("flt_fx_soft", 0x982351920e9a6c38),
    ("flt_fx_fold", 0xba498eab5731eaf5),
    ("flt_fx_stab", 0x00ef388155cdce8b),
    ("flt_front_fx", 0x0186830cde57e60f),
    // Task 8 (private #614): PLACE's mini glyph in its cell (every FLT front, row_flt,
    // large_va_drive) and FLT › FX's strip and curve (flt_fx_*, flt_led_*).
    ("flt_fx_soft_pre", 0x999ea6f9fd19cc8a),
    ("flt_fx_fold_post", 0x8dc545b177d7957a),
    // THEME's PAGES ROW (ADR 0145): every other screen is recorded under
    // STACK (`screen::ui_for`). FLT's three pages, RES's three, MOD at E2
    // with `>`, OSC at D1R with both arrows and at OP6 with `<`, AMP bare.
    // Re-recorded: the row's pages in full words (`ROW_WORDS`), OSC's operators
    // `OP1`–`OP6` (ADR 0319).
    ("row_flt", 0x51ab20fe12e65d68),
    ("row_res", 0x52e7d782b213fed2),
    ("row_mod", 0x7c2b4f04fda6fd7a),
    ("row_osc_mid", 0xcb54bff6693a9f55),
    ("row_osc_last", 0xbb77ca69f09ff1f4),
    ("row_osc_ops", 0xc1e38af115bc0f25),
    ("row_amp", 0xd04051edfa5af421),
    // New: VA OSC1 and OSC2 under STACK and ROW; the ROW bar says OSC1 / OSC2, not OSCILLATOR n.
    ("va_osc1", 0xd1e3b5b0c3a7a4fa),
    ("va_osc2", 0x8a5151f88fc586c3),
    // Then the row gains NOISE (ADR 0197): OSC1 · OSC2 · NOISE · PITCH.
    ("row_va_osc1", 0x01e9fb37113f3233),
    ("row_va_osc2", 0x27885c19410d9a3f),
    ("env_a", 0x4e9f3138703615bb),
    ("env_b_env_ad", 0xcfb572705ac049f9),
    ("env_b_env_ahr", 0x8027de37baeab87c),
    ("env_b_env_cycle", 0xfa9c03d64def296e),
    ("env_b_lfo_free", 0x2b83679fab6288dc),
    ("env_b_lfo_sync", 0x3a50202b47f9d61c),
    ("env_b_lfo_lfv", 0x08a5dca5aa5715c5),
    ("env_b_burst_ad", 0x2b1e2232c9647c44),
    ("env_b_burst_ahr", 0xc8d91ad6c14aaf4f),
    ("env_b_burst_cycle", 0xace5233f63f26a97),
    ("spd", 0x8354b555c4c1c4a0),
    // Re-recorded: the scope draws the LFO and each control its glyph;
    // RATE reads Hz (ADR 0177). Then re-recorded on the merge with private #614: the
    // chain map without DRV under main's LFO page.
    ("lfo_classic", 0x7568fbe111210775),
    ("lfo_func", 0xae823f94b4712202),
    // Re-recorded: AMP is the sends over FOLD, VEL, MIX, SYM one page down (sends Task 5);
    // mod_matrix_wide primes FOLD and MIX on their new cells. Then AMP is
    // the sends and VEL alone, SYM gone (private #614).
    ("amp_vel_dimmed", 0xe0e9af0d1e5315c0),
    ("amp_gate", 0x6ae868aee0dac711),
    // AMP › STEREO (ADR 0294).
    ("amp_stereo", 0x36c6666eafed4366),
    ("amp_sends", 0xec1cbb1eea22aa2f),
    ("amp_vel_live", 0xde881b03c2abdd57),
    // Re-recorded: PIT shows SNAP on E (TAPE Task 12b).
    // Re-recorded: a knob that glides shows a bar (ADR 0112).
    // Re-recorded: the scope's corner reads REF C4 (ADR 0201).
    ("algo_pitch", 0xa855bcd114423926),
    // Re-recorded: the EXC node (plan Task 13).
    // Re-recorded: PIT shows SNAP on E (TAPE Task 12b).
    // Re-recorded: a knob that glides shows a bar (ADR 0112).
    // Re-recorded: the scope's corner reads REF C4 (ADR 0201).
    ("modal_pitch", 0xb27a796f6f0f6d1e),
    // PIT on TAPE, SNAP MUSICAL: PITCH +19 in three clicks (TAPE Task 12b);
    // again for Task 15: PIT hangs under DECK.
    // Re-recorded: a knob that glides shows a bar (ADR 0112).
    // Re-recorded at the main merge: the header's Part dots (ADR 0150).
    // Re-recorded: its map names the machine, LOOP (ADR 0178).
    ("tape_pitch_musical", 0x1c3242673ae52f1c),
    // New: PIT's tuner (ADR 0201). Re-recorded at the integration: the map
    // under it says WALK (ADR 0203) and NOISE above PIT (ADR 0197).
    ("algo_pitch_note", 0x727a423bff17eae2),
    ("tape_pitch_root_unknown", 0x41efd681879222dd),
    ("large_va_pitch_note", 0x8a4d4faf7be0656d),
    // Re-recorded: the EXC node (plan Task 13).
    ("modal_exc", 0x531521dfbb4bf66c),
    // Re-recorded: the EXC node (plan Task 13).
    ("modal_exc_bank", 0xc82ee40dd02e8680),
    // Re-recorded: the EXC node (plan Task 13).
    ("modal_exc_bowed", 0x03aea24f2e3249fb),
    // Re-recorded: the EXC node (plan Task 13).
    ("modal_home", 0xedcfc7a8ab947a47),
    // Re-recorded: the EXC node (plan Task 13).
    ("modal_mdl2_symp", 0x958ab40a1a23a253),
    // Re-recorded: the EXC node (plan Task 13).
    ("modal_home_bowed", 0xedeb3ad6cfdbe66e),
    // Re-recorded: the EXC node (plan Task 13).
    ("modal_amp", 0x1732d805370d1645),
    // The Mix chain's map loses its TAPE node without `master-tape`
    // (ADR 0055); with it they have their own rows, run by `just test`.
    // Re-recorded: PRT's map node has VOICES under it (ADR 0281).
    #[cfg(not(feature = "master-tape"))]
    ("mixer_part", 0x9a39a0f2a0286417),
    #[cfg(not(feature = "master-tape"))]
    ("mixer_part_voices", 0x53ebc8ea314713c2),
    // mixer_sends, mixer_out_p2 re-recorded: the sends are the Sound's OUT block (ADR 0123).
    #[cfg(not(feature = "master-tape"))]
    ("mixer_sends", 0xd578b9a674b7fb77),
    // New for ADR 0324: the chorus's FLANGER moiré and PHASER ray gun.
    #[cfg(not(feature = "master-tape"))]
    ("mixer_fx_chorus_flanger", 0x429c4b0b20c6cbb7),
    #[cfg(not(feature = "master-tape"))]
    ("mixer_fx_chorus_phaser", 0x5dea656b9028f294),
    // Re-recorded: TYPE in front (ADR 0202).
    #[cfg(not(feature = "master-tape"))]
    ("mixer_fx_delay", 0x0858ddab18f1090a),
    // TYPE first, the panel's units, and REV › MORE (reverb TYPEs T6);
    // the REV pages re-recorded for RATE's default and law (ADR 0121).
    #[cfg(not(feature = "master-tape"))]
    ("mixer_fx_reverb", 0x4f823234d40bbfc4),
    #[cfg(not(feature = "master-tape"))]
    ("mixer_fx_reverb_more", 0x67d0dc4e7198932c),
    // HALL (its SIZE cell PLATE at SIZE 0) and GATE, each page (T10);
    // MORE re-recorded: the SYNC cell, and GATE's synced LENGTH (T12).
    #[cfg(not(feature = "master-tape"))]
    ("mixer_fx_reverb_hall", 0xdda5ec1b61316b36),
    #[cfg(not(feature = "master-tape"))]
    ("mixer_fx_reverb_hall_more", 0xed2c1f1cc1ae1563),
    // HALL re-recorded as fitted (T10b): its knobs, SPREAD, MORE 2's DENSITY.
    #[cfg(not(feature = "master-tape"))]
    ("mixer_fx_reverb_hall_more2", 0x2803da1ca58848ff),
    // REV › DUCK (ADR 0295).
    #[cfg(not(feature = "master-tape"))]
    ("mixer_fx_reverb_duck", 0x61b92168727683fa),
    #[cfg(not(feature = "master-tape"))]
    ("mixer_fx_reverb_gate", 0xe7a27e3bf03f7f81),
    #[cfg(not(feature = "master-tape"))]
    ("mixer_fx_reverb_gate_more", 0x343e170f63c10d89),
    #[cfg(not(feature = "master-tape"))]
    ("mixer_fx_reverb_gate_sync", 0xdab9b34a43a58751),
    // BLOOM, each page (T11).
    #[cfg(not(feature = "master-tape"))]
    ("mixer_fx_reverb_bloom", 0x1958625eb97cdd65),
    #[cfg(not(feature = "master-tape"))]
    ("mixer_fx_reverb_bloom_more", 0x3ecbb992e1f631b3),
    // Re-recorded: the map's DLY branch holds GRAIN (ADR 0202).
    #[cfg(not(feature = "master-tape"))]
    ("mixer_fx_delay_char", 0x9516a3306e4a4c36),
    // GRAIN: DLY, DLY › GRAIN at PITCH +12, and bank 2 closed (ADR 0202).
    #[cfg(not(feature = "master-tape"))]
    ("mixer_fx_delay_grain", 0xef1ed3ecaaa14bba),
    #[cfg(not(feature = "master-tape"))]
    ("mixer_fx_delay_grain_page", 0x2f7ae84534b38a06),
    #[cfg(not(feature = "master-tape"))]
    ("mixer_fx_delay_grain_needs_update", 0x78f187e3b2f91fe7),
    // SYNC (ADR 0302): TIME reads its note; CHAR and GRAIN above hold
    // SYNC in cell E.
    #[cfg(not(feature = "master-tape"))]
    ("mixer_fx_delay_sync", 0xf9941b61166b8fde),
    #[cfg(not(feature = "master-tape"))]
    ("mixer_master", 0x8fdc1da08a61e440),
    #[cfg(not(feature = "master-tape"))]
    ("mixer_master_level", 0xdb7d4a06628a9c1b),
    // KEY in MST's cell E, MAKEUP on LVL's C, the key under the curve
    // (ADR 0303).
    #[cfg(not(feature = "master-tape"))]
    ("mixer_master_key", 0x587fede5712909fd),
    // Re-recorded: the map names the master tape MTP, not REEL (private #646).
    // Re-recorded: PRT's map node has VOICES under it (ADR 0281).
    #[cfg(feature = "master-tape")]
    ("mixer_part", 0x7b06e645aff446d1),
    #[cfg(feature = "master-tape")]
    ("mixer_part_voices", 0xff983f205e596134),
    #[cfg(feature = "master-tape")]
    ("mixer_sends", 0xda65a8a7d63fcc81),
    // DLY's branch hides REV's label it ran into (TAPE Task 15). With master-tape
    // the delay pages, GRAIN's among them (private #749), map seven nodes with MTP (private #756).
    // ADR 0324's chorus pages, with MTP on the map.
    #[cfg(feature = "master-tape")]
    ("mixer_fx_chorus_flanger", 0xccdb9806b6c65165),
    #[cfg(feature = "master-tape")]
    ("mixer_fx_chorus_phaser", 0x033b565c849410ce),
    #[cfg(feature = "master-tape")]
    ("mixer_fx_delay", 0x5b21af63949b68dc),
    #[cfg(feature = "master-tape")]
    ("mixer_fx_reverb", 0x4dc769fd12091957),
    #[cfg(feature = "master-tape")]
    ("mixer_fx_reverb_more", 0x386995255309a673),
    #[cfg(feature = "master-tape")]
    ("mixer_fx_reverb_hall", 0x96b66494e33131c9),
    #[cfg(feature = "master-tape")]
    ("mixer_fx_reverb_hall_more", 0x40ea9f8b334fe91c),
    #[cfg(feature = "master-tape")]
    ("mixer_fx_reverb_hall_more2", 0xec9dcc70c3dcc1e8),
    #[cfg(feature = "master-tape")]
    ("mixer_fx_reverb_duck", 0x992a26843e1361a9),
    #[cfg(feature = "master-tape")]
    ("mixer_fx_reverb_gate", 0x7f8d7ae08ef421ae),
    #[cfg(feature = "master-tape")]
    ("mixer_fx_reverb_gate_more", 0xee4c4f5fda5a5e62),
    #[cfg(feature = "master-tape")]
    ("mixer_fx_reverb_gate_sync", 0xca91b1498a570a3e),
    #[cfg(feature = "master-tape")]
    ("mixer_fx_reverb_bloom", 0x5ee28976325a22aa),
    #[cfg(feature = "master-tape")]
    ("mixer_fx_reverb_bloom_more", 0xa4268cf47ee3f2ec),
    #[cfg(feature = "master-tape")]
    ("mixer_fx_delay_char", 0xf736f15aa7f13ba4),
    #[cfg(feature = "master-tape")]
    ("mixer_fx_delay_grain", 0x869e1540291fb66c),
    #[cfg(feature = "master-tape")]
    ("mixer_fx_delay_grain_page", 0xe77b33e5d4664d60),
    #[cfg(feature = "master-tape")]
    ("mixer_fx_delay_grain_needs_update", 0xdae5d78bf064f3f5),
    #[cfg(feature = "master-tape")]
    ("mixer_fx_delay_sync", 0x6953a742e52a5f70),
    #[cfg(feature = "master-tape")]
    ("mixer_tape", 0xd56bc8774f6193e4),
    #[cfg(feature = "master-tape")]
    ("mixer_master", 0xd0efbdb60b78b26e),
    #[cfg(feature = "master-tape")]
    ("mixer_master_level", 0x515e030fe1adb435),
    #[cfg(feature = "master-tape")]
    ("mixer_master_key", 0x80217e6639d75847),
    #[cfg(not(feature = "master-tape"))]
    ("mixer_out_p2", 0xebc3814764c9a5cd),
    #[cfg(feature = "master-tape")]
    ("mixer_out_p2", 0x9803b402170f8c7f),
    ("algo_out_p3", 0x543753bd58a29fa6),
    // Re-recorded: four fixed columns, FREQ Q VCA FOLD (filter-types § 7);
    // then ALGO's ten rows of 14, OP5 and OP6 with X cells (Task 17);
    // then FOLD's column named FX (private #614), here and in the next three.
    ("mod_matrix", 0x3e8a8279546f39ca),
    // Task 9 (private #614): its FX headers read SOFT's TONE, not SHAP.
    ("mod_matrix_wide", 0x2a2f8bbb0ca0416a),
    // OP5 → FREQ, the cursor on OP5's X cell and its hint; MODAL's eight
    // rows of 17 (Task 17).
    ("mod_matrix_algo_taps", 0x75fa771c24148945),
    ("mod_matrix_modal", 0x1efbd05266502c97),
    // Re-recorded: the pool meter, row costs, the hints' bytes (sound-pool
    // plan Task 6); and its refusal. Then the merge with filter-types: a
    // Sound is smaller (fixed columns, no registry entry).
    // Then, with the library_* screens: FACTORY joins the title and B ◂▸
    // moves to hint line 1 (showcase Task 4).
    // Maps as `Bindings` 0x001F: NEW's Sounds 34 B more (MIDI phase 1).
    ("sound_browser", 0x3edd10c40a4951bb),
    // pool_full, library_sounds/this_build/newer re-recorded: MAX_SOUND_COST 2288 → 2352 (VA).
    // Then pool_full: 2352 → 2544 (the formant fields).
    // Re-recorded at the merge: MAX_SOUND_COST 2688 (VOICEFX and PLAY's MODE).
    // Fourth TAPE merge: MAX_SOUND_COST 2656 (STAB, FB and TAPE), same picture.
    // Then SEM's MORPH: the dense fill leaves 0.1K FREE, not 0.0K. Then VA's
    // KIND and LEVEL (ADR 0197): each dense Sound 10 B more, the pool fills sooner.
    // Then the VCA's gate (ADR 0195): 15 B more. STRETCH GRAIN's four params
    // (ADR 0204): MAX_SOUND_COST 2720.
    // Maps as `Bindings` 0x001F: NEW's Sounds 34 B more (MIDI phase 1).
    ("sound_browser_pool_full", 0x4f2115395a858143),
    // The browser's title is its tabs and the Part (library plan Task 7); then
    // the LIBRARY tab: each Sound's build, its pages, what won't fit.
    // Merged: FACTORY in the title (showcase) beside the formant cost.
    // Maps as `Bindings` 0x001F: NEW's Sounds 34 B more (MIDI phase 1).
    ("library_empty", 0xd4f0b068fb297a11),
    // Maps as `Bindings` 0x001F: NEW's Sounds 34 B more (MIDI phase 1).
    ("library_no_card", 0x0ef3cabc0a005fac),
    // Maps as `Bindings` 0x001F: NEW's Sounds 34 B more (MIDI phase 1).
    ("library_sounds", 0xbec7d83f397940e2),
    // Maps as `Bindings` 0x001F: NEW's Sounds 34 B more (MIDI phase 1).
    ("library_this_build", 0x829879cdf7cd6545),
    // Maps as `Bindings` 0x001F: NEW's Sounds 34 B more (MIDI phase 1).
    ("library_cut_short", 0x1aa8b6c461a0b298),
    // Maps as `Bindings` 0x001F: NEW's Sounds 34 B more (MIDI phase 1).
    ("library_older", 0xc0c3d138fdb2a202),
    // Maps as `Bindings` 0x001F: NEW's Sounds 34 B more (MIDI phase 1).
    ("library_newer", 0x6cca8007b8187c03),
    // Maps as `Bindings` 0x001F: NEW's Sounds 34 B more (MIDI phase 1).
    ("library_wont_fit", 0x7d2db8a6cc7c6f03),
    // Maps as `Bindings` 0x001F: NEW's Sounds 34 B more (MIDI phase 1).
    ("library_pool_full", 0x6e75ee761f1f8c3b),
    ("library_naming", 0xa234ea336d54efbf),
    // The FACTORY tab: a row's description on line 2, the set's build on
    // line 3; empty, no card, and a TAPE file listed.
    // Re-recorded on the merge: the pool meter at the formant cost.
    // Maps as `Bindings` 0x001F: NEW's Sounds 34 B more (MIDI phase 1).
    ("factory_described", 0x3006cac3b9437a91),
    // Maps as `Bindings` 0x001F: NEW's Sounds 34 B more (MIDI phase 1).
    ("factory_empty", 0x4e7a62f82ecfe083),
    // Maps as `Bindings` 0x001F: NEW's Sounds 34 B more (MIDI phase 1).
    ("factory_no_card", 0xf2356a3f4d7b1db6),
    // Maps as `Bindings` 0x001F: NEW's Sounds 34 B more (MIDI phase 1).
    ("factory_tape_row", 0x4bd45a2cf12b8006),
    // Re-recorded: a fresh project's footer drops NEW (private #286).
    // Re-recorded: INVERT in cell F (ADR 0126).
    ("settings_personal_theme", 0x69eb789acb0d98db),
    // PERSONALIZE › CHAIN MAP: PAGES, ROW (ADR 0145).
    ("settings_personal_chain_map", 0x7aa40f30346b46bd),
    // Long user names, LARGE's pair (ADR 0154).
    // Maps as `Bindings` 0x001F: NEW's Sounds 34 B more (MIDI phase 1).
    ("sound_browser_long", 0x10e0bc2a1b2fa60b),
    // PERSONALIZE › TEXT SIZE at NORMAL (ADR 0154).
    ("settings_personal_text_size", 0x771bfc59119e85d2),
    // PERSONALIZE › PAD FOLLOW at IDLE (ADR 0268).
    ("settings_personal_pad_follow", 0x497d7bd253807ed7),
    ("settings_personal_algo", 0x58a2db7b44f67ab4),
    ("settings_personal_camera", 0x4da1c8220774daef),
    // Re-recorded for ADR 0224: SYNC's B cell is PROGRAM IN, OFF.
    ("settings_midi_sync", 0x46dea79f34ea9084),
    ("settings_midi_mpe", 0x99c383fb27b32791),
    // ADR 0260: AUDIO ROUTING › USB AUDIO.
    #[cfg(feature = "usb-audio")]
    ("settings_audio_usb", 0x51fd69f7c785bc65),
    ("settings_system_diag_aud_load", 0x7a49b957d6e98d9e),
    // Re-recorded: NEW holds TAPE's INIT too (TAPE Task 12), each Sound
    // sparser with the fixed columns, then VA's INIT: `12 · 2.2K`, 157K free.
    // Maps as `Bindings` 0x001F: NEW's Sounds 34 B more (MIDI phase 1).
    ("settings_project_pool", 0x960a342509ea0c21),
    // ORBIT's row opens its list (plan Task 17).
    ("settings_top", 0x08d6ee26dad9fb97),
    // Part 3's LIVE SNAP leaf (plan Task 15).
    ("settings_part_live_snap", 0x78c80cf3c4c1cc6a),
    // Part 1's RANDOMIZE, SEED 42 (ADR 0232).
    ("settings_part_randomize", 0x952fa34601d4bbb2),
    // SETTINGS › ORBIT and its SAVE TO PROJ (plan Task 17); the crumb
    // `SCENE n` (fix round 1).
    ("settings_orbit", 0xf0d520f40ac7f0bb),
    // Slot 3 written: MODIFIED, as ORBIT is in the project's CRC (Task 18).
    ("settings_orbit_save_to", 0xa4d2405ea9f09bf6),
    ("settings_load", 0x34b0bd576d341497),
    ("settings_prompt_load", 0xfb661eb8bbfd7b2b),
    ("settings_naming", 0x39679c2d5eca087a),
    // Every ORBIT page again for Task 16: the map gains SCN.
    // ORBIT's RHYTHM, CHRD and CUSTOM (plan Task 9); Task 10's header,
    // `SCENE n`, and the beat dot on the playing ones.
    // Re-recorded: a stepped param shows no bar (ADR 0112).
    ("orbit_rhythm", 0x6a2750f9c7181a45),
    // PLAY's cell (plan Task 14); KEY, SCALE and BARS gone to ORB; SEGS,
    // DEGREE and PLAY on A to C, D to F reserved (ADR 0079, 2026-10-03).
    ("orbit_chrd", 0x9e90b371b6b38670),
    // Chords played into segments: a name for a numeral (Task 14).
    ("orbit_chrd_played", 0x7739f4cbbc895e11),
    // ORB (plan Task 10); B to E gain KEY, SCALE, BARS, SCENE (ADR 0079),
    // and CUSTOM hangs under it; each ring's Part by its top and in RING,
    // and CUSTOM by EDIT on a named scale (ADR 0084).
    // Re-recorded: a stepped param shows no bar (ADR 0112).
    ("orbit_orb", 0xdd08d634fc91934e),
    ("orbit_orb_midi", 0x35a2ff6ecca97ad1),
    ("orbit_custom", 0x7c5bdf51a79d88a1),
    ("orbit_custom_named", 0x6f9acf1a43362d0e),
    // RING's VOICE and NOTES, a STEP ring's NOTES (plan Task 13).
    // Re-recorded: a stepped param shows no bar (ADR 0112).
    ("orbit_voice", 0x6500e49745a3f9dc),
    ("orbit_notes", 0x2865bfd4ee762860),
    // Re-recorded for private #961: eight chips are in the font a sharp fits.
    ("orbit_notes_step", 0x05fbacf2c8d5ac66),
    // 32 steps, step 32 picked: the row scrolled to its last eight.
    ("orbit_notes_step32", 0xb434a6c2c107d8c4),
    // TEXT SIZE LARGE (ADR 0154): each its NORMAL case's screen a size up.
    // Re-recorded on the merge of main (private #614): LARGE text (ADR 0154) over the
    // chain map without DRV, and FLT layout A: large_engine_algo,
    // large_algo_level, large_bigviz_filter, large_modal_amp, large_va_drive.
    ("large_engine_algo", 0x05c1170e863ceb31),
    ("large_algo_level", 0x14ef35031a573874),
    ("large_bigviz_filter", 0x817adbe81693e363),
    ("large_modal_amp", 0xb336bffa813829b0),
    // VA's NOISE page (ADR 0197): KIND · LEVEL; LEVEL at 60 with its bar;
    // KIND on DIGITAL.
    ("va_noise", 0xa02dcec5295dacbb),
    ("va_noise_level", 0x8994f6df7fba8367),
    ("va_noise_digital", 0x1eaa6a804b49021f),
    ("large_va_drive", 0x2257cff3560615e2),
    // The Mix chain's map has a TAPE node with `master-tape` (ADR 0055).
    #[cfg(not(feature = "master-tape"))]
    ("large_mixer_sends", 0x3ea6919e3a4e3772),
    #[cfg(feature = "master-tape")]
    ("large_mixer_sends", 0x2db88c25aaaa4ce0),
    ("large_settings_top", 0x9d2976351278b0df),
    // Re-recorded: PAD FOLLOW, a fifth row (ADR 0268).
    ("large_settings_personal", 0x7fb08f6d79eec40f),
    // Maps as `Bindings` 0x001F: NEW's Sounds 34 B more (MIDI phase 1).
    ("large_sound_browser", 0x6f98f58698dc1255),
    // Maps as `Bindings` 0x001F: NEW's Sounds 34 B more (MIDI phase 1).
    ("large_sound_browser_long", 0xa3f9ba036e5e694b),
    // Maps as `Bindings` 0x001F: NEW's Sounds 34 B more (MIDI phase 1).
    ("large_library_sounds", 0xf91bc5ae364fc05e),
    ("large_settings_text_size", 0xe57ffb4a4502d385),
    // SCN: a saved slot, SAVE's, a queued one filling (plan Task 16).
    ("orbit_scn", 0x7c2558bf895b7432),
    // TAPE's pages (TAPE Task 15): SRC, and DECK and the model page per machine.
    // Re-recorded at the main merge: the header's Part dots (ADR 0150).
    // Re-recorded: every machine cell shows its machine's glyph (ADR 0173).
    ("tape_src", 0x2ce444f656e7f685),
    ("tape_src_missing", 0x85708a674c5cfd05),
    // Re-recorded: MODEL lists ONE, LOOP and PING; DECK holds the glyph's
    // knobs, the model page TAPE, AGE, WOW and the rest (ADR 0178).
    ("tape_deck_oneshot", 0x8944e72960566c6b),
    ("tape_page_oneshot", 0xc3cd85e0a167dcc5),
    ("tape_deck_loop", 0x985dbe434b72743d),
    // New: bank 2 closed (ADR 0141).
    ("tape_deck_needs_update", 0x8ea88405e665e1bf),
    ("tape_page_loop", 0xe7cd81af75435750),
    ("tape_deck_tron", 0x1b5bd93b4f9c0f56),
    ("tape_page_tron", 0x2740d69794487bad),
    ("tape_deck_stretch", 0x20e758645ffd57e5),
    ("tape_page_stretch", 0x2d3d1c1a5b579443),
    ("tape_page_stretch_type", 0x83c0be743e8e02da),
    ("tape_deck_transwave", 0xde8bbeffbb06c81a),
    ("tape_page_transwave", 0x15ccdd37c0eb95e0),
    ("tape_deck_scrub", 0xda740d213c4e7248),
    ("tape_page_scrub", 0x659ce48876ea758d),
    ("tape_deck_pingpong", 0x11a47368772fcd7b),
    ("tape_deck_reverse", 0x5fcdae5da43716db),
    ("tape_deck_drift", 0x160c8f80a878e2db),
    ("tape_page_pingpong", 0xca0298768135a192),
    ("tape_strip_oneshot", 0xf2d5d8e8d317a65a),
    ("tape_strip_loop", 0x7c7e02bb60138e34),
    ("tape_strip_tron", 0x4a28255ecd58fa8c),
    ("tape_strip_stretch", 0xa8095293937600a7),
    ("tape_strip_transwave", 0x8578d1cff2b53962),
    ("tape_strip_scrub", 0x81d506fe7de6c3a2),
    ("tape_strip_pingpong", 0x83b65cfe419c64a1),
    ("tape_strip_loop_reversed", 0x8c6bc98f7858d886),
    ("tape_strip_oneshot_slice", 0x653bdf22c0400dea),
    ("tape_strip_oneshot_slice_reversed", 0xb25bf3e3ab896335),
    ("tape_strip_pingpong_reversed", 0xf1f38ad830237d16),
    ("tape_strip_tron_idle", 0xcce2e4d1be026dcf),
    ("tape_src_pool", 0x6ac82eb8b9a261f1),
    // Maps as `Bindings` 0x001F: NEW's Sounds 34 B more (MIDI phase 1).
    ("tape_src_card", 0x83a447e85f1aa483),
    // Maps as `Bindings` 0x001F: NEW's Sounds 34 B more (MIDI phase 1).
    ("tape_src_wont_fit", 0x1de0d425a65a9ffa),
    ("tape_src_loaded", 0x2570f7f781938fd9),
    ("tape_src_read_failed", 0xa7d6268da8eee639),
    ("busy", 0x198544cd36863145),
    ("toast_saved", 0xe344dd99a47d0dad),
    ("toast_exfat", 0xfc0cb3b4feb1a1b5),
    // Bank 2's install: DON'T POWER OFF over the whole screen.
    ("installing", 0xb2af55fe85e8e58d),
    // Its phase line at WRITING.
    ("installing_writing", 0x7f68e79694a6310d),
    // A slot holding other code: the install refused, nothing written.
    ("install_refused", 0xc046b081ce36613d),
    // New (MIDI phase 1, Task 13): MIDI MAP with every kind of control,
    // and FINE's pickup waiting below the knob.
    // midi_map_* re-recorded for ADR 0288: `+ NEW BINDING` ends the list
    // (its scroll bar), a Sound row's keys add EDIT TARGET; midi_map_layer
    // again: a layer row's keys stay B and E (no EDIT there).
    #[cfg(feature = "midi-map")]
    ("midi_map_mixed", 0xbceb78f40a940437),
    #[cfg(feature = "midi-map")]
    ("pickup_hint", 0xa90607689d854b4f),
    #[cfg(feature = "midi-map")]
    ("midi_map_pick", 0xe0f3c6a27ed04446),
    // Controller map EC4 picked, the bar on its first row (ADR 0255).
    #[cfg(feature = "midi-map")]
    ("midi_map_layer", 0x682c55b5eea4ad4a),
    // The bar on its row 0: rename and delete in the tail line.
    #[cfg(feature = "midi-map")]
    ("midi_map_layer_row0", 0x7f30bc83c4c02eb6),
    // New for ADR 0323: a flat map on VA, ALGO's rows dimmed; the same at
    // 40 rows, the bar on `+ NEW BINDING`. midi_map_layer re-recorded: a
    // map row's keys add EDIT TARGET.
    #[cfg(feature = "midi-map")]
    ("midi_map_flat", 0xbb0fd66e3c7bbbe7),
    #[cfg(feature = "midi-map")]
    ("midi_map_flat_new", 0xa21da13b7380b377),
    // New for ADR 0288: MIDI MAP's `+ NEW BINDING`, and pointing from it.
    #[cfg(feature = "midi-map")]
    ("midi_map_new_row", 0x0912b518f2717b3f),
    #[cfg(feature = "midi-map")]
    ("midi_map_pointing", 0xb477dffacf7b7f28),
    // DRUM's pages (ADR 0265, slice 1 Task 8). KIT's re-recorded for ADR
    // 0270's TONAL cell; drum_kit_machine's MACHINE reads BELL, its short;
    // drum_more's band draws the focused MACHINE's icon, large;
    // drum_kit_tonal's band says MIX + -/+ PAD, which steps the pad there.
    ("drum_kit", 0x56d07745de098d61),
    ("drum_kit_hint", 0xbc1f7defc070fe9a),
    ("drum_kit_machine", 0x2a6f27c504c4ecf0),
    // ADR 0318: pad 1 on NONE, MACHINE touched.
    ("drum_kit_none", 0xe6a86b0c50cb22e5),
    ("drum_kit_tonal", 0x4abc16a2fbe08a2d),
    ("drum_kit_tonal_clap", 0xe097d5da7b629a74),
    // drum_keys re-recorded for ADR 0280: CHOKE's hint line reads GROUPS 8/8.
    ("drum_keys", 0x64deb452cc630c17),
    ("drum_kit_variety", 0x6ae03d6a088612e1),
    ("drum_keys_variety", 0xc83f6b6dc14b5b5f),
    ("drum_keys_ninth", 0xe4a86de3f66faca5),
    ("drum_mch_kick", 0x594cf5845ea621b7),
    ("drum_mch_noise", 0xf5461cef3ef044be),
    ("drum_more", 0xee8182ab4e490390),
    // DRUM's FLT, AMP and MOD pages on pad 2 (ADR 0269, slice 2 Task 7):
    // the pad's curve and AHD, FMD's SEM OUTPUT the pad's; AMP's VEL lit (the pad's own).
    ("drum_flt_ladder", 0x43be25e55710a1df),
    ("drum_flt_sem", 0xc8012392d4981bc3),
    ("drum_flt_hint", 0x3a5a046f6b3281e5),
    ("drum_flt_fx_hint", 0xda5f12f5e007c358),
    ("drum_fmd_sem", 0x5b7b565a12fe0aa8),
    ("drum_amp", 0xbc5941949314d5df),
    ("drum_gate", 0xb501eeb461d297a5),
    ("drum_penv", 0xe4bb0864e3d62285),
    ("drum_plfo", 0xa6fcb88f71721ed4),
    ("drum_route", 0xf64831c15ebfa721),
    // PRISM's TONES HOME (PRISM plan Task 7). Re-recorded: HOME's MIX
    // (glyph review stage 1).
    ("prism_home", 0x804284ab8b97a84f),
    // FILTER on ALL, CUTOFF +12 (PRISM pictures plan Task 5); its band the
    // flat outlines of three OFF filters (glyph FILTER).
    ("prism_all_filter", 0x06205ee349df6b05),
    // HOME carrying A onto C (PRISM pictures plan Task 6). Re-recorded: MIX.
    ("prism_copy_carry", 0x065db948dfa46126),
    // MAX VOICES on a PRISM Part: N OF M TONES (PRISM pictures plan Task 7).
    // PRT's map has MTP on it with `master-tape`, as `mixer_part_voices`.
    #[cfg(not(feature = "master-tape"))]
    ("prism_voices_tones", 0x922bcbbc05deac9d),
    #[cfg(feature = "master-tape")]
    ("prism_voices_tones", 0xc07370ce77133cd3),
    // WAVE and PITCH pictures (PRISM glyphs).
    ("prism_wave_strike", 0x7fad4379dcc04805),
    ("prism_wave_loop", 0xbe2fc386efc1158f),
    ("prism_wave_rand", 0x4b26d1790c0d8c29),
    ("prism_wave_all", 0x22370402a236a474),
    ("prism_wave_table", 0xb7d946056fd6a986),
    ("prism_wave_noise", 0xbbc38107a8514576),
    ("prism_pitch", 0x6699576756598eca),
    ("prism_pitch_all", 0x420a4f2cba8a4c0b),
    ("prism_pitch_off", 0x164b5dad65f0fcac),
    // FILTER, L1 and FADE on the glyph design's GLASS BELLPAD, tone A
    // (glyph design `G['FILTER']`, `lfoPage`, `G['FADE']`).
    ("prism_filter", 0xd09fbad70efe5533),
    ("prism_filter_all", 0x34eefbf31da6048b),
    // Re-recorded: the traces start clear of the widest lane word (stage 1).
    ("prism_l1", 0xc19a35a05a739ca7),
    ("prism_l1_deep", 0x6b0f12d75501d6ba),
    ("prism_fade", 0xb42ad1efeb22b2c2),
    // The glyph pictures on the design's Sound (HOME and F.ENV's branch).
    // Re-recorded for the glyph review's stage 1: HOME is MIX or KEYS by
    // the focused cell, AMP takes the ALL line; KEYS redrawn as zone bars.
    ("prism_home_layers", 0xbf2cfa12cc5a9d96),
    ("prism_home_low", 0x6c2619b18d272b8a),
    ("prism_home_level", 0x78a34ece62df7a32),
    ("prism_home_all", 0x71695b7b95cfb1c1),
    ("prism_home_pan", 0x2ba534d35c9c2b09),
    // KEYS as zone bars: HIGH lit, ALL, a split with every tone on.
    ("prism_home_high", 0xf4dfa062ea9b2837),
    ("prism_home_keys_all", 0x6195236eda140c1b),
    ("prism_home_keys_split", 0x5fb905f3eb3ffcc5),
    ("prism_amp", 0x644e356596ccdbbe),
    ("prism_amp_all", 0x915b976fdb40281a),
    ("prism_fenv", 0x5ac509dfaab6ce12),
];

#[test]
fn screen_goldens_match() {
    let got: Vec<_> = case_names()
        .map(|name| {
            let fb = render(name);
            fb.dump(name);
            (name, fb.hash())
        })
        .collect();
    common::golden::check(GOLDENS, &got);
}

/// The LED's fill holds the peak, then falls to 0 over 150 ms, never
/// rising without a new peak (filter-types spec § 2, H1).
#[test]
fn clip_hold_holds_then_falls_in_150_ms() {
    use chimera_core::ui::ClipHold;
    let mut h = ClipHold::default();
    assert!(!h.lit());
    assert_eq!(h.step(1.0, 0), 1.0);
    let mut last = 1.0;
    for ms in [50, 100, 150] {
        let v = h.step(0.0, 50);
        assert!(v < last, "{ms} ms: {v} after {last}");
        if ms == 50 {
            assert_eq!(h.step(0.2, 0), v, "a smaller clip doesn't cut the fall");
        }
        last = v;
    }
    assert_eq!(last, 0.0);
    assert!(!h.lit(), "dark once the hold has ended");
    assert_eq!(h.step(0.5, 16), 0.5, "a new peak lights it again");
    assert!(h.lit());
}

#[test]
fn rendering_is_deterministic() {
    for &(name, _) in GOLDENS {
        assert_eq!(render(name).hash(), render(name).hash(), "{name}");
    }
}

#[test]
fn no_screen_draws_outside_240x320() {
    for &(name, _) in GOLDENS {
        assert_eq!(render(name).oob, 0, "{name}");
    }
}

/// BUSY and every toast draw only inside the band they report,
/// which the shell flushes, and draw something in every row of it.
#[test]
fn busy_draws_only_its_band() {
    use chimera_core::storage::FileError;
    use chimera_hal::store::{StoreError, Unsupported};
    let messages = [
        StoreError::NoCard,
        StoreError::Unsupported(Unsupported::Exfat),
        StoreError::Unsupported(Unsupported::NoPartitionTable),
        StoreError::Unsupported(Unsupported::NotFat(0)),
        StoreError::Unsupported(Unsupported::BadBootSector),
        StoreError::Unsupported(Unsupported::FatNotMirrored),
        StoreError::NotFound,
        StoreError::Full,
        StoreError::Timeout,
        StoreError::Corrupt,
        StoreError::Io,
    ]
    .map(StoreError::message)
    .into_iter()
    .chain(
        [
            FileError::Truncated,
            FileError::BadMagic,
            FileError::BadCrc,
            FileError::NeedsNewerFirmware,
            FileError::WrongKind,
            FileError::Bounds,
            FileError::BadName,
            FileError::Corrupt,
        ]
        .map(FileError::message),
    );
    let overlays = [Overlay::Busy].into_iter().chain(
        core::iter::once("SAVED")
            .chain(messages)
            .map(Overlay::Toast),
    );
    for label in overlays {
        let (fb, (y0, y1)) = render_overlay(label);
        assert_eq!(fb.oob, 0, "{label:?} draws off screen");
        assert!(y0 < y1 && y1 as usize <= H, "{label:?}: {y0}..{y1}");
        for y in 0..H {
            let row = &fb.px[y * W..(y + 1) * W];
            let inside = (y0 as usize..y1 as usize).contains(&y);
            assert_eq!(row.iter().any(|&p| p != 0), inside, "{label:?} row {y}");
        }
    }
}

/// PRISM's `N OF M TONES` band follows the tones sounding: drawn
/// incrementally over a frame already on screen, a change of N repaints it
/// as a fresh draw would.
#[test]
fn prism_voices_band_follows_the_tones_sounding() {
    use chimera_core::dsp::algo::engine::FormantView;
    use chimera_core::ui::perf::PerfStats;
    let audio = audio_fixture();
    let scope = scope_fixture();
    let mut ui = ui_for("prism_voices_tones");
    let mut shown = Fb::new();
    ui.render_dirty_with_audio(&mut shown, &PerfStats::zero(), Some(&audio), &scope);
    let mut views = [FormantView::NONE; chimera_core::hw::MAX_PARTS];
    views[0].tones = 6;
    ui.set_formant_views(&views);
    ui.render_dirty_with_audio(&mut shown, &PerfStats::zero(), Some(&audio), &scope);
    let fresh = render_ui(&ui);
    assert_eq!(shown.hash(), fresh.hash(), "the band shows 6 tones");
}

/// A carry's hint on a cell-grid tone page follows the carry: drawn
/// incrementally, its start past 500 ms, a step onto a tone whose cells
/// print the same, a step back onto the source, the copy and a cancel each
/// repaint the band as a fresh draw would. INIT's tones print alike.
#[test]
fn prism_carry_hint_follows_the_carry_on_filter() {
    use chimera_core::ui::UiState;
    use chimera_core::ui::perf::PerfStats;
    use chimera_hal::ButtonId;
    let audio = audio_fixture();
    let scope = scope_fixture();
    let mut ui = ui_for("prism_home");
    for _ in 0..3 {
        tap(&mut ui, ButtonId::Edit);
    }
    let mut shown = Fb::new();
    let mut check = |ui: &mut UiState, input: Input, what: &str| {
        feed(ui, input);
        ui.render_dirty_with_audio(&mut shown, &PerfStats::zero(), Some(&audio), &scope);
        assert_eq!(shown.hash(), render_ui(ui).hash(), "{what}");
    };
    let held = || Input::held(ButtonId::Mix);
    check(&mut ui, held().at(0), "FILTER on A");
    check(
        &mut ui,
        Input::chord(ButtonId::Mix, ButtonId::Plus).at(0),
        "armed on B",
    );
    check(
        &mut ui,
        held().and_held(ButtonId::Plus).at(600),
        "carrying A onto B",
    );
    check(
        &mut ui,
        Input::release(ButtonId::Plus)
            .and_held(ButtonId::Mix)
            .at(610),
        "PLUS up",
    );
    check(
        &mut ui,
        Input::chord(ButtonId::Mix, ButtonId::Plus).at(700),
        "onto C",
    );
    check(&mut ui, held().at(710), "PLUS up on C");
    check(
        &mut ui,
        Input::chord(ButtonId::Mix, ButtonId::Minus).at(800),
        "back onto B",
    );
    check(
        &mut ui,
        Input::chord(ButtonId::Mix, ButtonId::Minus).at(900),
        "onto A: cancels",
    );
    check(&mut ui, held().at(910), "MINUS up on A");
    check(
        &mut ui,
        Input::chord(ButtonId::Mix, ButtonId::Plus).at(1_000),
        "onto B",
    );
    check(&mut ui, Input::release(ButtonId::Mix).at(1_010), "copied");
    check(
        &mut ui,
        Input::chord(ButtonId::Mix, ButtonId::Plus).at(2_000),
        "armed on C",
    );
    check(
        &mut ui,
        held().and_held(ButtonId::Plus).at(2_600),
        "carrying B onto C",
    );
    check(
        &mut ui,
        Input::press(ButtonId::B1).and_held(ButtonId::Mix).at(2_700),
        "B1 cancels",
    );
}

/// HOME's picture follows every cell it draws (PRISM glyph review,
/// stage 1): drawn incrementally, each knob turned (TONE through PAN,
/// so MIX then KEYS) repaints the band as a fresh draw would, and moves
/// what the picture shows.
#[test]
fn prism_home_picture_follows_its_cells() {
    use chimera_core::ui::perf::PerfStats;
    use chimera_hal::EncoderId;
    let audio = audio_fixture();
    let scope = scope_fixture();
    let mut ui = ui_for("prism_home_layers");
    let mut shown = Fb::new();
    ui.render_dirty_with_audio(&mut shown, &PerfStats::zero(), Some(&audio), &scope);
    for (knob, cell) in [
        (EncoderId::C, "LEVEL"),
        (EncoderId::B, "WAVE"),
        (EncoderId::A, "TONE"),
        (EncoderId::D, "LOW"),
        (EncoderId::E, "HIGH"),
        (EncoderId::F, "PAN"),
    ] {
        let before = render_ui(&ui).hash();
        feed(&mut ui, Input::turn(knob, -6));
        ui.render_dirty_with_audio(&mut shown, &PerfStats::zero(), Some(&audio), &scope);
        let fresh = render_ui(&ui).hash();
        assert_ne!(fresh, before, "{cell} moves the picture");
        assert_eq!(shown.hash(), fresh, "{cell} repaints the band");
    }
}

/// PRISM's `N OF M TONES` band follows the pool: drawn incrementally, a
/// change in what admission holds back (`reserve`) changes M and
/// repaints the band as a fresh draw would.
#[test]
fn prism_voices_band_follows_the_pool() {
    use chimera_core::ui::perf::PerfStats;
    let scope = scope_fixture();
    let mut ui = ui_for("prism_voices_tones");
    let mut shown = Fb::new();
    let audio = audio_fixture();
    ui.render_dirty_with_audio(&mut shown, &PerfStats::zero(), Some(&audio), &scope);
    let mut held = audio_fixture();
    held.reserve = held.reserve.saturating_add(20_000);
    ui.render_dirty_with_audio(&mut shown, &PerfStats::zero(), Some(&held), &scope);
    let mut fresh = Fb::new();
    ui.render_with_audio(&mut fresh, &PerfStats::zero(), Some(&held), &scope);
    assert_ne!(render_ui(&ui).hash(), fresh.hash(), "the reserve moves M");
    assert_eq!(shown.hash(), fresh.hash(), "the band shows the new M");
}

/// The same band follows the Sound: tones turned off change M.
#[test]
fn prism_voices_band_follows_the_sound() {
    use chimera_core::project::PartId;
    use chimera_core::ui::perf::PerfStats;
    let scope = scope_fixture();
    let audio = audio_fixture();
    let mut ui = ui_for("prism_voices_tones");
    let mut shown = Fb::new();
    ui.render_dirty_with_audio(&mut shown, &PerfStats::zero(), Some(&audio), &scope);
    let before = render_ui(&ui).hash();
    let sound = &mut ui.project_mut().edit_part(PartId::ALL[0]).sound;
    let prism = sound.params.prism_mut().expect("a PRISM Sound");
    for tone in prism.tones.iter_mut().skip(1) {
        tone.on = false;
    }
    ui.render_dirty_with_audio(&mut shown, &PerfStats::zero(), Some(&audio), &scope);
    assert_ne!(render_ui(&ui).hash(), before, "one tone on moves M");
    assert_eq!(
        shown.hash(),
        render_ui(&ui).hash(),
        "the band shows the new M"
    );
}
