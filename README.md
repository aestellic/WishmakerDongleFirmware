# mb_adv Firmware

Firmware for the [mb_adv](https://github.com/aestellic/mb-adv) that automatically distributes GBA multiboot ROMs.

This project is provided as-is, without any warranty.

> [!WARNING]
> The project associated with this firmware is a work-in-progress and is currently incomplete.

> [!WARNING]
> The mb_adv is only compatible with certain devices. See [COMPATIBILITY.md](COMPATIBILITY.md) for more info.

## How to use

See [SETUP.md](SETUP.md).

## How it works

The Pico waits for a GBA in multiboot mode on the link cable. When one shows
up, it reads the 3-position switch, opens the matching ROM (`mb_1.gba`,
`mb_2.gba` or `mb_3.gba`) from the root of a FAT-formatted microSD card, and
sends it. Then it waits for the next GBA. Nothing needs resetting in between,
and the switch and card can be changed while the Pico stays on.

If the card or the selected file is missing, the GBA gets an error screen
instead.

While the mb_adv is plugged into a computer/phone, the SD card appears as a USB 
drive, so ROMs can be copied without taking the card out. Make sure to eject
the drive when done, as the mb_adv doesn't send ROMs while the drive is mounted. 

An LED blinks when something goes wrong. See [SETUP.md](SETUP.md#led-blink-codes) for more info.

## Pinout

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
- [COMPATIBILITY.md](COMPATIBILITY.md): Which devices the mb_adv is compatible with
- [DEVELOPERS.md](DEVELOPERS.md): setting up a dev environment, compiling,
  flashing, unit tests, the USB log and debugging.
- [DOCUMENTATION.md](DOCUMENTATION.md): how the code is structured.

## References

- zaksabeast/Portable-Pico-Multibooter: <https://github.com/zaksabeast/Portable-Pico-Multibooter>
- tangrs/usb-gba-multiboot: <https://github.com/tangrs/usb-gba-multiboot>
- GBATEK, multiboot: <https://problemkaputt.de/gbatek.htm#biosmultibootsinglegamepak>
- GBATEK, cartridge header: <https://problemkaputt.de/gbatek.htm#gbacartridgeheader>
- GBATEK, link port normal mode: <https://problemkaputt.de/gbatek.htm#sionormalmode>
- RP2040 datasheet: <https://datasheets.raspberrypi.com/rp2040/rp2040-datasheet.pdf>
- rust-fatfs: <https://github.com/rafalh/rust-fatfs>
- embedded-sdmmc 0.7: <https://docs.rs/embedded-sdmmc/0.7.0/embedded_sdmmc/>
- SD Physical Layer Simplified Specification: <https://www.sdcard.org/downloads/pls/>
- USB Mass Storage, Bulk-Only Transport: <https://www.usb.org/sites/default/files/usbmassbulk_10.pdf>
- SCSI command drafts (SPC-2, SBC-2), T10: <https://www.t10.org/drafts.htm>