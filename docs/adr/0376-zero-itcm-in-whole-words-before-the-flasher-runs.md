<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0376. Zero ITCM in whole words before the flasher runs

- **Status:** Proposed (2026-12-02)
- **Deciders:** firmware
- **Applies to:** `chimera-board/src/selfupdate.rs` (`stop_and_jump`), `tools/bank2-budget.txt`

## Context
ITCM's ECC word is 64 bits. ADR 0286 rules that ITCM is zeroed in whole 64-bit words before any sub-word store, because a byte or 32-bit store onto a word never written since power-on is a read-modify-write of noise (RM0433 § 2.4, AN5342). `shared::zero_itcm` does that at boot, but only over the firmware's own state, `__sitcm..__eitcm` (0x400..0xDA00 in the shipping sets, read from their ELFs on this branch).

The self-update handoff (ADR 0344) writes outside that range:
- the plan, with byte stores at `ITCM_PLAN` 0xE000..0xE12C;
- the flasher's stack, with 32-bit pushes and byte locals from `ITCM_STACK_TOP` 0x10000 down to the plan.

The blob's byte stores (0x400..0x2EDC for the `image` build's 10,956 B, 0x400..0x2F7C for `image,gate`'s 11,132 B) and the flasher's `.bss` (to 0x3EE8 in the `image` build's ELF) land inside the zeroed range only because of the current `__eitcm`. The unit has not shown a fault: the ADR 0344 gates passed. This ADR applies 0286's rule to the handoff; it is not a fix for an observed failure.

## Decision
1. `stop_and_jump` MUST zero ITCM from `ITCM_BLOB` to `ITCM_STACK_TOP` with aligned 64-bit volatile stores, after `quiesce` and before it copies the blob or writes the plan. In the default release build the loop is one `strd r1, r1, [r0], #8` a word (disassembled on this branch), the same store `zero_itcm` relies on.
2. The flasher blob MUST NOT change for this: the zeroing belongs to the handoff, in bank 2.

## Check
None automatic. The rule is a hardware one, and no host test sees ITCM's ECC. Review only, plus one `bank1` install on the unit (or ADR 0344's gates) before the release that carries it. The bank-2 lines in `tools/bank2-budget.txt` carry the loop's measured +32 B under this ADR.

## Alternatives considered
- Extend `zero_itcm` at boot to all of ITCM. It lost: that costs bank 1 bytes (bank 1 is frozen, ADR 0198) and boot time on every boot, for a case only the handoff meets.
- Have the flasher zero its own stack and plan. It lost: the plan is written before the flasher runs, and changing the blob reopens the unit gates.
- Leave it, since the gates passed. It lost: 0286's rule is accepted, and a noise word's behaviour on a cold unit is not something the gates sampled.

## Consequences
- Bank 2 grows by 32 B on default and bank2-gate; ORBIT's line absorbs it in alignment (measured on this branch after main f686a353, `CHIMERA_STAMP_CLEAN=1`). Bank 1 and the blob are unchanged.
- The handoff takes about 20 µs more (8,064 stores at 480 MHz, not measured on the unit).
- A unit install is owed before release.
- ADR 0286 still says sd-probe "has no ITCM state and no zeroing"; sd-probe is retired (chimera#47), so that line is out of date. 0286 is not edited.

## Sources
- ADR [0286](0286-the-audios-snapshots-live-in-itcm.md) (the ECC rule), ADR [0344](0344-bank-1-updates-itself-from-the-card-through-an-itcm-flasher.md) (the handoff and the flasher's layout).
- RM0433 § 2.4; ST AN5342.
- chimera#10 (the unsafe audit that found it).
