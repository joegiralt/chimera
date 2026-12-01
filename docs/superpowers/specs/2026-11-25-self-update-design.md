# Bank 1 updates itself from the card: Design

- **Status:** Proposed; built (owner's answers 2026-11-25: the root `.bin`, the two screens, 0.4.0 by DFU once, the bank-1 exception). § 12 records where the build differs from the design
- **Date:** 2026-11-25
- **Target:** 0.4.1
- **ADR:** [0344](../../adr/0344-bank-1-updates-itself-from-the-card-through-an-itcm-flasher.md) (Proposed). It supersedes in part [0137](../../adr/0137-bank-2-holds-sealed-code-behind-one-door.md) (bank 1's flash registers, the card root) and adds an exception line under [0198](../../adr/0198-bank-1-is-frozen-new-features-go-to-bank-2.md) point 2
- **Builds on:** ADR 0137 (seal, door, boot install), 0198 and 0251 (where code goes), 0272 (the 1 MB `.bk2`), 0266 and 0286 (ITCM), 0341 (RAM as it stands); bootloader 1.09's source (Ixox/preenfm3 65cb963)

## 1. Goal

Updating from the browser editor should be: connect, "update available?", yes, done. No device picker, no WinUSB driver, no buttons.

Today the editor `put`s `CHIMERA.BK2` to the card over the console. Then it reboots the unit into ST's ROM DFU to write `CHIMERA.BIN` at 0x08020000 over WebUSB, which needs a device pick and, on Windows, a driver. With this design the editor `put`s the `.bin` too and says `bank1 install`. The running firmware checks the pair, hands the CPU to a small flasher in ITCM, and that flasher rewrites bank 1 from the card. The new firmware's first boot then installs the staged `.bk2` itself, as it already does (ADR 0137).

## 2. What the design rests on

| Area | Range | Today |
|---|---|---|
| Sector 0: stock bootloader 1.09 | 0x08000000–0x0801FFFF | never erased or written, by anyone, on any path |
| Bank 1 firmware, sectors 1–7 | 0x08020000–0x080FFFFF (917,504 B) | ORBIT build 912,280 B (`tools/bank1-budget.txt`), 5,224 B free |
| Bank 2, S0–S7 | 0x08100000–0x081FFFFF (1 MB) | the `.bk2` is always exactly 1 MB (0272), so no spare sector to stage a `.bin` in |

These facts come from the repo and the research report:

- **The bootloader validates nothing.** Without a held button, 1.09 loads MSP from 0x08020000 and branches to word 1 (`bootloader.cpp:304-310`, research Q1). If the vector table is erased, it faults into its own `while(1)` HardFault handler, and the screen stays black until power is cycled. That is inferred from the source, not tried on a unit. MENU held at power-on stays in the bootloader menu: button 1 is FLASH, which writes a root `*.bin` chosen with −/+ to 0x08020000; 2 is DFU; 3 is SD card access (USB mass storage).
- **The card is SPI2, polled,** at 25 MHz from PLL2P's 100 MHz (`chimera-board/src/sd.rs`, `clocks.rs`). TAPE streaming already reads it raw: `Store::runs` turns a file into at most `MAX_RUNS` = 32 device-block runs (`Extents`, `chimera-hal/src/store.rs`). `sd_proto` (CMD17/CMD18 frames, CRC7/16, the token scan, the multi-block `Walk`), `sd_addr` (SDSC/SDHC addressing) and `h7_spi` (SPI2 register sequences) are pure and host-tested, and `card_dma.rs` runs them under DMA. (The flasher, as built, reads through `embedded_sdmmc` instead: § 13.)
- **Bank 2's installer** (`chimera-image::install`, `regs.rs`, `chimera-board/src/bank2.rs`) already erases and programs flash from the card. It uses 32-byte flash words at ×32, an `ERASE_TIMEOUT_MS` of 6 s and a `WORD_TIMEOUT_MS` of 5 ms, writes a commit word last and reads back before it trusts the result. Bank 1's registers (KEYR1/CR1/SR1/CCR1) have the same bits at offset −0x100.
- **The IWDG** times out after 100 ms (`WATCHDOG_TIMEOUT_MS`) and is kicked by the controls tick, while the audio renders and the UI loop has shown itself alive within 15 s (ADR 0353). Once interrupts are off, whatever runs has to kick it itself.
- **The seal** (`BANK2_SEAL`, 8 bytes, a linker-placed static in bank 1) pairs a `.bin` with its `.bk2`. The host checks that the `.bk2`'s seal appears in the `.bin` exactly once (`chimera-utils bank2-seal --check`).
- **Backup registers:** BKP0R–13R belong to DFU and boot, and BKP14R is bank 2's mark. BKP15R is free.
- **ITCM:** 0x0000_0400–0x0001_0000 holds the instrument's CPU-only state (ADR 0266, 0286), and no DMA master in use reaches it. Once the instrument has stopped, nothing in it is needed.

## 3. The decision in one paragraph

Bank 1 is written by a **flasher**, a separately linked, self-contained `no_std` image (`chimera-flasher`) of at most 12 KB (§ 12). It is linked to run from ITCM at 0x0000_0400 and stored as plain rodata in bank 2's S4–S7 groups.

`bank1 install <size> <crc>` runs in bank 2 behind a new `SelfUpdateDoor`. With the instrument still running, it reads `/CHIMERA.BIN` through FAT and checks five things: the length, the CRC-32, the vector table, the seal pairing it with the installed or staged bank 2, and the file's runs. It answers `OK`, and after the answer has gone out it stops the instrument: interrupts, DMA, SAI, USB, the caches and the MPU. It then copies the flasher into ITCM, writes a **plan** there (the file's ≤ 32 runs of card blocks, its length and CRC), and jumps.

The flasher owns the chip from then on. It re-initialises the card itself. It reads the whole file raw and checks the CRC (a **dry run**) before it erases anything: a failure there resets into the old firmware, which still works. Then it erases sector 1 first, writes and verifies sectors 1–7 **with the first flash word (the vector table) left erased**, checks the CRC of what flash now holds, programs the vector table last, and resets.

The new bank 1 boots, finds its bank 2 stale, and installs the staged `.bk2` (the existing boot install). Power lost at any point from the first erase to the last word leaves erased vectors, which the bootloader can't run. Recovery then works if bootloader 1.09 behaves on a unit as its source says (§ 11 risk 1; the owner's G6/G7 show it): MENU at power-on, FLASH, `CHIMERA.BIN`, which is the same file, on the card.

## 4. Alternatives and their trade-offs

