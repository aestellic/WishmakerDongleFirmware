# Setup

## Installing the firmware

You need the firmware as a `.uf2` file. If you're building it yourself, see
[DEVELOPERS.md](DEVELOPERS.md#making-a-uf2).

1. Hold the BOOTSEL button on the Pico while plugging it into your computer.
   It shows up as a USB drive called `RPI-RP2`.
2. Copy the `.uf2` file onto that drive.
3. The Pico reboots by itself when the copy is done. That's it.

The error screens are built into the firmware, so the `.uf2` is the only
file you need apart from the SD card.

## Preparing the SD card

- Format the card as FAT32. FAT16 works as well, but exFAT doesn't. Cards
  over 32 GB usually come formatted as exFAT, so reformat those first.
- Put your ROMs in the top folder of the card and name them `mb_1.gba`,
  `mb_2.gba` and `mb_3.gba`. The switch picks which one gets sent.
- The ROMs have to be multiboot ROMs (often named `*_mb.gba`), 256 KB or
  smaller. Regular cartridge ROMs won't work.

### Copying ROMs without taking the card out

With the card in the board, plug the Pico into a computer. The card shows up
as a removable drive and the ROMs can be copied straight onto it. It's slow,
so a full 256 KB ROM takes several seconds.

While the card is a drive the board doesn't send ROMs, because the computer
is using the card. A GBA plugged in then just waits, and the LED blinks twice.
Eject the drive on the computer (or unplug the USB cable) and the GBA gets its
ROM. Plugging the cable in again makes it a drive again.

## LED blink codes

The LED stays on after a ROM was sent successfully. If something goes wrong,
it blinks a number of times and then waits for the next GBA. When the card
isn't detected or the file is missing, the GBA also shows an error screen.

| Blinks | Problem |
|--------|---------|
| 2 | The SD card isn't detected, or isn't formatted as FAT. Or it's in use as a USB drive: eject it on the computer. |
| 3 | The selected `mb_N.gba` isn't on the card |
| 4 | The file isn't a usable multiboot ROM (bad header, too small, or bigger than 256 KB). This keeps blinking for as long as the GBA is waiting. |
