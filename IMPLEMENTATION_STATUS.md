# Implementation status

## Done

- `rp-pico` updated from 0.6 to 0.9. `embedded-hal` 0.2 is still used for GPIO; the 1.0 crates are used by the SD driver and the timer.
- ROMs are read from a microSD card (GP5 CS, GP6 SCK, GP20 DI, GP7 DO) instead of being embedded with `include_bytes!`.
  - The card's SPI runs on PIO1 (`src/storage/pio_spi.rs`), because the PCB has DI and DO on pins the hardware SPI0 can't use that way round.
  - `embedded-sdmmc` is used **only** as the SD block driver.
  - `rust-fatfs` handles the filesystem, via the adapter in `src/storage/fatfs_disk.rs` (512-byte blocks, one cached sector).
- The upload streams from the file in 512-byte chunks, so the ROM never has to fit in RAM.
- The GBA link runs on a PIO0 state machine (GP0-GP2) instead of the SPI peripheral.
- Protocol and storage code is in a library (`src/lib.rs`) with unit tests that run on the PC (`cargo test-host`):
  - a full upload against a simulated GBA, including padding, size limits, bad headers, a late or missing GBA, and CRC errors,
  - the SD adapter on a RAM disk, including formatting a FAT volume, writing `mb_1.gba` and uploading it after a remount,
  - waiting for a GBA to arrive and leave, serving several GBAs in a row, and a card put in after power-on.
- Serves one GBA after another without a reset. The switch and the SD card are read when each GBA shows up, not at boot.
- The SD card runs at 12.5 MHz once it's been initialised at 400 kHz (`src/storage/speed.rs`). If full speed fails where 400 kHz works, it stays at 400 kHz and logs a warning. Not tested on hardware yet.
- A missing SD card is reported in about 1.5 s (5 wake-up tries instead of the library's 50, and only one wake-up per GBA).
- Logs over the Pico's USB port as a serial device, and the LED blinks a code after a failed attempt (see the README).
- Sends a built-in error screen (`default_mb/`) when the SD card can't be read or the selected ROM is missing.
- USB Mass Storage: the SD card shows up as a drive next to the log serial port (composite device). Our own Bulk-Only Transport and SCSI code (`src/storage/usb_drive.rs`, `src/storage/scsi.rs`), with unit tests. The card is handed over explicitly, so the PC and the firmware never use it at the same time: the PC has it from when it connects until it ejects the drive or goes away, and the firmware waits for that. Not tested on hardware yet.
- Builds and links for `thumbv6m-none-eabi` with no compiler, clippy or rustdoc warnings.
- Tested on hardware with a FAT-formatted card and a GBA.
- End-user setup is in `SETUP.md`, build/test/debug instructions (including making a `.uf2`) are in `DEVELOPERS.md`, and how the code is structured is in `DOCUMENTATION.md`.

## To do

1. Allow passing picotool directory as environment variable at compile time.