| Option | For | Against | Verdict |
|---|---|---|---|
| **A. ITCM flasher, streams the `.bin` from the card by a plan of runs (chosen)** | Self-contained by its own link. RAM is free once the instrument stops. A raw reader already exists (pure `sd_proto`; as built, `embedded_sdmmc`, § 13). The dry run proves the reader before any erase. | A second link in the build. The flasher needs its own card init. | Chosen |
| B. Flasher runs in place from bank 2 (read-while-write across banks, RM0433 § 4) | No copy, no ITCM map | Bank 2 code calls into bank 1 freely (`memcpy`, `core::fmt`, the panic handler, outlined fragments, ADR 0251 § outliner): proving that none of it is reached while bank 1 is erased would need a new post-link check, and its failure mode is a fault mid-write. Its fault handlers would also have to live outside bank 1. | Rejected: a separate link proves isolation for free |
| C. Hold the whole `.bin` in RAM, then write it | No card reader in the flasher | 912 KB needs AXI + D2 + SRAM4 + DTCM (about 992 KB) while the FAT reader filling them still runs out of the same RAM. As bank 1 grows to 917,503 B the margin is gone. A failure while filling can't return safely either. | Rejected: fragile, no margin |
| D. Stage the `.bin` in bank 2 and copy it across | No card reads during the window | The `.bk2` fills bank 2 exactly (0272). Staging there erases the door and the flasher with it. | Rejected: no room |
| E. Reboot into the stock bootloader's SD FLASH | No new flash code | It needs MENU held at power-on and button presses. That is not "yes, done". | Rejected as the route; kept as **the recovery** |
| F. Bank swap (FLASH_OPTCR SWAP_BANK) | ST's own A/B scheme | It maps bank 2 over 0x08000000 and the bootloader goes. Option bytes are off limits (0137). | Rejected |
| G. Chimera's own bootloader in sector 0 | Could validate and resume | Sector 0 is never written (owner; custom bootloader ruled out 2026-11-12) | Rejected |
| H. The host streams the `.bin` to the flasher over USB | No card in the window | A USB device stack in ITCM, ten times the size. A cable pull mid-stream is worse than a card read. | Rejected |
| I. Install the `.bk2` first, then bank 1 | One continuous screen | Once the new bank 2 is in, the old bank 1's door is stale, so the flasher (in bank 2) is gone unless it was copied to RAM first, while the instrument still runs on that RAM. A bank-1 failure also leaves a mismatched pair. | Rejected: bank 1 first (§ 5.8) |

