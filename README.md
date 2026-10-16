# mb_adv Firmware

Firmware for the mb_adv which distributes GBA multiboot ROMs.

This project is provided as-is, without any warranty.

> [!WARNING]
> This firmware (and its associated project) are a work-in-progress and are currently incomplete.

## Running

1. Copy your multiboot roms to `mb_1.gba`, `mb_2.gba`, and `mb_3.gba` in the repo directory
2. Hold the pico reset button
3. Connect it to the computer
4. Run `cargo run --release`
5. Eject and reset the pico

## Credits

Original project by [Zaksabeast](https://github.com/zaksabeast/Portable-Pico-Multibooter).

Created from the [rp2040 project template](https://github.com/rp-rs/rp2040-project-template).

References:
- https://github.com/tangrs/usb-gba-multiboot
- https://problemkaputt.de/gbatek.htm

## External microSD / rust-fatfs migration

The storage migration is in progress. The current patch adds a `FatfsDisk` adapter in `src/storage/` that lets upstream `rust-fatfs` use a 512-byte block device. `embedded-sdmmc` is retained only as the low-level SD-card block driver; its FAT filesystem API is not used.

See [`IMPLEMENTATION_STATUS.md`](IMPLEMENTATION_STATUS.md) for the exact scope and remaining integration work. The current application entry point still uses build-time ROM embedding, so this patch is not yet the final SD/PIO/USB firmware.
