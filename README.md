# Wishmaker Dongle Firmware

Firmware for the [Wishmaker Dongle](https://github.com/aestellic/WishmakerDongle) that automatically distributes GBA multiboot ROMs.

This project is provided as-is, without any warranty.

> [!WARNING]
> The project associated with this firmware is a work-in-progress and is currently incomplete.

> [!WARNING]
> The Wishmaker Dongle is only compatible with certain devices. See [COMPATIBILITY.md](COMPATIBILITY.md) for more info.

## How to use

See [SETUP.md](SETUP.md).

## How it works

The Pico waits for a GBA in multiboot mode on the link cable. When one shows
up, it reads the 3-position switch, opens the matching ROM (`mb_1.gba`,
`mb_2.gba` or `mb_3.gba`) from the Pico's flash, and sends it. 
Then it waits for the next GBA. Nothing needs resetting in between,
and the switch can be changed while the Pico stays on.

An LED blinks when something goes wrong. See [SETUP.md](SETUP.md#led-blink-codes) for more info.

## Pinout

| GPIO                  | Function                            |
|-----------------------|-------------------------------------|
| GP0                   | Link port SC                        |
| GP1                   | Link port SO (GBA -> Pico)          |
| GP2                   | Link port SI (Pico -> GBA)          |
| GP3                   | Link port SD (Unused)               |
| GP21, GP22            | ROM select switch                   |

## Documentation

- [SETUP.md](SETUP.md): installing the firmware + LED blink codes reference.
- [COMPATIBILITY.md](COMPATIBILITY.md): Which devices the Wishmaker Dongle is compatible with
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