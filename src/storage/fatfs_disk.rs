//! Adapter that lets `rust-fatfs` run on an `embedded-sdmmc` block device.
//!
//! `fatfs` wants a byte stream it can read, write and seek anywhere in. The
//! SD card only reads and writes whole 512-byte blocks. [`SdCardFatfsBridge`]
//! sits between the two and keeps one sector cached in RAM.
//!
//! # References
//!
//! - `fatfs` I/O traits: <https://docs.rs/fatfs/latest/fatfs/trait.ReadWriteSeek.html>
//! - `embedded_sdmmc::BlockDevice`:
//!   <https://docs.rs/embedded-sdmmc/0.7.0/embedded_sdmmc/trait.BlockDevice.html>

use embedded_sdmmc::{Block, BlockCount, BlockDevice, BlockIdx};
use fatfs::{IoBase, Read, Seek, SeekFrom, Write};

/// SD cards always use 512-byte blocks in SPI mode.
const BLOCK_LEN: usize = 512;

// =============================================================================
// BRIDGE
// =============================================================================

/// Turns a 512-byte [`BlockDevice`] into the `Read + Write + Seek` stream
/// that [`fatfs::FileSystem`] expects.
///
/// Writes go into the cached sector and only reach the card when another
/// sector is loaded or [`Write::flush`] is called. `fatfs` flushes when the
/// filesystem is unmounted. Dropping the bridge without flushing loses
/// whatever is still in the cache.
pub struct SdCardFatfsBridge<D: BlockDevice> {
    sd_device: D,
    /// Current byte position on the card.
    offset: u64,
    sector_cache: [u8; BLOCK_LEN],
    /// Which sector `sector_cache` holds, if any.
    cached_sector_index: Option<u32>,
    /// True if `sector_cache` has writes the card hasn't seen yet.
    cache_dirty: bool,
}

impl<D: BlockDevice> SdCardFatfsBridge<D> {
    /// Wraps `sd_device` with the position at 0 and an empty cache.
    pub fn new(sd_device: D) -> Self {
        Self {
            sd_device,
            offset: 0,
            sector_cache: [0; BLOCK_LEN],
            cached_sector_index: None,
            cache_dirty: false,
        }
    }

    /// Writes the cached sector back to the card if it has been modified.
    fn flush_cache(&mut self) -> Result<(), ()> {
        if self.cache_dirty {
            if let Some(idx) = self.cached_sector_index {
                let mut blocks = [Block::new(); 1];
                blocks[0].contents.copy_from_slice(&self.sector_cache);
                self.sd_device
                    .write(&blocks, BlockIdx(idx))
                    .map_err(|e| log::error!("SD write to block {} failed: {:?}", idx, e))?;
            }
            self.cache_dirty = false;
        }
        Ok(())
    }

    /// Makes sure `sector_idx` is the sector in the cache. Writes back the
    /// old one first if it's dirty.
    fn load_sector(&mut self, sector_idx: u32) -> Result<(), ()> {
        if self.cached_sector_index == Some(sector_idx) {
            return Ok(());
        }

        self.flush_cache()?;

        let mut blocks = [Block::new(); 1];
        self.sd_device
            .read(&mut blocks, BlockIdx(sector_idx), "read")
            .map_err(|e| log::error!("SD read of block {} failed: {:?}", sector_idx, e))?;
        self.sector_cache.copy_from_slice(&blocks[0].contents);
        self.cached_sector_index = Some(sector_idx);
        Ok(())
    }

    /// Splits the current offset into a sector index and a byte offset
    /// inside that sector.
    fn position(&self) -> (u32, usize) {
        let sector = (self.offset / BLOCK_LEN as u64) as u32;
        let within = (self.offset % BLOCK_LEN as u64) as usize;
        (sector, within)
    }
}

// =============================================================================
// FATFS I/O TRAITS
// =============================================================================

