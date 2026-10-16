# Storage migration status

This change adds the first reusable storage layer for the external microSD + `rust-fatfs` design.

## Included in this patch

- Updates `rp-pico` from 0.6 to 0.9.
- Keeps `embedded-hal` 0.2 available for the existing GBA SPI code while adding the 1.0 ecosystem used by the SD driver.
- Adds `embedded-sdmmc` as a **block-device / SD transport driver only**.
- Pins upstream `rust-fatfs` to a commit containing the 0.4 no-std I/O traits used by `FatfsDisk`.
- Adds `src/storage/fatfs_disk.rs`, a byte-stream adapter that maps arbitrary reads, writes, and seeks to 512-byte block operations, with a single-sector cache and explicit flush handling.

## Not yet integrated / not hardware-verified

This is not yet a complete firmware migration. The current `main.rs` still embeds ROMs with `include_bytes!` and still uses SPI0 for the GBA protocol. The following steps remain before this should be treated as a firmware build for the revised PCB:

1. Confirm the actual SD socket GPIO assignment from the current PCB revision and initialize the SD `SpiDevice` at the required startup clock.
2. Replace compile-time ROM embedding with FAT file handles for `mb_1.gba`, `mb_2.gba`, and `mb_3.gba`.
3. Refactor GBA ROM transmission to stream from a file rather than require the entire ROM as a RAM slice.
4. Port the existing GBA SPI transfer routine to a PIO state machine and validate mode/timing against the actual link-port wiring.
5. Implement USB Mass Storage and an explicit ownership handoff so the PC and firmware never access the FAT filesystem concurrently.
6. Run `cargo check --target thumbv6m-none-eabi`, format/lint checks, and hardware tests with a FAT-formatted card and GBA.

The build environment used to prepare this patch did not contain `cargo`/`rustc`, so compilation could not be run here. Do not flash this intermediate patch as a completed firmware image.
