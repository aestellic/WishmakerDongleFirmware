//! Everything on the GBA side of the cable.
//!
//! - [`multiboot`]: the multiboot protocol. It is written against the
//!   [`Link`] trait and knows nothing about the RP2040.
//! - [`pio`]: the RP2040 implementation of [`Link`], using a PIO state machine.
//! - [`fallback`]: built-in error screens, sent when the real ROM can't be
//!   loaded.

pub mod fallback;
pub mod multiboot;
// Only built for the Pico: the HAL drags in the RP2040 interrupt table, which
// won't link into the PC test binary.
#[cfg(target_os = "none")]
pub mod pio;
pub use multiboot::*;

#[cfg(test)]
pub(crate) mod mock;
