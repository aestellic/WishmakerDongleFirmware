//! The SD card as a USB drive: USB Mass Storage, Bulk-Only Transport.
//!
//! Every command from the PC goes the same way over the two bulk
//! endpoints:
//!
//! 1. the PC sends a 31-byte Command Block Wrapper (CBW) with a SCSI command,
//! 2. the data, if any, goes one way or the other in 64-byte packets,
//! 3. we send a 13-byte Command Status Wrapper (CSW).
//!
//! [`UsbDrive`] runs that sequence, and `scsi.rs` next to it works out what
//! each command means and who has the card. Blocks are read from and written
//! to the card one at a time while the data moves, so nothing bigger than
//! one block is kept in RAM.
//!
//! The USB side is behind the [`BulkPipe`] trait, so all of this runs in the
//! unit tests without a Pico. `src/usb.rs` has the USB class around it.
//!
//! # References
//!
//! - USB Mass Storage Class, Bulk-Only Transport, rev 1.0:
//!   <https://www.usb.org/sites/default/files/usbmassbulk_10.pdf>
//! - USB Mass Storage Class Specification Overview:
//!   <https://www.usb.org/sites/default/files/Mass_Storage_Specification_Overview_v1.4_2-19-2010.pdf>

use core::slice;

use embedded_sdmmc::{Block, BlockDevice, BlockIdx};
use log::{error, warn};

use super::fatfs_disk::BLOCK_LEN;
use super::scsi::{Job, Scsi, Sense};

/// Bulk packet size at USB full speed.
pub const PACKET_LEN: usize = 64;

const CBW_SIGNATURE: [u8; 4] = *b"USBC";
const CSW_SIGNATURE: [u8; 4] = *b"USBS";
const CBW_LEN: usize = 31;

const STATUS_PASSED: u8 = 0;
const STATUS_FAILED: u8 = 1;
const STATUS_PHASE_ERROR: u8 = 2;

// =============================================================================
// USB SIDE
// =============================================================================

/// The drive's bulk IN and OUT endpoints.
pub trait BulkPipe {
    /// Takes the next packet from the PC, if one has arrived. Returns its
    /// length.
    fn read(&mut self, packet: &mut [u8; PACKET_LEN]) -> Option<usize>;
    /// Queues a packet for the PC. Returns false if the last one hasn't been
    /// picked up yet; try again later.
    fn write(&mut self, packet: &[u8]) -> bool;
    /// Stalls both endpoints, after a bad CBW.
    fn stall(&mut self);
}

/// A command from the PC.
struct Cbw {
    tag: u32,
    /// How many data bytes the PC expects to move.
    data_len: u32,
    /// True if the data goes to the PC.
    data_in: bool,
    /// The SCSI command, padded with zeros.
    cdb: [u8; 16],
}

impl Cbw {
    /// Checks and decodes a CBW (Bulk-Only Transport, 5.1 and 6.2.1).
    fn parse(packet: &[u8]) -> Option<Self> {
        if packet.len() != CBW_LEN || packet[..4] != CBW_SIGNATURE {
            return None;
        }
        let cdb_len = packet[14] as usize;
        if !(1..=16).contains(&cdb_len) {
            return None;
        }
        let mut cdb = [0; 16];
        cdb[..cdb_len].copy_from_slice(&packet[15..15 + cdb_len]);
        Some(Self {
            tag: u32::from_le_bytes([packet[4], packet[5], packet[6], packet[7]]),
            data_len: u32::from_le_bytes([packet[8], packet[9], packet[10], packet[11]]),
            data_in: packet[12] & 0x80 != 0,
            cdb,
        })
    }
}

// =============================================================================
// TRANSPORT
// =============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// Waiting for a CBW.
    Command,
    /// Sending data to the PC.
    DataIn,
    /// Receiving data from the PC.
    DataOut,
    /// Sending the CSW.
    Status,
    /// Got a bad CBW. The endpoints stay stalled until the PC resets us.
    Stalled,
}

