# Recovery: the stock bootloader and a clean reflash

The PreenFM3 runs two programs from flash: the stock bootloader at
`0x08000000` (128 KB), which runs first on every reset, and Chimera at
`0x08020000`. `just flash` only ever writes `0x08020000`. The bootloader is
never touched, but if it were ever lost or damaged, this page puts it back.

## The bootloader is Ixox's

The bootloader is Xavier Hosxe's (Ixox), from the stock PreenFM3 firmware:
github.com/Ixox/preenfm3 (`bootloader/`). It is not Chimera's code, and
Chimera never writes it.

Chimera doesn't carry a copy. The bootloader is Ixox's software, with
Ixox's own update mechanism and instructions, and Chimera rides on it (ADR
0314):

- **Where to get it:** the stock PreenFM3 firmware releases,
  https://github.com/Ixox/preenfm3/releases, and the source in that repo's
  `bootloader/`. Follow Ixox's instructions there to install or restore it.
- **The versions Chimera runs behind:** bootloader 1.09, `p3_boot_1_09.bin`,
  inside the stock v1.03 release's `pfm3_firmware_1_03.zip`
  (https://github.com/Ixox/preenfm3/releases/tag/v1.03), and 1.10 and
  1.11, which Ixox's PreenFM3 V2 upgrade installs (his web console's
  "Upgrade V1 to V2" writes `p3_boot_1_11.bin` today; it wrote 1.10
  before). `docs/guide/BOOTLOADER.md` walks a player through moving to it
  and back.
- `just backup-bootloader` takes a local copy, read off your own unit, into
  `~/chimera-backups/`.

If Ixox ships a new bootloader, Chimera follows it: check it against
Chimera on a unit, add it to `TESTED_BOOTLOADERS` in
`tools/chimera-usb.py`, then update this page.

## Which bootloader a unit has

`status` names it, from bank 2's lines (ADR 0422):

```
bootloader 1.10 crc=81164d20
```

The version is the one the bootloader's own menu prints, read off sector
0; `unknown` when there is none (1.07 titled itself differently).
The CRC is zlib's over the whole 128 KB sector, to tell builds of one
version apart: compare a known file padded with 0xFF to 131072 bytes.
`chimera-usb update` writes nothing behind a named bootloader it isn't
tested behind; `CHIMERA_UNTESTED_BOOTLOADER=1` goes on anyway. Firmware
before 0.4.2 prints no line.

## Behind bootloader 1.10 and 1.11

1.10 reads and zeroes RTC_BKP0R and BKP1R on every boot, before it starts
Chimera: BKP0R = `PFM3` flashes `FIRMWARE.BIN` from the card, BKP1R =
`DFU1` enters the ROM loader. Chimera's `to-dfu` and OS UPGRADE write
both its own marker (BKP0R) and 1.10's `DFU1` (BKP1R), so 1.10 enters
DFU itself and 1.09 leaves the pair to Chimera's boot; Chimera never
writes `PFM3`. 1.11 keeps the same two registers, DFU entry, menu buttons
and app address. Firmware before 0.4.2 behind 1.10 or 1.11 can't enter DFU itself:
its `to-dfu` restarts the synth. There, hold MENU at power-on and press
button 2 (DFU Mode); the self-update (`bank1 install`) works as it is.

A full flash of Ixox's V2 firmware erases 0x08020000–0x0817FFFF, which
takes bank 2's first half with bank 1: reinstall both
(`docs/guide/BOOTLOADER.md`, Step 4). V2 keeps nothing of its own in
internal flash.

## Board marker (1.11)

