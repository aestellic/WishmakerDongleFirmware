//! A RAM-backed SD card for the unit tests.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use embedded_sdmmc::{Block, BlockCount, BlockDevice, BlockIdx};
use fatfs::Write;

use super::fatfs_disk::{SdCardFatfsBridge, BLOCK_LEN};

/// A card in RAM. Clones share the same blocks, so a test can keep a handle
/// after giving one away.
#[derive(Clone)]
pub(crate) struct RamDisk {
    pub(crate) blocks: Rc<RefCell<Vec<Block>>>,
    pub(crate) writes: Rc<Cell<usize>>,
    /// False acts like the card has been pulled out.
    pub(crate) inserted: Rc<Cell<bool>>,
    /// Reads of this block fail, like a bad sector.
    pub(crate) bad_block: Rc<Cell<Option<u32>>>,
}

impl RamDisk {
    pub(crate) fn new(num_blocks: usize) -> Self {
        Self {
            blocks: Rc::new(RefCell::new(vec![Block::new(); num_blocks])),
            writes: Rc::new(Cell::new(0)),
            inserted: Rc::new(Cell::new(true)),
            bad_block: Rc::new(Cell::new(None)),
        }
    }

    fn check_inserted(&self) -> Result<(), ()> {
        if self.inserted.get() {
            Ok(())
        } else {
            Err(())
        }
    }

    pub(crate) fn bytes(&self, range: core::ops::Range<usize>) -> Vec<u8> {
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
            let idx = start.0 + i as u32;
            if self.bad_block.get() == Some(idx) {
                return Err(());
            }
            *block = disk.get(idx as usize).ok_or(())?.clone();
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
pub(crate) fn card_with(files: &[(&str, &[u8])]) -> RamDisk {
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
