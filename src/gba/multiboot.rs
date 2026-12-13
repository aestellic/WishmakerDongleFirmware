//! GBA multiboot upload ("normal mode", 32-bit, single client).
//!
//! The BIOS of a GBA that is booted with no cartridge (or with START+SELECT
//! held) waits for a server to send it a program over the link port. This
//! module is that server. [`upload`] streams the ROM straight from a file, so
//! the image never has to fit in the Pico's RAM.
//!
//! # References
//!
//! - GBATEK, "BIOS Multi Boot (Single Game Pak)", for the protocol, the
//!   encryption and the CRC:
//!   <https://problemkaputt.de/gbatek.htm#biosmultibootsinglegamepak>
//! - GBATEK, "GBA Cartridge Header", for the header layout and checksum:
//!   <https://problemkaputt.de/gbatek.htm#gbacartridgeheader>
//! - tangrs/usb-gba-multiboot, a C version of the same protocol:
//!   <https://github.com/tangrs/usb-gba-multiboot>

use log::{debug, info, warn};

// =============================================================================
// PROTOCOL CONSTANTS
// =============================================================================

/// Size of the cartridge header. The program code starts right after it.
const HEADER_LEN: u32 = 0xC0;
/// Smallest image the BIOS accepts: the header plus at least 0x100 bytes.
const MIN_TOTAL: u32 = HEADER_LEN + 0x100;
/// Largest image the BIOS accepts: 256 KB, all of EWRAM.
const MAX_TOTAL: u32 = 0x4_0000;
/// Boot logo palette byte, `0x81 + color*0x10 + dir*0x08 + speed*0x02`.
const PALETTE: u8 = 0xD1;
/// CRC polynomial for normal mode (multiplay mode uses `0xA1C1`).
const CRC_POLY: u32 = 0xC37B;
/// Fixed XOR applied to every encrypted word in normal mode ("Kc" in GBATEK).
const FIXED_KEY_XOR: u32 = 0x4320_2F2F;
/// How long to wait, after the last word, for the GBA to be ready for the CRC.
/// A 256 KB image needs seconds, not milliseconds; see step 8 of [`upload`].
const CRC_READY_TIMEOUT_MS: u32 = 10_000;

// =============================================================================
// ERRORS & HARDWARE ABSTRACTION
// =============================================================================

/// Why an [`upload`] failed.
///
/// The first three are problems with the ROM and won't go away by retrying.
/// The last three are link problems and usually just mean "try again".
#[derive(Debug, PartialEq, Eq)]
pub enum UploadError {
    /// The image is smaller than the header plus 0x100 bytes.
    TooSmall,
    /// The image is larger than 256 KB.
    TooBig,
    /// The header is truncated or its checksum is wrong.
    BadHeader,
    /// No GBA answered the handshake.
    NoGba,
    /// The GBA gave an unexpected reply partway through.
    Protocol,
    /// The GBA's CRC didn't match ours at the end.
    CrcMismatch,
}

/// One 32-bit full-duplex exchange, plus a delay.
///
/// That's all the protocol needs from the hardware. See
/// [`GbaLink`](super::pio::GbaLink) for the RP2040 version.
pub trait Link {
    /// Shifts `tx` out to the GBA and returns the word it sent back at the
    /// same time.
    ///
    /// In 16-bit steps of the protocol the GBA's reply sits in the upper
    /// half, which is why callers often do `>> 16`.
    fn transfer(&mut self, tx: u32) -> u32;

    /// Blocks for `ms` milliseconds.
    fn delay_ms(&mut self, ms: u32);
}

// =============================================================================
// HELPERS
// =============================================================================

/// The little-endian 32-bit word at byte `offset` of `rom`. Bytes past the
/// end of the ROM read as zero, which is the padding the BIOS needs.
fn word_at(rom: &[u8], offset: usize) -> u32 {
    let mut word = [0u8; 4];
    if let Some(rest) = rom.get(offset..) {
        let n = rest.len().min(4);
        word[..n].copy_from_slice(&rest[..n]);
    }
    u32::from_le_bytes(word)
}

/// Checks the header complement byte at `0xBD` and the fixed `0x96` at `0xB2`.
///
/// The BIOS rejects a header that fails this, so we check before sending.
/// See [GBATEK](https://problemkaputt.de/gbatek.htm#gbacartridgeheader).
fn header_checksum_ok(header: &[u8; HEADER_LEN as usize]) -> bool {
    // chk = -(sum of 0xA0..=0xBC) - 0x19
    let mut chk: u8 = 0;
    for &byte in &header[0xA0..=0xBC] {
        chk = chk.wrapping_sub(byte);
    }
    chk = chk.wrapping_sub(0x19);
    chk == header[0xBD] && header[0xB2] == 0x96
}

/// Folds one 32-bit word into the multiboot CRC: XOR it in, then 32
/// shift-right rounds with [`CRC_POLY`].
fn crc_step(mut crc: u32, data: u32) -> u32 {
    crc ^= data;
    for _ in 0..32 {
        let carry = crc & 1;
        crc >>= 1;
        if carry != 0 {
            crc ^= CRC_POLY;
        }
    }
    crc
}

