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

- LED on: the last upload finished.
- Blinks: something went wrong, see [Debugging](#debugging).

| GPIO                  | Function                            |
|-----------------------|-------------------------------------|
| GP5, GP6, GP20, GP7   | microSD (CS, SCK, DI, DO) on PIO1   |
| GP0                   | Link port SC                        |
| GP1                   | Link port SO (GBA -> Pico)          |
| GP2                   | Link port SI (Pico -> GBA)          |
| GP17, GP21            | ROM select switch                   |

## Running

1. Copy your multiboot ROMs to the root of a FAT-formatted microSD card as `mb_1.gba`, `mb_2.gba` and `mb_3.gba`
2. Hold the Pico's BOOTSEL button
3. Connect it to the computer
4. Run `cargo run --release` (needs [`flip-link`](https://github.com/knurling-rs/flip-link) and [`picotool`](https://github.com/raspberrypi/picotool))
5. Insert the card and reset the Pico

## Debugging

### Error screens

If the SD card can't be read, or the selected `mb_N.gba` isn't on it, the firmware sends a built-in error screen to the GBA instead. The sources are in `default_mb/`; rebuild them there and the next firmware build picks up the new `.gba` files.

### Blink codes

After a failed attempt the LED blinks a code, then the firmware goes back to waiting. For the first two, the GBA gets the error screen first:

| Blinks | Problem |
|--------|---------|
| 2 | SD card not answering, or no FAT filesystem on it |
| 3 | The selected `mb_N.gba` isn't on the card |
| 4 | The file isn't a usable multiboot ROM (bad header, too small, or over 256 KB). There's no screen for this, so the code repeats for as long as the GBA is waiting. |

No light at all means it's waiting for a GBA. Check the USB log if a GBA is plugged in and nothing happens.

A missing card takes about 1.5 s to report. Each GBA gets a fresh look at the card, so if the first try fails (for example while power is still settling), switching the GBA off and on tries again.

### USB log

The firmware also works as a USB serial port, so you don't need the SWD pins to see what it's doing.

1. Plug the Pico into your PC with the normal USB cable (no BOOTSEL).
2. Open the new serial port in any terminal: PuTTY or the Arduino serial monitor on Windows (it shows up as a COM port), `screen /dev/ttyACM0` on Linux, `screen /dev/tty.usbmodem*` on macOS. The baud rate doesn't matter.
3. Power the GBA on with no cartridge in.

The log is kept from boot, so it's fine to open the terminal a bit late. Example output (the numbers will differ):

```text
      12 INFO  mb_adv firmware 0.1.0
      12 INFO  switch selects mb_1.gba
     180 INFO  SD card found, 30436 MB
     215 INFO  ROM is 28672 bytes (28672 with padding), waiting for GBA
    5902 INFO  GBA found
    6050 DEBUG header sent, client data 0x5a
    6121 DEBUG sending 28480 bytes of program
    6431 INFO  upload done, CRC 0x1c2b
    6431 INFO  done, the GBA should be running mb_1.gba
```

While it's waiting, it prints `waiting for GBA, last reply ...` every few seconds. That reply value is the main clue when nothing happens: `0x00000000` means nothing is driving the SO line at all (wiring, or the GBA isn't powered).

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
