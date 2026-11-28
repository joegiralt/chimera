# 0344. Update bank 1 from the card with an ITCM flasher kept in bank 2

- **Status:** Proposed (2026-11-25). It supersedes in part [0137](0137-bank-2-holds-sealed-code-behind-one-door.md): "nothing writes … bank 1's flash registers", and "the root is listed and read, never written" for `/CHIMERA.BIN`. It adds an exception line under [0198](0198-bank-1-is-frozen-new-features-go-to-bank-2.md) point 2 (the update path)
- **Deciders:** owner (2026-11-25: an editor update should be connect, "update available?", yes, done, with no device picker, no driver and no buttons), firmware

## Context
The editor stages `CHIMERA.BK2` over the console, and the firmware installs bank 2 itself (0137). Bank 1 still goes by ST's ROM DFU over WebUSB, which needs a device pick and, on Windows, a WinUSB driver.

The firmware can't erase bank 1 while it runs from it. The `.bin` (~912 KB) doesn't fit in RAM beside the code that reads it. Bank 2 is a full 1 MB image (0272), so it has no sector to stage the `.bin` in.

Bootloader 1.09, which nothing may write, jumps to 0x08020000 with no check. With MENU held at power-on it offers FLASH, which writes a root `*.bin` from the card.

The card is SPI2, and TAPE streaming already reads it raw through `Store::runs` (≤ 32 runs) and the pure `sd_proto`. Spec: `docs/superpowers/specs/2026-11-25-self-update-design.md`.

## Decision
- **Files.** The `.bin` is `put` to the card root as `/CHIMERA.BIN`, whole and at most 917,503 B: at 917,504 B the stock bootloader's own SD FLASH would erase its sector (`just check-bin-size`), and that FLASH is the recovery. It is kept there as the recovery image that the bootloader's FLASH can pick; the FAT store writes and deletes this one root name and refuses every other (`BANK1_IMAGE`). `put` judges nothing; `bank1 install` does. The `.bk2` stays at `/CHIMERA/SYSTEM/BANK2.BK2`.
- **Protocol.**
  - `bank1 install <size> <crc>` and `bank1 dry <size> <crc>` (everything up to the first erase, then a reset) run in bank 2 behind `BoardDoor::self_update`. Bank 1 holds only the verb's row (its words an `EdLine`, unread there), the answer's carrier and its closed-door answer.
  - With the door closed it refuses. Otherwise it refuses, with nothing written, on: busy, unsaved changes, no file, a card error, the size, the CRC, the vectors, no seal pairing, a staged `.bk2` that isn't `Good`, or more than 32 runs. An image already in flash answers `OK already installed`.
  - Otherwise it answers `OK bank1 verified <size> <crc>, restarting`, and `RestartKind::Bank1` hands off once the answer is sent.
  - `status` adds, while the door is open, `selfupdate 1`, `unit <24 hex digits>` (the chip's 96-bit unique ID, words at 0x1FF1E800, +4, +8), and `bank1 last ok|dry ok <crc>`, `aborted <why>` or `interrupted` after a flasher run, while the backup registers keep it.
  - Gate verbs `install --same`, `pull erased|mid|vectors` and `card-fail once|always` exist only under `bank2-gate`.
- **Pairing.** The `.bin` must contain exactly once either the installed bank 2's seal or the staged `.bk2`'s seal, and in the second case that file must judge `Good` against it.
  - A `.bk2` of a newer format pairs when its magic (0x00), format (0x08), seal (0x18) and commit word (0xE0) sit where format 2 has them.
  - **These four offsets are frozen for every future header.**
- **Order.** Bank 1 first, by the old bank 2's flasher. Bank 2 second, by the new bank 1's existing boot install from the staged file.
- **The flasher** is the crate `chimera-flasher`: `no_std`, its own link at ITCM 0x0400–0xE000, at most 12 KB (its link script asserts it; 9,816 B as built), built by `chimera-board/build.rs` in its own target dir, stored as rodata in an S4 group and checked by its header CRC once copied.
  - Its core is pure and host-tested over `Card`, `Flash`, `Bar` and `Kick`.
  - Its shell turns the caches and the MPU off, and drives SPI2 polled, FLASH bank 1 (KEYR1/CR1/SR1/CCR1), the IWDG, SPI1 for a progress bar (a dim track, then the fill, red on failure), RTC_BKP15R/16R and the system reset.
  - It depends on nothing but `chimera-image` and `chimera-fat`'s pure modules.
- **Handoff** (bank 2 code, after the answer):
  - draw `INSTALLING <version>` / DON'T POWER OFF (`ui::installing`'s layout);
  - interrupts off;
  - the last outcome (BKP15R, 16R) cleared, so a run that writes none reads as none;
  - SAI, every DMA stream (DMA1, DMA2, BDMA, MDMA; `EN` cleared, not polled: nothing of the flasher's is in memory they reach, and Chimera never enables MDMA) and SPI2's DMA stopped, USB OTG reset;
  - the blob copied to ITCM 0x0400 and its CRC checked there, the plan written at 0xE000;
  - VTOR = 0x0400, MSP = 0x0001_0000, then branch.
- **The flasher's sequence:**
  1. Check the plan.
  2. Initialise the card itself.
  3. **Dry run:** read every run raw and check the CRC-32 and the vectors. Any failure marks `Aborted(why)` and resets into the untouched old firmware.
  4. Mark `Writing`.
  5. **Erase sector 1 first**, then every other sector the image spans.
  6. Program each sector from the card and verify it with masked ECC reads. The first flash word stays erased. A failed sector is retried up to 3 times, the card initialised again before each retry; a sector that still fails is `Failed`: red bar, the IWDG kicked until power is cycled.
  7. CRC the whole image in flash.
  8. **Program the vector word last** (only with the `Verified` step 7 returns) and verify it.
  9. Mark `Done`, then reset.

  Every wait kicks the 100 ms IWDG under its own deadline. Sector 0 and bank 2 can't be named: `Bank1Sector` is S1..=S7 and `Bank1Word` lies in 0x08020000..0x08100000.
- **Recovery** from a cut between the first erase and the last word, which leaves erased or torn vectors and a black screen: hold MENU at power-on, choose FLASH, then `CHIMERA.BIN`. The new bank 1 then installs the staged `.bk2`. The fallbacks are the bootloader's DFU and its SD-access mode. Nothing writes 0x08000000.
- **Bank 1's growth is a 0198 point 2 exception** (the update path; owner, 2026-11-25): the verb's row and its closed-door answer, the answer's carrier and its `fmt::Write` (a `dyn` table in bank 1 must point at bank 1's code), `put`'s root target, the store's one root name, the handoff after the drain and the door field. Each set's line is raised by its measured growth, citing this ADR.

