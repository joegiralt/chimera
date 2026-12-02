# 0344. Update bank 1 from the card with an ITCM flasher kept in bank 2

- **Status:** Accepted (2026-12-02; proposed 2026-11-25, revised 2026-11-29 with the two reviews of the carried PR, chimera#21, and 2026-11-30 and 2026-12-01 with the merges of main). It supersedes in part [0137](0137-bank-2-holds-sealed-code-behind-one-door.md): "nothing writes … bank 1's flash registers", and "the root is listed and read, never written" for `/CHIMERA.BIN`. It adds an exception line under [0198](0198-bank-1-is-frozen-new-features-go-to-bank-2.md) point 2 (the update path)
- **Deciders:** owner (2026-11-25: an editor update should be connect, "update available?", yes, done, with no device picker, no driver and no buttons), firmware

## Context
The editor stages `CHIMERA.BK2` over the console, and the firmware installs bank 2 itself (0137). Bank 1 still goes by ST's ROM DFU over WebUSB, which needs a device pick and, on Windows, a WinUSB driver.

The firmware can't erase bank 1 while it runs from it. The `.bin` (~912 KB) doesn't fit in RAM beside the code that reads it. Bank 2 is a full 1 MB image (0272), so it has no sector to stage the `.bin` in.

Bootloader 1.09, which nothing may write, jumps to 0x08020000 with no check. With MENU held at power-on it offers FLASH, which writes a root `*.bin` from the card.

The card is SPI2, read through `embedded_sdmmc`, and TAPE streaming already reads it raw by the runs `Store::runs` gives (≤ 32). Spec: `docs/superpowers/specs/2026-11-25-self-update-design.md`.

## Decision
- **Files.** The `.bin` is `put` to the card root as `/CHIMERA.BIN`, whole and at most 917,503 B: at 917,504 B the stock bootloader's own SD FLASH would erase its sector (`just check-bin-size`), and that FLASH is the recovery. It is kept there as the recovery image that the bootloader's FLASH can pick; the FAT store writes and deletes this one root name and refuses every other (`BANK1_IMAGE`). `put` judges nothing; `bank1 install` does. The `.bk2` stays at `/CHIMERA/SYSTEM/BANK2.BK2`.
- **Protocol.**
  - `bank1 install <size> <crc>` and `bank1 dry <size> <crc>` (everything up to the first erase, then a reset) run in bank 2 behind `BoardDoor::self_update`. Bank 1 holds only the verb's row (its words an `EdLine`, unread there), the answer's carrier and its closed-door answer.
  - With the door closed it refuses. Otherwise it refuses, with nothing written, on: busy, unsaved changes, no file, a card error, the size, the CRC, the vectors, no seal pairing, a staged `.bk2` that isn't `Good`, or more than 32 runs. An image already in flash answers `OK already installed`.
  - Otherwise it answers `OK bank1 verified <size> <crc>, restarting`, and `Usb::service` hands off once the answer is sent.
  - `status` adds, while the door is open, `selfupdate 1`, `unit <24 hex digits>` (the chip's 96-bit unique ID, words at 0x1FF1E800, +4, +8), and `bank1 last ok|dry ok <crc>`, `aborted <why>` or `interrupted` after a flasher run, while the backup registers keep it.
  - Gate verbs `install --same`, `pull erased|mid|vectors` and `card-fail once|always` exist only under `bank2-gate`. `card-fail` lives in a gate build's flasher alone (a card wrapper armed through RTC_BKP17R); neither the run nor the plan knows of it. A refused install drops the armings.
  - It links only with `card-put`, which stages its image: the bench sets carry none of it.
- **Pairing.** The `.bin` must contain exactly once either the installed bank 2's seal or the staged `.bk2`'s seal, and in the second case that file must judge `Good` against it.
  - A `.bk2` of a newer format pairs when its magic (0x00), format (0x08), seal (0x18) and commit word (0xE0) sit where format 2 has them.
  - **These four offsets are frozen for every future header.**
- **Order.** Bank 1 first, by the old bank 2's flasher. Bank 2 second, by the new bank 1's existing boot install from the staged file.
- **The flasher** is the crate `chimera-flasher`: `no_std`, its own link at ITCM 0x0400–0xE000, at most 12 KB (its link script and `seal_blob` assert it; 10,956 B as built, 11,132 B in a gate build), linked as the raw image by `chimera-board/build.rs` in its own target dir, stored as rodata in an S4 group and checked by its header CRC once copied. Neither the blob nor the plan carries a format: both binaries come from one commit in one image.
  - Its core is pure and host-tested over `Card`, `Flash`, `Bar`, `Marks` and `Clock`; the bar and the failure screen are a pure `Screen` over a `Paint`.
  - It reads the card through `embedded_sdmmc`'s `SdCard`, the driver the firmware reads it with, with the firmware's acquire options (CRC on, 3 retries), over a `SpiDevice` on the polled byte bus and a delay that kicks the watchdog. Every `init` starts again from the wake clocks and CMD0.
  - Its shell turns the caches and the MPU off, and drives SPI2 polled (8-bit frames, mode 3, set by the flasher itself), FLASH bank 1 (KEYR1/CR1/SR1/CCR1), the IWDG, SPI1 for the bar (a dim track, then the fill; on failure the DON'T POWER OFF lines blanked and the bar red), RTC_BKP15R/16R (17R in a gate build) and the system reset.
  - It depends on `chimera-image`, `chimera-hal` (its units and `Extents`), `chimera-fat`'s `h7_spi`, `embedded-hal` and `embedded-sdmmc`.
- **Handoff** (bank 2 code, after the answer):
  - draw `INSTALLING <version>` / DON'T POWER OFF (`ui::installing`'s layout);
  - interrupts off;
  - the last outcome (BKP15R, 16R) cleared, so a run that writes none reads as none (nothing clears them at boot);
  - SAI, every DMA stream (DMA1, DMA2, BDMA, MDMA; `EN` cleared, not polled: nothing of the flasher's is in memory they reach, and Chimera never enables MDMA) and SPI2's DMA stopped, USB OTG reset;
  - the blob copied to ITCM 0x0400 and its CRC checked there, the plan written at 0xE000;
  - VTOR = 0x0400, MSP = 0x0001_0000, then branch.
- **The flasher's sequence:**
  1. Check the plan.
  2. Initialise the card from scratch (wake clocks, CMD0), through `embedded_sdmmc`.
  3. **Dry run:** read every run raw and check the CRC-32 and the vectors. Any failure marks `Aborted(why)` and resets into the untouched old firmware.
  4. Mark `Writing`.
  5. **Erase sector 1 first**, then every other sector the image spans.
  6. Program each sector from the card and verify it with masked ECC reads. The first flash word stays erased. A failed sector gets 3 tries in all, the card initialised again before each retry; a sector that still fails is `Failed`.
  7. CRC the whole image in flash.
  8. **Program the vector word last** (only with the `Verified` step 7 returns) and verify it. A mismatch in 7, an ECC error there, or a vector word that fails in 8 erases and writes S1 again and checks again, 3 tries in all; if the vector word is then left programmed wrong, S1 is erased once more, so `Failed` always leaves erased vectors.
  9. Mark `Done`, then reset.

  An erase or program past its bound is waited for as long again before FLASH_CR1 is written; a controller still busy then fails the run with nothing more started. `Failed`: the DON'T POWER OFF lines blanked (powering off is now the way out), the bar red, the IWDG kicked until power is cycled. A fault while writing halts the same way.

  Every wait kicks the 100 ms IWDG under its own deadline. Sector 0 and bank 2 can't be named: `Bank1Sector` is S1..=S7 and `Bank1Word` lies in 0x08020000..0x08100000.
- **Recovery** from a cut between the first erase and the last word, which leaves erased or torn vectors and a black screen (a torn S1 erase that spares the vector word is the hardware's exception; spec § 11 risk 9): hold MENU at power-on, choose FLASH, then `CHIMERA.BIN`. The new bank 1 then installs the staged `.bk2`. The fallbacks are the bootloader's DFU and its SD-access mode. Nothing writes 0x08000000.
- **INSTALLING** names the staged `.bk2`'s version (the image's release); paired with bank 2 in flash, none.
- **Bank 1's growth is a 0198 point 2 exception** (the update path; owner, 2026-11-25): the verb's row and its closed-door answer, the answer's carrier and its `fmt::Write` (a `dyn` table in bank 1 must point at bank 1's code), `put`'s root target, the store's one root name, the handoff after the drain and the door field. Each set's line is raised by its measured growth, citing this ADR.

## Alternatives considered
- **Run the flasher in place from bank 2** (read-while-write across banks): bank 2 code may still reach bank 1 (`memcpy`, `fmt`, the panic handler, outlined fragments), and proving it doesn't would need a new post-link check. A separate link proves isolation by failing to link.
- **The whole `.bin` in RAM:** ~992 KB of RAM regions against a 917,503 B ceiling, filled while the FAT reader still uses them. There is no margin, and no safe return on failure.
- **Stage the `.bin` in bank 2:** there is no room (0272). It would also erase the door and the flasher.
- **The stock bootloader's SD FLASH as the route:** it needs buttons held at power-on. It is kept as the recovery.
- **Bank swap, or our own bootloader in sector 0:** each moves or writes the bootloader (option bytes, sector 0), which is ruled out.
- **The host streams the `.bin` to the flasher over USB:** a USB stack in ITCM, and a cable pull mid-stream is worse than a card read.
- **`.bk2` first, then bank 1:** that closes the old bank 1's door, and the flasher with it, and a bank-1 failure leaves a mismatched pair.
- **Vector table written in sector order, or unchanged sectors skipped:** either leaves a window in which a partial image is executable.
- **The flasher's own SD driver** (as first built, proven on the unit by G1): 272 B smaller, but a second implementation of a protocol the firmware already trusts, with ~500 lines of its own. The blob fits with `embedded_sdmmc`; G1 is re-run with it.
- **A timed-out flash op as `Failed` at once:** safe, but it gives up an erase that ran long and finished; waiting the bound again costs at most 6 s.
- **Clearing BKP15R at boot:** it would lose `bank1 last` before `status` reads it; the handoff's clear already makes "no mark" mean "no run".
- **A trailer or header field carrying the `.bin`'s CRC:** the header's spare bytes must be zero (0137), so old firmware would judge the new `.bk2` `Corrupt` and its `put` would delete it. The CRC rides on the command line instead.

## Consequences
- An update from 0.4.1 on needs no DFU, no driver and no picker. 0.4.0 → 0.4.1 still goes by DFU, once, because 0.4.0 has no flasher.
- **The vulnerable window** runs from sector 1's erase to the vector word: ~10 s typical, ~38 s worst, then the boot's `.bk2` install (0272's own window). A power cut inside it costs the bootloader-menu recovery, never the bootloader.
- **Bank 2 grows by the blob and the door's code:** ORBIT 703,840 → 719,968 B of 1 MB (`CHIMERA_STAMP_CLEAN=1`, ba73cc27 → this PR). **Bank 1 grows by 1,264 B on ORBIT** (907,688 → 908,952; +1,264 B default, +1,240 B `bank2-gate`), against the ~600 B estimated, 8,551 B under the 917,503 B ceiling. `console::answer` is kept out of line (`#[inline(never)]`): inlined into `Usb::service`, it made the growth 2,592 B on ORBIT; the cost is 672 B of `main`'s stack (the self-update as a whole takes 1,112 B of it over main, 1,096 B in `bank2-gate`). The owner accepted these figures on 2026-12-01; his acceptance of 2026-11-26 was of the private tree's growth then (912,104 → 913,232 B on ORBIT, +1,128 B), before the reviews. `tools/bank1-budget.txt` carries each set's measured line, citing this ADR.
- **Backup-register writes are read back before any reset.** On the unit, a reset right after a write to RTC_BKPxR lost the write, so every mark now waits until its read-back holds. BKP17R carries no breadcrumbs: `bank1 last` reports the outcome.
- No running RAM is added. At update time the flasher uses ~14 KB of ITCM, whose resident state is dead by then.
- With the door closed, a unit can't self-update. It still runs `bank2 install`, which is the step that recovers it.
- **N's flasher constrains N+1:**
  - bank 1 at 0x08020000, ≤ 917,503 B;
  - the four header offsets above;
  - the two file names.

  Breaking any of these costs that release a DFU update.
- One ~900 KB file stays in the card root.
- RTC_BKP15R/16R are the flasher's: the handoff clears them before each jump, the flasher writes its outcome, `status` reads them while they keep.
- After a failed write the screen no longer says DON'T POWER OFF; `chimera-usb.py`'s lost-unit help gives the red bar's steps before the wait.
- `chimera-usb.py update` and the editor prefer this route when `status` says `selfupdate 1`, and fall back to DFU otherwise.

## Sources
- Spec `docs/superpowers/specs/2026-11-25-self-update-design.md`.
- ADR 0025, 0137, 0198, 0251, 0266, 0272, 0286, 0341.
- `chimera-image/src/{install,regs,header,judge}.rs`, `chimera-core/src/console/{bank2,put}.rs`, `chimera-hal/src/store.rs` (`Runs`, `Extents`), `chimera-fat/src/h7_spi.rs`, `chimera-flasher/src/{run,screen,sd,main}.rs`, embedded-sdmmc 0.10 (`SdCard`, MIT/Apache-2.0, already the firmware's), `chimera-board/src/{sd,card_dma,dfu,watchdog,bank2}.rs`, `chimera-bootloader/src/main.rs` (`vectors_valid`), `tools/bank1-budget.txt`, `tools/bank2-budget.txt`.
- Ixox/preenfm3 65cb963 (GPLv3, read only): `bootloader/Src/main.c:116-129`, `bootloader/Src/bootloader.cpp:170-214, 250-251, 304-310, 373-410`.
- RM0433 § 4 (dual-bank flash, read-while-write, ECC, FLASH_CR1/SR1, no CR1 write under BSY/QW); DS12117 Table 51 (erase and program times); ARMv7-M ARM § B1.5.3 (VTOR), § B3.2.8 (CCR.BFHFNMIGN); SD Physical Layer Simplified Spec § 7 (SPI mode: CMD0/8/55/41/58/18/12).
