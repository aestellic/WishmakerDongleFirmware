# Code documentation

How the firmware is structured and what each part does. Build and test
instructions are in [DEVELOPERS.md](DEVELOPERS.md). Every module and public
item also has rustdoc comments, so `cargo doc --open` gives the same
information with links between types.

## Overview

A GBA that's switched on without a cartridge waits for a program to be sent
over the link cable (multiboot). The firmware reads a ROM from a microSD card
and sends it, acting as the master that would normally be a second GBA.

The link port and the SD card are both driven by PIO state machines: PIO0 for
the link port, PIO1 for the SD card's SPI. Logs go out over the Pico's USB
port as a serial device.

## Source layout

The code is split into a library and the firmware binary. The library is
everything that doesn't depend on the board, so it can be compiled and unit
tested on a PC:

- `src/lib.rs`: library root, module list and pin map
- `src/gba/multiboot.rs`: the multiboot protocol and the `Link` trait
- `src/gba/pio.rs`: `Link` for the RP2040, on PIO0
- `src/gba/fallback.rs`: the built-in error screens
- `src/gba/mock.rs`: simulated GBA, tests only
- `src/storage/mod.rs`: mounting the card, `init_sd_card!`
- `src/storage/fatfs_disk.rs`: adapter between the SD card and fatfs
- `src/storage/pio_spi.rs`: SPI on PIO1 for the SD card
- `src/switch.rs`: which ROM each switch position selects

The firmware binary connects the library to the Pico's hardware:

- `src/main.rs`: startup and the main loop
- `src/usb_log.rs`: log output over USB
- `src/utils.rs`: LED blink codes and the switch setup macro

`gba/pio.rs` and `storage/pio_spi.rs` are behind `#[cfg(target_os = "none")]`.
The RP2040 HAL pulls in the chip's interrupt table, which can't link into a
PC test binary.

## Startup

`main()` sets up, in order:

1. the clocks, from the 12 MHz crystal to a 125 MHz system clock
2. the USB log, first so that everything after it shows up in the log
3. the LED and the switch pins (`init_diagnostics_and_switches!`), without
   reading the switch yet
4. the link port on PIO0 (`GbaLink::new`), with SC on GP0, SI on GP2 and SO
   on GP1
5. the SD card's SPI and card driver (`init_sd_card!`), without talking to
   the card yet

## Main loop

Each pass of the loop handles one GBA:

1. `gba::wait_for_gba` polls the link port every 20 ms until a GBA in
   multiboot mode answers. Nothing is sent apart from the poll.
2. The switch is read, so it can be changed between GBAs.
3. The SD card is reset with `mark_card_uninit()` and mounted again with
   `storage::mount`. This is what lets a card be swapped or inserted while
   the Pico stays on.
4. The selected `mb_N.gba` is opened and sent with `gba::upload`.
5. `gba::wait_for_gba_to_leave` waits for half a second without an answer
   from the GBA, so the next pass doesn't pick up the same one again.

When the card can't be mounted or the file isn't there, the matching error
screen is sent instead and the LED blinks a code. Upload errors are handled
like this:

- `NoGba` (the GBA went away), `Protocol` and `CrcMismatch` (corrupted
  transfer): start over.
- `Fs` (the card failed mid-read): blink 2, start over.
- `TooSmall`, `TooBig`, `BadHeader`: blink 4, start over. There's no error
  screen for these, so while the GBA is still waiting it ends up here every
  pass and the code keeps blinking.

The loop never halts, so the Pico never needs resetting.

## Multiboot protocol

`src/gba/multiboot.rs` implements the master side of the BIOS multiboot
transfer in normal mode (32-bit, single GBA), following the "Multiboot
Transfer Protocol" section of GBATEK. It doesn't touch hardware directly but
goes through this trait:

```rust
pub trait Link {
    fn transfer(&mut self, tx: u32) -> u32;
    fn delay_ms(&mut self, ms: u32);
}
```

`transfer` exchanges one 32-bit word in each direction. For the 16-bit steps
of the protocol the GBA's answer is in the upper half, hence the `>> 16` all
over the code. On the Pico the `Link` is `GbaLink`; in the tests it's
`MockGba`.

