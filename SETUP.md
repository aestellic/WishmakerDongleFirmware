# Setup

## Obtaining the firmware

You need the latest mb_adv firmware (the `.uf2` file), which you can find [here](https://github.com/aestellic/mb-adv/releases/latest). 

- If you want to use the mb_adv as a GB-Link, download the latest GB-Link firmware [here](https://github.com/GB-Link/GBLink-Firmware/releases/latest).
- If you're a developer and want to make your own firmware, see [DEVELOPERS.md](DEVELOPERS.md#making-a-uf2).

## Installing the firmware

1. Hold the BOOTSEL button on the mb_adv while plugging it into your computer/phone.
   It'll show up as a USB drive called `RPI-RP2`.
2. Copy the `.uf2` file onto the `RPI-RP2` drive.
3. The mb_adv will eject itself and reboot when the copy is done.

## Preparing the SD card

- Format the SD card as FAT32. FAT16 works as well, but exFAT and NTFS do not. SD 
  cards over 32 GB usually come formatted as exFAT, so reformat those first.
- Put your ROMs in the root of the SD card and name them `mb_1.gba`,
  `mb_2.gba` and `mb_3.gba`. The switch on the mb_adv determines which one gets sent.
- The ROMs have to be multiboot ROMs, which are specially-formatted GBA ROMs that are 
  256 KB or smaller. Regular cartridge ROMs won't work.

### Copying ROMs without taking the card out

While the mb_adv is plugged into a computer/phone, the SD card appears as a USB
drive, so ROMs can be copied without taking the card out. Make sure to eject
the drive when done, as the mb_adv doesn't send ROMs while the drive is mounted.

### Where do I get multiboot ROMs?

Here's some cool multiboots I've found and/or helped develop so far:

- [Poké Transporter GB](https://www.ptgb.net/)
- [Pokémon Distribution ROMs](https://github.com/aestellic/AuraMewMultibootTool)
- Animal Crossing NES->GBA Ports (you will have to find/dump these on your own)
- [RTC Editor](https://www.gamebrew.org/wiki/RTCSET_Dump_GBA)

Feel free to email me if you've found/developed a multiboot that you think should be added to this list!

## Using the mb_adv

1. Plug the mb_adv into your GBA/GBA SP/Game Boy Player.
2. Turn on the GBA while holding Start + Select.
3. A multiboot from the SD card should be loaded onto your GBA/GBA SP/Game Boy Player.


### Troubleshooting

If you encounter any errors, please [ensure your device is compatible](COMPATIBILITY.md) with the mb_adv.

If something goes wrong, an LED on the mb_adv will blink a number of times (see the below chart).
If an SD card isn't detected or the selected multiboot ROM is missing, the GBA will also show an error screen.

| Blinks | Problem |
|--------|---------|
|Solid|The last upload finished successfully|
|  2  | The SD card isn't detected, or isn't formatted as FAT. Or it's in use as a USB drive: eject it on the computer. |
|  3  | The selected `mb_N.gba` isn't on the card |
|  4  | The file isn't a usable multiboot ROM (bad header, too small, or bigger than 256 KB). This keeps blinking for as long as the GBA is waiting. |
