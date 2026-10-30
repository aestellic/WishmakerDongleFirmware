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

## Quick start

```sh
rustup target add thumbv6m-none-eabi
cargo install flip-link
cargo run --release     # with the Pico plugged in while holding BOOTSEL
```

`cargo run` also needs [picotool](https://github.com/raspberrypi/picotool).

## Documentation

- [SETUP.md](SETUP.md): installing the tools, building, flashing, making a
  `.uf2`, preparing the SD card, wiring, the USB log and troubleshooting.
- [DOCUMENTATION.md](DOCUMENTATION.md): how the code works, part by part,
  and what the tests cover.
- [IMPLEMENTATION_STATUS.md](IMPLEMENTATION_STATUS.md): what's done and
  what's still missing.

The code itself has rustdoc comments; `cargo doc --open` to browse them.

## Credits

Original project by [Zaksabeast](https://github.com/zaksabeast/Portable-Pico-Multibooter).

Created from the [rp2040 project template](https://github.com/rp-rs/rp2040-project-template).

References:
- https://github.com/tangrs/usb-gba-multiboot
- https://problemkaputt.de/gbatek.htm
