# Setup

## Obtaining the firmware

You need the latest Wishmaker Dongle firmware (the `.uf2` file), which you can find [here](https://github.com/aestellic/WishmakerDongleFirmware/releases/latest). 

- If you want to use the Wishmaker Dongle as a GB-Link, download the latest GB-Link firmware [here](https://github.com/GB-Link/GBLink-Firmware/releases/latest).
- If you're a developer and want to make your own firmware, see [DEVELOPERS.md](DEVELOPERS.md#making-a-uf2).

## Installing the firmware

1. Hold the BOOTSEL button on the Wishmaker Dongle while plugging it into your computer/phone.
   It'll show up as a USB drive called `RPI-RP2`.
2. Copy the `.uf2` file onto the `RPI-RP2` drive.
3. The Wishmaker Dongle will eject itself and reboot when the copy is done.

### Where do I get multiboot ROMs?

Here's some cool multiboots I've found and/or helped develop so far:

- [Poké Transporter GB](https://www.ptgb.net/)
- [Pokémon Distribution ROMs](https://github.com/aestellic/AuraMewMultibootTool)
- Animal Crossing NES->GBA Ports (you will have to find/dump these on your own)
- [RTC Editor](https://www.gamebrew.org/wiki/RTCSET_Dump_GBA)

Feel free to email me if you've found/developed a multiboot that you think should be added to this list!

## Using the Wishmaker Dongle

1. Plug the Wishmaker Dongle into your GBA/GBA SP/Game Boy Player.
2. Turn on the GBA while holding Start + Select.
3. A multiboot from the Wishmaker Dongle should be loaded onto your GBA/GBA SP/Game Boy Player.


### Troubleshooting

If you encounter any errors, please [ensure your device is compatible](COMPATIBILITY.md) with the Wishmaker Dongle.

If something goes wrong, an LED on the Wishmaker Dongle will blink a number of times (see the below chart).

| Blinks | Problem |
|--------|---------|
|Solid|The last upload finished successfully|
|  2  | The file isn't a usable multiboot ROM (bad header, too small, or bigger than 256 KB). This keeps blinking for as long as the GBA is waiting. |