/// Waits for a GBA in multiboot mode and does the recognition handshake.
///
/// Gives up with [`UploadError::NoGba`] after roughly 200 tries.
fn find_gba<L: Link>(link: &mut L) -> Result<(), UploadError> {
    let mut reply = 0;
    for attempt in 0..200 {
        let mut hits = 0u8;
        for _ in 0..200 {
            // 0x6202 is the server's poll: 0x62 means "looking for clients" and
            // bit 1 of the low nibble stands for client 1. A GBA waiting for
            // multiboot answers 0x7202 ("client 1 here") in the upper 16 bits.
            // We want 15 of those in a row.
            reply = link.transfer(0x6202);
            if (reply >> 16) as u16 == 0x7202 {
                hits += 1;
                if hits == 15 {
                    break;
                }
            } else {
                hits = 0;
                link.delay_ms(2);
            }
        }
        if hits == 15 {
            // 0x6102: "recognition ok", with bit 1 set for client 1.
            let ack = link.transfer(0x6102);
            if (ack >> 16) as u16 == 0x7202 {
                info!("GBA found");
                return Ok(());
            }
            warn!("GBA answered polls but not recognition ok: {:#010x}", ack);
        } else if attempt % 10 == 0 {
            // The last reply is the best clue when nothing works. SO has a
            // pull-down, so 0x00000000 means nothing is driving it at all.
            debug!("waiting for GBA, last reply {:#010x}", reply);
        }
        link.delay_ms(62); // GBATEK: wait about 1/16 s, then start over
    }
    Err(UploadError::NoGba)
}

/// How often to poll while waiting for a GBA to show up or go away. The link
/// isn't touched in between, so a game running on the GBA is left alone.
const IDLE_POLL_MS: u32 = 20;

/// Blocks until a GBA waiting for multiboot answers a poll.
///
/// This only listens; the transfer itself starts in [`upload`]. In between,
/// the firmware reads the switch, so it is only looked at once there's a 
/// GBA to send to.
pub fn wait_for_gba<L: Link>(link: &mut L) {
    let mut polls: u32 = 0;
    loop {
        let reply = link.transfer(0x6202);
        if (reply >> 16) as u16 == 0x7202 {
            return;
        }
        polls += 1;
        if polls.is_multiple_of(250) {
            // About every 5 s.
            debug!("waiting for a GBA, last reply {:#010x}", reply);
        }
        link.delay_ms(IDLE_POLL_MS);
    }
}

/// Blocks until the GBA stops answering polls for half a second, i.e. it is
/// running what we sent or has been switched off.
///
/// Called after each upload, so the next [`wait_for_gba`] waits for a new
/// GBA instead of finding the same one again.
pub fn wait_for_gba_to_leave<L: Link>(link: &mut L) {
    let quiet_polls_needed = 500 / IDLE_POLL_MS;
    let mut quiet_polls = 0;
    while quiet_polls < quiet_polls_needed {
        if (link.transfer(0x6202) >> 16) as u16 == 0x7202 {
            quiet_polls = 0;
        } else {
            quiet_polls += 1;
        }
        link.delay_ms(IDLE_POLL_MS);
    }
}

// =============================================================================
// UPLOAD
// =============================================================================

