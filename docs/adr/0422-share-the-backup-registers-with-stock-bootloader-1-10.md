<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0422. Share the backup registers with stock bootloader 1.10

- **Status:** Proposed (2026-12-29)
- **Deciders:** owner (stay in step with Ixox's bootloaders, 2026-12-24); firmware
- **Applies to:** `chimera-image/src/backup.rs`, `chimera-image/src/bootloader.rs`, `chimera-board/src/sector0.rs`, `chimera-engine/src/boot.rs` (`after_reset`, `StockDfu`), `chimera-board/src/dfu.rs`, `chimera-stm32/build.rs` (the S6 group), `tools/chimera-usb.py` (`TESTED_BOOTLOADERS`)
- **Would supersede in part:** [0068](0068-usb-console.md): the DFU request in BKP0R alone, `after_reset(marker, readback, cause)`, and the boot count in BKP1R

## Context
Ixox's PreenFM3 V2 shipped stock bootloader 1.10; since df8f485 (2026-12-22) his web console's "Upgrade V1 to V2" writes 1.11 (`p3_boot_1_11.bin`). Both keep the handling below, and 1.11 adds V3 mainboard support and a board check. Read in Ixox/preenfm3 V2.00 at df8f485 (`bootloader/src/main.c`, `preen_lib/include/FirmwareUpdate.h`), it reads and zeroes RTC_BKP0R and BKP1R on every boot, before it starts the app: `0x50464D33` ("PFM3") in BKP0R flashes `0:/FIRMWARE.BIN`, `0x44465531` ("DFU1") in BKP1R jumps to ROM DFU. BKP2R–31R are never touched. 1.09 touches no backup register.

0.4.1 kept its DFU request in BKP0R and its boot count in BKP1R. Behind 1.10 the request is gone before Chimera's boot reads it, so every way into DFU from the firmware (SETTINGS' UPDATE MODE, the console's `dfu`, `just flash`, the editor's DFU fallback) restarts the synth (chimera#132), and the boot count reads 0 every boot, so every reset with an empty RCC_RSR reads as a power-on.

The ROM's `:leave` jumps to 0x08020000 without a reset (seen with BOOT0 bridged, `docs/recovery.md`), so a request the bootloader served is still in BKP0R when Chimera starts after the flash.

No register or USB descriptor gives the bootloader's version (chimera#144). Its menu prints "pfm3 BootLoader " and then its version; the compiler lays the two strings one after the other (1.09 at 0x0800E760/E771, read off the owner's unit; the served 1.10 at 0x0800F033/F044).

## Decision
1. Every RTC backup register Chimera uses MUST be named in `BackupReg` (`chimera-image/src/backup.rs`); none MAY be written by number. Only `Marker` (BKP0R) and `StockDfu` (BKP1R) sit where 1.10+ zeroes; anything kept from one boot to the next MUST NOT.
2. The boot count moves to BKP18R (`BackupReg::Boots`).
3. `dfu::enter` MUST write both `DFU_MAGIC` to BKP0R and `StockRequest::Dfu` to BKP1R. 1.10+ serves its own; behind 1.09 Chimera's boot sees both.
4. `boot::after_reset` MUST enter DFU only if BKP1R still held the stock request (`StockDfu::Left`), on top of 0068's rules; `dfu::after_reset` clears BKP1R every boot. A request 1.10 served then never sends the next boot back into DFU.
5. Chimera MUST NOT write `StockRequest::FlashFromCard`, and `DFU_MAGIC` MUST differ from both stock words.
6. `status` prints `bootloader <M.mm|unknown> crc=<8 hex>` from bank 2's self-update lines: the version after the menu's title in sector 0 (`Bootloader::find`), and the zlib CRC-32 of the whole 128 KB sector. Hosts read the second word; more `key=value` words may follow. No line means firmware before 0.4.2, or bank 2 closed.
7. The firmware only reports; hosts judge. `chimera-usb update` writes nothing behind a named bootloader not in `TESTED_BOOTLOADERS` (1.09 today; 1.10 and 1.11 join after chimera#146), unless `CHIMERA_UNTESTED_BOOTLOADER=1`.

## Check
`cargo test -p chimera-image --test backup_test --test bootloader_test`; `cargo test -p chimera-core --test boot_test` (`a_request_stock_took_boots_the_synth`, `chimeras_magic_is_neither_of_the_stock_words`); `python3 -m unittest discover -s tools -p 'test_chimera_usb.py'` (the `Update` bootloader tests, `ToDfu`). `cargo test -p chimera-utils --test bank2_test` (`a_v3_marked_bin_is_refused`). The unit run behind 1.09, 1.10 and 1.11 is chimera#146.

## Alternatives considered
- **Move Chimera's marker off BKP0R, to a register 1.10 keeps.** After a 1.10-served DFU and `:leave`'s jump it would still be set and send the unit back into DFU; Chimera would need to know which bootloader ran. Writing 1.10's own request lets the bootloader decide.
- **Enter DFU only through 1.10's register.** Behind 1.09 nothing reads BKP1R; the pair works behind both.
- **Read the version from a fixed address or a hash list in firmware.** The address moves with every build, and a list would need a firmware release per bootloader; the title and a CRC the host compares cost neither.
- **Gate in the firmware.** A new bootloader would need a new firmware to accept it; the host's list is one line.

## Consequences
- Bank 1, release builds against 0.4.1: default +0 B, orbit −16 B, bank2-gate −8 B, orbit,usb-config-writer −8 B (`dfu::after_reset` −4, `enter` +4 on default). Bank 2: +992 B on default, +960 B on orbit, +1024 B on bank2-gate, all in an S6 group (`.bank2_boot.*`); S4-S5 unchanged. Voices and RAM: none (no audio path; no new state).
- Bootloader 1.11 boots and flashes only images with "P3V3" at 0x0802001C on V3 mainboards, and only images without it on older ones ("No valid firmware", "Wrong board"). Chimera's word is 0 and V3 boards are not supported (other SD and backlight pins), so `bank2-seal` refuses a `.bin` carrying the marker (`chimera_image::board`). V3 support is out of scope.
- A 1.10 build from git between 4a6b63b and d031f5d zeroes BKP0R but has no BKP1R request; Chimera can't reach DFU behind it. Not served; not handled.
- Firmware before 0.4.2 behind 1.10 still can't enter DFU itself; its own self-update (BKP13R–17R) is untouched and works. The front panel's DFU (MENU at power-on, button 2) works behind every stock bootloader.
- 0068's text still describes BKP0R alone; it is Proposed and stays as written until accepted or superseded.

## Sources
[0068](0068-usb-console.md), [0344](0344-bank-1-updates-itself-from-the-card-through-an-itcm-flasher.md); chimera#132, chimera#143, chimera#144, chimera#146; Ixox/preenfm3 V2.00 at df8f485 (`FirmwareUpdate.h`, `bootloader/src/main.c`, `bootloader/src/bootloader.cpp`); RM0433 § RTC backup registers.