impl<D: BlockDevice> IoBase for SdCardFatfsBridge<D> {
    // The driver's error type depends on the SPI bus type, which isn't worth
    // carrying around. fatfs only needs to know that something failed.
    type Error = ();
}

impl<D: BlockDevice> Read for SdCardFatfsBridge<D> {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, Self::Error> {
        let mut bytes_read = 0;

        while bytes_read < buf.len() {
            let (sector_idx, sector_offset) = self.position();
            self.load_sector(sector_idx)?;

            // Copy up to the end of this sector, or until buf is full.
            let n = core::cmp::min(buf.len() - bytes_read, BLOCK_LEN - sector_offset);
            buf[bytes_read..bytes_read + n]
                .copy_from_slice(&self.sector_cache[sector_offset..sector_offset + n]);

            self.offset += n as u64;
            bytes_read += n;
        }

        Ok(bytes_read)
    }
}

impl<D: BlockDevice> Write for SdCardFatfsBridge<D> {
    fn write(&mut self, buf: &[u8]) -> Result<usize, Self::Error> {
        let mut bytes_written = 0;

        while bytes_written < buf.len() {
            let (sector_idx, sector_offset) = self.position();
            // Read-modify-write: load the whole sector, then patch it.
            self.load_sector(sector_idx)?;

            let n = core::cmp::min(buf.len() - bytes_written, BLOCK_LEN - sector_offset);
            self.sector_cache[sector_offset..sector_offset + n]
                .copy_from_slice(&buf[bytes_written..bytes_written + n]);

            self.cache_dirty = true;
            self.offset += n as u64;
            bytes_written += n;
        }

        Ok(bytes_written)
    }

    fn flush(&mut self) -> Result<(), Self::Error> {
        self.flush_cache()
    }
}

impl<D: BlockDevice> Seek for SdCardFatfsBridge<D> {
    fn seek(&mut self, pos: SeekFrom) -> Result<u64, Self::Error> {
        match pos {
            SeekFrom::Start(p) => self.offset = p,
            // We don't track the card size, and fatfs never seeks the device
            // from the end, so this isn't supported.
            SeekFrom::End(_) => return Err(()),
            SeekFrom::Current(p) => self.offset = (self.offset as i64 + p) as u64,
        }
        Ok(self.offset)
    }
}

// =============================================================================
// BORROWED CARD
// =============================================================================

/// A [`BlockDevice`] that borrows the card instead of owning it.
///
/// `fatfs::FileSystem` takes its storage by value. Wrapping the card in this
/// lets the filesystem be mounted again for every GBA while the card driver
/// itself stays put.
pub struct CardRef<'a, D>(pub &'a D);