/// Sends the multiboot image in `rom` to the GBA on `link`.
///
/// `rom` is the whole ROM image, e.g. from `include_bytes!`, so nothing has
/// to be copied into RAM first. The image is padded with zeros so the part after the header is a multiple
/// of 16 bytes, which the BIOS requires.
///
/// It returns `Ok(())` once the GBA has confirmed the CRC and is running the
/// program. See [`UploadError`] for which errors are worth retrying.
///
/// The steps follow the "Multiboot Transfer Protocol" section of
/// [GBATEK](https://problemkaputt.de/gbatek.htm#biosmultibootsinglegamepak).
pub fn upload<L: Link>(link: &mut L, rom: &[u8]) -> Result<(), UploadError> {
    // --- 1. Inspect the ROM ---
    let size = rom.len() as u32;
    // Round the part after the header up to a multiple of 16.
    let total = HEADER_LEN + ((size.saturating_sub(HEADER_LEN) + 0xF) & !0xF);
    if total < MIN_TOTAL {
        warn!("ROM is {} bytes, the minimum is {}", size, MIN_TOTAL);
        return Err(UploadError::TooSmall);
    }
    if total > MAX_TOTAL {
        warn!("ROM is {} bytes, the maximum is {}", size, MAX_TOTAL);
        return Err(UploadError::TooBig);
    }

    let hdr = match rom.first_chunk::<{ HEADER_LEN as usize }>() {
        Some(hdr) if header_checksum_ok(hdr) => hdr,
        _ => {
            warn!("ROM header checksum is wrong, is this a multiboot ROM?");
            return Err(UploadError::BadHeader);
        }
    };
    info!(
        "ROM is {} bytes ({} with padding), waiting for GBA",
        size, total
    );

    // --- 2. Find the GBA ---
    find_gba(link)?;

    // --- 3. Send the 0xC0-byte header, 16 bits at a time (even in 32-bit mode) ---
    for i in 0..(HEADER_LEN as usize / 2) {
        let half = u16::from_le_bytes([hdr[2 * i], hdr[2 * i + 1]]);
        link.transfer(half as u32); // the GBA just counts down 0x60..0x01
    }
    link.transfer(0x6200); // header done
    link.transfer(0x6202); // exchange client info again

    // --- 4. Palette, client data and handshake ---
    // Keep sending the palette until the GBA answers 0x73cc, where cc is a
    // random "client data" byte.
    let client_data = {
        let mut client_data = None;
        let mut reply = 0;
        for _ in 0..1000 {
            reply = (link.transfer(0x6300 | PALETTE as u32) >> 16) as u16;
            if reply >> 8 == 0x73 {
                client_data = Some((reply & 0xFF) as u8);
                break;
            }
            link.delay_ms(1);
        }
        client_data.ok_or_else(|| {
            warn!(
                "no answer to the palette after the header, last reply {:#06x}",
                reply
            );
            UploadError::Protocol
        })?
    };
    debug!("header sent, client data {:#04x}", client_data);
    // hh = 0x11 + client data of clients 1..3. clients 2 and 3 aren't there,
    // so they count as 0xFF.
    let handshake = 0x11u8
        .wrapping_add(client_data)
        .wrapping_add(0xFF)
        .wrapping_add(0xFF);
    link.transfer(0x6400 | handshake as u32);
    link.delay_ms(70); // the BIOS needs about 1/16 s here

    // --- 5. Length info. The GBA answers 0x73rr with a random byte rr ---
    let len_info = ((total - HEADER_LEN) / 4 - 0x34) as u16;
    let reply = link.transfer(len_info as u32);
    if (reply >> 24) as u8 != 0x73 {
        warn!("unexpected answer to the length info: {:#010x}", reply);
        return Err(UploadError::Protocol);
    }
    let random = ((reply >> 16) & 0xFF) as u8;
    debug!("sending {} bytes of program", total - HEADER_LEN);

    // --- 6. Set up the CRC and the key stream (normal mode values) ---
    let mut crc: u32 = 0xC387;
    // GBATEK writes these as dword(pp,cc,cc,cc) and dword(hh,rr,rr,rr), with
    // the two missing clients as 0xFF. Same layout as zaksabeast's original
    // Portable-Pico-Multibooter, which works on hardware.
    let mut key: u32 = 0xFFFF_0000 | ((client_data as u32) << 8) | PALETTE as u32;
    let crc_final: u32 = 0xFFFF_0000 | ((random as u32) << 8) | handshake as u32;

    // --- 7. Stream the program, encrypting each word ---
    let mut ptr: u32 = HEADER_LEN; // byte offset into the image
    while ptr < total {
        // Zero padding past the end of the ROM, so `total` is always reached.
        let data = word_at(rom, ptr as usize);
        crc = crc_step(crc, data); // the CRC covers the plain data
        key = key.wrapping_mul(0x6F64_6573).wrapping_add(1);
        // The word lands at 0x02000000 + ptr in GBA RAM, and its
        // negated address is part of the encryption.
        let enc = data ^ 0u32.wrapping_sub(0x0200_0000).wrapping_sub(ptr) ^ key ^ FIXED_KEY_XOR;
        link.transfer(enc);
        ptr += 4;
    }

    // --- 8. Finish: compare CRCs ---
    crc = crc_step(crc, crc_final) & 0xFFFF;
    link.transfer(0x0065); // "main block done, ask for CRC"
    // 0x0074 means the GBA is still busy, 0x0075 means it's ready. The BIOS
    // keeps answering 0x0074 for a while after the last word, and that time
    // grows with the size of the image: a fixed budget of a few hundred ms
    // (the old 10,000 back-to-back polls) was enough for a small ROM but
    // made every large one fail. So wait by the clock, polling once a
    // millisecond, and give up only after CRC_READY_TIMEOUT_MS.
    let mut waited_ms: u32 = 0;
    loop {
        let reply = (link.transfer(0x0065) >> 16) as u16;
        if reply == 0x0075 {
            debug!("GBA ready for the CRC after about {} ms", waited_ms);
            break;
        }
        if waited_ms >= CRC_READY_TIMEOUT_MS {
            warn!(
                "GBA never got ready for the CRC (waited {} ms), last reply {:#06x}",
                waited_ms, reply
            );
            return Err(UploadError::Protocol);
        }
        link.delay_ms(1);
        waited_ms += 1;
    }
    link.transfer(0x0066); // "CRC follows"
    let gba_crc = (link.transfer(crc) >> 16) as u16; // the GBA answers with its own CRC
    if gba_crc as u32 == crc {
        info!("upload done, CRC {:#06x}", crc);
        Ok(())
    } else {
        warn!("CRC mismatch: ours {:#06x}, GBA's {:#06x}", crc, gba_crc);
        Err(UploadError::CrcMismatch)
    }
}
