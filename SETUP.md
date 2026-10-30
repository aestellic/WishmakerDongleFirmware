# Setup

How to get from a fresh clone to a Pico that sends ROMs to a GBA. If you
only want to install a finished `.uf2` on a Pico, skip to
[Installing a .uf2](#installing-a-uf2).

For how the code itself works, see [DOCUMENTATION.md](DOCUMENTATION.md).

## What you need

Hardware:

- a Raspberry Pi Pico (RP2040)
- a microSD card and an SPI breakout for it (we use the Adafruit 4682)
- a GBA link cable, cut or broken out so it can be wired to the Pico
- a 3-position switch for picking the ROM (optional, it defaults to `mb_3.gba`)
- a GBA to send things to

Software:

- Rust, through [rustup](https://rustup.rs/)
- [flip-link](https://github.com/knurling-rs/flip-link), the linker the build uses
- [picotool](https://github.com/raspberrypi/picotool), for `cargo run`
- optionally [elf2uf2-rs](https://github.com/JoNil/elf2uf2-rs), for making `.uf2` files

The firmware was built and tested with Rust 1.99. It uses a few fairly new
standard library functions, so if the build complains about a missing
method, run `rustup update` first.

## Installing the tools

```sh
rustup target add thumbv6m-none-eabi
cargo install flip-link
cargo install elf2uf2-rs   # only needed for .uf2 files
```

For picotool, either grab a prebuilt binary from Raspberry Pi's
[pico-sdk-tools releases](https://github.com/raspberrypi/pico-sdk-tools/releases)
or build it from the [picotool repo](https://github.com/raspberrypi/picotool).
Make sure `picotool` is on your `PATH`; `cargo run` calls it by name.

On Linux, picotool needs permission to talk to the Pico over USB without
`sudo`. The picotool README explains the udev rule for this.

## Building

```sh
git clone https://github.com/Faariq-Siddiqui/RPi_2040_GBA_R_FN.git
cd RPi_2040_GBA_R_FN
cargo build --release
```

The firmware ends up in `target/thumbv6m-none-eabi/release/mb-adv-firmware`.
That's an ELF file, which is what picotool and debug probes want. You don't
need to pass `--target`, it's set in `.cargo/config.toml`.

### Windows: "An Application Control policy has blocked this file"

If you get this during a build, it's Windows Smart App Control (or a similar
policy) refusing to run the small helper programs cargo compiles for some
dependencies. It isn't a problem with the code. Check
**Windows Security > App & browser control > Smart App Control**. Be aware
that once Smart App Control is turned off, Windows won't let you turn it back
on without reinstalling. Building inside WSL avoids it too.

## Flashing

1. Hold the Pico's BOOTSEL button while plugging it into your computer. It
   shows up as a USB drive called `RPI-RP2`.
2. Run:

   ```sh
   cargo run --release
   ```

   This builds the firmware and loads it with
   `picotool load --update --verify --execute`. The Pico restarts into the new
   firmware when it's done.

If you have a debug probe on the SWD pins, `Embed.toml` and
`.vscode/launch.json` are set up for probe-rs as well, but you don't need one.

## Making a .uf2

A `.uf2` is the file people drag onto the Pico, so it's the easiest way to
give the firmware to someone who doesn't have Rust installed.

```sh
cargo build --release
elf2uf2-rs target/thumbv6m-none-eabi/release/mb-adv-firmware mb-adv-firmware.uf2
```

picotool can do the same conversion:

```sh
picotool uf2 convert target/thumbv6m-none-eabi/release/mb-adv-firmware -t elf mb-adv-firmware.uf2
```

If your picotool version asks for a family, add `--family rp2040`.

The error screens are built into the firmware, so the `.uf2` is the only file
anyone needs, apart from their own SD card.

## Installing a .uf2

1. Hold BOOTSEL while plugging the Pico in.
2. Drag the `.uf2` onto the `RPI-RP2` drive.
3. The Pico reboots by itself once the copy finishes.

## Preparing the SD card

- Format it as **FAT32** (FAT12 and FAT16 work too). exFAT does **not** work,
  and cards bigger than 32 GB usually come formatted as exFAT, so reformat
  those.
- Put the ROMs in the top folder of the card, named exactly `mb_1.gba`,
  `mb_2.gba` and `mb_3.gba`.
- They have to be multiboot ROMs (built to run from RAM, often named
  `*_mb.gba`), up to 256 KB each. Normal cartridge ROMs won't work, and the
  firmware rejects files with a broken header.

## Wiring

| Pico pin   | Goes to                                   |
|------------|-------------------------------------------|
| GP0        | link cable SC                             |
| GP1        | link cable SO (data from the GBA)         |
| GP2        | link cable SI (data to the GBA)           |
| GP5        | SD card CS                                |
| GP6        | SD card SCK (CLK)                         |
| GP20       | SD card DI (data into the card)           |
| GP7        | SD card DO (data out of the card)         |
| GP17, GP21 | ROM switch, with the switch's common to GND |
| 3V3, GND   | SD card power                             |

The SD card pins look odd because they match our PCB, which has DI and DO on
pins the RP2040's hardware SPI can't use that way round. The firmware drives
the card with PIO instead, so any pins would work; change them in
`init_sd_card!` (`src/storage/mod.rs`) if your board differs.

The firmware turns on the Pico's internal pull-ups for the SD pins, so you
don't need external ones.

### Powering it from the GBA

The GBA's power from the link port goes to the Pico's **VSYS** pin (pin 39),
not 3V3. Two things worth knowing:

- Put a Schottky diode in series between the GBA's supply and VSYS. The Pico
  stops VSYS from feeding back into USB, but not the other way round, so
  without the diode, plugging the Pico into a PC while a GBA is connected
  pushes the USB's ~5 V back into the GBA.
- SD cards draw a burst of current while they start up. If the card works on
  USB power but not on GBA power (the log shows `TimeoutCommand(41)`), the
  supply is sagging. A capacitor across VCC and GND right at the SD breakout
  is the usual fix. Check the voltage at the breakout while it starts, with a
  scope or a meter that has min-hold, to see how bad the dip is.

## First run

1. Put the SD card in and plug the Pico into your computer (no BOOTSEL).
2. Open its serial port to watch the log (see below).
3. Switch the GBA on with **no cartridge** in. With a cartridge in, hold
   START + SELECT while it boots.

The GBA should show its boot logo, then run the ROM. After that the Pico
waits for the next GBA; nothing needs resetting.

## Watching the log

The firmware shows up as a USB serial port, so you can see what it's doing
without a debug probe. The baud rate doesn't matter.

- **Windows:** it appears as a COM port in Device Manager. Open it with PuTTY
  or the Arduino serial monitor.
- **Linux:** `tio /dev/serial/by-id/usb-mb_adv_RPi_Pico_USB_0001-if00`
  (or `screen` with the same path). If you get permission errors, add yourself
  to the `dialout` group (`uucp` on Arch) and log in again.
- **macOS:** `screen /dev/tty.usbmodem*`

Everything logged since power-on is kept until a terminal connects, so it's
fine to open it late. A normal run looks something like this (your numbers
will differ):

```text
      12 INFO  mb_adv firmware 0.1.0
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

## Troubleshooting

### LED blink codes

After a failed attempt the LED blinks a code, then the firmware goes back to
waiting. For the first two, the GBA also gets an error screen.

| Blinks | Problem |
|--------|---------|
| 2 | SD card not answering, or no FAT filesystem on it |
| 3 | The selected `mb_N.gba` isn't on the card |
| 4 | The file isn't a usable multiboot ROM (bad header, too small, or over 256 KB). There's no screen for this, so the code repeats for as long as the GBA is waiting. |

A steady light means the last upload worked. No light means it's waiting for
a GBA.

### Things the log can tell you

- `waiting for a GBA, last reply 0x00000000` forever: nothing is driving the
  SO line. Check the link cable wiring and that the GBA is on, with no
  cartridge.
- `SD card not responding: CardNotFound` with a card in: the card isn't
  answering at all. Check the SD wiring and that DI and DO aren't swapped.
- `SD card not responding: TimeoutCommand(41)`: the card started up and then
  went quiet. That's almost always power, see
  [Powering it from the GBA](#powering-it-from-the-gba).
- `can't open mb_N.gba`: the card is fine but the file is missing or named
  differently.
- `upload failed (Protocol)` or `(CrcMismatch)`, over and over: the transfer
  is getting corrupted on the way. A long or spliced link cable can do that.
  Try a shorter cable first; if that's not possible, raising
  `INTER_TRANSFER_GAP_US` in `src/gba/pio.rs` gives the GBA more time between
  words.

### VS Code shows "proc macro server error"

That's rust-analyzer, not the compiler. Run **rust-analyzer: Restart server**
from the command palette. If it keeps coming back, `cargo clean` and reopen
the folder.

## Running the tests

The protocol and SD card code have unit tests that run on your computer, no
Pico needed:

```sh
cargo test-host
```

That's an alias for `cargo test --target host-tuple`, set in
`.cargo/config.toml`. A plain `cargo test` won't work, because the default
target is the Pico. [DOCUMENTATION.md](DOCUMENTATION.md#tests) explains what
the tests cover.

## Rebuilding the error screens

The screens the GBA shows when something is wrong live in `default_mb/`, one
folder each. They're small GBA programs written in C with
[libtonc](https://github.com/devkitPro/libtonc), built with
[devkitPro](https://devkitpro.org/wiki/Getting_Started)'s devkitARM.

To change one, edit its `graphics/error.png` (or the C source) and run `make`
in that folder. It writes `<folder>_mb.gba`, for example
`error_mb_1/error_mb_1_mb.gba`. The firmware includes those files when it's
built, so rebuild the firmware afterwards to pick up the change.
