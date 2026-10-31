//! # mb_adv firmware
//!
//! Firmware for the mb_adv board: a Raspberry Pi Pico that reads a GBA
//! multiboot ROM from a microSD card and sends it to a Game Boy Advance over
//! the link cable.
//!
//! This library holds the parts that don't depend on the board wiring, so
//! they can be unit tested on a PC. The firmware itself is `src/main.rs`.
//! It sets up the link ([`gba::pio::GbaLink`]) and the SD card
//! ([`init_sd_card!`]), then for every GBA that's plugged in:
//!
//! 1. waits until the GBA is waiting for a multiboot ([`gba::wait_for_gba`]),
//! 2. reads the 3-position switch to pick `mb_1.gba`, `mb_2.gba` or `mb_3.gba`
//!    ([`switch::selected_rom`]),
//! 3. mounts the SD card from scratch ([`storage::mount`]), so a card put in
//!    after power-on is picked up too,
//! 4. sends the ROM with [`gba::upload`], or an error screen from
//!    [`gba::fallback`] if the card or file is missing,
//! 5. waits for that GBA to go away ([`gba::wait_for_gba_to_leave`]).
//!
//! The on-board LED stays on after a successful transfer and blinks a code
//! when something is wrong. The firmware also logs what it is doing over the
//! Pico's USB port, and shows the SD card to a PC as a USB drive
//! ([`storage::usb_drive`]). The card is only ever used by one side at a time.
//!
//! ## Pin map
//!
//! | GPIO       | Function                          |
//! |------------|-----------------------------------|
//! | GP0        | Link port SC (clock, Pico drives) |
//! | GP1        | Link port SO (GBA -> Pico)        |
//! | GP2        | Link port SI (Pico -> GBA)        |
//! | GP3        | Link port SD (unused)             |
//! | GP5        | SD card CS                        |
//! | GP6        | SD card SCK (PIO1)                |
//! | GP20       | SD card MOSI, to the card's DI    |
//! | GP7        | SD card MISO, from the card's DO  |
//! | GP17, GP21 | ROM select switch (active low)    |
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
pub mod switch;