`upload()` goes through these steps, numbered the same way in the code:

1. The file size is rounded up so the part after the 0xC0-byte header is a
   multiple of 16 bytes, padded with zeros when sending. It has to be between
   0x1C0 bytes and 256 KB. The header checksum (0xBD) and the fixed 0x96 at
   0xB2 are checked too, since the BIOS refuses the ROM otherwise. All this
   happens before anything is sent, so a bad file never reaches the GBA.
2. `find_gba` sends `0x6202` until the GBA answers `0x7202` fifteen times in a
   row, then sends `0x6102`. After 200 rounds without that it returns `NoGba`.
3. The header goes out 16 bits at a time, followed by `0x6200` and `0x6202`.
4. `0x63pp` is sent with the logo palette (`PALETTE`, 0xD1) until the GBA
   answers `0x73cc`, where `cc` is a random byte from the GBA. Then the
   handshake `0x64hh`, with `hh = 0x11 + cc + 0xFF + 0xFF` (0xFF for each of
   the two missing slaves).
5. The length is sent as `(bytes after the header) / 4 - 0x34`. The GBA
   answers `0x73rr` with another random byte.
6. The key starts at `0xFFFF0000 | cc << 8 | pp`, and the CRC finaliser is
   `0xFFFF0000 | rr << 8 | hh`.
7. The program is read in 512-byte chunks, so it never has to fit in RAM.
   Each 32-bit word is added to the CRC (`crc_step`, polynomial 0xC37B), the
   key advances (`key * 0x6F646573 + 1`), and the word is sent as
   `data ^ (-0x2000000 - offset) ^ key ^ 0x43202F2F`.
8. `0x0065` is sent until the GBA answers `0x0075` (`0x0074` means busy),
   then `0x0066` and our CRC. The GBA answers with its own CRC; if they match,
   it starts the program.

Every place that waits for a particular answer logs the answer it actually
got when it gives up, so a failed upload says in the log which step it was.

`wait_for_gba` and `wait_for_gba_to_leave` use the same `0x6202` poll every
20 ms (`IDLE_POLL_MS`). `wait_for_gba_to_leave` wants 500 ms of no answer in
a row and starts counting again if the GBA answers in between.

## Link port (PIO0)

`src/gba/pio.rs`. In normal mode the link port works like SPI with the GBA as
the slave: the Pico drives SC, sends on the GBA's SI and reads its SO. SC
idles high, data changes on the falling edge and is read on the rising edge,
MSB first.

```text
pull block      side 1
set x, 31       side 1
bitloop:
out pins, 1     side 0 [1]
in pins, 1      side 1
jmp x-- bitloop side 1
push block      side 1
```

The state machine runs at 4 MHz (125 MHz / 31.25) and a bit takes 4 cycles,
so SC is 1 MHz. The GBA accepts up to 2 MHz on an external clock.

After every word `transfer` waits `INTER_TRANSFER_GAP_US` (20 µs) because the
BIOS handles each word in software. If transfers get corrupted, that's the
value to raise.

## SD card

