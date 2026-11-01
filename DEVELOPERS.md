# Developer notes

Building, flashing, testing and debugging the firmware. For how the code is
put together, see [DOCUMENTATION.md](DOCUMENTATION.md). The pin map is in the
[README](README.md).

## Dev environment

You need Rust (through [rustup](https://rustup.rs/)), the RP2040 target, and
[flip-link](https://github.com/knurling-rs/flip-link), which the build uses
as its linker:

```sh
rustup target add thumbv6m-none-eabi
cargo install flip-link
```

For `cargo run` you also need [picotool](https://github.com/raspberrypi/picotool)
on your `PATH`. Prebuilt binaries are in Raspberry Pi's
[pico-sdk-tools releases](https://github.com/raspberrypi/pico-sdk-tools/releases).
On Linux, picotool needs a udev rule to reach the Pico without `sudo`; its
README covers that.

The firmware is built with Rust 1.99. A couple of newer standard library
functions are used, so run `rustup update` if the build complains about a
missing method.

## Compiling

```sh
cargo build --release
```

The output is `target/thumbv6m-none-eabi/release/mb-adv-firmware`, an ELF
file. `--target` isn't needed, it's set in `.cargo/config.toml`.

On Windows, if the build stops with "An Application Control policy has
blocked this file", that's Smart App Control blocking the build scripts cargo
compiles for some dependencies, not a problem with the code. It can be turned
off under Windows Security > App & browser control, but Windows won't let you
turn it back on without a reinstall. Building in WSL avoids it.

## Flashing

Hold BOOTSEL while plugging in the Pico, then:

```sh
cargo run --release
```

That builds and loads the firmware with
`picotool load --update --verify --execute`, and the Pico restarts into it.

`Embed.toml` and `.vscode/launch.json` are set up for probe-rs, if you have a
debug probe on the SWD pins.

## Making a .uf2

```sh
cargo install elf2uf2-rs
cargo build --release
elf2uf2-rs target/thumbv6m-none-eabi/release/mb-adv-firmware mb-adv-firmware.uf2
```

picotool can convert it too:

```sh
picotool uf2 convert target/thumbv6m-none-eabi/release/mb-adv-firmware -t elf mb-adv-firmware.uf2
```

Add `--family rp2040` if your picotool asks for one.

## Unit tests

```sh
cargo test-host
```

This is an alias for `cargo test --target host-tuple`. A plain `cargo test`
fails because the default target is the Pico.

The tests run on your computer and cover the library side of the code. They
use a simulated GBA (`src/gba/mock.rs`), which plays the console's half of the
multiboot protocol and panics if anything arrives out of order, and an SD card
in RAM (`src/storage/ram_disk.rs`) that can be formatted as FAT, "pulled out"
and put back, or given a bad block. The USB drive tests play the PC: they send
real command blocks and check every status block that comes back.

Covered:

- uploads: padding, the size limits, any client data and random byte, CRC
  mismatch, a busy GBA, a GBA that turns up late or not at all, and bad files
  being rejected before anything is sent
- waiting for a GBA to arrive and leave, and two GBAs one after the other
- the SD adapter: reads and writes across block boundaries, the write cache,
  seeking, reading past the end
- mounting: a ROM uploaded from a FAT card after a remount, mounting again for
  every GBA, a card put in after power-on, a blank card, a missing file
- the SD clock: every wake-up at 400 kHz and everything after at full
  speed, back to 400 kHz for each new card, staying at 400 kHz if full speed
  fails, and a pulled card not being mistaken for that
- all four error screens, and the switch positions
- the USB drive: reading and writing blocks, padding and residues, a bad
  block, reads past the end, unknown commands, mismatched transfers, a bad
  command block and the reset after it, and handing the card over (to the PC
  when it connects, back on eject, suspend or reset, and an empty slot). One
  test copies a whole FAT volume with a ROM over USB, ejects, and uploads the
  ROM to the simulated GBA.

The two PIO drivers and the USB glue in `src/usb.rs` need the real chip, so
they aren't covered.

## Watching the log

The firmware shows up as a USB serial port while the Pico is plugged into a
computer, next to the SD card drive. The baud rate doesn't matter.

- Windows: a COM port in Device Manager. PuTTY or the Arduino serial monitor
  both work.
- Linux: `tio /dev/serial/by-id/usb-mb_adv_RPi_Pico_USB_0001-if00`. If it
  won't open, add yourself to the `dialout` group (`uucp` on Arch) and log in
  again.
- macOS: `screen /dev/tty.usbmodem*`

Everything since power-on is kept until a terminal connects (up to 16 KB), so
it's fine to open it late. A normal run looks roughly like this:

```text
      12 INFO  mb_adv firmware 0.2.0
      12 INFO  waiting for a GBA
    4180 INFO  GBA found, switch selects mb_1.gba
    4215 INFO  SD card found, 3728 MB
    4302 INFO  ROM is 28672 bytes (28672 with padding), waiting for GBA
    4330 INFO  GBA found
    4480 DEBUG header sent, client data 0x5a
    4551 DEBUG sending 28480 bytes of program
    5861 INFO  upload done, CRC 0x1c2b
    5861 INFO  done, the GBA should be running mb_1.gba
    6380 INFO  waiting for a GBA
```

The first number is milliseconds since boot.

## Debugging

What the log usually means when something goes wrong:

- `waiting for a GBA, last reply 0x00000000`, forever: nothing is driving
  the GBA's SO line. Check the link cable wiring, and that the GBA is on with
  no cartridge in (or START + SELECT held while it boots).
- `SD card not responding: CardNotFound` with a card in: the card isn't
  answering at all. Check the SD wiring, DI and DO especially.
- `SD card not responding: TimeoutCommand(41)`: the card answered the first
  commands, then went quiet when it powered itself up (that's what ACMD41
  does). That's the supply dipping. If it only happens when running off the
  GBA, a capacitor across VCC and GND right at the SD breakout should fix it.
- `the SD card failed at full speed but works at 400 kHz`: the SD lines
  don't cope with 12.5 MHz. Everything still works, only slower. Shorter
  wires usually fix it. If not, set `FULL_SPEED_CLOCK_DIV` in
  `src/storage/pio_spi.rs` to `(3, 0)` for 8.3 MHz.
- `can't open mb_N.gba`: the card is fine, the file is missing or misnamed.
- `the SD card is in use as a USB drive, eject it on the PC to carry on`: a
  GBA showed up while the computer has the card. Eject the drive, or unplug
  the cable. The log port stays open either way; ejecting only gives up the
  drive.
- `no SD card for the USB drive`: there was no card (or it didn't answer)
  when the computer connected. Plug the USB cable in again after putting one
  in.
- `upload failed (Protocol)` or `(CrcMismatch)` again and again: words are
  getting corrupted on the link. A long or spliced cable can do that. Raising
  `INTER_TRANSFER_GAP_US` in `src/gba/pio.rs` gives the GBA more time between
  words.

If VS Code shows "proc macro server error" on `#[entry]` or `#[interrupt]`,
that's rust-analyzer, not the compiler. Restart the rust-analyzer server from
the command palette, or `cargo clean` and reopen the folder.

## Rebuilding the error screens

The screens in `default_mb/` are small C programs using
[libtonc](https://github.com/devkitPro/libtonc), built with
[devkitPro](https://devkitpro.org/wiki/Getting_Started)'s devkitARM. Change
`graphics/error.png` or the source, then run `make` in that folder. It writes
`<folder>_mb.gba`, which the firmware picks up with `include_bytes!` on the
next build.
