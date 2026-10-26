//! Test helpers: a fake GBA and an in-memory file.
//!
//! [`MockGba`] plays the GBA side of the multiboot protocol as described in
//! GBATEK. It decrypts and checksums what it receives on its own (the CRC is
//! done bit by bit, like the original Portable-Pico-Multibooter), so it does
//! not just mirror `multiboot.rs`. Anything sent out of order makes it panic.

use std::collections::VecDeque;

use fatfs::{IoBase, Read, Seek, SeekFrom};

use super::Link;

/// Builds a `len`-byte ROM with a valid header and some non-trivial data.
pub fn test_rom(len: usize) -> Vec<u8> {
    let mut rom: Vec<u8> = (0..len).map(|i| (i * 7 + i / 251) as u8).collect();
    rom[0xB2] = 0x96;
    let sum = rom[0xA0..=0xBC].iter().fold(0u8, |a, &b| a.wrapping_add(b));
    rom[0xBD] = 0u8.wrapping_sub(sum).wrapping_sub(0x19);
    rom
}

// =============================================================================
// IN-MEMORY FILE
// =============================================================================

pub struct MemFile {
    data: Vec<u8>,
    pos: u64,
}

impl MemFile {
    pub fn new(data: Vec<u8>) -> Self {
        Self { data, pos: 0 }
    }
}

impl IoBase for MemFile {
    type Error = ();
}

impl Read for MemFile {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, Self::Error> {
        let start = (self.pos as usize).min(self.data.len());
        // Hand out at most 100 bytes per call to exercise short reads.
        let n = buf.len().min(self.data.len() - start).min(100);
        buf[..n].copy_from_slice(&self.data[start..start + n]);
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for MemFile {
    fn seek(&mut self, pos: SeekFrom) -> Result<u64, Self::Error> {
        self.pos = match pos {
            SeekFrom::Start(p) => p,
            SeekFrom::End(d) => (self.data.len() as i64 + d) as u64,
            SeekFrom::Current(d) => (self.pos as i64 + d) as u64,
        };
        Ok(self.pos)
    }
}

// =============================================================================
// FAKE GBA
// =============================================================================

#[derive(Debug, Clone, Copy, PartialEq)]
enum Phase {
    Search,
    Header(usize),
    HeaderEnd,
    SlaveInfo,
    Palette,
    Handshake,
    Length,
    Data,
    Finish,
    Crc,
    Done,
}

pub struct MockGba {
    phase: Phase,
    /// Polls to ignore before answering, as if the GBA was switched on late.
    /// `u32::MAX` means it never shows up.
    pub boot_delay: u32,
    /// How many `0x0065` polls to answer with "busy" before "ready".
    pub busy_polls: u32,
    /// Answer with a wrong CRC at the end.
    pub corrupt_crc: bool,
    /// Scripted answers to polls after the upload, one per poll: `true` means
    /// "slave 1 here". Once it runs out, the GBA stays quiet like a running
    /// program would.
    pub after_upload: VecDeque<bool>,
    pub client_data: u8,
    pub random: u8,

    /// Everything the GBA received.
    pub header: Vec<u8>,
    pub program: Vec<u8>,
    pub palette: Option<u8>,
    pub transfers: u32,
    /// Total time spent in `delay_ms`.
    pub elapsed_ms: u64,

    handshake: u8,
    program_len: usize,
    key: u32,
    crc: u32,
}

impl MockGba {
    pub fn new() -> Self {
        Self {
            phase: Phase::Search,
            boot_delay: 0,
            busy_polls: 0,
            corrupt_crc: false,
            after_upload: VecDeque::new(),
            client_data: 0x5A,
            random: 0xC3,
            header: Vec::new(),
            program: Vec::new(),
            palette: None,
            transfers: 0,
            elapsed_ms: 0,
            handshake: 0,
            program_len: 0,
            key: 0,
            crc: 0,
        }
    }

    pub fn finished(&self) -> bool {
        self.phase == Phase::Done
    }

