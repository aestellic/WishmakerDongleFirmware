# mb_adv Firmware

Firmware for the mb_adv which distributes GBA multiboot ROMs.

This project is provided as-is, without any warranty.

> [!WARNING]
> This firmware (and its associated project) are a work-in-progress and are currently incomplete.

## How it works

At power-on the Pico reads the 3-position switch, opens the matching ROM
(`mb_1.gba`, `mb_2.gba` or `mb_3.gba`) from the root of a FAT-formatted
microSD card, and keeps sending it over the link cable until a GBA in
multiboot mode accepts it.

- LED on: upload finished.
- Three blinks, then off: the file is missing or isn't a valid multiboot ROM.

| GPIO                  | Function                            |
|-----------------------|-------------------------------------|
| GP5, GP6, GP7, GP20   | microSD (SPI0: CS, SCK, MISO, MOSI) |
| GP10                  | Link port SC                        |
| GP11                  | Link port SI (Pico -> GBA)          |
| GP12                  | Link port SO (GBA -> Pico)          |
| GP14, GP15            | ROM select switch                   |

## Running

1. Copy your multiboot ROMs to the root of a FAT-formatted microSD card as `mb_1.gba`, `mb_2.gba` and `mb_3.gba`
2. Hold the Pico's BOOTSEL button
3. Connect it to the computer
4. Run `cargo run --release` (needs [`flip-link`](https://github.com/knurling-rs/flip-link) and [`picotool`](https://github.com/raspberrypi/picotool))
5. Insert the card and reset the Pico

## Tests

The protocol and SD card code have unit tests that run on your PC (no Pico needed):

```sh
cargo test-host
```

That's an alias for `cargo test --target host-tuple`, set in `.cargo/config.toml`.

## Documentation

The code is documented with rustdoc. Run `cargo doc --open` to browse it.

## Credits

Original project by [Zaksabeast](https://github.com/zaksabeast/Portable-Pico-Multibooter).

Created from the [rp2040 project template](https://github.com/rp-rs/rp2040-project-template).

References:
- https://github.com/tangrs/usb-gba-multiboot
- https://problemkaputt.de/gbatek.htm

See [`IMPLEMENTATION_STATUS.md`](IMPLEMENTATION_STATUS.md) for what is done and what is still missing.