/// The SD card as a USB Mass Storage device.
pub struct UsbDrive {
    scsi: Scsi,
    stage: Stage,
    tag: u32,
    data_len: u32,
    /// Bytes moved in the data stage so far.
    moved: u32,
    /// How many of those were real data rather than padding. The PC gets
    /// `data_len - real` as the residue in the CSW.
    real: u32,
    status: u8,
    job: Job,
    /// One block of data on its way through.
    block: Block,
    /// Data in: next byte of `block` to send, out of `len`. Data out: bytes
    /// of `block` filled so far.
    pos: usize,
    len: usize,
    /// `block` holds padding (or a short reply already counted in `real`).
    padding: bool,
}

impl Default for UsbDrive {
    fn default() -> Self {
        Self::new()
    }
}

impl UsbDrive {
    pub const fn new() -> Self {
        Self {
            scsi: Scsi::new(),
            stage: Stage::Command,
            tag: 0,
            data_len: 0,
            moved: 0,
            real: 0,
            status: STATUS_PASSED,
            job: Job::None,
            block: Block {
                contents: [0; BLOCK_LEN],
            },
            pos: 0,
            len: 0,
            padding: false,
        }
    }

    /// True while the PC has the card. The firmware must leave it alone.
    pub fn pc_has_card(&self) -> bool {
        self.scsi.pc_has_card()
    }

    /// The PC has set the USB device up (SET_CONFIGURATION).
    pub fn usb_configured(&mut self) {
        self.scsi.pc_connected();
    }

    /// The USB bus has gone quiet: the cable was pulled, or the PC is
    /// asleep. If the PC wakes up it gets the card back.
    pub fn usb_suspended(&mut self) {
        self.scsi.give_card_back("USB suspended");
    }

    /// USB bus reset. Whatever was going on is dropped, and the PC has to set
    /// the device up again before it gets the card.
    pub fn usb_reset(&mut self) {
        self.mass_storage_reset();
        self.scsi.pc_done("USB reset");
    }

    /// Bulk-Only Mass Storage Reset request: drop the current command and
    /// wait for a new CBW. The PC clears the endpoint stalls itself.
    pub fn mass_storage_reset(&mut self) {
        self.stage = Stage::Command;
        self.job = Job::None;
    }

    /// Moves things along as far as the endpoints allow. Call it whenever
    /// something happened on USB.
    ///
    /// `card` is `None` while the firmware has taken the card. A PC that
    /// doesn't have the card yet gets it here if `card` is `Some`.
    pub fn poll<P: BulkPipe, D: BlockDevice>(&mut self, pipe: &mut P, card: Option<&D>) {
        loop {
            let moved_on = match self.stage {
                Stage::Command => self.receive_command(pipe, card),
                Stage::DataIn => self.send_data(pipe, card),
                Stage::DataOut => self.receive_data(pipe, card),
                Stage::Status => self.send_status(pipe),
                Stage::Stalled => false,
            };
            if !moved_on {
                return;
            }
        }
    }

    fn receive_command<P: BulkPipe, D: BlockDevice>(
        &mut self,
        pipe: &mut P,
        card: Option<&D>,
    ) -> bool {
        let mut packet = [0; PACKET_LEN];
        let Some(n) = pipe.read(&mut packet) else {
            return false;
        };
        let Some(cbw) = Cbw::parse(&packet[..n]) else {
            warn!("USB drive: bad command block, waiting for a reset");
            pipe.stall();
            self.stage = Stage::Stalled;
            return false;
        };
        self.start(cbw, card);
        true
    }

