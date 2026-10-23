//! # mb_adv firmware
//!
//! Firmware for the mb_adv board: a Raspberry Pi Pico that reads a GBA
//! multiboot ROM from a microSD card and sends it to a Game Boy Advance over
//! the link cable.
//!
//! This library holds the parts that don't depend on the board wiring, so
//! they can be unit tested on a PC. The firmware itself is `src/main.rs`.
//! On boot it:
//!
//! 1. reads the 3-position switch to pick `mb_1.gba`, `mb_2.gba` or `mb_3.gba`,
//! 2. mounts the FAT filesystem on the SD card ([`init_storage_stack!`]),
//! 3. starts the PIO link driver ([`gba::pio::GbaLink`]),
//! 4. keeps trying [`gba::upload`] until a GBA accepts the ROM.
//!
//! The on-board LED stays on after a successful transfer. If it blinks three
//! times and goes dark, the file is missing or isn't a valid multiboot image.
//!
//! ## Pin map
//!
//! | GPIO       | Function                          |
//! |------------|-----------------------------------|
//! | GP4        | SD card MISO (SPI0 RX)            |
//! | GP5        | SD card CS                        |
//! | GP6        | SD card SCK                       |
//! | GP7        | SD card MOSI (SPI0 TX)            |
//! | GP10       | Link port SC (clock, Pico drives) |
//! | GP11       | Link port SI (Pico -> GBA)        |
//! | GP12       | Link port SO (GBA -> Pico)        |
//! | GP14, GP15 | ROM select switch (active low)    |
//! | GP25       | Status LED                        |
//!
//! ## References
//!
//! - GBATEK, multiboot transfer protocol:
//!   <https://problemkaputt.de/gbatek.htm#biosmultibootsinglegamepak>
//! - RP2040 datasheet: <https://datasheets.raspberrypi.com/rp2040/rp2040-datasheet.pdf>
//! - Raspberry Pi Pico pinout: <https://datasheets.raspberrypi.com/pico/Pico-R3-A4-Pinout.pdf>
//! - `rp-pico` BSP: <https://docs.rs/rp-pico/0.9.0/rp_pico/>

#![cfg_attr(not(test), no_std)]

pub mod gba;
pub mod storage;
