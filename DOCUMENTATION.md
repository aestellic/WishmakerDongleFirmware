# How the firmware works

This is a walk through the code: what each part does, why it's built the way
it is, and where to look when changing something. For building, flashing and
wiring, see [SETUP.md](SETUP.md).

The code also has rustdoc comments on every module and public item.
`cargo doc --open` shows the same information in a browsable form, with links
between the types.

## Contents

- [The big picture](#the-big-picture)
- [Project layout](#project-layout)
- [What happens at power-on](#what-happens-at-power-on)
- [The main loop](#the-main-loop)
- [The multiboot protocol](#the-multiboot-protocol)
- [The link port driver (PIO0)](#the-link-port-driver-pio0)
- [SD card and FAT](#sd-card-and-fat)
- [Error screens](#error-screens)
- [ROM select switch](#rom-select-switch)
- [USB log](#usb-log)
- [Status LED](#status-led)
- [Tests](#tests)
- [Things that are easy to get wrong](#things-that-are-easy-to-get-wrong)
- [References](#references)

## The big picture

A GBA switched on with no cartridge waits for another device to send it a
program over the link cable. That's called multiboot. The Pico plays the
other device: it reads a ROM from a microSD card and sends it, using the same
protocol a second GBA would.

Three blocks of hardware do the work:

```text
  microSD card  <--SPI on PIO1-->  RP2040  <--link port on PIO0-->  GBA
                                     |
                                    USB  -->  serial log on a PC
```

Both the SD card and the link cable are driven by PIO state machines, the
RP2040's small programmable I/O blocks. The link port needs a very specific
32-bit clocking pattern, and the SD card's pins on our PCB are on pins the
hardware SPI can't use the way they're wired, so PIO covers both.

## Project layout

The code is split into a **library** (`src/lib.rs` and below) and the
**firmware binary** (`src/main.rs`, `src/usb_log.rs`, `src/utils.rs`).

The library holds everything that doesn't care which board it runs on: the
multiboot protocol, the SD card to FAT adapter, the error screens and the
switch logic. Because of that split it can be compiled for a normal PC and
unit tested there. The firmware binary wires the library to the Pico's actual
pins and peripherals.

```text
src/
  lib.rs              library root: overview, pin map, module list
  main.rs             firmware entry point and main loop
  usb_log.rs          log output over the Pico's USB port
  utils.rs            status LED blink codes, switch setup macro
  switch.rs           which ROM the switch position picks
  gba/
    mod.rs            re-exports the protocol
    multiboot.rs      the multiboot protocol, the `Link` trait
    pio.rs            `Link` for the RP2040, on PIO0
    fallback.rs       built-in error screens
    mock.rs           a simulated GBA for the tests
  storage/
    mod.rs            mounting, `init_sd_card!`, retry count
    fatfs_disk.rs     512-byte blocks <-> byte stream for fatfs
    pio_spi.rs        SPI on PIO1 for the SD card
default_mb/           sources of the error screens (C, devkitPro)
memory.x              flash and RAM layout for the linker
.cargo/config.toml    default target, linker flags, `cargo test-host`
```

`gba/pio.rs` and `storage/pio_spi.rs` are only compiled for the Pico
(`#[cfg(target_os = "none")]`). The RP2040 HAL brings in the chip's interrupt
table, which won't link into a PC test binary, so those two files are left
out of PC builds.

## What happens at power-on

`main()` in `src/main.rs` sets things up in this order:

1. **Clocks.** The 12 MHz crystal is multiplied up to a 125 MHz system clock.
   The USB clock comes out of the same call.
2. **USB log.** Started first, so every later step can be seen in a serial
   terminal, including failures.
3. **LED and switch.** `init_diagnostics_and_switches!` turns the LED off and
   sets up the switch pins, but doesn't read the switch yet.
4. **Link port.** `GbaLink::new` loads the link program into PIO0. The pins
   are GP0 (SC), GP2 (SI) and GP1 (SO).
5. **SD card driver.** `init_sd_card!` sets up SPI on PIO1 and the card
   driver. Nothing is sent to the card yet.

Then it enters the main loop and stays there.

## The main loop

Every pass of the loop serves one GBA:

```text
wait_for_gba  ->  read switch  ->  mount SD  ->  open mb_N.gba  ->  upload
                                       |               |              |
                                 no card: send   missing: send    ok: LED on
                                 NO_SD screen    mb_N screen
                                       |               |              |
                                       +-------> wait_for_gba_to_leave
```

1. **`gba::wait_for_gba`** polls the link port every 20 ms until a GBA
   waiting for multiboot answers. It only listens; nothing is sent to the GBA
   yet.
2. **The switch is read now**, not at boot. The Pico can stay powered from a
   PC while GBAs come and go, and the switch can be moved in between.
3. **The SD card is woken up and mounted fresh** (`mark_card_uninit()` and
   then `storage::mount`). A card that was swapped or put in after power-on
   is found this way.
4. **The selected file is opened** and sent with `gba::upload`.
5. **`gba::wait_for_gba_to_leave`** waits until the GBA has stopped answering
   for half a second, meaning it's running what it got or has been switched
   off. Without this, the next pass could find the same GBA again.

If something fails, the GBA gets an error screen where there is one, the LED
blinks a code, and the loop starts over. Nothing in the loop halts the
firmware, so it never needs a reset.

How each `UploadError` is handled:

| Error | Meaning | What happens |
|---|---|---|
| `NoGba` | The GBA went away before the transfer started | Start over |
| `Protocol`, `CrcMismatch` | The transfer got corrupted | Start over |
| `Fs` | Reading the file from the card failed | Blink 2, start over |
| `TooSmall`, `TooBig`, `BadHeader` | The file isn't a usable multiboot ROM | Blink 4, start over |

## The multiboot protocol

`src/gba/multiboot.rs` implements the master side of the GBA BIOS multiboot
transfer in "normal mode": 32-bit transfers, one GBA. It follows the
"Multiboot Transfer Protocol" section of GBATEK step by step, and the step
numbers in `upload()` match the list below.

The protocol code never touches hardware directly. It talks to a `Link`:

```rust
pub trait Link {
    fn transfer(&mut self, tx: u32) -> u32; // one 32-bit full-duplex exchange
    fn delay_ms(&mut self, ms: u32);
}
```

On the Pico that's `GbaLink` (PIO0). In the tests it's `MockGba`. The GBA's
reply to the 16-bit steps sits in the upper half of the word, which is why
the code often does `>> 16`.

### `upload()`, step by step

1. **Check the file.** Its length is rounded up so the part after the 0xC0
   byte header is a multiple of 16 bytes, which the BIOS requires; the extra
   bytes are sent as zeros. The total must be at least 0x1C0 bytes and at
   most 256 KB (the GBA's EWRAM). The header checksum at 0xBD and the fixed
   byte 0x96 at 0xB2 are checked, because the BIOS rejects the ROM otherwise.
   All of this happens before anything goes out on the link, so a bad file
   never disturbs the GBA.
2. **Find the GBA** (`find_gba`). Send the poll `0x6202` until the GBA answers
   `0x7202` ("slave 1 here") 15 times in a row, then send `0x6102`
   ("recognition ok"). It tries 200 rounds with a short pause between them
   before giving up with `NoGba`.
3. **Send the header**, 16 bits at a time (even in 32-bit mode), then
   `0x6200` and another `0x6202`.
4. **Palette and handshake.** Send `0x63pp` with the boot logo palette
   (`PALETTE = 0xD1`) until the GBA answers `0x73cc`, where `cc` is a random
   "client data" byte. Then send `0x64hh` with the handshake byte
   `hh = 0x11 + cc + 0xFF + 0xFF` (the two `0xFF`s stand in for the missing
   slaves 2 and 3).
5. **Length.** Send `(length after header) / 4 - 0x34`. The GBA answers
   `0x73rr` with another random byte `rr`.
6. **Keys.** The encryption key starts as `0xFFFF_0000 | cc << 8 | pp` and
   the CRC finaliser is `0xFFFF_0000 | rr << 8 | hh`.
7. **Program.** The file is read in 512-byte chunks, so the ROM never has to
   fit in the Pico's RAM. For every 32-bit word:
   - the plain word goes into the CRC (`crc_step`, polynomial `0xC37B`),
   - the key moves on: `key = key * 0x6F646573 + 1`,
   - the word is sent as `data ^ (-0x2000000 - offset) ^ key ^ 0x43202F2F`.
8. **Finish.** Send `0x0065` until the GBA answers `0x0075` (it says `0x0074`
   while it's still busy), then `0x0066`, then our CRC. The GBA answers with
   its own CRC. If they match, the GBA starts the program and `upload`
   returns `Ok(())`.

Every step that waits for the GBA logs what it got if the answer is wrong,
so a failure in the USB log says which step it was.

### Waiting for a GBA to arrive and leave

`wait_for_gba` and `wait_for_gba_to_leave` use the same `0x6202` poll as
`find_gba`, but only every 20 ms (`IDLE_POLL_MS`). Between polls the link is
left alone, so a program running on the GBA isn't disturbed much.
`wait_for_gba_to_leave` needs 500 ms of silence in a row; if the GBA answers
again partway through, the count starts over.

## The link port driver (PIO0)

`src/gba/pio.rs`. In normal mode the GBA link port is basically SPI: the
master drives the clock (SC), sends on the GBA's SI and receives on its SO.
SC idles high, data changes on the falling edge and is sampled on the rising
edge, most significant bit first.

The PIO program shifts one 32-bit word each way:

```text
pull block      side 1     ; wait for a word, SC high
set x, 31       side 1
bitloop:
out pins, 1     side 0 [1] ; SC low: put our bit out
in pins, 1      side 1     ; SC high: GBA takes ours, we read theirs
jmp x-- bitloop side 1
push block      side 1     ; hand the GBA's word to the CPU
```

The state machine runs at 4 MHz (125 MHz / 31.25) and each bit takes 4
cycles, so SC is 1 MHz. The GBA accepts an external clock of up to 2 MHz.

After each word, `transfer` waits `INTER_TRANSFER_GAP_US` (20 µs). The GBA's
BIOS handles every word in software and needs that time before the next one.
If transfers get corrupted, for example with a long cable, this is the first
number to raise.

## SD card and FAT

The storage code is a stack of layers:

```text
fatfs::FileSystem          FAT12/16/32, files and folders
SdCardFatfsBridge          byte stream  <->  512-byte blocks
CardRef                    lets the bridge borrow the card
embedded_sdmmc::SdCard     the SD card protocol over SPI
PioSpi                     SPI on PIO1
```

`embedded-sdmmc` has its own FAT code, but we only use its card driver.
[rust-fatfs](https://github.com/rafalh/rust-fatfs) does the filesystem.

### `PioSpi` (`src/storage/pio_spi.rs`)

On our PCB the card's DI is on GP20 and DO on GP7. The RP2040's hardware
SPI0 can only send on GP7 and receive on GP20, the opposite way round, so the
card gets its own SPI on PIO1, which can use any pins.

It's SPI mode 0 (clock idles low, sample on the rising edge), 8 bits at a
time, MSB first, at 400 kHz. Cards have to be started at 400 kHz or less; the
firmware stays at that speed afterwards too. That's slow: a full 256 KB ROM
takes several seconds just to read. Raising the speed after start-up is on
the to-do list.

**The pins have pull-ups, and that matters.** Before the card starts driving
its DO line, the line has to read as `0xFF`. With a pull-down it reads
`0x00`, which the SD driver takes as a reply, and the card is never found.
That was the cause of an early "SD card not detected" bug.

### `SdCardFatfsBridge` (`src/storage/fatfs_disk.rs`)

fatfs wants a byte stream it can read, write and seek anywhere in. The card
only reads and writes whole 512-byte blocks. The bridge sits in between and
keeps one block cached in RAM:

- **Reads** load the block that holds the current position and copy out of
  it, moving to the next block as needed.
- **Writes** change the cached block and mark it dirty. It's written back
  when another block is loaded or on `flush()`, which fatfs calls when it
  unmounts.
- **Errors** from the card driver are logged with the block number and then
  reported to fatfs.

### Mounting (`src/storage/mod.rs`)

`fatfs::FileSystem` takes its storage by value. To mount the card again for
every GBA without rebuilding the driver, the bridge is given a `CardRef`, a
wrapper around a borrowed card that passes every call through.

`mount()`:

1. asks the card for its size. That's what wakes it up, and it's logged as
   `SD card found, N MB`.
2. mounts the FAT filesystem.

It returns `MountError::NoCard` if no card answers and
`MountError::NotFat` if one answers but has no FAT filesystem on it.

The card driver is created with `ACQUIRE_RETRIES = 5`. The library's default
of 50 tries, at about 0.3 s each when no card answers, made a missing card
take around 15 seconds to report. A card that's present practically always
answers on the first or second try.

`init_sd_card!` is a macro rather than a function only because the full type
of the SPI and card driver stack is very long, and a macro avoids writing it
out in `main.rs`.

## Error screens

`src/gba/fallback.rs` embeds four small GBA programs from `default_mb/` into
the firmware with `include_bytes!`:

| Screen | Sent when |
|---|---|
| `NO_SD` | the card can't be mounted |
| `missing_rom("mb_N.gba")` | that file isn't on the card |

They're sent with the same `upload()` as a normal ROM. `RomSlice` lets
`upload` read them straight from flash, the same way it reads a file from the
card. There's no screen for a broken ROM file; that case only blinks the LED.

The screens are rebuilt from C sources; see
[SETUP.md](SETUP.md#rebuilding-the-error-screens).

## ROM select switch

`src/switch.rs`. The switch's common pin goes to ground and GP17 and GP21
have pull-ups, so a pin reads low when the switch points at it:

| GP17 | GP21 | File |
|------|------|------|
| low  | -    | `mb_1.gba` |
| high | low  | `mb_2.gba` |
| high | high | `mb_3.gba` |

`selected_rom()` is a plain function so it can be tested. The macro in
`src/utils.rs` sets up the pins and hands back a `read_switch` closure, which
the main loop calls each time a GBA shows up.

## USB log

`src/usb_log.rs` makes the Pico show up as a USB serial port (CDC-ACM) and
plugs it into the [`log`](https://docs.rs/log) crate, so any `info!`,
`warn!` and so on anywhere in the code, including inside the library and
inside fatfs, ends up there.

- **Lines are queued, not sent directly.** They go into a 16 KB buffer, and
  the USB interrupt sends them as the PC reads. Logging never waits on USB,
  so it can't upset the link timing.
- **Nothing is sent until a terminal opens the port** (the port's DTR
  signal). Until then everything stays queued, which is why the log since
  power-on is still there when you connect late. If the buffer fills up, new
  lines are dropped and a `[N bytes of log lost]` note is added.
- **Each line starts with milliseconds since boot**, read from the RP2040's
  timer.
- **The SD driver's own debug output is filtered out.** It logs every retry,
  which buries everything else. Its warnings and errors still come through.
- **USB ID.** The device uses Raspberry Pi's USB ID for the Pico SDK serial
  port, `2e8a:0009`, and calls itself `RPi_Pico_USB`. On Linux that gives it
  the stable path `/dev/serial/by-id/usb-mb_adv_RPi_Pico_USB_0001-if00`.

The panic handler in `main.rs` logs the panic message before stopping. The
USB interrupt keeps running afterwards, so the message still reaches the
terminal.

## Status LED

`src/utils.rs`. The LED is on after a successful upload and goes off when
the next GBA shows up. After a failure, `blink_code` blinks a number of times
and pauses:

| Blinks | Constant | Meaning |
|---|---|---|
| 2 | `blink::SD_CARD` | card missing, unreadable, or no FAT filesystem |
| 3 | `blink::NO_ROM` | the selected `mb_N.gba` isn't on the card |
| 4 | `blink::BAD_ROM` | the file isn't a usable multiboot ROM |

## Tests

The tests cover the library, so they run on a PC:

```sh
cargo test-host
```

There are two pieces of test equipment:

- **`MockGba`** (`src/gba/mock.rs`) plays the GBA's side of the protocol. It
  decrypts what it receives and works out the CRC on its own, bit by bit, the
  way the original Portable-Pico-Multibooter did, so it doesn't just repeat
  `multiboot.rs`. It panics on anything sent out of order, so every test also
  checks that the steps come in the right order. Options make it show up
  late, stay busy, send a wrong CRC, or keep answering after the upload.
- **`RamDisk`** (in the tests of `src/storage/fatfs_disk.rs`) is an SD card
  in RAM. It can be "pulled out" and "put back", and `card_with()` formats it
  as FAT and writes files to it.

What's covered:

| Area | Tests |
|---|---|
| Upload | a full upload with padding; smallest and largest sizes; any client data and random byte; CRC mismatch; a busy GBA; a GBA that shows up late; no GBA at all; bad files rejected before anything is sent |
| Arriving and leaving | `wait_for_gba` returns when the GBA answers; `wait_for_gba_to_leave` needs 500 ms of quiet, waits while the BIOS still answers, and starts over if it answers again; two GBAs one after the other |
| SD card | reads and writes across block boundaries; caching and flushing; seeking; reading past the end of the card |
| Mounting | a ROM written to a FAT card and uploaded after a remount; mounting again for every GBA; a card put in after power-on; a blank card; a missing file |
| Error screens | all four upload to the simulated GBA |
| Switch | each position, and both pins low at once |

Not covered by tests: the two PIO drivers, the USB log and anything else that
needs the real chip. Those can only be checked on real hardware.

## Things that are easy to get wrong

- **`cargo test` on its own fails.** The default target is the Pico. Use
  `cargo test-host`.
- **The SD pins need pull-ups.** See [above](#piospi-srcstoragepio_spirs).
- **The link pin order.** `GbaLink::new` takes SC, SI, SO in that order, and
  on this board SI is GP2 and SO is GP1, not the other way round.
- **`USBCTRL_IRQ` has to be called exactly that.** The `#[interrupt]`
  attribute ties the function to the interrupt by its name. rust-analyzer
  sometimes flags the name as not being snake_case; the compiler doesn't.
- **`memory.x` needs the `.boot2` section.** Without it the Pico doesn't
  start at all.
- **Power.** If the card works on USB power but not on GBA power, it's the
  supply, not the code. See [SETUP.md](SETUP.md#powering-it-from-the-gba).

## References

- GBATEK, multiboot protocol:
  <https://problemkaputt.de/gbatek.htm#biosmultibootsinglegamepak>
- GBATEK, cartridge header: <https://problemkaputt.de/gbatek.htm#gbacartridgeheader>
- GBATEK, link port normal mode: <https://problemkaputt.de/gbatek.htm#sionormalmode>
- RP2040 datasheet (PIO is chapter 3):
  <https://datasheets.raspberrypi.com/rp2040/rp2040-datasheet.pdf>
- Raspberry Pi Pico pinout: <https://datasheets.raspberrypi.com/pico/Pico-R3-A4-Pinout.pdf>
- rust-fatfs: <https://github.com/rafalh/rust-fatfs>
- embedded-sdmmc 0.7: <https://docs.rs/embedded-sdmmc/0.7.0/embedded_sdmmc/>
- SD Physical Layer Simplified Specification: <https://www.sdcard.org/downloads/pls/>
- tangrs/usb-gba-multiboot, a C version of the protocol:
  <https://github.com/tangrs/usb-gba-multiboot>
- zaksabeast/Portable-Pico-Multibooter, the original project:
  <https://github.com/zaksabeast/Portable-Pico-Multibooter>