    fn start<D: BlockDevice>(&mut self, cbw: Cbw, card: Option<&D>) {
        self.tag = cbw.tag;
        self.data_len = cbw.data_len;
        self.moved = 0;
        self.real = 0;
        self.pos = 0;
        self.len = 0;
        self.padding = false;

        let job = self.scsi.command(&cbw.cdb, &mut self.block.contents, card);
        self.status = if job.is_some() {
            STATUS_PASSED
        } else {
            STATUS_FAILED
        };
        self.job = job.unwrap_or(Job::None);

        // The PC must expect the transfer the command needs (the "thirteen
        // cases", Bulk-Only Transport 6.7). If not, it gets a phase error and
        // any data is padded or thrown away.
        let block_bytes = |count: u32| count as u64 * BLOCK_LEN as u64;
        let fits = match self.job {
            Job::None => true,
            Job::Reply(_) => cbw.data_in || cbw.data_len == 0,
            Job::Read { count, .. } => {
                block_bytes(count) == cbw.data_len as u64 && (cbw.data_in || count == 0)
            }
            Job::Write { count, .. } => {
                block_bytes(count) == cbw.data_len as u64 && (!cbw.data_in || count == 0)
            }
        };
        if !fits {
            warn!(
                "USB drive: command {:#04x} doesn't match the transfer the PC asked for",
                cbw.cdb[0]
            );
            self.status = STATUS_PHASE_ERROR;
            self.job = Job::None;
        }

        if let Job::Reply(n) = self.job {
            // Short replies go out padded to what the PC asked for, so every
            // packet but the last is full. The PC learns the real length
            // from the residue.
            self.block.contents[n..].fill(0);
            self.len = BLOCK_LEN;
            self.padding = true;
            self.real = (n as u32).min(cbw.data_len);
            self.job = Job::None;
        }

        self.stage = if cbw.data_len == 0 {
            Stage::Status
        } else if cbw.data_in {
            Stage::DataIn
        } else {
            Stage::DataOut
        };
    }

    fn send_data<P: BulkPipe, D: BlockDevice>(&mut self, pipe: &mut P, card: Option<&D>) -> bool {
        if self.pos == self.len {
            self.load_next(card);
        }
        let left = (self.data_len - self.moved) as usize;
        let n = PACKET_LEN.min(left).min(self.len - self.pos);
        if !pipe.write(&self.block.contents[self.pos..self.pos + n]) {
            return false;
        }
        self.pos += n;
        self.moved += n as u32;
        if !self.padding {
            self.real += n as u32;
        }
        if self.moved == self.data_len {
            self.stage = Stage::Status;
        }
        true
    }

    /// Fills `block` with the next block to send: from the card for a READ,
    /// zeros once there's nothing real left.
    fn load_next<D: BlockDevice>(&mut self, card: Option<&D>) {
        self.pos = 0;
        self.len = BLOCK_LEN;
        if let Job::Read { lba, count } = self.job {
            if count > 0 {
                let result = match card {
                    Some(card) => card
                        .read(slice::from_mut(&mut self.block), BlockIdx(lba), "usb")
                        .map_err(|e| error!("USB drive: reading block {} failed: {:?}", lba, e)),
                    None => Err(()),
                };
                match result {
                    Ok(()) => {
                        self.job = Job::Read {
                            lba: lba + 1,
                            count: count - 1,
                        };
                        self.padding = false;
                        return;
                    }
                    Err(()) => self.fail(Sense::READ_ERROR),
                }
            }
        }
        self.block.contents.fill(0);
        self.padding = true;
    }

    fn receive_data<P: BulkPipe, D: BlockDevice>(
        &mut self,
        pipe: &mut P,
        card: Option<&D>,
    ) -> bool {
        let mut packet = [0; PACKET_LEN];
        let Some(n) = pipe.read(&mut packet) else {
            return false;
        };
        let n = n.min((self.data_len - self.moved) as usize);
        self.moved += n as u32;

        let mut data = &packet[..n];
        while !data.is_empty() {
            let take = data.len().min(BLOCK_LEN - self.len);
            self.block.contents[self.len..self.len + take].copy_from_slice(&data[..take]);
            self.len += take;
            data = &data[take..];
            if self.len == BLOCK_LEN {
                self.len = 0;
                self.store_block(card);
            }
        }

        if self.moved == self.data_len {
            self.stage = Stage::Status;
        }
        true
    }

    /// Writes a block the PC sent to the card. Data after a failure, or for
    /// a command that doesn't write, is thrown away.
    fn store_block<D: BlockDevice>(&mut self, card: Option<&D>) {
        let Job::Write { lba, count } = self.job else {
            return;
        };
        if count == 0 {
            return;
        }
        let result = match card {
            Some(card) => card
                .write(slice::from_ref(&self.block), BlockIdx(lba))
                .map_err(|e| error!("USB drive: writing block {} failed: {:?}", lba, e)),
            None => Err(()),
        };
        match result {
            Ok(()) => {
                self.job = Job::Write {
                    lba: lba + 1,
                    count: count - 1,
                };
                self.real += BLOCK_LEN as u32;
            }
            Err(()) => self.fail(Sense::WRITE_ERROR),
        }
    }