The card is read through several layers. `PioSpi` provides SPI,
`embedded_sdmmc::SdCard` speaks the SD protocol on top of it,
`SdCardFatfsBridge` turns the card's 512-byte blocks into the byte stream
fatfs expects, and [rust-fatfs](https://github.com/rafalh/rust-fatfs)
handles the filesystem. Only the card driver of `embedded-sdmmc` is used, not
its FAT code.

### PioSpi

`src/storage/pio_spi.rs`. On the PCB the card's DI is on GP20 and DO on GP7.
The RP2040's hardware SPI0 can only send on GP7 and receive on GP20, so the
card has its own SPI on PIO1 instead. It's SPI mode 0, MSB first, one byte at
a time, at 400 kHz. Cards have to be initialised at 400 kHz or less, and the
firmware stays at that speed afterwards, which means a full 256 KB ROM takes
several seconds to read. Speeding it up after initialisation is on the to-do
list.

### SdCardFatfsBridge

`src/storage/fatfs_disk.rs`. fatfs wants to read, write and seek anywhere,
byte by byte; the card only does whole 512-byte blocks. The bridge keeps one
block in RAM. Reads copy out of it and load the next block when needed.
Writes change the cached block and mark it dirty, and it's written back when
another block gets loaded or on `flush()`, which fatfs calls when it
unmounts. Card driver errors are logged with the block number.

`CardRef` wraps a borrowed card and passes every call through. fatfs takes
its storage by value, so this is what allows mounting the same card again for
every GBA.

### Mounting

`storage::mount()` first asks the card for its size, which is what makes the
card driver initialise it, and logs `SD card found, N MB`. Then it mounts the
FAT filesystem. It returns `MountError::NoCard` when nothing answers and
`MountError::NotFat` when a card answers but has no FAT filesystem.

`init_sd_card!` creates the card driver with `ACQUIRE_RETRIES` (5) tries to
initialise the card. Each try takes about 0.3 s when there's no card, and the
library's default of 50 meant a missing card took around 15 s to report.
`init_sd_card!` is a macro only because the full type of the SPI and driver
stack is very long.

## Error screens

`src/gba/fallback.rs` includes four GBA programs from `default_mb/` with
`include_bytes!`. `NO_SD` is sent when the card can't be mounted, and
`missing_rom("mb_N.gba")` returns the screen for a missing file. They're sent
with the normal `upload()`; `RomSlice` lets it read them from flash the same
way it reads a file from the card.

## ROM switch

`src/switch.rs`. The switch connects GP17 or GP21 to ground, so the pin it's
set to reads low. GP17 low selects
`mb_1.gba`, otherwise GP21 low selects `mb_2.gba`, otherwise it's `mb_3.gba`.
That's a plain function so it can be tested. The macro in `src/utils.rs`
returns a `read_switch` closure for the main loop to call.

## USB log

`src/usb_log.rs` makes the Pico a USB serial device (CDC-ACM) and installs it
as the backend for the [`log`](https://docs.rs/log) crate. That way the
`info!`, `warn!` etc. in the library, and fatfs's own warnings, all end up
there.

Log lines go into a 16 KB buffer and the USB interrupt sends them, so logging
never waits on USB and can't upset the link timing. Nothing is sent until a
terminal opens the port (DTR), which keeps everything since power-on. If the
buffer fills up, new lines are dropped and a `[N bytes of log lost]` line is
added. Each line starts with the milliseconds since boot. The SD driver logs
every retry at debug level, so its debug lines are filtered out, but its
warnings and errors still come through.

The device uses Raspberry Pi's USB ID for the Pico SDK serial port
(`2e8a:0009`) and the product name `RPi_Pico_USB`.

The panic handler in `main.rs` logs the panic message. The USB interrupt
keeps running after a panic, so the message still makes it out.

## Status LED

`src/utils.rs`. The LED turns on after a successful upload and off when the
next GBA shows up. After a failure `blink_code` blinks it 2, 3 or 4 times
(`blink::SD_CARD`, `blink::NO_ROM`, `blink::BAD_ROM`) and pauses. What the
codes mean is in [SETUP.md](SETUP.md#led-blink-codes).

## References

- GBATEK, multiboot: <https://problemkaputt.de/gbatek.htm#biosmultibootsinglegamepak>
- GBATEK, cartridge header: <https://problemkaputt.de/gbatek.htm#gbacartridgeheader>
- GBATEK, link port normal mode: <https://problemkaputt.de/gbatek.htm#sionormalmode>
- RP2040 datasheet: <https://datasheets.raspberrypi.com/rp2040/rp2040-datasheet.pdf>
- rust-fatfs: <https://github.com/rafalh/rust-fatfs>
- embedded-sdmmc 0.7: <https://docs.rs/embedded-sdmmc/0.7.0/embedded_sdmmc/>
- SD Physical Layer Simplified Specification: <https://www.sdcard.org/downloads/pls/>
- tangrs/usb-gba-multiboot: <https://github.com/tangrs/usb-gba-multiboot>
- zaksabeast/Portable-Pico-Multibooter: <https://github.com/zaksabeast/Portable-Pico-Multibooter>
