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
the link port, PIO1 for the SD card's SPI. The Pico's USB port is a serial
port for the log and a USB drive for the SD card at the same time.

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
- `src/storage/speed.rs`: SD clock, slow for waking the card up, fast after
- `src/storage/usb_drive.rs`: the USB drive's Bulk-Only Transport
- `src/storage/scsi.rs`: the drive's SCSI commands, and who has the card
- `src/storage/ram_disk.rs`: SD card in RAM, tests only
- `src/switch.rs`: which ROM each switch position selects

The firmware binary connects the library to the Pico's hardware:

- `src/main.rs`: startup and the main loop
- `src/usb.rs`: the USB device, with the log port and the drive
- `src/utils.rs`: LED blink codes and the switch setup macro

`gba/pio.rs` and `storage/pio_spi.rs` are behind `#[cfg(target_os = "none")]`.
The RP2040 HAL pulls in the chip's interrupt table, which can't link into a
PC test binary.

## Startup

`main()` sets up, in order:

1. the clocks, from the 12 MHz crystal to a 125 MHz system clock
2. USB, first so that everything after it shows up in the log
3. the LED and the switch pins (`init_diagnostics_and_switches!`), without
   reading the switch yet
4. the link port on PIO0 (`GbaLink::new`), with SC on GP0, SI on GP2 and SO
   on GP1
