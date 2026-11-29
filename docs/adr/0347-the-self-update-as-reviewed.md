# 0347. The self-update as reviewed: one card driver, a failed write that says so, the tail retried

- **Status:** Proposed (2026-11-29)
- **Deciders:** firmware (the adversarial and over-engineering reviews of private #1156, carried as chimera#21); amends ADR 0344

## Context
Two reviews of the self-update (ADR 0344) found its core sound, and found where it wasn't:

- On a failed write the flasher, which has no font, turned the bar red under the handoff's DON'T POWER OFF. Powering off is the only way out of that state.
- The whole image's CRC and the vector word failed the run at once, while each sector got three tries.
- An erase or program past its bound was finished at once: a register write over a controller still busy.
- The install screen named the installed bank 2's version, which a release that pairs with it may not share.
- The flasher carried its own SD driver, beside the `embedded_sdmmc` one the firmware already trusts.

The reviews also found statements in ADR 0344 that the code does not do.

## Decision
- **The card.** The flasher reads through `embedded_sdmmc`'s `SdCard`, over a `SpiDevice` on the polled byte bus and a delay that kicks the watchdog. Every `init` starts from the wake clocks and CMD0, before the dry run and before every retry. The blob is 10,552 B (gate build 10,696 B) of its 12 KB ceiling; with the hand-written driver it was 10,204 B as carried, 9,812 B once the breadcrumbs went.
- **A failed write.** The flasher blanks the DON'T POWER OFF lines' band with the background, then paints the bar red, then kicks the watchdog until the power goes. The bands are constants both sides read (`chimera_image::flasher::{BAR, WARN}`), and a core test holds the warning inside `WARN`.
- **The tail.** A whole-image CRC that doesn't match, an ECC error while it is read, and a vector word that fails or reads back wrong all erase and write S1 again, then check again: three tries in all, as a sector gets. S1's erase leaves the vectors erased, as after the first erase.
- **A late op.** An erase or program past its bound is waited for as long again before FLASH_CR1 is written. If the controller is still busy, nothing more is started on it, and the run fails.
- **The install screen** names the staged `.bk2`'s version (the image's release). Paired with bank 2 in flash, it names none.
- **The gate.** RTC_BKP17R holds no breadcrumbs. In a gate build it holds `bank1 card-fail`'s arming for that build's flasher, which wraps its card. Neither the run nor the plan knows of it. A refused install drops the armed pull and card fault.
- **Where it links.** The self-update links only with `card-put`, which stages its image, so the bench sets carry none of it.

### Where ADR 0344's text and the code differ
The code is right in each case, and this record states what it does.

- **"RTC_BKP15R is the flasher's, read and cleared at boot."** Nothing clears it at boot. The handoff clears BKP15R and 16R before each jump, so a run that writes no mark reads as none (spec § 5.7).
- **"A failed sector is retried up to 3 times."** It gets three tries in all: the first, then two retries.
- **"The shell drives … RTC_BKP15R/16R" and "depends on nothing but `chimera-image` and `chimera-fat`'s pure modules."** The shell also drives BKP17R, in gate builds only. The crate also depends on `chimera-hal` (its units and `Extents`), `embedded-hal` and `embedded-sdmmc`.
- **"Its own card init."** It is `embedded_sdmmc`'s, run from scratch.
- **"9,816 B as built."** That was the hand-written driver. The size is now the one above.
- **"Bank 1 grows by 1,128 B on ORBIT (912,104 → 913,232)."** Measured on public main with `CHIMERA_STAMP_CLEAN=1`, bank 1 on ORBIT goes from 912,160 B to 913,488 B (+1,328 B; +1,280 B default, +912 B `bank2-gate`), 4,015 B under the 917,503 B ceiling. `tools/bank1-budget.txt` carries each set's measured line.

## Alternatives considered
- **Keep the hand-written SD driver.** It was 272 B smaller (9,812 → 10,084 B at the swap), and it was proven on the unit (G1 ×3, mid-stream). But it was a second implementation of a protocol the repo already trusts, with ~500 lines of its own tests. The blob fits with `embedded_sdmmc`, so the driver goes. G1 is re-run on the unit with the new driver before G6/G7.
- **Treat a timed-out op as `Failed` at once.** That is safe, but it gives up an erase that ran long and then finished. Waiting the bound again costs at most 6 s.
- **Retry the whole write on a tail failure.** It would recover a mismatch outside S1, but it costs a full rewrite. Rewriting S1 (the only sector with the vector word) and re-checking is what keeps the vectors erased, and a persistent mismatch elsewhere still fails after three tries.
- **Clear BKP15R at boot,** as 0344 said. That would lose `bank1 last` before `status` reads it. The handoff's clear already gives "no mark means no run".

## Consequences
- After a failed write, the screen no longer tells the user not to power off. `chimera-usb.py`'s lost-unit help lists the red bar's steps before the wait.
- The flasher's card code is the firmware's. The unit gates restart at G1 for the new driver. G6 and G7 stay the owner's, and the PR stays draft until they pass.
- A torn S1 erase that spares the vector word remains a hardware risk the order can't remove (spec § 11 risk 9). The stock FLASH shares it.
- A stuck flash controller now fails with the vectors erased instead of starting a retry over a busy op. Recovery is § 5.9's.

## Sources
- ADR 0344, its spec `docs/superpowers/specs/2026-11-25-self-update-design.md` (§ 11–13).
- `chimera-flasher/src/{run,screen,sd}.rs`, `chimera-image/src/{bank1,flasher}.rs`, `chimera-core/src/console/selfupdate.rs`, `chimera-board/src/selfupdate.rs`.
- RM0433 § 4 (FLASH_CR1 under BSY/QW); embedded-sdmmc 0.10 (`SdCard`, MIT/Apache-2.0, already a dependency of the firmware).
