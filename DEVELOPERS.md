# Developer notes

This file documents how to build, flash, test, and debug the firmware. 
General experience with utilizing terminal is assumed. For the general 
code structure, see [DOCUMENTATION.md](DOCUMENTATION.md). The pin map is 
in [README.md](README.md).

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
On Linux, picotool needs a udev rule to communicate with the Pico without `sudo`. 
This can be found in the picotool README.

The firmware is built with Rust 1.99. A couple of newer standard library
functions are used, so run `rustup update` if the build complains about a
missing method.

## Inserting new multiboots

Add any needed multiboot ROMs to the `in` folder in the repo's root directory.
They should be named `mb_N.gba`, where N is a number between 1 and 3
(corresponding to the position of the switch on the dongle).

If a multiboot ROM is omitted, an error screen ROM will be used instead (`default_mb`).

## Compiling

First add the multiboot ROMs to `in/` (see [Inserting new multiboots](#inserting-new-multiboots)). Then:

```sh
cargo build --release
```

The ELF file is outputted to `target/thumbv6m-none-eabi/release/wishmaker_dongle_firmware`.

On Windows, if the build stops with "An Application Control policy has
blocked this file", then Smart App Control is blocking the build scripts cargo
compiles for some dependencies. This can be turned off under Windows Security > 
App & browser control, but Windows won't let you turn it back on without a reinstall.
Building in WSL avoids this.

## Flashing

First add the multiboot ROMs to `in/` (see [Inserting new multiboots](#inserting-new-multiboots)). Then:

Hold BOOTSEL while plugging in the Pico, then:

```sh
cargo run --release
```

That builds and loads the firmware with
`picotool load --update --verify --execute`, and the Pico restarts into it.

## Making a .uf2

First add the multiboot ROMs to `in/` (see [Inserting new multiboots](#inserting-new-multiboots)). 

Then, use one of the following methods to make the .uf2 file.

elf2uf2-rs:
```sh
cargo install elf2uf2-rs
cargo build --release
elf2uf2-rs target/thumbv6m-none-eabi/release/wishmaker_dongle_firmware wishmaker_dongle_firmware.uf2
```

picotool:
```sh
picotool uf2 convert target/thumbv6m-none-eabi/release/wishmaker_dongle_firmware -t elf wishmaker_dongle_firmware.uf2
```

Add `--family rp2040` if picotool asks for one.

## Watching the log

The firmware shows up as a USB serial port while the Pico is plugged into a
computer. The baud rate doesn't matter.

- Windows: a COM port in Device Manager. PuTTY or the Arduino serial monitor
  both work.
- Linux: `tio /dev/serial/by-id/usb-WishmakerDongle_RPi_Pico_USB_0001-if00`. If it
  won't open, add yourself to the `dialout` group (`uucp` on Arch) and log in
  again.
- macOS: `screen /dev/tty.usbmodem*`

Everything since power-on is kept until a terminal connects (up to 16 KB), so
it's fine to open it late. A normal run looks roughly like this:

```text
       0 INFO  WishmakerDongle firmware 1.0.0
       0 INFO  waiting for a GBA
    4993 DEBUG waiting for a GBA, last reply 0x00000000
    7199 INFO  GBA found, switch selects mb_1.gba
    7199 INFO  ROM is 8252 bytes (8256 with padding), waiting for GBA
    7200 INFO  GBA found
    7206 DEBUG header sent, client data 0x88
    7277 DEBUG sending 8064 bytes of program
    7533 INFO  upload done, CRC 0x0761
    7534 INFO  done, the GBA should be running mb_1.gba
    8035 INFO  waiting for a GBA
```

The first number is milliseconds since boot.

## Debugging

What the log usually means when something goes wrong:

- `waiting for a GBA, last reply 0x00000000`, forever: nothing is driving
  the GBA's SO line. Check the link cable wiring, and that the GBA is on with
  no cartridge in (or START + SELECT held while it boots).
- `upload failed (Protocol)` or `(CrcMismatch)` again and again: words are
  getting corrupted on the link. This may be due to a long or spliced cable
  Raising `INTER_TRANSFER_GAP_US` in `src/gba/pio.rs` gives the GBA more time 
  between words.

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
