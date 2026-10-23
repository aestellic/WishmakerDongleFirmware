# Implementation status

## Done

- `rp-pico` updated from 0.6 to 0.9. `embedded-hal` 0.2 is still used for GPIO; the 1.0 crates are used by the SD driver and the timer.
- ROMs are read from a microSD card (SPI0, GP4-GP7) instead of being embedded with `include_bytes!`.
  - `embedded-sdmmc` is used **only** as the SD block driver.
  - `rust-fatfs` handles the filesystem, via the adapter in `src/storage/fatfs_disk.rs` (512-byte blocks, one cached sector).
- The upload streams from the file in 512-byte chunks, so the ROM never has to fit in RAM.
- The GBA link runs on a PIO0 state machine (GP10-GP12) instead of the SPI peripheral.
- Protocol and storage code is in a library (`src/lib.rs`) with unit tests that run on the PC (`cargo test-host`):
  - a full upload against a simulated GBA, including padding, size limits, bad headers, a late or missing GBA, and CRC errors,
  - the SD adapter on a RAM disk, including formatting a FAT volume, writing `mb_1.gba` and uploading it after a remount.
- Builds and links for `thumbv6m-none-eabi` with no compiler, clippy or rustdoc warnings.

## To do

1. Check the SD socket and link port GPIOs against the current PCB revision.
2. Test on hardware with a FAT-formatted card and a GBA. The PIO driver (`src/gba/pio.rs`) can't be unit tested; watch the link timing (`INTER_TRANSFER_GAP_US`) in particular.
3. Raise the SD SPI clock once the card has been initialised (it currently stays at 400 kHz).
4. USB Mass Storage, with an explicit handoff so the PC and the firmware never use the FAT filesystem at the same time. `usb-device` and `usbd_scsi` are already in `Cargo.toml` for this.