    fn expect(&self, tx: u32, want: u32) {
        assert_eq!(tx, want, "unexpected {tx:#x} during {:?}", self.phase);
    }
}

fn crc_word(mut crc: u32, mut value: u32) -> u32 {
    for _ in 0..32 {
        let bit = (crc ^ value) & 1;
        crc >>= 1;
        if bit != 0 {
            crc ^= 0xC37B;
        }
        value >>= 1;
    }
    crc
}

impl Link for MockGba {
    fn transfer(&mut self, tx: u32) -> u32 {
        self.transfers += 1;

        let reply: u16 = match self.phase {
            Phase::Search => {
                if self.boot_delay > 0 {
                    self.boot_delay -= 1;
                    return 0;
                }
                match tx {
                    0x6202 => 0x7202,
                    0x6102 => {
                        self.phase = Phase::Header(0);
                        0x7202
                    }
                    _ => panic!("unexpected {tx:#x} while searching"),
                }
            }
            Phase::Header(n) => {
                assert!(tx <= 0xFFFF, "header is sent 16 bits at a time");
                self.header.extend_from_slice(&(tx as u16).to_le_bytes());
                self.phase = if n + 1 == 0x60 {
                    Phase::HeaderEnd
                } else {
                    Phase::Header(n + 1)
                };
                (((0x60 - n) << 8) | 0x02) as u16
            }
            Phase::HeaderEnd => {
                self.expect(tx, 0x6200);
                self.phase = Phase::SlaveInfo;
                0
            }
            Phase::SlaveInfo => {
                self.expect(tx, 0x6202);
                self.phase = Phase::Palette;
                0x7202
            }
            Phase::Palette => {
                self.expect(tx & 0xFF00, 0x6300);
                self.palette = Some(tx as u8);
                self.phase = Phase::Handshake;
                0x7300 | self.client_data as u16
            }
            Phase::Handshake => {
                self.expect(tx & 0xFF00, 0x6400);
                // 0x11 + client data of slaves 1..3, missing slaves count as 0xFF
                let want = 0x11u8.wrapping_add(self.client_data).wrapping_add(0xFE);
                self.expect(tx & 0xFF, want as u32);
                self.handshake = want;
                self.phase = Phase::Length;
                0x7300
            }
            Phase::Length => {
                assert!(tx <= 0xFFFF);
                self.program_len = ((tx as usize) + 0x34) * 4;
                self.key =
                    0xFFFF_0000 | (self.client_data as u32) << 8 | self.palette.unwrap() as u32;
                self.crc = 0xC387;
                self.phase = Phase::Data;
                0x7300 | self.random as u16
            }
            Phase::Data => {
                let ptr = 0xC0 + self.program.len() as u32;
                self.key = self.key.wrapping_mul(0x6F64_6573).wrapping_add(1);
                let data = tx ^ self.key ^ 0xFE00_0000u32.wrapping_sub(ptr) ^ 0x4320_2F2F;
                self.program.extend_from_slice(&data.to_le_bytes());
                self.crc = crc_word(self.crc, data);
                if self.program.len() == self.program_len {
                    self.phase = Phase::Finish;
                }
                ptr as u16
            }
            Phase::Finish => match tx {
                0x0065 if self.busy_polls > 0 => {
                    self.busy_polls -= 1;
                    0x0074
                }
                0x0065 => 0x0075,
                0x0066 => {
                    self.phase = Phase::Crc;
                    0x0075
                }
                _ => panic!("unexpected {tx:#x} after the program"),
            },
            Phase::Crc => {
                let fin = 0xFFFF_0000 | (self.random as u32) << 8 | self.handshake as u32;
                let crc = (crc_word(self.crc, fin) & 0xFFFF) as u16;
                self.phase = Phase::Done;
                if self.corrupt_crc {
                    crc ^ 1
                } else {
                    crc
                }
            }
            Phase::Done => {
                // Only polls are expected now.
                self.expect(tx, 0x6202);
                if self.after_upload.pop_front().unwrap_or(false) {
                    0x7202
                } else {
                    0
                }
            }
        };

        (reply as u32) << 16
    }

    fn delay_ms(&mut self, ms: u32) {
        self.elapsed_ms += ms as u64;
    }
}
