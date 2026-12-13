# Wishmaker Dongle Firmware

Firmware for the [Wishmaker Dongle](https://github.com/aestellic/WishmakerDongle) that automatically distributes GBA multiboot ROMs.

This project is provided as-is, without any warranty.

> [!WARNING]
> The Wishmaker Dongle is only compatible with certain devices. See [COMPATIBILITY.md](COMPATIBILITY.md) for more info.

## How to use

See [SETUP.md](SETUP.md).

## How it works

The Pico waits for a GBA in multiboot mode on the link cable. When one shows
up, it reads the 3-position switch, opens the matching ROM (`mb_1.gba`,
`mb_2.gba` or `mb_3.gba`) from the Pico's flash, and sends it. 
Then it waits for the next GBA/reset.

An blue LED blinks twice if an invalid multiboot ROM is used. 
See [SETUP.md](SETUP.md#troubleshooting) for more info.

## Pinout

| GPIO                  | Function                            |
|-----------------------|-------------------------------------|
| GP0                   | Link port SC                        |
| GP1                   | Link port SO (GBA -> Pico)          |
| GP2                   | Link port SI (Pico -> GBA)          |
| GP3                   | Link port SD (Unused)               |
| GP21, GP22            | ROM select switch                   |

## Documentation

- [SETUP.md](SETUP.md): installing the firmware + troubleshooting
- [COMPATIBILITY.md](COMPATIBILITY.md): which devices the Wishmaker Dongle is compatible with
- [DEVELOPERS.md](DEVELOPERS.md): setting up a dev environment, compiling,
  flashing, the USB log and debugging.
- [DOCUMENTATION.md](DOCUMENTATION.md): how the code is structured.

## References

- zaksabeast/Portable-Pico-Multibooter: <https://github.com/zaksabeast/Portable-Pico-Multibooter>
- tangrs/usb-gba-multiboot: <https://github.com/tangrs/usb-gba-multiboot>
- GBATEK, multiboot: <https://problemkaputt.de/gbatek.htm#biosmultibootsinglegamepak>
- GBATEK, cartridge header: <https://problemkaputt.de/gbatek.htm#gbacartridgeheader>
- GBATEK, link port normal mode: <https://problemkaputt.de/gbatek.htm#sionormalmode>
- RP2040 datasheet: <https://datasheets.raspberrypi.com/rp2040/rp2040-datasheet.pdf>

# License
This project is fully open sourced under the [MIT License](LICENSE).

# Disclaimers
- Both the hardware and software used in this project is provided as-is, without any warranty. While the Wishmaker Dongle has been tested for proper functionality, I am not liable for any damages arising from usage of this device to itself or any device it connects to.
- This project is neither endorsed nor affiliated with Nintendo, The Pokémon Company, and Game Freak in any way, shape, or form.
- This device is neither designed to nor capable of circumventing any digital locks.
- This device is not capable of being used to load a commercial video game onto a Nintendo game console, due to the 256KiB multiboot ROM size limit.
- No copyrighted material is shipped with this device or its associated firmware.
- No confidential information was utilized in the creation of this project.
- To the extent of my knowledge, no generative AI was utilized in the creation of this project.

For any legal inquiries, please reach out to stella@aestellic.dev