//! Storage adapters for the external microSD card.
//!
//! The SD protocol driver is intentionally kept separate from the filesystem:
//! `embedded-sdmmc` supplies the low-level 512-byte block-device driver, while
//! `fatfs` parses the FAT filesystem and opens game files.

mod fatfs_disk;

pub use fatfs_disk::SdCardFatfsBridge;

/// Mount a FAT volume using `rust-fatfs` over an `embedded-sdmmc` block device.
///
/// The caller must ensure that the USB host is not concurrently modifying the
/// same card. For USB Mass Storage mode, unmount/eject on the host before
/// calling this function.
pub fn mount_fatfs<D: embedded_sdmmc::BlockDevice>(
    device: D,
) -> Result<fatfs::FileSystem<SdCardFatfsBridge<D>>, fatfs::Error<()>> {
    fatfs::FileSystem::new(SdCardFatfsBridge::new(device), fatfs::FsOptions::new())
}