5. the SD card's SPI and card driver (`init_sd_card!`), without talking to
   the card yet. The card goes straight to the USB side with
   `usb::give_sd_card`, see [USB drive](#usb-drive).

## Main loop

Each pass of the loop handles one GBA:

1. `gba::wait_for_gba` polls the link port every 20 ms until a GBA in
   multiboot mode answers. Nothing is sent apart from the poll.
2. The switch is read, so it can be changed between GBAs.
3. `take_sd_card` takes the card from the USB side. If a PC has it as a
   drive, this waits, blinking 2, until the PC ejects it.
4. The SD card is reset with `mark_card_uninit()` and mounted again with
   `storage::mount`. This is what lets a card be swapped or inserted while
   the Pico stays on.
5. `send_rom` opens the selected `mb_N.gba` and sends it with `gba::upload`.
6. The card goes back to the USB side, and `gba::wait_for_gba_to_leave`
   waits for half a second without an answer from the GBA, so the next pass
   doesn't pick up the same one again.

`send_rom` returns an `Outcome`, which says whether to turn the LED on, wait
for an error screen to be picked up, or blink a code. When the card can't be
mounted or the file isn't there, the matching error screen is sent instead
and the LED blinks a code. Upload errors are handled like this:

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
`embedded_sdmmc::SdCard` speaks the SD protocol on top of it, `SpeedSwitch`
sets the SPI clock around it, `SdCardFatfsBridge` turns the card's 512-byte
blocks into the byte stream
fatfs expects, and [rust-fatfs](https://github.com/rafalh/rust-fatfs)
handles the filesystem. Only the card driver of `embedded-sdmmc` is used, not
its FAT code.

### PioSpi

`src/storage/pio_spi.rs`. On the PCB the card's DI is on GP20 and DO on GP7.
The RP2040's hardware SPI0 can only send on GP7 and receive on GP20, so the
card has its own SPI on PIO1 instead. It's SPI mode 0, MSB first, one byte at
a time. Each bit takes 5 state machine cycles, so the clock divider sets the
speed: 62.5 gives 400 kHz, 2 gives 12.5 MHz. `set_full_speed` switches
between the two.

Cards take up to 25 MHz in SPI mode, but 12.5 MHz leaves timing margin. MISO
is sampled at the rising edge of SCK, 48 ns after the falling edge where the
card changes it. The GPIO input synchronisers take 16 ns of that, and the
card's output delay can be up to 14 ns. The rest is left for the wiring.

### SpeedSwitch

`src/storage/speed.rs`. Cards must be initialised at 400 kHz or less.
`SpeedSwitch` wraps the card driver and drops to 400 kHz whenever the card is
woken up again (`mark_card_uninit`, once per GBA and whenever the USB side
gets the card back). It wakes the card at that speed, then switches to
12.5 MHz for everything after.

If an access fails at full speed, it starts over: it wakes the card at
400 kHz and tries the access once more. If that works, the wiring probably
can't take the faster clock. The card then stays at 400 kHz until the Pico
is reset, and the log says so. If the access fails at both speeds (the card
was pulled out, say), that doesn't count against full speed.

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
`init_sd_card!` is a macro because it takes single pins and peripherals out
of `pins` and `pac`. The type it builds is `storage::SdCard`.

## Error screens

`src/gba/fallback.rs` includes four GBA programs from `default_mb/` with
`include_bytes!`. `NO_SD` is sent when the card can't be mounted, and
`missing_rom("mb_N.gba")` returns the screen for a missing file. They're sent
with the normal `upload()`; `RomSlice` lets it read them from flash the same
way it reads a file from the card.

## ROM switch

`src/switch.rs`. The switch connects GP17 or GP21 to ground, so the pin it's
set to reads low. GP17 low selects
`mb_3.gba`, otherwise GP21 low selects `mb_2.gba`, otherwise it's `mb_1.gba`.
That's a plain function so it can be tested. The macro in `src/utils.rs`
returns a `read_switch` closure for the main loop to call.

## USB log

`src/usb.rs` sets the Pico up as a composite USB device: a serial port
(CDC-ACM) for the log and a Mass Storage interface for the
[USB drive](#usb-drive). Everything USB runs in the USB interrupt. The serial
port is installed as the backend for the [`log`](https://docs.rs/log) crate,
so the `info!`, `warn!` etc. in the library, and fatfs's own warnings, all
end up there.

Log lines go into a 16 KB buffer and the USB interrupt sends them, so logging
never waits on USB and can't upset the link timing. Nothing is sent until a
terminal opens the port (DTR), which keeps everything since power-on. If the
buffer fills up, new lines are dropped and a `[N bytes of log lost]` line is
added. Each line starts with the milliseconds since boot. The SD driver logs
every retry at debug level, so its debug lines are filtered out, but its
warnings and errors still come through.

The device uses Raspberry Pi's USB ID for the Pico SDK serial port
(`2e8a:0009`) and the product name `RPi_Pico_USB`. The serial port is
interface 0, as it was before the drive was added, so its Linux
`/dev/serial/by-id/` name didn't change. The device release number went from
0.10 to 2.00 with the drive, so Windows sets the device up again instead of
reusing what it remembered for the serial-only version.

The panic handler in `main.rs` logs the panic message. The USB interrupt
keeps running after a panic, so the message still makes it out.

## USB drive

With the Pico plugged into a PC, the SD card shows up as a removable drive.
The PC sees raw blocks and does the FAT itself.

### Who has the card

The PC and the firmware must never use the card at the same time. The PC
keeps parts of the FAT cached and would overwrite changes it doesn't know
about, and the firmware could read a ROM the PC is halfway through writing.
So the card belongs to one side at a time:

- The `SdCard` lives in a static in `src/usb.rs` while nobody is using it.
  The main loop takes it out for each GBA (`usb::take_sd_card`) and puts it
  back after the upload (`usb::give_sd_card`). While it's out, the USB side
  can't touch it.
- A PC that has set the device up (`SET_CONFIGURATION`) asks for the card,
  and gets it on its next command if the card is in the static. From then on
  `take_sd_card` returns `None` and the main loop waits.
- The PC gives the card back when the drive is ejected (START STOP UNIT with
  LoEj set), when the bus is suspended (cable pulled, PC asleep) or when the
  bus is reset. After a suspend it gets the card again when it wakes up;
  after an eject or a reset it doesn't until it's plugged in again.
- While the PC doesn't have the card it's told there's no medium, like a
  card reader with nothing in it. When it gets the card, its next command
  fails with "medium may have changed", so it forgets its cache and reads the
  card again.

If the card doesn't answer when the PC asks for it, the PC is told there's no
medium and doesn't ask again until it's plugged in again. With no card, every
try holds up the USB interrupt for over a second.

### Transport

`src/storage/usb_drive.rs` is the Bulk-Only Transport. Each command is a
31-byte CBW from the PC, then the data in 64-byte packets, then a 13-byte CSW
back. Blocks are read from or written to the card one at a time while the
data moves, so only one block is in RAM. A reply shorter than what the PC
asked for is padded and the CSW gives the real length as the residue. If the
PC expects a different transfer from the one the command needs, it gets a
phase error. A bad CBW stalls both endpoints until the PC sends a Bulk-Only
Mass Storage Reset. The endpoints are behind the `BulkPipe` trait, so the
unit tests can play the PC.

`src/storage/scsi.rs` answers the SCSI commands: INQUIRY, REQUEST SENSE,
TEST UNIT READY, READ CAPACITY(10), READ FORMAT CAPACITIES, READ(10),
WRITE(10), MODE SENSE(6) and (10), START STOP UNIT, PREVENT ALLOW MEDIUM
REMOVAL, VERIFY(10) and SYNCHRONIZE CACHE(10). That's enough for Linux,
Windows and macOS. Anything else fails with "invalid command".

`MassStorage` in `src/usb.rs` is the `usb-device` class around it: the
interface and endpoint descriptors, GET MAX LUN (always 0), the Bulk-Only
reset request, and passing the card to `UsbDrive::poll`.

The USB interrupt holds up the main loop while it reads or writes a block,
which at 12.5 MHz is well under a millisecond plus whatever the card itself
takes. That doesn't matter for uploads, since the PC never has the card
while a GBA is being served.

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
- USB Mass Storage, Bulk-Only Transport: <https://www.usb.org/sites/default/files/usbmassbulk_10.pdf>
- SCSI command drafts (SPC-2, SBC-2), T10: <https://www.t10.org/drafts.htm>
- tangrs/usb-gba-multiboot: <https://github.com/tangrs/usb-gba-multiboot>
- zaksabeast/Portable-Pico-Multibooter: <https://github.com/zaksabeast/Portable-Pico-Multibooter>
