# Code documentation

How the firmware is structured and what each part does. Build and test
instructions are in [DEVELOPERS.md](DEVELOPERS.md). Every module and public
item also has rustdoc comments, so `cargo doc --open` gives the same
information with links between types.

## Overview

A GBA that's switched on without a cartridge waits for a program to be sent
over the link cable (multiboot). The firmware reads a ROM from a flash
and sends it, acting as the server that would normally be a second GBA.

The link port is driven by a PIO state machine over PIO0. The Pico's USB port 
is a serial port for the log.

## Source layout

The code is split into a library and the firmware binary. The library is
everything that doesn't depend on the board, so it can be compiled and unit
tested on a PC:

- `src/lib.rs`: library root, module list and pin map
- `src/gba/multiboot.rs`: the multiboot protocol and the `Link` trait
- `src/gba/pio.rs`: `Link` for the RP2040, on PIO0
- `src/switch.rs`: which ROM each switch position selects

The firmware binary connects the library to the Pico's hardware:

- `src/main.rs`: startup and the main loop
- `src/usb.rs`: the USB device, with the log port and the drive
- `src/utils.rs`: LED blink codes and the switch setup macro

`gba/pio.rs` is behind `#[cfg(target_os = "none")]`.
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

## Main loop

Each pass of the loop handles one GBA:

1. `gba::wait_for_gba` polls the link port every 20 ms until a GBA in
   multiboot mode answers. Nothing is sent apart from the poll.
2. The switch is read, so it can be changed between GBAs.
3. `send_rom` opens the selected `mb_N.gba` and sends it with `gba::upload`.
4. `gba::wait_for_gba_to_leave` waits for half a second without an answer 
   from the GBA, so the next pass doesn't pick up the same one again.

`send_rom` returns an `Outcome`, which says whether to turn the LED on or 
blink a code. Upload errors are handled like this:

- `NoGba` (the GBA went away): start over.
- `Protocol` and `CrcMismatch` (corrupted transfer, or the GBA stopped
  answering): start over. After 3 of these in a row the LED blinks 3 times
  (`UPLOAD_FAILED`), then it keeps trying.
- `TooSmall`, `TooBig`, `BadHeader`: blink 4, start over. There's no error
  screen for these, so while the GBA is still waiting it ends up here every
  pass and the code keeps blinking.

The loop never halts, so the Pico never needs resetting.

## Multiboot protocol

`src/gba/multiboot.rs` implements the server side of the BIOS multiboot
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
over the code. On the Pico the `Link` is `GbaLink`.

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
   the two missing clients).
5. The length is sent as `(bytes after the header) / 4 - 0x34`. The GBA
   answers `0x73rr` with another random byte.
6. The key starts at `0xFFFF0000 | cc << 8 | pp`, and the CRC finaliser is
   `0xFFFF0000 | rr << 8 | hh`.
7. The program is read in 512-byte chunks, so it never has to fit in RAM.
   Each 32-bit word is added to the CRC (`crc_step`, polynomial 0xC37B), the
   key advances (`key * 0x6F646573 + 1`), and the word is sent as
   `data ^ (-0x2000000 - offset) ^ key ^ 0x43202F2F`.
8. `0x0065` is sent until the GBA answers `0x0075` (`0x0074` means busy). The
   BIOS stays busy for a time that grows with the size of the ROM, so this
   polls once a millisecond and waits up to `CRC_READY_TIMEOUT_MS` (10 s); the
   log says how long it actually took ("GBA ready for the CRC after about N
   ms"). Then `0x0066` and our CRC. The GBA answers with its own CRC; if they match,
   it starts the program.

Every place that waits for a particular answer logs the answer it actually
got when it gives up, so a failed upload says in the log which step it was.

`wait_for_gba` and `wait_for_gba_to_leave` use the same `0x6202` poll every
20 ms (`IDLE_POLL_MS`). `wait_for_gba_to_leave` wants 500 ms of no answer in
a row and starts counting again if the GBA answers in between.

## Link port (PIO0)

`src/gba/pio.rs`. In normal mode the link port works like SPI with the GBA as
the client: the Pico drives SC, sends on the GBA's SI and reads its SO. SC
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

## ROM switch

`src/switch.rs`. The switch connects GP21 or GP22 to ground, so the pin it's
set to reads low. GP21 low selects `mb_2.gba`, otherwise GP22 low selects 
`mb_3.gba`, otherwise it's `mb_1.gba`.
The macro in `src/utils.rs` returns a `read_switch` closure for the main loop
to call.

## USB log

`src/usb.rs` sets the Pico up as a composite USB device with a serial port
(CDC-ACM) for the log. This runs in the USB interrupt. The serial
port is installed as the backend for the [`log`](https://docs.rs/log) crate,
so the `info!`, `warn!` etc. in the library all end up there.

Log lines go into a 16 KB buffer and the USB interrupt sends them, so logging
never waits on USB and can't upset the link timing. Nothing is sent until a
terminal opens the port (DTR), which keeps everything since power-on. If the
buffer fills up, new lines are dropped and a `[N bytes of log lost]` line is
added. Each line starts with the milliseconds since boot.

The device uses Raspberry Pi's USB ID for the Pico SDK serial port
(`2e8a:0009`) and the product name `RPi_Pico_USB`. The serial port is
interface 0, as it was before the drive was added, so its Linux
`/dev/serial/by-id/` name didn't change. The device release number went from
0.10 to 2.00 with the drive, so Windows sets the device up again instead of
reusing what it remembered for the serial-only version.

The panic handler in `main.rs` logs the panic message. The USB interrupt
keeps running after a panic, so the message still makes it out.

## Status LED

`src/utils.rs`. The LED turns on after a successful upload and off when the
next GBA shows up. After a failure `blink_code` blinks it 2 times
(`blink::BAD_ROM`) and pauses. See
[SETUP.md](SETUP.md#troubleshooting).

## References

- GBATEK, multiboot: <https://problemkaputt.de/gbatek.htm#biosmultibootsinglegamepak>
- GBATEK, cartridge header: <https://problemkaputt.de/gbatek.htm#gbacartridgeheader>
- GBATEK, link port normal mode: <https://problemkaputt.de/gbatek.htm#sionormalmode>
- RP2040 datasheet: <https://datasheets.raspberrypi.com/rp2040/rp2040-datasheet.pdf>
- tangrs/usb-gba-multiboot: <https://github.com/tangrs/usb-gba-multiboot>
- zaksabeast/Portable-Pico-Multibooter: <https://github.com/zaksabeast/Portable-Pico-Multibooter>