1.11 reads the word at the app's offset 0x1C, the vector table's reserved
word (Ixox's `PFM3_BOARD_MARKER_OFFSET`). On a V3 mainboard it boots and
flashes only an image holding `P3V3` (0x33563350) there; on an older board
only an image that doesn't. Otherwise it shows "No valid firmware" at boot
or "Wrong board" when flashing from the card. Chimera's word is 0, so it
boots behind 1.11 on every board before V3. Chimera doesn't run on V3
mainboards: their SD card and backlight sit on other pins.
`chimera-utils bank2-seal` refuses a `.bin` holding `P3V3`, both when it
seals a build and on `--check`.

## Taking a backup

```
just backup-bootloader
```

- It needs the unit in ROM DFU (`0483:df11`). With Chimera running and the
  console up, the recipe gets there itself (`chimera-tools usb to-dfu`
  sends `dfu`; it finds the console through Linux's sysfs). Otherwise, and on
  macOS, bridge BOOT0 on the back and re-plug first (`dfu-util -l` sees it).
- It reads (`dfu-util -U`, upload only) 131072 bytes from `0x08000000` into
  `~/chimera-backups/preenfm3-bootloader-<YYYY-MM-DD>.bin`, and writes a
  `.sha256` beside it. It never writes to the unit.
- It refuses to overwrite a backup that already exists. A failed or
  interrupted read leaves no partial file.
- Afterwards the unit is still in DFU: power-cycle it (jumper off) to play.

The local backup lives in `~/chimera-backups/`.

## Restoring

Both steps need the BOOT0 jumper bridged and the unit re-plugged, so it
enumerates as `0483:df11` (`dfu-util -l` lists it). A broken bootloader
means Chimera's `dfu` cannot be reached, so the jumper is the way in.

1. Check the backup:

   ```
   cd ~/chimera-backups && sha256sum -c preenfm3-bootloader-<date>.bin.sha256
   ```

2. Write the bootloader back at `0x08000000` from your backup (without one,
   use Ixox's release and instructions, above):

   ```
   dfu-util -a0 -d 0483:df11 -s 0x08000000 -D ~/chimera-backups/preenfm3-bootloader-<date>.bin
   ```

3. Write Chimera at `0x08020000`, and leave DFU:

   ```
   cargo build --release -p chimera-stm32 --target thumbv7em-none-eabihf
   rust-objcopy -O binary target/thumbv7em-none-eabihf/release/chimera-stm32 target/chimera.bin
   dfu-util -a0 -d 0483:df11 -D target/chimera.bin -s 0x8020000:leave
   ```

   (`just flash` does the same with the jumper bridged.)

4. Take the jumper off and power-cycle. The bootloader runs and jumps to
   Chimera.

## Back in DFU after a flash with the jumper on

With BOOT0 bridged, a `to-dfu` (or OS UPGRADE's `ENTER DFU`) leaves
Chimera's DFU marker set: the reset it asks for goes straight to the ROM
loader, so nothing clears the marker. After the flash, `:leave` starts
the new image, which sees the marker and goes back into DFU. Leave DFU a
second time, flashing nothing; the first trip cleared the marker:

```
dfu-util -a0 -d 0483:df11 -s 0x8020000:leave
```

Without the jumper this never happens (private #305).

## No console after a cold power-on

Known issue (private #331). From a cold
power-on the USB console doesn't come up: the OTG core's reset never
completes, and about a second after PART 1 the screen toasts
`USB OFF: csrst`. The synth plays normally. Once the unit has been
through the ROM loader, the console works until the next power-off.

Once per session, after powering on:

1. SETTINGS › SYSTEM › OS UPGRADE, then `ENTER DFU`. The unit enumerates
   as `0483:df11`.
2. Leave DFU, flashing nothing:

   ```
   dfu-util -a0 -d 0483:df11 -s 0x8020000:leave
   ```

   dfu-util then reports an error and exits 74: `:leave` resets the unit
   under it, so the final status request fails. That is expected (the
   `Justfile`'s `flash` recipe accepts it the same way). `just flash`
   flashes and leaves the same way.

Chimera restarts with the console up (`0483:5740`), and `just status`,
`just flash` and the rest work hands-free until the unit is powered off.

## Never write the option bytes

The ROM loader offers a second DFU alternate setting, alt 1, `@Option
Bytes`. Never write to it: no `-a1` with `-D`. The option bytes hold the
read protection level and the boot addresses, and a bad write can lock
the chip or stop the ROM loader from starting, which no jumper undoes.
Every command here and in the `Justfile` uses `-a0`, internal flash, only.

The ROM loader itself is in system memory and cannot be written, so with
the jumper and a bootloader backup the unit can always be brought back.