Two choices inside A:
- **Vector table last, sector 1 erased first.** The image is not executable from the first erase to the last word. The bootloader then hangs harmlessly on erased vectors, instead of running a half-new image that might do anything, including writing flash.
- **Skip unchanged sectors: no.** Releases move nearly every address, and any skipped sector would still have to be checked. Every sector the image spans is erased (as 1.09's own SD flash does).

## 5. Design

### 5.1 Files on the card

| File | Written by | Kept |
|---|---|---|
| `/CHIMERA/SYSTEM/BANK2.BK2` | `put`, as today | yes, as today |
| `/CHIMERA.BIN` (**new: the card root**) | `put` | yes: it is the recovery image, and the next update replaces it |

The `.bin` goes in the **root**, as an 8.3 name, so the stock bootloader's FLASH can find it with no host and no case opening (the card is inside, see memory "SD card internal"). Keeping one ~900 KB file that always matches the installed firmware is a recovery image, not junk. This supersedes in part 0137's "the root is listed and read, never written" for this one name. It is also an owner question (§ 10).

`put /CHIMERA.BIN <size> <crc>` takes the file whole, like the `.bk2`. It deletes the old one first, writes, and reads back the host's CRC. It refuses a size over 917,503 B and a first 8 bytes that fail `vectors_valid` (the rule `chimera-bootloader` already states: SP 8-byte aligned in DTCM or AXI; reset Thumb, inside 0x08020000..0x08100000). Pairing is `bank1 install`'s job, not `put`'s.

### 5.2 Console protocol

```
> status
...
selfupdate 1                      (new: only while the door is open and the flasher blob's CRC holds)
bank1 last ok 1a2b3c4d            (new: only after a flasher run, from BKP15R; see 5.7)

> put /CHIMERA.BIN 912288 1a2b3c4d
... (put's usual chunk protocol)
OK

> bank1 install 912288 1a2b3c4d
OK bank1 verified 912288 1a2b3c4d, restarting
(the unit leaves USB; ~10 s typical, ~40 s worst; it comes back as the new firmware)
```

**`bank1 install <size> <crc>` refuses, in this order, with nothing written:**

| Check | Answer |
|---|---|
| door closed (the verb's bank-1 stub) | `ERR bank1: needs bank 2 open, update by DFU` |
| card work pending | `ERR bank1: busy` |
| unsaved changes (`install_guard`, as `bank2 install` and `sweep`) | `ERR bank1: unsaved changes, save first` |
| no `/CHIMERA.BIN` | `ERR bank1: nothing staged` |
| card error | `ERR bank1: <StoreError message>` |
| length ≠ `size`, or over 917,503 | `ERR bank1: size <have> not <want>` |
| CRC-32 (ISO-HDLC, `put`'s) ≠ `crc` | `ERR bank1: crc <have> not <want>` |
| `vectors_valid` fails | `ERR bank1: not a firmware` |
| no seal pairs it with the installed bank 2 or the staged `.bk2` (§ 5.3) | `ERR bank1: no bank 2 for it, put its .bk2` |
| paired with a staged `.bk2` that doesn't judge `Good` | `ERR bank1: staged: <bank2 state>` |
| more than 32 runs (`Fragmented`) | `ERR bank1: file fragmented (<runs> runs), put it again` |
| flash `[0x08020000, +size)` already has this CRC | `OK already installed` (no restart) |

The size and CRC on the command line make it "install exactly this image". A leftover root `.bin` from another attempt can never be installed by mistake.

The handoff is `Usb::service`'s, which takes the answer's plan only once the answer is `sent`, as `dfu`'s restart is, so a stalled answer keeps the unit up for the host to ask again. It (§ 5.4) runs in place of a reset.

**Gate verbs** (cargo feature `bank2-gate`, never shipped), after `bank2 erase`/`pull`:
- `bank1 dry <size> <crc>`: everything up to and including the flasher's dry run, then a reset back into the same firmware. Bank 1 is never erased.
- `bank1 install --same <size> <crc>`: skips the "already installed" check, so the running image can be rewritten onto itself.
- `bank1 pull <point>`: the next install holds 3 s for a hand on the power. The points are `erased` (sector 1 erased), `mid` (sector 4 written) and `vectors` (just before the vector word).
- `bank1 card-fail once|always`: the flasher's raw reader fails one block once, or the same block every time.

### 5.3 Verify, while the instrument runs (bank 2, `SelfUpdateDoor`)

1. The guard: busy, then unsaved.
2. One FAT pass over `/CHIMERA.BIN` (`read_at`, 4 KiB at a time). It computes the CRC-32, keeps the first 32 bytes, and counts each candidate seal with a rolling 8-byte match. The candidates are the **installed** bank 2's seal (the header in flash, which is this build's) and the **staged** `BANK2.BK2`'s header seal, if one exists.
3. Pairing:
   - **Installed:** the installed seal appears exactly once. The new bank 1 pairs with the bank 2 already in flash, as when a release changes bank 1 only. Nothing staged is needed.
   - **Staged:** otherwise the staged seal appears exactly once, and the staged file judges `Good` against it. This uses `judge` with the staged seal in place of this build's (`Stale` is what this build's own seal would say). The host's `check_pair` uses the same rule.
   - **Neither:** refuse.
4. Runs: `Store::runs(/CHIMERA.BIN)` gives an `Extents` (≤ 32 runs, device LBAs), and its length must equal the FAT length.
5. "Already installed": the CRC-32 of flash `[0x08020000, +size)` against `crc`.

**Forward compatibility of the pairing.** A later release's `.bk2` may bump `FORMAT`, and this firmware's judge would then say `Format(n)`. Step 3 therefore accepts a newer format when the magic, the commit word and the seal are where format 2 has them. The full judge is the new firmware's job at its boot. This adds a rule for every future header: **the magic (0x00), the format (0x08), the seal (0x18) and the commit word (0xE0) never move** (ADR 0344).

The verify costs about 1 s of card reads at today's FAT speed. The UI loop is held, as in `bank2 install`, while the audio plays on. No static RAM is added: `Extents` (264 B), the plan (~300 B) and the scan state live on the UI stack, which has DTCM's ≥ 32 KB floor (ADR 0025) and a ~15 KB high-water mark.

### 5.4 Handoff (bank 2, after the answer is sent)

All of this runs from bank 2 flash. Bank 1 is still intact, so calling bank-1 helpers is allowed. The only hazard is code in ITCM, which is about to be overwritten. The copy is therefore a plain volatile word loop in bank 2, and no ITCM-resident function is called after step 3.

1. Draw the install screen (bank 1's `ui::installing`, `INSTALLING <version>` with DON'T POWER OFF, plus a bar outline at a fixed band) and wait for the frame's SPI1 transfer to finish.
2. `cpsid i`. SysTick off. NVIC: every interrupt disabled and its pending bit cleared.
3. Stop the bus masters:
   - SAI: `SAIEN` cleared (silence; the DACs see zeros);
   - DMA1, DMA2, BDMA and MDMA: every stream's `EN` cleared. `EN` isn't polled to 0: the flasher's code, plan, buffer and stack are all in ITCM, which DMA1, DMA2 and BDMA can't reach, and MDMA (which can) is never enabled by Chimera; a stream finishing its last beat into AXI or D2 writes memory nobody reads again;
   - SPI2: `CFG1.RXDMAEN/TXDMAEN` cleared, CS high;
   - USB OTG: RCC reset, so the host sees the detach at once instead of timing out.

   TAPE streams use SPI2 under DMA2 S0/S1 from the audio interrupt. With interrupts off and the streams disabled, a CMD18 may be left half-done. The flasher re-initialises the card anyway (§ 5.6).
4. D-cache cleaned and invalidated, then D-cache and I-cache disabled. The flasher's read-back must see the flash, not stale lines of the old image. The MPU is off, giving the default map: flash readable, ITCM executable, peripherals Device.
5. Copy the blob (from bank 2 rodata) to ITCM 0x0400. Read it back and check the blob header's CRC (§ 5.5). On a mismatch: BKP15R `Aborted(Blob)`, reset.
6. Write the plan at ITCM 0xE000 with its CRC.
7. BKP13R `SOFT_INTENT` (as other firmware resets do). `DSB; ISB`. VTOR = 0x0400, MSP = 0x0001_0000, branch to the blob's reset vector.

### 5.5 The flasher image

- **Crate `chimera-flasher`**, `no_std`, two parts:
  - `lib.rs`: the pure core (§ 5.6), generic over five traits: `Card` (`init()`, `read(Lba, &mut [Block])`), `Flash` (`unlock`, `start_erase(Bank1Sector)`, `start_program(Bank1Word, &FlashWordBytes)`, `poll`, `finish`, `read(Bank1Word) -> Option<FlashWordBytes>`), `Bar` (`progress(PerMille)`, `failed()`), `Marks` and `Clock`; `screen` (the bar and the failure, over a `Paint`) and `sd` (`embedded_sdmmc` over a `SpiBus`). All host-tested.
  - `main.rs`: the register shell. It runs SPI2 polled (8-bit frames, mode 3, set by the flasher), FLASH bank 1, IWDG KR, SPI1 + DC GPIO for the screen, RTC BKP15R/16R (17R in a gate build) and `AIRCR.SYSRESETREQ`.

  It depends on `chimera-image` (the types, CRC-32, flash register values), `chimera-hal` (units, `Extents`), `chimera-fat` (`h7_spi`'s dividers), `embedded-hal` and `embedded-sdmmc`. It is built `opt-level = "z"`, `panic = "abort"`, and its panic handler is the fault path.
- **Its own link** (`chimera-flasher/memory.x`): one region, `ITCM_FLASHER` 0x0400–0xE000. The vector table comes first (1 KB aligned at 0x0400, so VTOR is legal), then `.text`, `.rodata`, `.data` and `.bss` (the reset handler zeroes `.bss`; `.data` travels in the image, there being no separate load address). A reference to anything outside fails the link, so the "isolated from bank 1" proof comes for free.
- **ITCM at update time:**

  | Range | Use |
  |---|---|
  | 0x0000–0x03FF | untouched (the firmware's guard, `ITCM_ORIGIN`) |
  | 0x0400–0x33FF | the blob, at most 12 KB (asserted; § 12) |
  | after the blob, below 0xE000 | its `.bss`: the eight-block card buffer (4 KB) and its statics |
  | 0xE000–0xE12B | the plan |
  | 0xE12C–0xFFFF | the stack, from 0x10000 down |

  Nothing else in RAM is touched. DTCM, AXI, D2 and SRAM4 keep the dead instrument's bytes until the reset.
- **The blob header** (32 B, after the vector table at a fixed offset): magic `CHFLASH1`, length and a CRC-32 over the rest of the blob; the entry is the reset vector. `chimera-image::flasher` defines the header and `Plan` (little-endian, magic and CRC, no format: both binaries come from one commit in one image). Both sides build from that one definition.
- **Build:** `chimera-board/build.rs` builds the blob with a nested `cargo build -p chimera-flasher --features image --release` (its own target dir, `target/flasher`, to avoid the lock), links it `--oformat=binary` (the ITCM image from 0x400; `chimera-flasher/build.rs`), seals its header (`seal_blob`) and emits it for `include_bytes!` into the S4 group (`chimera_board::selfupdate`'s rodata). There is no separate `just check-flasher`; what it would check is covered where it can't be skipped:
  - `flasher.x`'s link asserts: the 16 vectors then the header at 0x0400, the image ≤ 12 KB, `.bss` below the plan at 0xE000;
  - `seal_blob` refuses an image over `BLOB_MAX` or without its header, failing the firmware build;
  - the handoff checks the header's CRC on the ITCM copy before it jumps (`blob_ok`, else `aborted blob`);
  - `check-door-placed` pins the self-update's code to the S4 group wherever it links.

### 5.6 The flasher's sequence

The plan is checked first (magic, CRC, `len ≤ 917,503`, 1–32 runs holding at least `ceil(len / 512)` blocks). Anything wrong is `Aborted(Plan)`, followed by a reset. Then:

```
Phase::Dry (bank 1 untouched; any failure → BKP15R Aborted(why), reset → old firmware)
  1. Card init from scratch: CS high + 80 clocks at ≤ 400 kHz, then embedded-sdmmc's acquire
     (CMD0, CMD59, CMD8, ACMD41, CMD58), SCK to 25 MHz (§ 13).
  2. Read every block of the plan's runs (a read per run crossed, eight blocks at most, CRC16
     checked), CRC-32 the first `len` bytes. ≠ plan.crc → Aborted(Crc).
  3. Keep the first 32 bytes (the vectors) in the plan's scratch; vectors_valid or Aborted(Vectors).
  (`bank1 dry`: BKP15R Dry(crc), reset here.)

Phase::Write (BKP15R Writing first)
  4. Erase sector 1 (the vectors are gone from here on).
  5. Sectors 2..=last (last = sector of len − 1): erase each.
  6. For each spanned sector, in order: read its blocks again from the card and program each
     32-byte flash word; in sector 1 the first word is skipped. The last word is padded with 0xFF.
     After the sector: read it back (masked ECC reads, § 7) and compare against a CRC-32 of the
     card bytes for that sector.
     A failed erase, program, card read or compare: that sector again (erase, write, compare),
     3 tries in all; then Phase::Failed. An op past its bound is waited for as long again before
     the controller is written; still busy, Phase::Failed at once.
  7. CRC-32 over flash [0x08020000 + 32, +len − 32) chained after the kept 32 bytes must equal
     plan.crc.
  8. Program the vector word (the kept 32 bytes) at 0x08020000, read it back.
     A mismatch or ECC error in 7, or a vector word that fails in 8: S1 erased and written again,
     then 7 and 8 again, 3 tries in all; then Phase::Failed.
  9. BKP15R Done(crc). AIRCR SYSRESETREQ.

Phase::Failed: DON'T POWER OFF blanked and the bar red, then the flasher loops kicking the IWDG
               until power is cycled.
               Bank 1's vectors read erased (step 4), so the next power-on needs § 5.9.
```

- **The watchdog.** Each wait is a loop with its own DWT deadline, and every pass through it calls `Kick` (IWDG KR = 0xAAAA). The waits are: an erase (≤ 6 s, and as long again if it overruns), a word (≤ 5 ms), the card driver's waits (every SPI byte and every delay kicks) and the hold of `bank1 pull`. Every other loop (the CRCs, the read-backs, the bar's fills, `halt`) kicks as it goes. The host test drives a fake clock and asserts no gap over 50 ms between kicks. The IWDG stays at its 100 ms: a flasher that truly hangs is reset. Before step 4 that lands in the old firmware; after it, at the black screen of § 5.9, which is no worse than the hang.
- **Faults.** The blob's vector table points HardFault, NMI and the rest at one handler. In `Dry` it marks `Aborted(Fault)` and resets. In `Write` it halts as `Failed` does (warning blanked, red bar, power cycle). The phase is a static in the blob's `.bss`.
- **The bar.** The handoff draws the install screen's words; the flasher paints the bar's track (`ACCENT_SOFT`) first, then fills it in `ACCENT` as `per_mille` moves: Dry is the first 10 %, then erase, write, verify. On `Failed` it fills the DON'T POWER OFF lines' band with the background, then the bar in `ALERT`: powering off is then the way out. Each fill is a CASET/PASET/RAMWR of one colour on SPI1, polled. The bands are constants both sides read (`chimera_image::flasher::{BAR, WARN}`, a core test holding the warning inside `WARN`); the plan carries the four colours (the theme's palette applied). ILI9341 holds the rest of the frame unaided.
- **Time** (estimates; RM0433/DS12117 bounds from `regs.rs`):

  | Step | Typical | Worst |
  |---|---|---|
  | Dry run: 912 KB polled at 25 MHz SCK | ~0.7 s | ~2 s |
  | 7 sector erases | ~7 s (ADR 0272's ~1 s each) | 28 s (4 s each) |
  | 28,509 words programmed | ~1–2 s | 7.4 s (260 µs each) |
  | Second card read + read-back CRCs | ~0.8 s | ~2 s |
  | **The vulnerable window** (step 4 to step 8) | **~10 s** | **~38 s** |
  | Then the boot's `.bk2` install, if bank 2 changed (0272) | ~8 s | ~32 s |

### 5.7 After the reset

- The new bank 1 boots through 1.09's normal path. `status` reads BKP15R and 16R through the door each time it answers (`bank1 last ok <crc>` / `dry ok <crc>` / `aborted <why>` / `interrupted`); nothing clears them at boot. The handoff clears both before each jump, so a run that ends with no mark (a lock-up, a reset before the flasher's first write) reads as none, never as the run before it. `Writing` read by a running firmware means a reset or a power cycle came mid-write and a recovery flash followed (§ 5.9): `interrupted`. The registers keep across resets but not a power-off.
- Bank 2's boot judge finds the old bank 2 `Stale` for the new seal. `find_staged` picks `/CHIMERA/SYSTEM/BANK2.BK2`, and the existing install runs behind DON'T POWER OFF, with its own power-cut handling (0137, 0272). If bank 2 already pairs, the judge says `Good` and nothing is installed.
- The editor is waiting for the console to come back (§ 9). It reads `status`, and expects the new version, `bank2 open <version>` and `bank1 last ok <crc>`.

**What the owner sees** is one `INSTALLING <version> / DON'T POWER OFF` screen with a bar filling. It blinks once at the reset, then the boot's install shows the same words, with the version that is now installed. The two screens share `ui::installing` on purpose: one package, one command, one install screen (memory "One-step install"). § 10 asks whether the blink is acceptable.

### 5.8 Order with bank 2, and what each failure leaves

**Bank 1 first, then bank 2 at the new firmware's boot.** The flasher lives in the *old* bank 2, which the old bank 1's door opens. Writing the new `.bk2` first would close that door and lose the flasher. After bank 1 is written, the new bank 1 installs its own bank 2 by the path every release already uses.

| When | What flash holds | What happens | What the user sees | Recovery |
|---|---|---|---|---|
| A refusal (§ 5.2) | old pair | nothing | `ERR bank1: …` in the editor | fix and retry |
| Blob or plan check, card init, dry-run read, CRC or vectors fail | old pair, untouched | `Aborted(why)`, reset | the old firmware back, `bank1 last aborted <why>` | retry; DFU if it repeats |
| Power lost before step 4 | old pair | — | the old firmware at power-on | retry |
| Erase, program or read-back error mid-write | partial bank 1, vectors erased | 3 tries per sector, then a red bar | red bar; the editor's lost-unit help (§ 9) | § 5.9 |
| Power or cable lost, steps 4–7 | partial bank 1, vectors erased | — | black screen at power-on | § 5.9 |
| Power lost during step 8 (the vector word) | whole image, vector word torn (ECC) | the bootloader faults reading it | black screen | § 5.9 |
| Reset done; the `.bk2` boot install is cut or fails | new bank 1; bank 2 torn, empty or stale | 0137's boot handling: S0 erased and the install retried from the staged file at the next boot | the install screen again, or `NEEDS UPDATE` | power on again; or the editor re-`put`s the `.bk2` and sends `bank2 install` (bank 1 code, works with the door closed) |
| Staged `.bk2` corrupt on the card after the check (bit rot) | new bank 1, old bank 2 | the boot ignores it (not `Good`), door closed | `NEEDS UPDATE`, `status` `bank2 stale` | the editor re-`put`s the `.bk2`, `bank2 install` |

With the door closed, the new bank 1 can't self-update (the flasher is in bank 2): `status` omits `selfupdate 1`. It can always run `bank2 install`, and that is all it needs.

### 5.9 Recovery from a black screen

This uses only the stock bootloader, never writes 0x08000000, and needs no host:

1. Power off. Hold **MENU** (the button above the six left buttons) and power on: the 1.09 menu appears.
2. Choose **FLASH** (button 1), pick **`CHIMERA.BIN`** with −/+, and confirm. It is the image this update was installing, verified by CRC before any erase.
3. It reboots into the new bank 1, which installs the staged `.bk2` (§ 5.7) and comes up. `status` reads `bank1 last interrupted`, if BKP15R survived (only when the power was not lost).

The fallbacks are for a card that won't read in the bootloader: menu button 2 (DFU: the editor's or `chimera-usb.py`'s existing WebUSB/dfu-util route) or button 3 (SD card access: copy any release `.bin` over USB mass storage, then FLASH).

The design's own claims are that the bootloader is never touched, that the software's order never leaves a partial image executable, and that the image needed for recovery is on the card before any erase. One hardware case is outside the order: an S1 erase cut short may leave the vector word whole over a body partly erased (§ 11 risk 9).

### 5.10 Compatibility

- **0.4.0 has no flasher.** 0.4.0 → 0.4.1 goes by DFU, one last time. The editor sees no `selfupdate 1` and keeps its DFU route. From 0.4.1 on, N → N+1 uses N's flasher.
- **What N's flasher assumes of N+1:**
  - a bank-1 image at 0x08020000 of at most 917,503 B with a valid vector table (the bootloader fixes both);
  - a `.bk2` whose magic, format, seal and commit-word offsets stay put (§ 5.3);
  - `/CHIMERA.BIN` and `/CHIMERA/SYSTEM/BANK2.BK2` keep their names.

  A release that breaks any of these ships one DFU update, as 0.4.1 does.
- **The host's `chimera-usb.py update`** prefers self-update when `status` says `selfupdate 1`: put the `.bk2` (skipped when its seal is the installed one), put the `.bin`, send `bank1 install`, then wait for the console without a timeout wrapper (memory "No timeout on update"). It falls back to today's DFU route otherwise. `just flash` follows it.

## 6. Budget

| Where | Bytes | Against |
|---|---|---|
| **Bank 2: the flasher blob** | ≤ 12 KB, asserted (§ 12, § 13 for the built size); estimated 4–6 KB (card init + CMD18 walk ~1.5 KB, flash ops ~0.6 KB, CRC-32 bitwise ~0.1 KB, core + retries ~1 KB, bar ~0.15 KB, vectors and fault ~0.3 KB, header) | ORBIT bank 2 681,152 B used of 1 MB (`tools/bank2-budget.txt`): ~365 KB free, almost all in S4–S7 |
| **Bank 2: `SelfUpdateDoor`** (verify, pairing, plan, handoff, `bank1` parse and answers, status lines, gate verbs behind `bank2-gate`) | ~4 KB, S4 group | the same |
| **Bank 1: stubs and the update path** (0198 point 2) | estimated ≤ 600 B: the `bank1` verb and its closed-door answer (~150), `put`'s root `CHIMERA.BIN` target and its `vectors_valid` check (~250), the handoff calling the door (~60), BKP15R's read at boot (~80), the door field | ORBIT bank 1 912,280 B: 5,224 B free. Every set's line rises by its measured growth, citing ADR 0344 |
| **RAM while the instrument runs** | 0 B static; ≤ 1 KB of UI stack during the verify | AXI 2,400 B above margin on ORBIT, ITCM 2,048 B, D2 3,040 B (ADR 0341): all untouched |
| **RAM at update time** | ITCM only: ≤ 12 KB blob, 4 KB buffer in its `.bss`, the plan and the stack above it: under 0x10000 − 0x400 = 63 KB | the instrument has stopped; its ITCM state is dead |

`bank1-budget.txt` is measured, not reasoned about (0198): the PR raises each line by its measured size. If the bank-1 side came out over ~1 KB, the `put` root target would move behind the door first, since it is only needed while the door is open.

## 7. Types (as built)

- `Bank1Sector`: S1..=S7, an enum; there is no S0 to name, so the bootloader's sector can't be erased by construction. `Bank1Word(u32)`: 32-aligned, inside 0x08020000..0x08100000, `new` → `Option`. `VECTOR_WORD` is written only by the run's `seal_vectors`, which takes the `Verified` token the whole image's CRC (`whole_crc`) returns; `program` refuses the vector word. The shell asserts each program's address range again where the bytes go out.
- `ImageLen(u32)`: 32..=917,503 (`IMAGE_MAX`, under the stock bootloader's self-erase); `sectors()` from S1, `within(sector)`, `blocks() -> BlockCount`. `ImageCrc(u32)`: the image's CRC-32 from the host's line through the checks, the plan and the outcome mark. `VectorWord`: the vector word, checked by `vectors_valid`, the only thing `seal_vectors` programs. `FlashWordBytes`: a flash word's 32 bytes.
- `Plan { mode: Mode, pull, len: ImageLen, crc: ImageCrc, cpu: Hz, spi_kernel: Hz, ext: Extents }`: the file's runs are the store's `Extents` (≤ 32), read with `transfers()`. Encoded by `chimera-image::flasher` with the bar's `BarColours` (`PanelRgb565` ×4; `PLAN_LEN` 0x12C, magic and CRC); `Plan::new` and `decode` both require runs holding all of `len`'s blocks; `decode` is an `Option`. The card is `Lba`/`FileBlock`/`BlockCount` from `Card::read` to the run's fills; clocks `Hz`, waits `Millis`, the counter `Cycles`; the bar a `PerMille`.
- `Bank1Mark { Writing, Done(ImageCrc), Dry(ImageCrc), Aborted(AbortWhy) }`: a CRC only where the outcome has one. `word()` ↔ BKP15R (`0xB1A1_xxxx`), `crc_word()` ↔ BKP16R, `read(word, crc_word)`. `BackupReg { Mark = 15, MarkCrc = 16, GateCardFail = 17 }`: both sides name the registers through it; 17 holds only a gate build's armed card fault (`GateCardFail`).
- `Outcome { Done, Dry, Aborted(AbortWhy), Failed }`: the shell resets after all but `Failed`, which holds the red bar.
- Console side: `Bank1Verb { Run(Bank1Arg), Pull, CardFail }` (the last two gate-only), `Bank1Arg { ask: Mode, size, crc: ImageCrc, same }`, `Pairing { Installed, Staged(Version) }`, `Checked { len, crc, ext, pairing }`, `NotRun { Already, Refused(Bank1Refusal) }`, `Bank1Unit` (busy, unsaved, the installed seal, the clocks) for `run_answer`; the answer is a bank-1 `Bank1Answer` (text, `Option<Plan>`, title) that bank 2 writes through its own `fmt::Write`.
- Flash register values: `regs::erase_cr1(cr, Bank1Sector)` beside bank 2's `erase_cr`, both from one private helper.

## 8. Testing

### 8.1 Host (targeted in the task, the full suite before the PR)

- **The core over fakes** (`chimera-flasher/tests/`):
  - `FakeFlash` refuses a program over a non-erased word and any sector-0 or bank-2 address (unreachable by type; asserted anyway). It records every operation and can inject an erase, program or ECC failure.
  - `FakeCard` serves runs and can fail a block once or always, or flip a byte (CRC16 or CRC-32 mismatch).
  - `FakeClock` checks the kick gap.
- **Properties:**
  1. A clean run ends with flash equal to the image, and the vector word is the last program.
  2. **The power-cut sweep,** sampled, since each cut copies 900 KB of fake flash: in an image of two sectors and a bit, every erase, the first and last 40 ops and every 11th between; in the release images (893,776 B and 908,952 B), every erase, the last 2 ops and the ops around the padded last word. Each stops at op N and classifies flash, which is either *old image intact* (N before the first erase) or *vectors erased*, never *vectors valid with a partial body*. For N in the vector word's program, it is *vector word torn*.
  3. Any dry-run failure (card init, read, CRC, vectors, a bad plan) → no erase, mark `Aborted(why)`.
  4. A one-off card failure mid-write is retried and succeeds. An `always` failure → `Failed` after 3 tries, vectors erased.
  5. A short last word is padded with 0xFF. Lengths of 32, 33, 513, 131,072, 131,073, 893,776, 908,952 and 917,503 bytes each span exactly the expected sectors.
  6. Runs: a fragmented file (32 runs, odd lengths) reads in file order (with `Extents::locate`'s tests).
  7. Kick gap ≤ 50 ms of fake time on every path, including the 6 s erase.
- **Pure firmware side** (`chimera-core/tests/self_update_test.rs`):
  - the `bank1` parse and every refusal in § 5.2's order, with their exact text;
  - the pairing (installed, staged, neither, seal twice, unsealed, a newer `FORMAT` with fixed offsets);
  - `vectors_valid` (restated in `chimera-image`; `chimera-bootloader`'s copy stays, as that crate is hands-off);
  - `Bank1Mark` round trips;
  - `status` lines with the door open and closed.
- **Card init:** the flasher reads through embedded-sdmmc, the driver the firmware already trusts (§ 13), so it has no card tests of its own; the run's fakes model a failing, wedged and re-initialised card.
- **Build checks:** `flasher.x`'s asserts and `seal_blob` (§ 5.5); `check-bank1` and `check-bank2` lines; `check-door-placed` pins the self-update's symbols to the S4 group.
- **`tools/test_chimera_usb_selfupdate.py`:** the self-update route, the DFU fallback when `selfupdate` is absent, the skipped `.bk2` when the seal is already installed, and no timeout wrapper.

### 8.2 On the unit

All of it runs under the unit's lock. Nothing writes 0x08000000. The owner's OK comes before the first flash, and the power pulls are the owner's hands.

| Gate | What | Who |
|---|---|---|
| G1 dry | The shipping ORBIT build (`bank1 dry` ships), by DFU, then `put` its own `.bin`; `bank1 dry`. The 2026-11-29 run was of the default build; the flasher in the default and ORBIT builds is the same binary. Expect a reset into the same firmware, `bank1 last dry ok <crc>`, audio back, a project loads. Repeat ×5, with a TAPE stream playing during the command (the quiesce mid-CMD18). | Claude |
| G2 same | `bank1 install --same`: bank 1 rewritten with its own bytes. Boot, `status`, `bank1 last ok`, `bank2 open` unchanged, a full e2e pass (memory "Unit end-to-end test"). Time it. | Claude |
| G3 up | rc1 → rc2 with a changed bank 2: put both, `bank1 install`. Expect the boot's `.bk2` install, `bank2 open <rc2>`, `bank1 last ok`. Record audio across it (MOTU 6–7): silence, no pop beyond a reset's. | Claude |
| G4 down | rc2 → rc1 by the same route (both carry a flasher). | Claude |
| G5 refusals | unsaved, wrong CRC, wrong size, unpaired `.bin`, fragmented file (gate-made), door closed (bank 2 erased with `bank2 erase`): each refuses with nothing written, but door closed, which ends in `RST WDOG` after about 15 s (ADR 0353). | Claude |
| G6 card fail | `bank1 card-fail once` → install succeeds. `always` → red bar; the owner power-cycles; black screen; § 5.9 recovery; `bank1 last interrupted` absent (power lost) or present. | owner for the power |
| G7 pulls | `bank1 pull erased`, `mid` and `vectors`: the owner pulls power (or the USB cable, if it powers the unit) in each hold. Expect a black screen at power-on; § 5.9 FLASH `CHIMERA.BIN`; boot, the `.bk2` installs, e2e. One more pull during the dry run: the old firmware boots. | owner |
| G8 editor | The editor on macOS and on Windows with no WinUSB driver: connect, update, done, with no picker after the reconnect. | owner or tester |

G1 is the gate that matters most and costs nothing: it proves the handoff, the blob, the card init and the raw reader on the real card before anything is erased. It stops before the flash is unlocked, so it proves nothing of the write half.

**Owed on this PR's head, none passed there, in this order** (2026-11-30; the earlier builds' runs in §§ 12–13 don't carry over, as the blob's bytes and the handoff changed):

1. **G1:** `bank1 dry` ×5 with a TAPE stream playing.
2. **Two real installs with the shipping blob:** from G1's state, put the **default** pair (`.bin` and its own `.bk2`) and `bank1 install` it, then put the **ORBIT** pair and install that back. The first erase, program, read-back, whole CRC and vector word by this binary, with the padded last word at both remainders (893,776 B, 16 over a multiple of 32; 908,952 B, 24 over). Installing the running ORBIT image instead answers `OK already installed` and erases nothing: that OK is no pass. After each: `bank1 last ok <crc>`, the build and seal of the pair just installed, a full e2e pass.
3. **G6:** `card-fail once` (the install succeeds), then `always` (red bar, recovery).
4. **G7:** pulls at `erased`, `mid` and `vectors`, and one during the dry run. The gate image (898,032 B, 16 over) makes the recovery FLASH meet a length that isn't a multiple of 32 too.

G2–G5 last passed on 2026-11-26 on private builds (hand-written SD driver, another handoff), so they are owed again:

- **G2** (`--same`, time, e2e): needs the `bank2-gate` build, so it fits G6's session.
- **G3** (changed `.bk2`): the two installs above are it, if audio is recorded across them.
- **G4** (down): the end-of-session restore to 0.4.0.
- **G5** (refusals): `Store::runs` changed under them, and they are cheap: wrong CRC, wrong size, unsaved, missing file, each with nothing written. Unpaired and fragmented are host-tested (`self_update_test`). Door closed needs `bank2 erase` (`bank2-gate`) and now ends in `RST WDOG` after about 15 s, not in a hang or a refusal (ADR 0353): expect that; the boot reinstalls the staged `.bk2`.

G2, G6 and G7 need `bank2-gate`, whose flasher is another binary (its card wrapped, 11,132 B against 10,956 B): they test the code, not the shipping blob, which is why 2 is a gate of its own.

**No gate covers:** the tail retry (a whole-image CRC mismatch, a vector word that won't take), `Stuck`, the fault handler (`halt()` while writing, `Aborted(Fault)` while dry), `Aborted(Blob)` and `Aborted(Plan)`, and a torn S1 erase that spares the vectors (§ 11 risk 9). Host tests cover the tail retry and `Stuck` and model the torn erase; the blob and plan checks are tested only as functions; the fault handler is tested nowhere.

## 9. The editor (follow-up, not this firmware's PR)

- `status` → `selfupdate 1` → offer the update. Put the `.bk2` if its seal differs, put the `.bin`, send `bank1 install <size> <crc>`, show "Installing… don't power off" with a time estimate.
- Wait for the port through `navigator.serial`'s `connect` event or a `getPorts()` poll. A port already granted re-attaches with no picker, provided the console's USB identity (0483:5740, its serial string) is the same across releases. That needs a check on the unit in G8.
- If the unit isn't back within 3 minutes, show § 5.9's steps with the picture of MENU. No `rm`-style instructions (memory "No destructive commands for testers").

## 10. Questions only the owner can answer

1. **The `.bin` in the card root** (`/CHIMERA.BIN`, kept as the recovery image that the stock bootloader's FLASH can pick) or hidden in `/CHIMERA/SYSTEM/BANK1.BIN`? Hidden keeps the root clean, but recovery then needs the bootloader's DFU or SD-access mode and a computer. The recommendation is the root.
2. **Is two screens back to back acceptable as "one install screen"?** The flasher's `INSTALLING <version>` with a bar, then a reset blink, then the boot's `.bk2` install with the same words.
3. **0.4.0 → 0.4.1 goes by DFU one last time.** 0.4.0 has no flasher, so self-update starts with 0.4.1 → 0.4.2. Is that fine for the release notes?
4. **G6 and G7 need your hands** on the power (two to four pulls, each followed by the bootloader-menu recovery). When suits you?

## 11. Risks

1. **The bootloader's behaviour on erased vectors is inferred, not tested** (research Q1). If 1.09 did something other than hang, the recovery story changes. G7 tests it first, on purpose, with the owner present.
2. **Masked ECC reads on bank 1.** The read-back uses FAULTMASK + `CCR.BFHFNMIGN` and FLASH_SR1.DBECCERR, as the slot guard does on bank 2 (0272's spike). That bank 1 behaves the same is assumed. G2/G7 exercise it. There is no retry path for a fault: a fault while writing halts (warning blanked, red bar, power cycle, § 5.9), and a fault the masked read doesn't mask (one under FAULTMASK that isn't a bus fault) locks the core up, so the IWDG resets into the black screen without the red bar. Either way § 5.9 recovers it.
3. **The quiesce misses a bus master or an interrupt source.** For example, a DMA stream still writing, or USB's internal DMA. ITCM is out of reach of DMA1/DMA2/BDMA and USB, and MDMA is disabled explicitly. G1 runs with a TAPE stream mid-CMD18 to prove the card re-init.
4. **The watchdog at 100 ms with interrupts off.** One missed kick mid-write is a black screen. Every wait is one helper that kicks, and the host test bounds the gap.
5. **The nested cargo build of the blob** adds build time and a second link to keep in step (build CPU budget). Fallback: a Justfile step that builds the blob first and an env path for `build.rs`.
6. **Forward compatibility.** N's flasher constrains N+1 (§ 5.10). The ADR states the frozen offsets so no one breaks them silently.
7. **WebSerial reattachment without a picker** after the reset is assumed (§ 9), and checked in G8.
8. **An old `CHIMERA.BIN` in the root** could be flashed by hand from the bootloader menu. The result is a stale pair (`bank2 stale`), recoverable from the editor, never a brick.
9. **A torn S1 erase can spare the vector word.** An erase cut short pulses every cell together: it may leave the first word whole (or ECC-bad) over a body partly erased, which 1.09 would run. The order can't prevent it (the vectors live in S1); the stock bootloader's own FLASH has the same ~1–4 s exposure. The host sweep models it (`a_torn_s1_erase_that_spares_the_vectors_is_the_one_partial_image`): only a cut in S1's erase gives it.

## 12. As built (2026-11-25)

Where the implementation differs from §§ 5–6, and why (as of that date; § 13 holds where they differ, and its gate results are those builds', not this head's):

- **The ceiling is 917,503 B, not 917,504.** The stock bootloader's SD FLASH erases `len / 128K + 1` sectors from S1, so a 917,504 B image reaches sector 8, which wraps to its own S0 (`just check-bin-size`). FLASH is the recovery, so `ImageLen` stops one byte short.
- **The blob is 9,816 B; its ceiling is 12 KB.** Card init, the CMD18 reader, CRC tables (CRC-32 1 KB, CRC16 512 B) and `memcpy` make it larger than the 4–6 KB estimate. Cutting it further would cost speed (a table-less CRC) for no flash anyone needs: bank 2 has ~365 KB free.
- **The flasher turns the caches and the MPU off,** not the handoff, so the handoff calls no cortex-m cache or MPU routine. What it does call of bank 1's (`dsb`, `isb`, `bootstrap`, `sys_reset`, an outlined `cpsid`, `memcmp`) is whole until the flasher erases it, and the firmware keeps no code in ITCM for the copy to overwrite.
- **The bar** is a dim track (`ACCENT_SOFT`), its fill (`ACCENT`) and red (`ALERT`) on failure, all painted by the flasher. The handoff draws only the install screen's words.
- **`put` judges nothing about the `.bin`;** `bank1 install` does. The store writes exactly one root name, `BANK1_IMAGE`.
- **`bank1 dry` ships** (the editor's optional pre-flight). The gate's verbs (`--same`, `pull`, `card-fail`) ride `bank2-gate`, not a feature of their own.
- **`status` also prints `unit <uid>`** (the coordinator's request for the editor's reconnect): the 96-bit unique ID's three words at 0x1FF1E800, +4, +8, each `%08x`.
- **Nothing in bank 2 is behind a `dyn` table of its own.** A trait object's table is anonymous rodata, which lands in bank 1 and may not point into bank 2 (ADR 0251). The checks therefore read the file through bank 1's `CardImage`, and the answer is a bank-1 type with its own `fmt::Write`. The flash CRC is a generic, not a `dyn FnMut`.
- **The backup registers are RTC + 0x50 + 4n on the H7** (BKP0R at 0x5800_4050, as the PAC lays them out), not + 0x100. The first unit run wrote the marks to reserved space, so nothing reached `status`. The board now names them through the PAC; the flasher, which has no PAC, carries the base with that note. Gate builds print `bank1 step <hex> mark <hex>` from BKP17R, the handoff's and the flasher's breadcrumbs.
- **Bank 1: +912 B on ORBIT** (912,280 → 913,192, `tools/bank1-budget.txt`'s lines on the private 0.4; an earlier measurement against aee8797aa read 912,104 → 913,232), and on public main § 13's. The approved estimate was ~600 B; the rest is the `whole_session` and `answer` reshuffles LTO made around the new arms, which were cut where real.

### Unit gates (2026-11-26, under the unit's lock)

| Gate | Result |
|---|---|
| Gate build by DFU | `selfupdate 1`, `unit 0123456789abcdef01234567` |
| Self-install, gate A → B with a changed `.bk2` (`chimera-usb.py update` chose the route itself) | B's seal open; 106 s end to end with both puts, the flasher and the boot's `.bk2` install; `bank1 last ok 6bedfdc5` |
| `bank1 dry` ×3 | `bank1 last dry ok`, each 5.3 s from the command to the console back; bank 1 untouched |
| `bank1 install --same` | answered in 2.2 s, console back 15 s later; `bank1 last ok` |
| Self-update down to the 0.4.0 release | 91 s end to end; `build 0.4.0 de07edf9`, `bank2 open … seal=11fb160bf6afa16a` |
| G1 with a TAPE stream playing (TAPE GATE, BED7 25 s streamed, WALK; card IRQ busy) ×3 | each `bank1 dry` mid-stream: back in 6.3 s, `bank1 last dry ok 20b61e7d`; the flasher's own card init (the hand-written driver, before § 13) recovers the bus a stream left mid-CMD18 |
| G5, door closed | not reached: the gate's `bank2 erase` empties S0 while the door is open, and the UI loop's next call into bank 2 hangs (the interrupts still fed the watchdog then; ADR 0353 now resets a UI loop that hangs for 15 s). The verb is a power-pull aid; it needed the power cycle after it. Bank 1 is untouched and the boot reinstalls the staged `.bk2`. The refusal itself is host-tested (`console_answer_test::bank1_with_the_door_closed_refuses_and_status_says_nothing_of_it`). |
| G5, fragmented `/CHIMERA.BIN` | not reachable on this card: 40 one-cluster holes made with tuning files, the `.bin` put over them, and `bank1 dry` ran (`dry ok`). On the unit's 14.8 GB FAT32 card the 902,688 B image spans about 28 clusters, under the 32-run limit, and `put` frees the old file's run first. The refusal is host-tested (`self_update_test::a_file_in_more_than_32_runs_is_refused`); the filler files were removed. |
| Restore | self-update down to 0.4.0 de07edf9 (93 s), `MIDI.PRGIN` OFF |

After the hang, quick off/on power cycles left the card wedged: the firmware saw `NO CARD`, and even the stock bootloader's SD-card access read a garbled CSD (a 2.15 TB device holding no filesystem). The card was not reseated. What cleared it was a longer power-off: the unit left off for a while, then switched on. Then the boot reinstalled the staged `.bk2` and the card read normally. After any pull or power cycle, the unit stays off for about 30 s.
| Power pulls G6, G7 | the owner's |

Two bugs found on the unit, both fixed:
- **The backup registers' base** was RTC + 0x100 (another family's layout), so no mark reached `status`. It is now RTC + 0x50, named through the PAC in the board.
- **A reset right after a backup write lost the write.** Every mark and step is now read back until it holds.

## 13. As reviewed (2026-11-29, ADR 0344 revised)

Two reviews of the carried PR (chimera#21) changed the build. Where §§ 5–8 and § 12 differ from it, this section holds:

- **The card is `embedded_sdmmc`'s,** the driver the firmware already reads it with, with the firmware's acquire options (CRC on, 3 retries, so a lost card ends red in seconds), over a `SpiDevice` on the polled byte bus and a delay that kicks. SPI2's frame (8 bits) and mode (3) are set by the flasher, not inherited. A byte-level fake card holds the path on the host (`chimera-flasher/tests/sd_test.rs`). The hand-written driver, its commands in `sd_proto`/`sd_addr` and its tests are gone. G1 passed again on the unit with the new driver, at 52dcad33 (2026-11-29, the default build), not at this head (§ 8.2).
- **A failed write blanks DON'T POWER OFF** before the bar turns red (`chimera_flasher::screen`, pure over a `Paint`; the bands `BAR` and `WARN` are constants; the plan carries the background).
- **The tail is retried:** a whole-image CRC mismatch, an ECC error in it or a vector word that fails writes S1 again and checks again, three tries in all; a vector word left programmed wrong after the last try is erased once more, so `Failed` leaves erased vectors.
- **A late op is waited out:** past its bound, as long again before FLASH_CR1 is written; still busy, the run fails with nothing more started.
- **INSTALLING** names the staged image's version, none when the image pairs with bank 2 in flash.
- **No breadcrumbs:** BKP17R holds only a gate build's `card-fail` arming, read by that build's flasher, which wraps its card; the run and the plan carry nothing gate-only. A refused install drops the gate's armings.
- **One plan type:** the plan carries the store's `Extents`, encoded once at the handoff with the bar's colours; neither the blob nor the plan carries a format; the blob links `--oformat=binary`.
- **The handoff calls `installing::draw`;** bank 1's `installing` is as on main.
- **The self-update links only with `card-put`,** so the bench sets carry none of it.
- **The guard and checks are the core's `run_answer`,** host-tested for busy, unsaved, a fragmented file and a card error mid-check.
- **After merging main c11bedc9 (2026-11-30),** ADR 0348's lints apply: a checked access where an index could panic (its failure a card or write retry, which no plan reaches), named conversions for `as`, one unsafe operation a block. Merged alone, the blob was byte for byte 52dcad33's; with the lint edits it is not, so G1's runs at 52dcad33 don't cover it. The flasher's host tests run in `just check-host`, its clippy in `just clippy-main`.
- **After merging ba73cc27 (chimera#38, 2026-12-01),** the blob is byte for byte 8fda67ea's (default and gate); the handoff is a new build of the same source. The 15 s UI check (ADR 0353) covers the checks and the put through the card's clock, and the handoff stops SysTick, so the flasher kicks the IWDG alone as before. `Store::runs` now reads the file's last block once (private #710): an image the card's end cuts short is refused as `Corrupt`, before the checks read it. `console::answer` is `#[inline(never)]`: inlined into `Usb::service`, it cost bank 1 ~1.3 KB more (default +2,576, ORBIT +2,592), for 672 B less of `main`'s stack (the self-update as a whole takes 1,112 B of it over main). The owner accepted the sizes below on 2026-12-01.
- **Sizes** (`CHIMERA_STAMP_CLEAN=1`, ba73cc27 → this branch):

  | Set | Bank 1 | Bank 2 used | Blob |
  |---|---|---|---|
  | default | 892,512 → 893,776 (+1,264) | 670,592 → 686,688 (+16,096) | 10,956 B |
  | orbit | 907,688 → 908,952 (+1,264) | 703,840 → 719,968 (+16,128) | 10,956 B |
  | bank2-gate | 896,792 → 898,032 (+1,240) | 670,592 → 687,296 (+16,704) | 11,132 B |

  At 8fda67ea, over main c11bedc9: bank 1 894,816 (+1,224) / 910,096 (+1,280) / 899,384 (+992), bank 2 663,392 (+16,128) / 696,544 (+16,096) / 663,936 (+16,704), the same blobs.
  At 52dcad33, over main 7606cac2: bank 1 898,176 (+1,272) / 913,480 (+1,320) / 902,576 (+896), blob 10,672 B (gate 10,808 B).
  As carried, before the review: bank 1 898,136 / 913,224 / 902,736, bank 2 664,416 / 697,600 / 665,088, blob 10,204 B. The blob's ceiling is 12,288 B.
- **The flasher's stack** (0xE12C–0x10000, ~7.9 KB, above the plan) has no depth check: the blob links as the raw image, so `just stack-check` has no ELF of it. Its frames are small (embedded-sdmmc's included); an overflow would reach `.bss` (`WRITING`), and a write-phase fault would then reset instead of halting, into the same black-screen recovery.