    fn fail(&mut self, sense: Sense) {
        self.scsi.set_sense(sense);
        self.status = STATUS_FAILED;
        self.job = Job::None;
    }

    fn send_status<P: BulkPipe>(&mut self, pipe: &mut P) -> bool {
        let mut csw = [0; 13];
        csw[..4].copy_from_slice(&CSW_SIGNATURE);
        csw[4..8].copy_from_slice(&self.tag.to_le_bytes());
        csw[8..12].copy_from_slice(&(self.data_len - self.real).to_le_bytes());
        csw[12] = self.status;
        if !pipe.write(&csw) {
            return false;
        }
        self.stage = Stage::Command;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gba::mock::{test_rom, MockGba};
    use crate::storage::mount;
    use crate::storage::ram_disk::{card_with, RamDisk};
    use std::collections::VecDeque;

    /// The two bulk endpoints. Like on the Pico, only one IN packet can be
    /// waiting for the PC at a time.
    #[derive(Default)]
    struct Pipe {
        from_pc: VecDeque<Vec<u8>>,
        to_pc: Option<Vec<u8>>,
        stalled: bool,
    }

    impl BulkPipe for Pipe {
        fn read(&mut self, packet: &mut [u8; PACKET_LEN]) -> Option<usize> {
            if self.stalled {
                return None;
            }
            let data = self.from_pc.pop_front()?;
            packet[..data.len()].copy_from_slice(&data);
            Some(data.len())
        }

        fn write(&mut self, packet: &[u8]) -> bool {
            if self.stalled || self.to_pc.is_some() {
                return false;
            }
            self.to_pc = Some(packet.to_vec());
            true
        }

        fn stall(&mut self) {
            self.stalled = true;
        }
    }

    struct Reply {
        data: Vec<u8>,
        residue: u32,
        status: u8,
    }

    /// Plays the PC.
    struct Pc {
        drive: UsbDrive,
        pipe: Pipe,
        tag: u32,
    }

    impl Pc {
        /// A PC that has just set the device up.
        fn connected() -> Self {
            let mut pc = Self::not_connected();
            pc.drive.usb_configured();
            pc
        }

        fn not_connected() -> Self {
            Self {
                drive: UsbDrive::new(),
                pipe: Pipe::default(),
                tag: 0x1000,
            }
        }

        /// Sends a command and runs it through to the CSW, checking the
        /// transport rules on the way.
        fn command(
            &mut self,
            cdb: &[u8],
            data_len: u32,
            data_in: bool,
            data_out: &[u8],
            card: Option<&RamDisk>,
        ) -> Reply {
            self.tag += 1;
            let mut cbw = vec![0; CBW_LEN];
            cbw[..4].copy_from_slice(b"USBC");
            cbw[4..8].copy_from_slice(&self.tag.to_le_bytes());
            cbw[8..12].copy_from_slice(&data_len.to_le_bytes());
            cbw[12] = if data_in { 0x80 } else { 0 };
            cbw[14] = cdb.len() as u8;
            cbw[15..15 + cdb.len()].copy_from_slice(cdb);
            self.pipe.from_pc.push_back(cbw);
            for packet in data_out.chunks(PACKET_LEN) {
                self.pipe.from_pc.push_back(packet.to_vec());
            }

            let mut data = Vec::new();
            loop {
                self.drive.poll(&mut self.pipe, card);
                let packet = self.pipe.to_pc.take().expect("the drive is stuck");
                if data_in && data.len() < data_len as usize {
                    data.extend_from_slice(&packet);
                    // Only the last packet of the data may be short.
                    assert!(packet.len() == PACKET_LEN || data.len() == data_len as usize);
                    continue;
                }
                assert_eq!(packet.len(), 13);
                assert_eq!(&packet[..4], b"USBS");
                assert_eq!(packet[4..8], self.tag.to_le_bytes());
                assert!(self.pipe.from_pc.is_empty(), "data left over");
                return Reply {
                    data,
                    residue: u32::from_le_bytes(packet[8..12].try_into().unwrap()),
                    status: packet[12],
                };
            }
        }

        fn test_unit_ready(&mut self, card: Option<&RamDisk>) -> u8 {
            self.command(&[0x00; 6], 0, false, &[], card).status
        }

        fn sense(&mut self) -> Sense {
            let reply = self.command(&[0x03, 0, 0, 0, 18, 0], 18, true, &[], None);
            assert_eq!(reply.status, STATUS_PASSED);
            Sense {
                key: reply.data[2],
                asc: reply.data[12],
                ascq: reply.data[13],
            }
        }

        fn read(&mut self, lba: u32, count: u16, card: &RamDisk) -> Reply {
            let cdb = rw_cdb(0x28, lba, count);
            self.command(&cdb, count as u32 * 512, true, &[], Some(card))
        }

        fn write(&mut self, lba: u32, data: &[u8], card: &RamDisk) -> Reply {
            let count = (data.len() / 512) as u16;
            let cdb = rw_cdb(0x2A, lba, count);
            self.command(&cdb, data.len() as u32, false, data, Some(card))
        }

        fn eject(&mut self, card: Option<&RamDisk>) -> u8 {
            self.command(&[0x1B, 0, 0, 0, 0x02, 0], 0, false, &[], card)
                .status
        }

        /// Gets past the "medium changed" a PC sees when it gets the card.
        fn take_card(&mut self, card: &RamDisk) {
            assert_eq!(self.test_unit_ready(Some(card)), STATUS_FAILED);
            assert_eq!(self.sense(), Sense::MEDIUM_CHANGED);
            assert_eq!(self.test_unit_ready(Some(card)), STATUS_PASSED);
        }
    }

    fn rw_cdb(op: u8, lba: u32, count: u16) -> [u8; 10] {
        let mut cdb = [0; 10];
        cdb[0] = op;
        cdb[2..6].copy_from_slice(&lba.to_be_bytes());
        cdb[7..9].copy_from_slice(&count.to_be_bytes());
        cdb
    }

    fn pattern(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i * 7 % 251) as u8).collect()
    }

    #[test]
    fn inquiry_works_without_a_card() {
        let mut pc = Pc::not_connected();
        let reply = pc.command(&[0x12, 0, 0, 0, 36, 0], 36, true, &[], None);
        assert_eq!(reply.status, STATUS_PASSED);
        assert_eq!(reply.data[1], 0x80, "should be removable");
        assert_eq!(&reply.data[8..16], b"mb_adv  ");
        assert_eq!(reply.residue, 0);

        // Asking for more gets padding, and the residue says how much.
        let reply = pc.command(&[0x12, 0, 0, 0, 255, 0], 255, true, &[], None);
        assert_eq!(reply.data.len(), 255);
        assert_eq!(reply.residue, 255 - 36);
    }

    #[test]
    fn drive_is_empty_until_a_pc_sets_it_up() {
        let card = card_with(&[]);
        let mut pc = Pc::not_connected();
        assert_eq!(pc.test_unit_ready(Some(&card)), STATUS_FAILED);
        assert_eq!(pc.sense(), Sense::NO_MEDIUM);
        assert!(!pc.drive.pc_has_card());
    }

    #[test]
    fn pc_gets_the_card_and_is_told_it_changed() {
        let card = card_with(&[]);
        let mut pc = Pc::connected();
        pc.take_card(&card);
        assert!(pc.drive.pc_has_card());

        let cdb = [0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let reply = pc.command(&cdb, 8, true, &[], Some(&card));
        assert_eq!(reply.status, STATUS_PASSED);
        // Last block 4095, 512-byte blocks.
        assert_eq!(reply.data, [0, 0, 0x0F, 0xFF, 0, 0, 0x02, 0x00]);
    }

    #[test]
    fn read_blocks() {
        let card = card_with(&[("mb_1.gba", &test_rom(0x800))]);
        let mut pc = Pc::connected();
        pc.take_card(&card);

        let reply = pc.read(0, 3, &card);
        assert_eq!(reply.status, STATUS_PASSED);
        assert_eq!(reply.residue, 0);
        assert_eq!(reply.data, card.bytes(0..3 * 512));
    }

    #[test]
    fn write_blocks() {
        let card = RamDisk::new(64);
        let mut pc = Pc::connected();
        pc.take_card(&card);

        let data = pattern(2 * 512);
        let reply = pc.write(10, &data, &card);
        assert_eq!(reply.status, STATUS_PASSED);
        assert_eq!(reply.residue, 0);
        assert_eq!(card.writes.get(), 2);
        assert_eq!(card.bytes(10 * 512..12 * 512), data);
        assert_eq!(card.bytes(9 * 512..10 * 512), vec![0; 512]);
    }

    #[test]
    fn eject_hands_the_card_to_the_firmware() {
        let card = card_with(&[]);
        let mut pc = Pc::connected();
        pc.take_card(&card);

        // Start/stop without LoEj is only about power and changes nothing.
        let reply = pc.command(&[0x1B, 0, 0, 0, 0x00, 0], 0, false, &[], Some(&card));
        assert_eq!(reply.status, STATUS_PASSED);
        assert!(pc.drive.pc_has_card());

        assert_eq!(pc.eject(Some(&card)), STATUS_PASSED);
        assert!(!pc.drive.pc_has_card());
        assert_eq!(pc.test_unit_ready(Some(&card)), STATUS_FAILED);
        assert_eq!(pc.sense(), Sense::NO_MEDIUM);
    }

    #[test]
    fn pc_waits_while_the_firmware_has_the_card() {
        let card = card_with(&[]);
        let mut pc = Pc::connected();

        // The firmware is busy with a GBA: the PC sees an empty drive.
        assert_eq!(pc.test_unit_ready(None), STATUS_FAILED);
        assert_eq!(pc.sense(), Sense::NO_MEDIUM);
        assert!(!pc.drive.pc_has_card());

        // Once it's handed back, the PC gets it.
        pc.take_card(&card);
        assert!(pc.drive.pc_has_card());
    }

    #[test]
    fn no_card_in_the_slot() {
        let card = card_with(&[]);
        card.inserted.set(false);
        let mut pc = Pc::connected();
        assert_eq!(pc.test_unit_ready(Some(&card)), STATUS_FAILED);
        assert_eq!(pc.sense(), Sense::NO_MEDIUM);

        // It doesn't keep trying the card; that waits until the PC connects
        // again.
        card.inserted.set(true);
        assert_eq!(pc.test_unit_ready(Some(&card)), STATUS_FAILED);
        assert!(!pc.drive.pc_has_card());

        pc.drive.usb_reset();
        pc.drive.usb_configured();
        pc.take_card(&card);
    }

    #[test]
    fn suspend_gives_the_card_back_until_the_pc_wakes_up() {
        let card = card_with(&[]);
        let mut pc = Pc::connected();
        pc.take_card(&card);

        pc.drive.usb_suspended();
        assert!(!pc.drive.pc_has_card());

        // Awake again, it gets the card back and is told to re-read it.
        pc.take_card(&card);
    }

    #[test]
    fn usb_reset_forgets_the_pc() {
        let card = card_with(&[]);
        let mut pc = Pc::connected();
        pc.take_card(&card);

        pc.drive.usb_reset();
        assert!(!pc.drive.pc_has_card());
        assert_eq!(pc.test_unit_ready(Some(&card)), STATUS_FAILED);
        assert_eq!(pc.sense(), Sense::NO_MEDIUM);
    }

    #[test]
    fn reading_past_the_end_fails() {
        let card = card_with(&[]);
        let mut pc = Pc::connected();
        pc.take_card(&card);

        let reply = pc.read(4095, 2, &card);
        assert_eq!(reply.status, STATUS_FAILED);
        assert_eq!(reply.data, vec![0; 1024]);
        assert_eq!(reply.residue, 1024);
        assert_eq!(pc.sense(), Sense::LBA_OUT_OF_RANGE);
    }

    #[test]
    fn bad_block_is_a_read_error() {
        let card = card_with(&[]);
        card.bad_block.set(Some(1));
        let mut pc = Pc::connected();
        pc.take_card(&card);

        let reply = pc.read(0, 3, &card);
        assert_eq!(reply.status, STATUS_FAILED);
        assert_eq!(reply.data.len(), 3 * 512);
        assert_eq!(reply.data[..512], card.bytes(0..512));
        assert_eq!(reply.residue, 2 * 512);
        assert_eq!(pc.sense(), Sense::READ_ERROR);
    }

    #[test]
    fn unknown_command_and_short_replies() {
        let card = card_with(&[]);
        let mut pc = Pc::connected();
        pc.take_card(&card);

        let reply = pc.command(&[0xC7, 0, 0, 0, 0, 0], 0, false, &[], Some(&card));
        assert_eq!(reply.status, STATUS_FAILED);
        assert_eq!(pc.sense(), Sense::INVALID_COMMAND);

        // MODE SENSE(6) for all pages: only the 4-byte header comes back.
        let reply = pc.command(&[0x1A, 0, 0x3F, 0, 192, 0], 192, true, &[], Some(&card));
        assert_eq!(reply.status, STATUS_PASSED);
        assert_eq!(reply.data[..4], [3, 0, 0, 0]);
        assert_eq!(reply.residue, 192 - 4);
    }

    #[test]
    fn transfer_that_doesnt_match_the_command_is_a_phase_error() {
        let card = card_with(&[]);
        let mut pc = Pc::connected();
        pc.take_card(&card);

        // READ of two blocks, but the PC only expects one.
        let reply = pc.command(&rw_cdb(0x28, 0, 2), 512, true, &[], Some(&card));
        assert_eq!(reply.status, STATUS_PHASE_ERROR);

        // WRITE, but the PC wants to read. Nothing gets written.
        let writes = card.writes.get();
        let reply = pc.command(&rw_cdb(0x2A, 0, 1), 512, true, &[], Some(&card));
        assert_eq!(reply.status, STATUS_PHASE_ERROR);
        assert_eq!(card.writes.get(), writes);

        assert_eq!(pc.test_unit_ready(Some(&card)), STATUS_PASSED);
    }

    #[test]
    fn bad_command_block_stalls_until_reset() {
        let card = card_with(&[]);
        let mut pc = Pc::connected();
        pc.take_card(&card);

        pc.pipe.from_pc.push_back(vec![0xAA; CBW_LEN]);
        pc.drive.poll(&mut pc.pipe, Some(&card));
        assert!(pc.pipe.stalled);
        assert!(pc.pipe.to_pc.is_none());

        // Reset recovery: the class request, then the PC clears the stalls.
        pc.drive.mass_storage_reset();
        pc.pipe.stalled = false;
        assert_eq!(pc.test_unit_ready(Some(&card)), STATUS_PASSED);
    }

    #[test]
    fn pc_copies_a_rom_and_the_gba_gets_it() {
        let rom = test_rom(0x3456);
        // What the PC writes: a whole FAT volume with mb_1.gba on it.
        let image = card_with(&[("mb_1.gba", &rom)]);
        let card = RamDisk::new(4096);

        let mut pc = Pc::connected();
        pc.take_card(&card);
        for lba in (0..4096).step_by(64) {
            let data = image.bytes(lba * 512..(lba + 64) * 512);
            assert_eq!(pc.write(lba as u32, &data, &card).status, STATUS_PASSED);
        }
        assert_eq!(pc.eject(Some(&card)), STATUS_PASSED);
        assert!(!pc.drive.pc_has_card());

        // Now the firmware mounts it and sends the ROM.
        let fs = mount(&card).unwrap();
        let mut file = fs.root_dir().open_file("mb_1.gba").unwrap();
        let mut gba = MockGba::new();
        assert_eq!(crate::gba::upload(&mut gba, &mut file), Ok(()));
        assert_eq!(gba.program[..rom.len() - 0xC0], rom[0xC0..]);
    }
}
