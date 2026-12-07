//! # WishmakerDongle firmware
//!
//! Firmware for the WishmakerDongle board: a Raspberry Pi Pico that reads a GBA
//! multiboot ROM from flash and sends it to a Game Boy Advance over
//! the link cable.
//!
//! This library holds the parts that don't depend on the board wiring.The firmware 
//! itself is `src/main.rs`. It sets up the link ([`gba::pio::GbaLink`]), then for every
//! GBA that's plugged in:
//!
//! 1. waits until the GBA is waiting for a multiboot ([`gba::wait_for_gba`]),
//! 2. reads the 3-position switch to pick `mb_1.gba`, `mb_2.gba` or `mb_3.gba`
//!    ([`switch::selected_rom`]),
//! 3. sends the ROM with [`gba::upload`], or an error screen from
//!    [`gba::fallback`] file is missing,
//! 4. waits for that GBA to go away ([`gba::wait_for_gba_to_leave`]).
//!
//! The on-board LED stays on after a successful transfer and blinks a code
//! when something is wrong. The firmware also logs what it is doing over the
//! Pico's USB port.
//!
//! ## Pin map
//!
//! | GPIO       | Function                          |
//! |------------|-----------------------------------|
//! | GP0        | Link port SC (clock, Pico drives) |
//! | GP1        | Link port SO (GBA -> Pico)        |
//! | GP2        | Link port SI (Pico -> GBA)        |
//! | GP3        | Link port SD (unused)             |
//! | GP21, GP22 | ROM select switch (active low)    |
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
pub mod switch;
