//! Built-in ROMs sent when the real one can't be loaded, so the GBA shows
//! what went wrong instead of sitting at the boot logo.
//!
//! The sources are in `default_mb/`. Rebuild them there and the new `.gba`
//! files get picked up on the next firmware build.

use fatfs::{IoBase, Read, Seek, SeekFrom};

static MB_1: &[u8] = include_bytes!(env!("MB_1"));
static MB_2: &[u8] = include_bytes!(env!("MB_2"));
static MB_3: &[u8] = include_bytes!(env!("MB_3"));

pub fn get_rom(filename: &str) -> Option<&'static [u8]> {
    match filename {
        "mb_1.gba" => Some(MB_1),
        "mb_2.gba" => Some(MB_2),
        "mb_3.gba" => Some(MB_3),
        _ => None,
    }
}

// =============================================================================
// ROM IN FLASH AS A FILE
// =============================================================================

/// Lets [`upload`](super::upload) read a ROM straight from flash
pub struct RomSlice {
    data: &'static [u8],
    pos: usize,
}

impl RomSlice {
    pub fn new(data: &'static [u8]) -> Self {
        Self { data, pos: 0 }
    }
}

impl IoBase for RomSlice {
    type Error = ();
}

impl Read for RomSlice {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, Self::Error> {
        let rest = self.data.get(self.pos..).unwrap_or(&[]);
        let n = buf.len().min(rest.len());
        buf[..n].copy_from_slice(&rest[..n]);
        self.pos += n;
        Ok(n)
    }
}

impl Seek for RomSlice {
    fn seek(&mut self, pos: SeekFrom) -> Result<u64, Self::Error> {
        let new = match pos {
            SeekFrom::Start(p) => p as i64,
            SeekFrom::End(d) => self.data.len() as i64 + d,
            SeekFrom::Current(d) => self.pos as i64 + d,
        };
        if new < 0 {
            return Err(());
        }
        self.pos = new as usize;
        Ok(self.pos as u64)
    }
}