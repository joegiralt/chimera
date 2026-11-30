<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0353. A UI loop that stops for 15 s resets the unit

- **Status:** Accepted (2026-11-30)
- **Deciders:** firmware (private #969)
- **Supersedes in part:** ADR 0034 ("A UI-only hang is not caught"). The rest
  of it stands.

## Context
ADR 0034's watchdog is kicked by the controls tick while the audio renders. A
UI loop that hangs (a spin in a driver, a UI bug) leaves a unit that plays
held notes, answers no control, never saves and needs a power pull, with no
trace of why. The loop can't simply be given a short deadline: card work, a
bank-2 install and a host's `put` hold it for seconds to minutes.

## Decision
The UI thread beats (`watchdog::ui_alive_now`, `audio_out::UiBeat`); the tick
kicks only if the audio has rendered, as before, and the last beat is under
`UI_HANG`, 15 s, old. Past that the IWDG runs out (100 ms) and the boot
shows RST WDOG. A beat takes `ui_thread::UiThread`, a proof neither `Send` nor
`Sync` that the boot mints once, so no interrupt can make one. Progress beats, not a "busy" flag: a flag left set, or a hang
inside the work it covers, would switch the check off. A beat is made

- at the top of each UI lap;
- each time the UI takes the card's bus or waits for it (`SharedCard`'s
  clock): every block call of every card operation;
- before each bank-2 sector erase;
- each time the console asks the host for a byte (`put`).

`watchdog::start` beats before it arms.

No stretch between beats reaches 15 s. The UI's own times are with nothing
playing; an audio load of L draws them out by 1/(1 - L). The voice budget books
80 % (ADR 0343), so a lap of 100 ms is 0.5 s; a load kept above 99 % of a block,
which admission and the load net (ADR 0273) are there to prevent, would reach
15 s, and the unit that then resets had a dead UI already.

| Path | Longest without a beat |
|---|---|
| A UI lap: input, ORBIT's view, render, a whole flush, a panel re-init | under 1 s |
| USB bring-up (`tend_usb`): each wait bounded (`READY_WAIT_MS` 50 ms) | under 1 s |
| A console answer: `STALL_MS` 250 ms, `ANSWER_MS` 1 s from its last `fresh`; the drain before a restart 20 ms | 1 s |
| Card work (load, save, library, sweep's ask, SYSTEM, `ls`, `get`, `rm`): a block call that moves nothing ends at 600 ms, an acquire at 1.5 s, the wait for the bus at 600 ms, then the next call beats | 1.5 s. Each call moves one block, so `SD_IDLE_MS` (600 ms) is what bounds it, under any operation's cap: `SD_OP_CAP_MS` (10 s), a `put`'s (up to 121 s) or the bench's `card` |
| A source's room on the card before its `put` (private #769): as card work, 2 s of it at most | as card work |
| `put`: a byte's wait 500 ms at most, then as card work | as card work |
| Bank-2 install: an erase 2 s as a rule, 6 s at `ERASE_TIMEOUT_MS`; words 5 ms each, read from the card as they go; the read back under 1 s | 6 s |
| The gate build's PULL NOW hold before an erase | 3 s + 6 s |
| The bench's `card`: the card's bus as above, a DMA burst 1 s | 1 s |
| Bank 1's self-update (ADR 0344, chimera#21): its checks read the image through the store, as card work, and bank 1's CRC in under 1 s; the handoff draws one screen (under 1 s), masks interrupts and stops SysTick, so this check is off and the flasher kicks the IWDG itself under its own deadlines | as card work |

Nothing before `watchdog::start` (boot's load, sweep, install and refusal
screen) is under it, as ADR 0034 has it.

## Alternatives considered
- A busy token over errands (`Errand`) and a 3 s window elsewhere: a hang in
  card work, the likeliest, is never caught; the token costs a write at each
  errand.
- A shorter window with more beats (inside the erase's poll loop): a beat in
  a spin proves nothing about the spin.
- A cause of its own in `ResetCause`: needs a backup register written from
  the tick, in frozen bank 1; RST WDOG already says it was the watchdog.

## Consequences
A hung UI loop resets in about 15 s instead of never; unsaved work is lost, as
with the power pull it replaces. New UI-thread work that can run 15 s with
none of the beats above calls `ui_alive_now` as it makes progress. A debugger's halt stops SysTick
and, as before, the IWDG.

## Sources
ADR 0034, 0068, 0092, 0137, 0222, 0344; `chimera-board/src/{watchdog,sd}.rs`,
`chimera-board/src/bank2/flash.rs`, `chimera-fat/src/shared_card.rs`,
`chimera-image/src/regs.rs`, `chimera-core/src/console/{mod,put}.rs`.
