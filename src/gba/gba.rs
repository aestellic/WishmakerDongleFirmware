use fatfs::{Read, Seek, SeekFrom};

const HEADER_LEN: u32 = 0xC0; // ROM header; the main program starts after it
const MIN_TOTAL: u32 = 0xC0 + 0x100; // protocol minimum: 0x100 bytes after the header
const MAX_TOTAL: u32 = 0x4_0000; // 256 KB: all of EWRAM
const PALETTE: u8 = 0xD1; // boot-logo animation colour/speed (0x81+color*0x10+...)
const GBATEK_GENERATOR_CONST: u32 = 0xC37B; // CRC XOR mask for normal mode
const FIXED_KEY_XOR: u32 = 0x4320_2F2F; // fixed key xor

#[derive(Debug)]
pub enum UploadError {
    Fs,
    TooSmall,
    TooBig,
    BadHeader,
    NoGba,
    Protocol,
    CrcMismatch,
}

// Hardware abstraction: one 32-bit full-duplex exchange, and a delay.
// The protocol code below doesn't know it's running on an RP2040.
pub trait Link {
    fn transfer(&mut self, tx: u32) -> u32;
    fn delay_ms(&mut self, ms: u32);
}

// Fill `buf` from the file, looping because read() may return short counts.
fn read_full<R: Read>(read_var: &mut R, buf: &mut [u8]) -> Result<usize, UploadError> {
    let mut total_bytes_read = 0;
    while total_bytes_read < buf.len() {
        let bytes_received = read_var
            .read(&mut buf[total_bytes_read..])
            .map_err(|_| UploadError::Fs)?;
        if bytes_received == 0 {
            break;
        } // end of file
        total_bytes_read += bytes_received;
    }
    Ok(total_bytes_read)
}

// The BIOS rejects headers with a bad checksum, so check before sending.
fn header_checksum_verification(header: &[u8; HEADER_LEN as usize]) -> bool {
    let mut check_var: u8 = 0;
    for &current_bytes in &header[0xA0..=0xBC] {
        check_var = check_var.wrapping_sub(current_bytes);
    } // complement check over title..version
    check_var = check_var.wrapping_sub(0x19);
    check_var == header[0xBD] && header[0xB2] == 0x96 // stored checksum matches, fixed byte is 0x96
}

// The multiboot checksum: xor in the word, then 32 shift-right rounds.
fn multiboot_crc_check(mut crc_check_var: u32, data: u32) -> u32 {
    crc_check_var ^= data;
    for _ in 0..32 {
        let carry = crc_check_var & 1; // bit shifted out
        crc_check_var >>= 1;
        if carry != 0 {
            crc_check_var ^= GBATEK_GENERATOR_CONST;
        } // normal-mode polynomial
    }
    crc_check_var
}

// Wait for a GBA in download mode and do the "recognition" handshake.
fn find_gba<L: Link>(link: &mut L) -> Result<(), UploadError> {
    for _ in 0..200 {
        let mut hits = 0u8;
        for _ in 0..200 {
            // Upper 16 bits of the reply are the slave's answer. We need 0x7202, 15 times in a row.
            // 0x6202 is a polling message: the high byte 0x62 marks it as a "search for slaves"
            // message, and the low nibble 2 has bit 1 set, which stands for slave number 1.
            let reply_var = (link.transfer(0x6202) >> 16) as u16;
            // 0x7202 is what a GBA in download mode answers: 0x72 means "I'm a slave",
            // and the 2 again marks slave 1.
            if reply_var == 0x7202 {
                hits += 1;
                if hits == 15 {
                    break;
                }
            } else {
                hits = 0;
                link.delay_ms(2);
            }
        }
        // 0x6102: "recognition ok", bit 1 set = we saw slave #1.
        if hits == 15 && (link.transfer(0x6102) >> 16) as u16 == 0x7202 {
            return Ok(());
        }
        link.delay_ms(62); // spec: wait ~1/16 s, then restart
    }
    Err(UploadError::NoGba)
}

