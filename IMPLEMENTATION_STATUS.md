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
- A missing SD card is reported in about 1.5 s (5 wake-up tries instead of the library's 50, and only one wake-up per GBA).
- Logs over the Pico's USB port as a serial device, and the LED blinks a code after a failed attempt (see the README).
- Sends a built-in error screen (`default_mb/`) when the SD card can't be read or the selected ROM is missing.
- Builds and links for `thumbv6m-none-eabi` with no compiler, clippy or rustdoc warnings.

## To do

1. Test on hardware with a FAT-formatted card and a GBA. The PIO driver (`src/gba/pio.rs`) can't be unit tested; watch the link timing (`INTER_TRANSFER_GAP_US`) in particular.
2. Raise the SD SPI clock once the card has been initialised (it currently stays at 400 kHz).
3. USB Mass Storage, with an explicit handoff so the PC and the firmware never use the FAT filesystem at the same time. `usb-device` is already used for the log port, and `usbd_scsi` is in `Cargo.toml` for this. The log serial port and Mass Storage can share the USB connection as a composite device.
4. Allow passing picotool directory as environment variable at compile time.
5. Create more detailed instructions for building and compiling firmware (`rustup target add thumbv6m-none-eabi`, setting up picotool and flip-link, how to build .uf2 file, etc.)
6. Move unit test instructions to separate markdown file.