## Alternatives considered
- **Run the flasher in place from bank 2** (read-while-write across banks): bank 2 code may still reach bank 1 (`memcpy`, `fmt`, the panic handler, outlined fragments), and proving it doesn't would need a new post-link check. A separate link proves isolation by failing to link.
- **The whole `.bin` in RAM:** ~992 KB of RAM regions against a 917,504 B ceiling, filled while the FAT reader still uses them. There is no margin, and no safe return on failure.
- **Stage the `.bin` in bank 2:** there is no room (0272). It would also erase the door and the flasher.
- **The stock bootloader's SD FLASH as the route:** it needs buttons held at power-on. It is kept as the recovery.
- **Bank swap, or our own bootloader in sector 0:** each moves or writes the bootloader (option bytes, sector 0), which is ruled out.
- **The host streams the `.bin` to the flasher over USB:** a USB stack in ITCM, and a cable pull mid-stream is worse than a card read.
- **`.bk2` first, then bank 1:** that closes the old bank 1's door, and the flasher with it, and a bank-1 failure leaves a mismatched pair.
- **Vector table written in sector order, or unchanged sectors skipped:** either leaves a window in which a partial image is executable.
- **A trailer or header field carrying the `.bin`'s CRC:** the header's spare bytes must be zero (0137), so old firmware would judge the new `.bk2` `Corrupt` and its `put` would delete it. The CRC rides on the command line instead.

## Consequences
- An update from 0.4.1 on needs no DFU, no driver and no picker. 0.4.0 → 0.4.1 still goes by DFU, once, because 0.4.0 has no flasher.
- **The vulnerable window** runs from sector 1's erase to the vector word: ~10 s typical, ~38 s worst, then the boot's `.bk2` install (0272's own window). A power cut inside it costs the bootloader-menu recovery, never the bootloader.
- **Bank 2 grows by the blob (9,816 B) and the door's code**, against ~365 KB free on ORBIT. **Bank 1 grows by 1,128 B on ORBIT** (912,104 → 913,232, against the ~600 B estimated), of 5,400 B free before. The owner accepted this growth on 2026-11-26; `tools/bank1-budget.txt` carries the measured lines, citing this ADR.
- **Backup-register writes are read back before any reset.** On the unit, a reset right after a write to RTC_BKPxR lost the write, so every mark and breadcrumb now waits until its read-back holds.
- No running RAM is added. At update time the flasher uses ~14 KB of ITCM, whose resident state is dead by then.
- With the door closed, a unit can't self-update. It still runs `bank2 install`, which is the step that recovers it.
- **N's flasher constrains N+1:**
  - bank 1 at 0x08020000, ≤ 917,504 B;
  - the four header offsets above;
  - the two file names.

  Breaking any of these costs that release a DFU update.
- One ~900 KB file stays in the card root.
- RTC_BKP15R is the flasher's, read and cleared at boot.
- `chimera-usb.py update` and the editor prefer this route when `status` says `selfupdate 1`, and fall back to DFU otherwise.

## Sources
- Spec `docs/superpowers/specs/2026-11-25-self-update-design.md`.
- ADR 0025, 0137, 0198, 0251, 0266, 0272, 0286, 0341.
- `chimera-image/src/{install,regs,header,judge}.rs`, `chimera-core/src/console/{bank2,put}.rs`, `chimera-hal/src/store.rs` (`Runs`, `Extents`), `chimera-fat/src/{sd_proto,sd_addr,h7_spi}.rs`, `chimera-board/src/{sd,card_dma,dfu,watchdog,bank2}.rs`, `chimera-bootloader/src/main.rs` (`vectors_valid`), `tools/bank1-budget.txt`, `tools/bank2-budget.txt`.
- `~/dev/bank2-slots-research.md`. Ixox/preenfm3 65cb963 (GPLv3, read only): `bootloader/Src/main.c:116-129`, `bootloader/Src/bootloader.cpp:170-214, 250-251, 304-310, 373-410`.
- RM0433 § 4 (dual-bank flash, read-while-write, ECC, FLASH_CR1/SR1); DS12117 Table 51 (erase and program times); ARMv7-M ARM § B1.5.3 (VTOR), § B3.2.8 (CCR.BFHFNMIGN); SD Physical Layer Simplified Spec § 7 (SPI mode: CMD0/8/55/41/58/18/12).
