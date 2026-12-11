<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0398. CAMERA sets the panel's refresh for filming

- **Status:** Proposed (2026-12-11)
- **Deciders:** owner (2026-12-11: camera mode in 0.4.1, a small bank 1 growth allowed), firmware (the rates, the cell's place and values)
- **Applies to:** `chimera-hal/src/panel.rs` (`FrameRate`, `init`, `tend`, `set_frame_rate`); `chimera-engine/src/theme_settings.rs` (`Camera`, `ThemeSettings::CAMERA`); `chimera-core/src/ui/theme_settings.rs` (`frame_rate`); `chimera-core/src/ui/settings/tree.rs` (PERSONALIZE › CAMERA); `chimera-board/src/display.rs`, `chimera-board/src/lib.rs` (`apply_theme`)

## Context
A user filming the unit at 30 fps with a 1/60 s shutter saw the screen flicker (chimera-releases#17). The backlight is not it: TIM1 drives it at 20 kHz, hundreds of periods in any exposure. The panel's scan is: an LCD's light ripples once a frame as each line is driven.

Chimera's init (from PreenFM3's `ili9341.c`) sends FRMCTR1 `B1h 00 18`: DIVA 00, RTNA 24 clocks a line. The datasheet (V1.11 § 8.3.2) gives frame rate = fosc / (clocks per line × division ratio × (lines + VBP + VFP)), with fosc 615 kHz (§ 7.2.1), lines 320 (`B6h`'s NL 27h) and VFP = VBP = 2 (`B5h`'s reset, never written): 615 000 / (24 × 324) = 79.1 Hz, the table's 79 Hz. The chip's own reset, RTNA 27, is 70 Hz; the panel has never run at it.

A camera exposure of T seconds collects f × T frames of ripple. When that count is whole, every exposure gathers the same light whatever its phase; when it is not, the leftover fraction moves with the phase and shows as a band rolling through the picture. At 79.1 Hz a 1/60 s exposure holds 1.32 frames.

## Decision
1. SETTINGS › PERSONALIZE gains CAMERA, a one-cell leaf (the THEME page's six cells are taken), the cell CAMERA with OFF, 60 HZ and 50 HZ, named for the mains standard a camera's anti-flicker setting uses. Disk codes 0, 1, 2 are frozen; it is held in the THEME block and stored in SYSTEM with it. A SYSTEM without it, or with an unknown code, loads OFF.
2. OFF MUST keep `B1h 00 18` (79 Hz): today's init, byte for byte.
3. 60 HZ MUST send RTNA 16 (`B1h 00 10`), 118.6 Hz: 1.98 frames in 1/60 s, 0.99 in 1/120 s. 50 HZ MUST send RTNA 19 (`B1h 00 13`), 99.9 Hz: 2.00 frames in 1/50 s, 1.00 in 1/100 s. DIVA stays 00 throughout.
4. The rate is a type, `chimera_hal::panel::FrameRate`; its constructor is private, so the only rates are its consts `STOCK`, `HZ119` and `HZ100`, each checked against the datasheet's prohibited RTNA 0–15 when the const is built. `panel::init` and `panel::tend` take it, so the health check's re-init (ADR 0326) MUST send the chosen rate, not the table's.
5. A change applies live, one FRMCTR1 write from `apply_theme`; no restart.

## Check
`chimera-core/tests/camera_test.rs` (each choice's bytes and nominal rate; OFF's init unchanged; the rate in the table's place); `panel_link_test::a_re_init_keeps_camera_s_rate`; `system_file_test` `a_system_from_before_camera_is_off`; the screen golden `settings_personal_camera`; the `disk_codes_v1`, `nrpn_v1` and editor `settings-schema` fixtures.

## Alternatives considered
- **About 60 Hz** (RTNA 31 is 61.2 Hz; exactly 59.3 needs DIVA 01): fits 1/60 and 1/30 but not 1/120, and halves the scan rate a viewer sees in person.
- **One mode at 119 Hz**: 2.37 frames in 1/50 s, so a 25 or 50 fps camera keeps the band. 50 HZ is the 100 Hz row of the same table.
- **The camera's job**: a user can set a 1/79 s shutter, but cameras rarely offer it, and the issue asks not to tune by trial.
- **Backlight PWM**: already 20 kHz; not the cause.
- **A cell on THEME**: no free cell.

## Consequences
- The datasheet gives fosc only as 615 kHz with a ±10 % allowance (§ 7.3's example); this unit's oscillator is unmeasured. At −10 % 60 HZ would be 107 Hz, 1.78 frames in 1/60 s: better than OFF's 1.32 but not clean. The owner's filming is the measurement this rests on; if a unit's band persists, a finer RTNA step is the next lever.
- A faster scan may draw slightly more panel current; unmeasured. No CPU or SPI cost: the framebuffer's flushes are ours and do not follow the scan.
- The health check reads RDDPM, MADCTL and COLMOD back (ADR 0332), not FRMCTR1: a byte the link garbles there goes unseen until the next re-init, the same blind spot as the rest of init's registers. Its only effect is a frame rate off the chosen one.
- Flash: bank 1 grows 540 B in the default build, 468 B with ORBIT, 468–684 B across the 13 budgeted sets (measured on the branch merged with main 4a276691; `tools/bank1-budget.txt` names this ADR). About two thirds is closed-door data (the spec, codes and names, the page, leaf and row); the rest is the FRMCTR1 write in `apply_theme`, the substitution in `panel::init` and the block's match arms. Bank 2: +128 B default, +32 B ORBIT. The owner allowed the growth. RAM: one byte for the setting, one focus slot (page id 122).
- SETTINGS now has 33 values, past one word: `ed since`'s SETTINGS mask (`console/ed/since.rs`, `SETTINGS_WORDS`) takes two.
- The editor's settings schema gains the CAMERA page; its fixture in chimera-releases must be regenerated.

## Sources
ILI9341 datasheet V1.11 (ILI Technology): § 8.3.2 FRMCTR1 (pp. 155–156), § 7.2.1 (p. 52, fosc 615 kHz), § 7.3 (p. 53, ±10 %). [0326](0326-keep-the-display-link-at-50-mhz-and-re-init-a-panel-that-leaves-its-mode.md), [0332](0332-the-real-panels-answer.md), [0033](0033-theme-applied-in-the-display-shell.md). joegiralt/chimera-releases#17. PreenFM3 `lib/Src/ili9341.c` (the `B1h 00 18` init).
