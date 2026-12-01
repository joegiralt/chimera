<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0365. Keep VA's aliasing where a cleaner mode costs voices

- **Status:** Accepted (2026-12-01)
- **Deciders:** owner

## Context
Four VA modes alias more than they could when an oscillator steps (a saw or pulse), mostly on high notes. A fix for each was built and measured, and each costs voices or the room toward more:

| Mode | Where it aliases | Worst alias, now and fixed | What the fix costs a voice |
|---|---|---|---|
| PHASE (private #688) | OSC 2 steps over 6 times a block: a pulse over 2.25 kHz, a saw over 4.5 kHz | −11.7, −40.8 dB (to 14 steps a block) | 54 cycles of the 65 between its bill and the 0.4 unit's reading (751, 686); no voice today |
| RING (private #449) | Locked oscillators' steps meet | −25.5, −47.8 dB | 60 billed: rev Y 6 to 5 voices, rev V stays at 7; bank 1 +88 to 96 B |
| MAX (private #672) | A saw's or pulse's step swaps the larger wave | −34.5, −48.9 dB | 60 billed; voices not counted; bank 1 +208 B |
| FM (private #650) | A saw or pulse OSC 2 steps OSC 1's rate | −23.3, −47.3 dB (saw on saw, C6) | 70 billed with a stepped OSC 2: rev V 7 to 6 voices |

Voices at INIT's filter. The fixes' cycles are counted on the release ELF, not read on the unit.

## Decision
1. The four modes keep their 0.4 sound. Their aliasing is a known property of the design, not an open bug.
2. Voices come before a cleaner alias in VA: the pool is twelve and these four modes play fewer (at INIT's filter, 7 or so on rev V). A cleaner mode is taken only when it costs no voice and none of the room toward one.
3. PHASE's fix is held, the other three dropped, until voices can be spared.

## Alternatives considered
- **All four.** FM loses a voice on rev V and RING one on rev Y, for grit heard mostly on high notes.
- **PHASE alone.** No voice is lost today, but it spends the slack its bill could be trimmed by; whether a trimmed bill reaches another voice is not known.
- **The aliasing as a fault to remove at any cost.** Aliasing is part of how digital virtual analogs sound. It has not been judged by ear in modulated playing here, either way.

## Consequences
- Locked RING, stepped FM and MAX, and PHASE under a high OSC 2 keep the aliasing above; the alias gates in `va_modes_test` keep their present bounds.
- Revisit if VA's voices get cheaper or the hardware faster. The fixes are kept on branches: PHASE 428ba19e, RING 9f45a707, MAX ce43bd62, FM 9a6631ba. Their draft ADRs (0357 to 0359) were never merged and their numbers stay unused.

## Sources
- ADR 0118, 0159, 0160, 0343.
- Välimäki & Huovilainen 2007 (polyBLEP).
