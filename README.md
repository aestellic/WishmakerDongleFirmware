# mb_adv Firmware

Firmware for the mb_adv which distributes GBA multiboot ROMs.

This project is provided as-is, without any warranty.

> [!WARNING]
> This firmware (and its associated project) are a work-in-progress and are currently incomplete.

## How it works

The Pico waits for a GBA in multiboot mode on the link cable. When one shows
up, it reads the 3-position switch, opens the matching ROM (`mb_1.gba`,
`mb_2.gba` or `mb_3.gba`) from the root of a FAT-formatted microSD card, and
sends it. Then it waits for the next GBA. Nothing needs resetting in between,
and the switch and card can be changed while the Pico stays on.

If the card or the selected file is missing, the GBA gets an error screen
instead.

Plugged into a computer, the board shows the SD card as a USB drive, so ROMs
can be copied without taking the card out. Eject the drive when done; the
board doesn't send ROMs while the computer has the card. The same USB port
also carries a serial log.

- LED on: the last upload finished.
- LED blinking: something went wrong. The number of blinks says what, see
  [SETUP.md](SETUP.md#led-blink-codes).

| GPIO                  | Function                            |
|-----------------------|-------------------------------------|
| GP5, GP6, GP20, GP7   | microSD (CS, SCK, DI, DO) on PIO1   |
| GP0                   | Link port SC                        |
| GP1                   | Link port SO (GBA -> Pico)          |
| GP2                   | Link port SI (Pico -> GBA)          |
| GP17, GP21            | ROM select switch                   |

## Documentation

- [SETUP.md](SETUP.md): installing the firmware, preparing the SD card and
  the LED blink codes.
- [DEVELOPERS.md](DEVELOPERS.md): setting up a dev environment, compiling,
  flashing, unit tests, the USB log and debugging.
- [DOCUMENTATION.md](DOCUMENTATION.md): how the code is structured.
- [IMPLEMENTATION_STATUS.md](IMPLEMENTATION_STATUS.md): what's done and
  what's still missing.

## Credits

Original project by [Zaksabeast](https://github.com/zaksabeast/Portable-Pico-Multibooter).

Created from the [rp2040 project template](https://github.com/rp-rs/rp2040-project-template).

References:
- https://github.com/tangrs/usb-gba-multiboot
- https://problemkaputt.de/gbatek.htm
