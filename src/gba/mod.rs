//! GBA multiboot: the protocol (`gba.rs`) streams the ROM straight from a FAT
//! file, and `pio.rs` provides the link-port hardware it runs over.

mod gba;
pub mod pio;

pub use gba::{upload, Link, UploadError};
