//! Built-in ROMs sent when the real one can't be loaded, so the GBA shows
//! what went wrong instead of sitting at the boot logo.
//!
//! The sources are in `default_mb/`. Rebuild them there and the new `.gba`
//! files get picked up on the next firmware build.

use fatfs::{IoBase, Read, Seek, SeekFrom};

/// Shown when the SD card can't be read.
pub static NO_SD: &[u8] = include_bytes!("../../default_mb/error_no_sd/error_no_sd_mb.gba");

static MISSING_MB_1: &[u8] = include_bytes!("../../default_mb/error_mb_1/error_mb_1_mb.gba");
static MISSING_MB_2: &[u8] = include_bytes!("../../default_mb/error_mb_2/error_mb_2_mb.gba");
static MISSING_MB_3: &[u8] = include_bytes!("../../default_mb/error_mb_3/error_mb_3_mb.gba");

/// The "`filename` not found" ROM for one of `mb_1.gba`..`mb_3.gba`.
pub fn missing_rom(filename: &str) -> Option<&'static [u8]> {
    match filename {
        "mb_1.gba" => Some(MISSING_MB_1),
        "mb_2.gba" => Some(MISSING_MB_2),
        "mb_3.gba" => Some(MISSING_MB_3),
        _ => None,
    }
}

// =============================================================================
// ROM IN FLASH AS A FILE
// =============================================================================

/// Lets [`upload`](super::upload) read a ROM straight from flash, the same
/// way it reads one from the SD card.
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gba::mock::MockGba;
    use crate::gba::upload;

    #[test]
    fn every_fallback_uploads() {
        let roms = [
            NO_SD,
            missing_rom("mb_1.gba").unwrap(),
            missing_rom("mb_2.gba").unwrap(),
            missing_rom("mb_3.gba").unwrap(),
        ];
        for rom in roms {
            let mut gba = MockGba::new();
            assert_eq!(upload(&mut gba, &mut RomSlice::new(rom)), Ok(()));
            assert_eq!(gba.header, rom[..0xC0]);
            assert_eq!(gba.program[..rom.len() - 0xC0], rom[0xC0..]);
        }
    }

    #[test]
    fn no_fallback_for_other_names() {
        assert_eq!(missing_rom("mb_4.gba"), None);
    }
}