// `rom` is any fatfs file: Read + Seek is all we need.
pub fn upload<L: Link, R: Read + Seek>(link: &mut L, rom: &mut R) -> Result<(), UploadError> {
    // --- 1. Inspect the file ---
    let size = rom.seek(SeekFrom::End(0)).map_err(|_| UploadError::Fs)? as u32; // file length
    rom.seek(SeekFrom::Start(0)).map_err(|_| UploadError::Fs)?; // rewind
    // The BIOS wants (length after header) as a multiple of 16: pad with zeros.
    let total = HEADER_LEN + ((size.saturating_sub(HEADER_LEN) + 0xF) & !0xF);
    if total < MIN_TOTAL {
        return Err(UploadError::TooSmall);
    }
    if total > MAX_TOTAL {
        return Err(UploadError::TooBig);
    }

    let mut hdr = [0u8; HEADER_LEN as usize];
    if read_full(rom, &mut hdr)? != hdr.len() || !header_checksum_verification(&hdr) {
        return Err(UploadError::BadHeader);
    } // file cursor is now at 0xC0

    // --- 2. Find the GBA ---
    find_gba(link)?;

    // --- 3. Send the 0xC0-byte header, 16 bits at a time (even in 32-bit mode) ---
    for counter in 0..(HEADER_LEN as usize / 2) {
        let half = u16::from_le_bytes([hdr[2 * counter], hdr[2 * counter + 1]]);
        link.transfer(half as u32); // replies just count down 0x60..0x01
    }
    link.transfer(0x6200); // header complete
    link.transfer(0x6202); // exchange slave info again

    // --- 4. Palette / client data / handshake ---
    let gba_reply_lower_byte = {
        let mut gba_reply_lower_byte = None;
        for _ in 0..1000 {
            let gba_reply_higher_byte = (link.transfer(0x6300 | PALETTE as u32) >> 16) as u16;
            if gba_reply_higher_byte >> 8 == 0x73 {
                gba_reply_lower_byte = Some((gba_reply_higher_byte & 0xFF) as u8);
                break;
            } // slave should reply: 0x73CC
            link.delay_ms(1);
        }
        gba_reply_lower_byte.ok_or(UploadError::Protocol)? // random "client data" from the GBA
    };
    // Handshake byte: 0x11 + client data of slaves 1..3 (missing slaves count as 0xFF).
    let handshake_byte = 0x11u8
        .wrapping_add(gba_reply_lower_byte)
        .wrapping_add(0xFF)
        .wrapping_add(0xFF);
    link.transfer(0x6400 | handshake_byte as u32);
    link.delay_ms(70); // BIOS waits ~1/16 s here

    // --- 5. Length info; the reply carries the GBA's random seed byte ---
    let len_info = ((total - HEADER_LEN) / 4 - 0x34) as u16;
    let reply = link.transfer(len_info as u32);
    if (reply >> 24) as u8 != 0x73 {
        return Err(UploadError::Protocol);
    }
    let rpi_pico_reply = ((reply >> 16) & 0xFF) as u8;

    // --- 6. Checksum and encryption state (normal mode constants) ---
    let mut checksum_value: u32 = 0xC387; // running checksum
    // NOTE: byte order of these two seeds follows my reading of GBATEK's
    // dword(pp,cc,cc,cc) and dword(hh,rr,rr,rr) with the two missing slaves as 0xFF.
    // If the CRC check at the end fails, swap the byte order here first.
    let mut generator_seed: u32 =
        0xFFFF_0000 | ((gba_reply_lower_byte as u32) << 8) | PALETTE as u32; // key generator
    let checksum_finaliser: u32 =
        0xFFFF_0000 | ((rpi_pico_reply as u32) << 8) | handshake_byte as u32; // checksum finaliser

    // --- 7. Stream the program from the file, encrypting each word ---
    let mut ptr: u32 = HEADER_LEN; // byte offset in the image
    let mut chunk = [0u8; 512]; // small read buffer; the file never sits fully in RAM
    while ptr < total {
        let want = ((total - ptr) as usize).min(chunk.len());
        let total_bytes_read = read_full(rom, &mut chunk[..want])?;
        chunk[total_bytes_read..want].fill(0); // zero-pad past the end of the file
        for word in chunk[..want].chunks_exact(4) {
            let data = u32::from_le_bytes([word[0], word[1], word[2], word[3]]);
            checksum_value = multiboot_crc_check(checksum_value, data); // checksum the plain word
            generator_seed = generator_seed.wrapping_mul(0x6F64_6573).wrapping_add(1); // advance key stream
            // The word's destination address in GBA RAM is 0x02000000 + ptr.
            let enc = data
                ^ 0u32.wrapping_sub(0x0200_0000).wrapping_sub(ptr) // -0x2000000 - ptr
                ^ generator_seed
                ^ FIXED_KEY_XOR;
            link.transfer(enc);
            ptr += 4;
        }
    }

    // --- 8. Finish: checksum exchange ---
    checksum_value = multiboot_crc_check(checksum_value, checksum_finaliser); // fold in the finaliser
    let crc = (checksum_value & 0xFFFF) as u32;
    link.transfer(0x0065); // "main block done, request CRC"
    let mut ready = false;
    for _ in 0..10_000 {
        if (link.transfer(0x0065) >> 16) as u16 == 0x0075 {
            ready = true;
            break;
        } // 0x0074 = still busy
    }
    if !ready {
        return Err(UploadError::Protocol);
    }
    link.transfer(0x0066); // "CRC follows"
    let slave_crc = (link.transfer(crc) >> 16) as u16; // GBA answers with its own CRC
    if slave_crc as u32 == crc {
        Ok(())
    } else {
        Err(UploadError::CrcMismatch)
    }
}