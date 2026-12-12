# CLAUDE.md — Chimera Synth Firmware

## What this project is

Chimera is a custom Rust firmware for the PreenFM3 hardware (STM32H753). It replaces the stock FM synthesizer with a multi-engine, multitimbral digital synth with chain-based LSDJ-style navigation.

Decisions: `docs/adr/README.md` (the index; every later decision lives in an ADR). Current specs: `docs/chimera-product-architecture.md`, `docs/chimera-sitemap.md`, `docs/chimera-modulation-spec.md`, and the feature specs in `docs/superpowers/specs/`. `docs/chimera-synth-design.md` is the 2026-04 first draft, superseded in most parts.

## Workspace layout

```
chimera-engine/      — no_std model and DSP, everything the audio runs (opt 2)
chimera-core/        — no_std UI, console and params; re-exports the engine (opt z)
chimera-hal/         — trait definitions (Controls, ChimeraDisplay, Link, Store, Files)
chimera-board/       — the unit off the audio path: boot, UI loop, drivers (opt z)
chimera-stm32/       — hardware target: main, audio ISR, MIDI DIN, bench (opt 2)
chimera-image/       — bank 2's image: header, seal, the door (ADR 0137)
chimera-midi/        — MIDI vocabulary and pure decisions
chimera-fat/         — FAT16/FAT32 over chimera-hal's store
chimera-theory/      — music theory as const data
chimera-waves/       — ALGO's wave-table recipes (ADR 0023)
chimera-circuits/    — circuit models kept for reference (ADR 0196)
chimera-screen/      — the browser editor's glyphs (headless UiState, WASM)
chimera-desktop/     — simulator (minifb window, cpal audio) and importers
chimera-utils/       — host tools: A/B renders, clips, budget measures
chimera-tools/    — host lint/budget/release tools, the USB console's developer commands (Rust ports of tools/*.py)
chimera-bootloader/  — Chimera's own jump stub (bootloader.bin), never shipped
(editor)             — the Elm browser editor and site live in joegiralt/chimera-releases (`editor/`)
tools/               — the players' USB tool (chimera-usb.py) and the checks' data
```

## Task runner

| Task | Command |
|---|---|
| Desktop simulator | `just desktop` |
| Build firmware | `just firmware` |
| Check all | `just check` |
| Tests | `just test` |
| Clippy | `just clippy` |
| Flash to hardware | `just flash` |

## Hardware

- STM32H753 @ 480 MHz, 2 MB flash in two 1 MB banks; firmware at 0x08020000 (bank 1, 917,504 B); bank 2 per private #460
- ILI9341 240x320 TFT via SPI1
- 3x CS4344 DAC via SAI (48 kHz, 32-bit)
- HC165 shift registers for encoders/buttons (3 GPIO pins: DATA, LOAD, CLK)
- USART1 MIDI @ 31250 baud + USB MIDI
- SD card via SPI2

## Rules

- No `unsafe` without `// SAFETY:` comment
- No heap allocation in audio callback
- No libc
- Audio thread never blocks, never allocates
- All parameter changes lerped in UI — never snap
- Type-driven first: if the type system can solve it, it must. Encode invariants in types — newtypes for units and ranges (`Hz`, `MidiNote`), enums over magic numbers, illegal states unrepresentable, `const` validation of statics — so the compiler rejects misuse. Use a runtime check or test only for what a type can't express; reviews flag any check or test a type could replace.
- Code is neat and organised, written to be read by people and by robots. Files: soft limit 1,000 lines, hard limit 2,000 — past it, split the file. `just file-size` warns past 1,000 and fails past 2,000 (ADR 0342).
- No single-letter names: a name says what it holds. Allowed: `x`/`y` only for screen coordinates and DSP samples (anywhere else, name it); `_`, generic and lifetime parameters, closure parameters on one line (`.map(|v| v * 2)`). Loop indices get names (`idx`, `voice_idx`, `row`), never `i`/`j`. `just idents` ratchets the old ones down (ADR 0342).
- Follow the Rust API Guidelines and standard naming (`UpperCamelCase` types, `snake_case` items, `SCREAMING_SNAKE_CASE` consts, `as_`/`to_`/`into_` conversions); type-driven stays the core rule.
- No surprise mass refactors: a large refactor or sweeping style change needs an issue agreed with the maintainer first, then lands in small move-only steps. A refactor commit changes no behaviour, goldens stay bit-identical, and each symbol keeps its flash bank (`chimera-stm32/build.rs` places bank 2 by module path).
- Bugs, known issues and follow-ups go in a GitHub issue, never in repo files, in the repo the fix lands in: firmware code (engine and every hardware port) in joegiralt/chimera, labelled `preenfm3` or `blackbox` (neither for the shared engine); the PreenFM3 editor, site, manual and downloads in joegiralt/chimera-releases. Users file in their hardware's releases repo; code issues are transferred to chimera.
- Reference an issue as `chimera#N` or `chimera-releases#N` (or a full URL in docs a user reads), never a bare `#N`. `private #N` is the archived private tracker; `docs/private-issues.md` maps the ones imported to their public numbers (ADR 0346).
- joegiralt/chimera is the source of truth; chimera-private takes no new work and is archived when 0.4.1 ships.
- Decisions that constrain future work (architecture, algorithm choice and provenance, UX behavior, licensing) get an ADR in `docs/adr/` (template `0000-template.md`, add it to `docs/adr/README.md`). Check existing ADRs before re-deciding something; never edit an accepted ADR — supersede it with a new one.
