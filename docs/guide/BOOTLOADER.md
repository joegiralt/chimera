<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# The bootloader: 1.09, 1.10 and 1.11

The bootloader is the small program that starts first every time you turn the PreenFM3 on. It is Ixox's, from the stock PreenFM3 firmware, and Chimera never changes it. Chimera runs behind **bootloader 1.09**, **bootloader 1.10** and **bootloader 1.11**. Ixox's PreenFM3 V2 upgrade brings the newer ones: today it puts on 1.11 (it used to put on 1.10).

Chimera doesn't run on a PreenFM3 with a **V3 mainboard** yet. Behind 1.11 such a unit shows **No valid firmware** instead of starting Chimera.

## Which one do I have?

1. Turn the PreenFM3 off.
2. Hold down **MENU** and turn it back on. Keep holding until the screen lights up.
3. The top line says `pfm3 BootLoader 1.09`, `pfm3 BootLoader 1.10` or `pfm3 BootLoader 1.11`.
4. Turn the PreenFM3 off and on again to play.

## Do I need a newer one?

No. Chimera plays and updates the same behind 1.09, 1.10 and 1.11. Move on from 1.09 only if you want Ixox's V2 firmware, or want the newest stock bootloader.

## Moving to Ixox's newer bootloader

Ixox's V2 upgrade ("Upgrade V1 to V2" on his web console) puts bootloader 1.11 on the unit together with his V2 firmware, and his firmware takes Chimera's place. Afterwards you put Chimera back from the card. Your projects and Sounds stay on the card the whole time.

**You need:**

- a USB cable between the PreenFM3 and a computer;
- Chrome or Edge on that computer (Ixox's upgrade page needs one of them; Firefox and Safari can't reach the PreenFM3);
- this release's `CHIMERA.BIN` and `CHIMERA.BK2`: open https://github.com/joegiralt/chimera-releases/releases, click the newest release, and under **Assets** click each file to download it.

### Step 1: Copy your CHIMERA folder to the computer

1. Turn the PreenFM3 off, hold **MENU**, and turn it on.
2. Press **button 3 (SD card access)**. The card shows up on your computer.
3. Drag the whole **CHIMERA** folder to your computer. This is your backup.
4. Eject the card on your computer, then press **MENU** on the PreenFM3.

### Step 2: Run Ixox's V2 upgrade

This puts Ixox's bootloader 1.11 on the PreenFM3, together with a small version of his V2 firmware. Chimera doesn't carry the bootloader; it comes only from Ixox's page.

1. On the computer, open Chrome or Edge and go to **https://preen-console.ixox.fr**.
2. Click the **menu button** (three lines, top right of the page).
3. Click **Upgrade V1 to V2**. A window titled **Upgrade V1 to V2** opens. Leave it open.
4. Put the PreenFM3 in **DFU mode**: turn it off, hold **MENU**, turn it on, and press **button 2 (DFU Mode)**. The screen goes dark: that is DFU mode.
5. In the window, click **Go!**.
6. Click **Select DFU**. Chrome (or Edge) opens a small box listing USB devices.
7. In that box, click the one with **DFU** or **STM32** in its name, then click **Connect**. If the box is empty, check the USB cable and that the screen is dark (step 4), then click **Select DFU** again.
8. Wait while it writes. **Don't unplug the cable or turn the PreenFM3 off until the PreenFM3 starts Ixox's V2 firmware on its own.** This is the one moment it must stay powered.
9. Close the window on the computer.

**On Linux**, the browser needs permission to use the PreenFM3 in DFU mode (USB ID `0483:df11`). Installing the `dfu-util` package gives it on most distributions.

### Step 3: Check the bootloader

Turn the PreenFM3 off, hold **MENU**, and turn it on. The top line now says `pfm3 BootLoader 1.11` (or `1.10`, from an older upgrade). Stay in this menu for the next step.

### Step 4: Put Chimera back

1. Press **button 3 (SD card access)**.
2. The card shows up on your computer as a drive. Drag the `CHIMERA.BIN` and `CHIMERA.BK2` you downloaded onto it, next to the **CHIMERA** folder (not inside it). If the computer asks to replace older copies, say yes.
3. Eject the card on your computer, then press **MENU** on the PreenFM3.
4. Turn **−** / **+** until the menu shows `CHIMERA.BIN`. Ixox's `FIRMWARE.BIN` may be on the list too: check the name before you go on.
5. Press **button 1 (flash)** and wait for it to finish.
6. Turn the PreenFM3 off and on. The first start installs `CHIMERA.BK2` and shows **DON'T POWER OFF**: leave it on until PART 1 appears.

That's it: Chimera is back, with your projects and Sounds.

## Updating Chimera behind 1.10 or 1.11

Everything works as behind 1.09 from Chimera 0.4.2 on, **SETTINGS › SYSTEM › OS UPGRADE** included.

Chimera 0.4.1 and older behind 1.10 or 1.11: **OS UPGRADE** only restarts the synth. Update from the card instead (Step 4 above), or enter DFU mode from the bootloader menu (hold **MENU** while turning on, then **button 2**).

## Going back to bootloader 1.09

Bootloader 1.09 is `p3_boot_1_09.bin`, in Ixox's stock v1.03 release (https://github.com/Ixox/preenfm3/releases/tag/v1.03). Follow Ixox's instructions there to put it on; it writes only the bootloader, so Chimera stays where it is. Afterwards, check the top line of the bootloader menu as above.

## Going back to Ixox's firmware

Chimera never changes the bootloader, so you can always go back: install Ixox's firmware from the bootloader menu, as his instructions say. Your Chimera folder stays on the card for when you return.