impl<D: BlockDevice> BlockDevice for CardRef<'_, D> {
    type Error = D::Error;

    fn read(&self, blocks: &mut [Block], start: BlockIdx, reason: &str) -> Result<(), D::Error> {
        self.0.read(blocks, start, reason)
    }

    fn write(&self, blocks: &[Block], start: BlockIdx) -> Result<(), D::Error> {
        self.0.write(blocks, start)
    }

    fn num_blocks(&self) -> Result<BlockCount, D::Error> {
        self.0.num_blocks()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gba::mock::{test_rom, MockGba};
    use crate::storage::{mount, MountError};
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    /// A RAM-backed card. Clones share the same blocks, so a test can keep a
    /// handle after giving one to the bridge.
    #[derive(Clone)]
    struct RamDisk {
        blocks: Rc<RefCell<Vec<Block>>>,
        writes: Rc<Cell<usize>>,
        /// False acts like the card has been pulled out.
        inserted: Rc<Cell<bool>>,
    }

    impl RamDisk {
        fn new(num_blocks: usize) -> Self {
            Self {
                blocks: Rc::new(RefCell::new(vec![Block::new(); num_blocks])),
                writes: Rc::new(Cell::new(0)),
                inserted: Rc::new(Cell::new(true)),
            }
        }

        fn check_inserted(&self) -> Result<(), ()> {
            if self.inserted.get() {
                Ok(())
            } else {
                Err(())
            }
        }

        fn bytes(&self, range: core::ops::Range<usize>) -> Vec<u8> {
            let blocks = self.blocks.borrow();
            range
                .map(|i| blocks[i / BLOCK_LEN].contents[i % BLOCK_LEN])
                .collect()
        }
    }

    impl BlockDevice for RamDisk {
        type Error = ();

        fn read(&self, blocks: &mut [Block], start: BlockIdx, _reason: &str) -> Result<(), ()> {
            self.check_inserted()?;
            let disk = self.blocks.borrow();
            for (i, block) in blocks.iter_mut().enumerate() {
                *block = disk.get(start.0 as usize + i).ok_or(())?.clone();
            }
            Ok(())
        }

        fn write(&self, blocks: &[Block], start: BlockIdx) -> Result<(), ()> {
            self.check_inserted()?;
            let mut disk = self.blocks.borrow_mut();
            for (i, block) in blocks.iter().enumerate() {
                *disk.get_mut(start.0 as usize + i).ok_or(())? = block.clone();
            }
            self.writes.set(self.writes.get() + blocks.len());
            Ok(())
        }

        fn num_blocks(&self) -> Result<BlockCount, ()> {
            self.check_inserted()?;
            Ok(BlockCount(self.blocks.borrow().len() as u32))
        }
    }

    /// A 2 MB FAT card with `files` written to its root.
    fn card_with(files: &[(&str, &[u8])]) -> RamDisk {
        use fatfs::{FileSystem, FormatVolumeOptions, FsOptions};

        const SECTORS: u32 = 4096;
        let disk = RamDisk::new(SECTORS as usize);
        let mut bridge = SdCardFatfsBridge::new(disk.clone());
        fatfs::format_volume(
            &mut bridge,
            FormatVolumeOptions::new().total_sectors(SECTORS),
        )
        .unwrap();
        bridge.flush().unwrap();

        let fs = FileSystem::new(SdCardFatfsBridge::new(disk.clone()), FsOptions::new()).unwrap();
        for (name, data) in files {
            let mut file = fs.root_dir().create_file(name).unwrap();
            file.write_all(data).unwrap();
            file.flush().unwrap();
        }
        fs.unmount().unwrap();
        disk
    }

    fn pattern(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i % 253) as u8).collect()
    }

    #[test]
    fn read_and_write_across_sectors() {
        let disk = RamDisk::new(8);
        let mut bridge = SdCardFatfsBridge::new(disk.clone());
        let data = pattern(1500);

        bridge.seek(SeekFrom::Start(300)).unwrap();
        assert_eq!(bridge.write(&data), Ok(data.len()));
        bridge.flush().unwrap();
        assert_eq!(disk.bytes(300..1800), data);
        assert_eq!(disk.bytes(0..300), vec![0; 300]);

        let mut back = vec![0; data.len()];
        bridge.seek(SeekFrom::Start(300)).unwrap();
        assert_eq!(bridge.read(&mut back), Ok(data.len()));
        assert_eq!(back, data);
    }

    #[test]
    fn writes_stay_cached_until_flush_or_sector_change() {
        let disk = RamDisk::new(8);
        let mut bridge = SdCardFatfsBridge::new(disk.clone());

        bridge.write(&[1, 2, 3]).unwrap();
        bridge.write(&[4, 5, 6]).unwrap();
        assert_eq!(disk.writes.get(), 0);
        assert_eq!(disk.bytes(0..6), vec![0; 6]);

        // Moving to another sector writes the dirty one back first.
        bridge.seek(SeekFrom::Start(3 * 512)).unwrap();
        bridge.read(&mut [0; 4]).unwrap();
        assert_eq!(disk.writes.get(), 1);
        assert_eq!(disk.bytes(0..6), [1, 2, 3, 4, 5, 6]);

        // Nothing dirty now, so flushing doesn't write.
        bridge.flush().unwrap();
        assert_eq!(disk.writes.get(), 1);
    }

    #[test]
    fn seek() {
        let mut bridge = SdCardFatfsBridge::new(RamDisk::new(1));
        assert_eq!(bridge.seek(SeekFrom::Start(100)), Ok(100));
        assert_eq!(bridge.seek(SeekFrom::Current(-40)), Ok(60));
        assert_eq!(bridge.seek(SeekFrom::Current(5)), Ok(65));
        assert_eq!(bridge.seek(SeekFrom::End(0)), Err(()));
    }

    #[test]
    fn read_past_end_of_card_fails() {
        let mut bridge = SdCardFatfsBridge::new(RamDisk::new(2));
        bridge.seek(SeekFrom::Start(2 * 512)).unwrap();
        assert_eq!(bridge.read(&mut [0; 1]), Err(()));
    }

    #[test]
    fn upload_rom_from_fat_card() {
        use fatfs::{FileSystem, FormatVolumeOptions, FsOptions};

        const SECTORS: u32 = 4096; // 2 MB
        let disk = RamDisk::new(SECTORS as usize);
        let rom = test_rom(0x9876);

        let mut bridge = SdCardFatfsBridge::new(disk.clone());
        fatfs::format_volume(
            &mut bridge,
            FormatVolumeOptions::new().total_sectors(SECTORS),
        )
        .unwrap();
        bridge.flush().unwrap();

        let fs = FileSystem::new(SdCardFatfsBridge::new(disk.clone()), FsOptions::new()).unwrap();
        let mut file = fs.root_dir().create_file("mb_1.gba").unwrap();
        file.write_all(&rom).unwrap();
        file.flush().unwrap();
        drop(file);
        fs.unmount().unwrap();

        // Mount again from what actually reached the disk, like after a reboot.
        let fs = FileSystem::new(SdCardFatfsBridge::new(disk), FsOptions::new()).unwrap();
        let mut file = fs.root_dir().open_file("mb_1.gba").unwrap();
        let mut gba = MockGba::new();
        assert_eq!(crate::gba::upload(&mut gba, &mut file), Ok(()));
        assert_eq!(gba.header, rom[..0xC0]);
        assert_eq!(gba.program[..rom.len() - 0xC0], rom[0xC0..]);
    }

    #[test]
    fn mount_again_for_every_gba() {
        let rom = test_rom(0x1234);
        let card = card_with(&[("mb_1.gba", &rom)]);

        // The firmware mounts once per GBA, all from the same card driver.
        for _ in 0..3 {
            let fs = mount(&card).unwrap();
            let mut file = fs.root_dir().open_file("mb_1.gba").unwrap();
            let mut gba = MockGba::new();
            assert_eq!(crate::gba::upload(&mut gba, &mut file), Ok(()));
            assert_eq!(gba.program[..rom.len() - 0xC0], rom[0xC0..]);
        }
    }

    #[test]
    fn mount_picks_up_a_card_put_in_later() {
        let card = card_with(&[("mb_2.gba", &test_rom(0x400))]);
        card.inserted.set(false);
        assert!(matches!(mount(&card), Err(MountError::NoCard)));

        card.inserted.set(true);
        let fs = mount(&card).unwrap();
        assert!(fs.root_dir().open_file("mb_2.gba").is_ok());
    }

    #[test]
    fn mount_fails_on_a_blank_card() {
        assert!(matches!(
            mount(&RamDisk::new(4096)),
            Err(MountError::NotFat)
        ));
    }

    #[test]
    fn missing_file_is_reported_not_mounted_wrong() {
        let card = card_with(&[("mb_1.gba", &test_rom(0x400))]);
        let fs = mount(&card).unwrap();
        assert!(fs.root_dir().open_file("mb_3.gba").is_err());
    }
}
