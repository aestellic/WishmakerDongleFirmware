# Setup

## Obtaining the firmware

You will need the Wishmaker Dongle firmware (the `.uf2` file).

- If you want to use the Wishmaker Dongle as a GB-Link, download the latest GB-Link firmware [here](https://github.com/GB-Link/GBLink-Firmware/releases/latest).
- If you want to make your own firmware (or swap out which multiboots are loaded), see [DEVELOPERS.md](DEVELOPERS.md).

> Note: If you purchased the pre-setup addon when ordering your Wishmaker Dongle (and emailed me the multiboot ROMs to install), you will have been provided the .uf2 firmware file through email.

## Installing the firmware

1. Hold the BOOTSEL button on the Wishmaker Dongle while plugging it into your computer/phone (it's the one furthest away from the link port).
   A USB drive called `RPI-RP2` will appear on your computer/phone.
2. Copy the `.uf2` file onto the `RPI-RP2` drive.
3. The Wishmaker Dongle will eject itself and reboot when the installation is done.

### Where do I get multiboot ROMs?

Here's some cool multiboots I've found and/or helped develop so far:

- [Poké Transporter GB](https://www.ptgb.net/)
- [Pokémon Distribution ROMs](https://github.com/aestellic/AuraMewMultibootTool)
- Animal Crossing NES->GBA Ports (you will have to find/dump these on your own)
- [RTC Editor](https://www.gamebrew.org/wiki/RTCSET_Dump_GBA) (Note: this is a Japanese program, but it works with all langauge cartridges to my understanding)

Feel free to email me if you've found/developed a multiboot that you think should be added to this list!

## Using the Wishmaker Dongle

1. Plug the Wishmaker Dongle into your GBA/GBA SP/Game Boy Player.
2. Turn on the GBA while holding Start + Select.
3. A multiboot from the Wishmaker Dongle should be loaded onto your GBA/GBA SP/Game Boy Player.

### Troubleshooting

If you encounter any errors, please [ensure your device is compatible](COMPATIBILITY.md) with the Wishmaker Dongle.

If an invalid multiboot ROM is used with the Wishmaker Dongle, a blue LED on the Wishmaker Dongle will blink twice.
