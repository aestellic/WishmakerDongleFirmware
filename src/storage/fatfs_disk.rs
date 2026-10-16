use fatfs::{IoBase, Read, Seek, SeekFrom, Write};
use embedded_sdmmc::{Block, BlockIdx, BlockDevice};

/// A bridge to adapt the physical 512-byte SD card block driver into 
/// the arbitrary-length byte stream required by the `fatfs` crate.
pub struct SdCardFatfsBridge<D: BlockDevice> {
    sd_device: D,
    offset: u64,
    sector_cache: [u8; 512],
    cached_sector_index: Option<u32>,
    cache_dirty: bool,
}

impl<D: BlockDevice> SdCardFatfsBridge<D> {
    pub fn new(sd_device: D) -> Self {
        Self {
            sd_device,
            offset: 0,
            sector_cache: [0; 512],
            cached_sector_index: None,
            cache_dirty: false,
        }
    }

    /// Writes the currently cached sector to the physical SD card if it has been modified.
    fn flush_cache(&mut self) -> Result<(), ()> {
        if self.cache_dirty {
            if let Some(idx) = self.cached_sector_index {
                let mut blocks = [Block::new(); 1];
                blocks[0].contents.copy_from_slice(&self.sector_cache);
                self.sd_device.write(&blocks, BlockIdx(idx)).map_err(|_| ())?;
            }
            self.cache_dirty = false;
        }
        Ok(())
    }

    /// Loads a specific 512-byte sector from the SD card into the RAM cache.
    fn load_sector(&mut self, sector_idx: u32) -> Result<(), ()> {
        // Skip if the sector is already loaded in cache
        if self.cached_sector_index == Some(sector_idx) {
            return Ok(());
        }
        
        // Flush any existing dirty data before overwriting the cache
        self.flush_cache()?;
        
        let mut blocks = [Block::new(); 1];
        self.sd_device
            .read(&mut blocks, BlockIdx(sector_idx), "fatfs_bridge")
            .map_err(|_| ())?;
        self.sector_cache.copy_from_slice(&blocks[0].contents);
        self.cached_sector_index = Some(sector_idx);
        Ok(())
    }
}

// 1. Base trait definition
impl<D: BlockDevice> IoBase for SdCardFatfsBridge<D> {
    type Error = (); // Map to your specific hardware error in production
}

// 2. Read implementation for fatfs
impl<D: BlockDevice> Read for SdCardFatfsBridge<D> {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, Self::Error> {
        let mut bytes_read = 0;
        
        while bytes_read < buf.len() {
            // Calculate which 512-byte sector holds our current offset
            let sector_idx = (self.offset / 512) as u32;
            let sector_offset = (self.offset % 512) as usize;
            
            self.load_sector(sector_idx)?;
            
            // Calculate how many bytes we can copy from the current sector
            let bytes_to_copy = core::cmp::min(buf.len() - bytes_read, 512 - sector_offset);
            buf[bytes_read..bytes_read + bytes_to_copy]
                .copy_from_slice(&self.sector_cache[sector_offset..sector_offset + bytes_to_copy]);
                
            self.offset += bytes_to_copy as u64;
            bytes_read += bytes_to_copy;
        }
        
        Ok(bytes_read)
    }
}

// 3. Write implementation for fatfs (Handles Faariq's initialization requests)
impl<D: BlockDevice> Write for SdCardFatfsBridge<D> {
    fn write(&mut self, buf: &[u8]) -> Result<usize, Self::Error> {
        let mut bytes_written = 0;
        
        while bytes_written < buf.len() {
            let sector_idx = (self.offset / 512) as u32;
            let sector_offset = (self.offset % 512) as usize;
            
            self.load_sector(sector_idx)?;
            
            let bytes_to_copy = core::cmp::min(buf.len() - bytes_written, 512 - sector_offset);
            self.sector_cache[sector_offset..sector_offset + bytes_to_copy]
                .copy_from_slice(&buf[bytes_written..bytes_written + bytes_to_copy]);
                
            self.cache_dirty = true;
            self.offset += bytes_to_copy as u64;
            bytes_written += bytes_to_copy;
        }
        
        Ok(bytes_written)
    }

    fn flush(&mut self) -> Result<(), Self::Error> {
        self.flush_cache()
    }
}

// 4. Seek implementation for filesystem navigation
impl<D: BlockDevice> Seek for SdCardFatfsBridge<D> {
    fn seek(&mut self, pos: SeekFrom) -> Result<u64, Self::Error> {
        match pos {
            SeekFrom::Start(p) => self.offset = p,
            SeekFrom::End(_) => return Err(()), // fatfs rarely uses End without knowing size
            SeekFrom::Current(p) => self.offset = (self.offset as i64 + p) as u64,
        }
        Ok(self.offset)
    }
}
