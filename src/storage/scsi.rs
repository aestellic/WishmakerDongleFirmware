//! The SCSI commands behind the USB drive, and who gets the SD card.
//!
//! USB Mass Storage carries SCSI commands. Only the handful a PC sends to a
//! plain card reader are answered here; Linux, Windows and macOS all get by
//! with these. Anything else fails with "invalid command", which hosts
//! expect from small devices.
//!
//! # Handing the card over
//!
//! The PC and the firmware must never use the card at the same time. The PC
//! keeps parts of the FAT in its own cache, and the firmware could read a
//! ROM the PC is halfway through writing. So the card belongs to one side at
//! a time:
//!
//! - When a PC sets the USB device up, it asks for the card. It gets it the
//!   next time it sends a command and the firmware isn't busy with a GBA.
//! - It gives the card back when the drive is ejected, when the USB bus goes
//!   quiet (cable pulled, PC asleep) or when the bus is reset.
//! - While the PC doesn't have the card it's told the drive is empty, like a
//!   card reader with no card in it. When it gets the card it's told the
//!   medium changed, so it reads the filesystem again from scratch.
//!
//! # References
//!
//! - SCSI Primary Commands (SPC-2) and Block Commands (SBC-2), T10:
//!   <https://www.t10.org/drafts.htm>
//! - Seagate SCSI Commands Reference Manual (more readable than the
//!   standards): <https://www.seagate.com/files/staticfiles/support/docs/manual/Interface%20manuals/100293068j.pdf>

use embedded_sdmmc::{BlockCount, BlockDevice};
use log::{info, warn};

use super::fatfs_disk::BLOCK_LEN;

// =============================================================================
// COMMANDS
// =============================================================================

const TEST_UNIT_READY: u8 = 0x00;
const REQUEST_SENSE: u8 = 0x03;
const INQUIRY: u8 = 0x12;
const MODE_SENSE_6: u8 = 0x1A;
const START_STOP_UNIT: u8 = 0x1B;
const PREVENT_ALLOW_MEDIUM_REMOVAL: u8 = 0x1E;
const READ_FORMAT_CAPACITIES: u8 = 0x23;
const READ_CAPACITY_10: u8 = 0x25;
const READ_10: u8 = 0x28;
const WRITE_10: u8 = 0x2A;
const VERIFY_10: u8 = 0x2F;
const SYNCHRONIZE_CACHE_10: u8 = 0x35;
const MODE_SENSE_10: u8 = 0x5A;

/// INQUIRY reply: a removable direct-access disk, SPC-2. The PC shows the
/// vendor and product, e.g. "mb_adv SD card USB Device" on Windows.
const INQUIRY_DATA: [u8; 36] = *b"\x00\x80\x04\x02\x1f\x00\x00\x00\
mb_adv  \
SD card         \
0.2 ";

/// What a command needs moved over USB once it's been accepted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Job {
    /// Nothing, just the status.
    None,
    /// The first `n` bytes of the reply buffer go to the PC.
    Reply(usize),
    /// `count` blocks from the card go to the PC, starting at `lba`.
    Read { lba: u32, count: u32 },
    /// `count` blocks come from the PC and are written to the card at `lba`.
    Write { lba: u32, count: u32 },
}

// =============================================================================
// SENSE DATA
// =============================================================================

/// Why the last command failed. The PC asks with REQUEST SENSE after every
/// failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sense {
    pub key: u8,
    pub asc: u8,
    pub ascq: u8,
}

impl Sense {
    pub const NONE: Self = Self::new(0x00, 0x00, 0x00);
    /// The drive is empty, or the firmware has the card right now.
    pub const NO_MEDIUM: Self = Self::new(0x02, 0x3A, 0x00);
    pub const READ_ERROR: Self = Self::new(0x03, 0x11, 0x00);
    pub const WRITE_ERROR: Self = Self::new(0x03, 0x0C, 0x00);
    pub const INVALID_COMMAND: Self = Self::new(0x05, 0x20, 0x00);
    pub const LBA_OUT_OF_RANGE: Self = Self::new(0x05, 0x21, 0x00);
    pub const INVALID_FIELD: Self = Self::new(0x05, 0x24, 0x00);
    /// "Not ready to ready change, medium may have changed": the PC just got
    /// the card and has to forget what it had cached.
    pub const MEDIUM_CHANGED: Self = Self::new(0x06, 0x28, 0x00);

    const fn new(key: u8, asc: u8, ascq: u8) -> Self {
        Self { key, asc, ascq }
    }

    /// Fixed-format sense data (SPC-2, 7.23.2).
    fn to_bytes(self) -> [u8; 18] {
        let mut data = [0; 18];
        data[0] = 0x70; // current error, fixed format
        data[2] = self.key;
        data[7] = 10; // additional sense length
        data[12] = self.asc;
        data[13] = self.ascq;
        data
    }
}

// =============================================================================
// COMMAND HANDLING
// =============================================================================

/// Answers SCSI commands and keeps track of who has the card.
pub(crate) struct Scsi {
    /// A PC is connected and hasn't ejected the drive.
    pc_wants_card: bool,
    /// The PC has the card. The firmware mustn't touch it while this is set.
    pc_has_card: bool,
    /// The PC got the card and hasn't been told yet.
    medium_changed: bool,
    /// Card size, read when the PC gets it.
    blocks: u32,
    sense: Sense,
}

impl Scsi {
    pub(crate) const fn new() -> Self {
        Self {
            pc_wants_card: false,
            pc_has_card: false,
            medium_changed: false,
            blocks: 0,
            sense: Sense::NONE,
        }
    }

    pub(crate) fn pc_has_card(&self) -> bool {
        self.pc_has_card
    }

    /// A PC has set the device up. It gets the card on its next command,
    /// unless the firmware is using it.
    pub(crate) fn pc_connected(&mut self) {
        self.pc_wants_card = true;
    }

    /// The PC gives the card back but will want it again, e.g. when it's
    /// asleep. `why` goes in the log.
    pub(crate) fn give_card_back(&mut self, why: &str) {
        if self.pc_has_card {
            info!("{}, the SD card is the firmware's again", why);
            self.pc_has_card = false;
        }
    }

    /// The PC is gone, or ejected the drive. It doesn't get the card again
    /// until it's connected again.
    pub(crate) fn pc_done(&mut self, why: &str) {
        self.give_card_back(why);
        self.pc_wants_card = false;
    }

    pub(crate) fn set_sense(&mut self, sense: Sense) {
        self.sense = sense;
    }

    /// Runs the command in `cdb`. A reply goes into `reply` (at least 36
    /// bytes). Returns what's left to transfer, or `None` if the command
    /// failed; the sense data then says why.
    pub(crate) fn command<D: BlockDevice>(
        &mut self,
        cdb: &[u8; 16],
        reply: &mut [u8],
        card: Option<&D>,
    ) -> Option<Job> {
        match self.run(cdb, reply, card) {
            Ok(job) => Some(job),
            Err(sense) => {
                self.sense = sense;
                None
            }
        }
    }

    fn run<D: BlockDevice>(
        &mut self,
        cdb: &[u8; 16],
        reply: &mut [u8],
        card: Option<&D>,
    ) -> Result<Job, Sense> {
        // These two work with or without a card, and don't use up a pending
        // "medium changed".
        match cdb[0] {
            INQUIRY => {
                // EVPD set asks for a vital product data page; we have none.
                if cdb[1] & 0x01 != 0 {
                    return Err(Sense::INVALID_FIELD);
                }
                return Ok(Job::Reply(put(reply, &INQUIRY_DATA, be16(cdb, 3))));
            }
            REQUEST_SENSE => {
                let data = self.sense.to_bytes();
                self.sense = Sense::NONE;
                return Ok(Job::Reply(put(reply, &data, cdb[4] as usize)));
            }
            _ => {}
        }

        self.take_card_if_wanted(card);
        if self.pc_has_card && self.medium_changed {
            self.medium_changed = false;
            return Err(Sense::MEDIUM_CHANGED);
        }

        match cdb[0] {
            START_STOP_UNIT => {
                self.start_stop(cdb[4]);
                Ok(Job::None)
            }
            // Asks us not to let the card be taken out. Nothing to do: the
            // firmware only takes it after an eject.
            PREVENT_ALLOW_MEDIUM_REMOVAL => Ok(Job::None),
            // Just the header: not write protected, no mode pages.
            MODE_SENSE_6 => Ok(Job::Reply(put(reply, &[3, 0, 0, 0], cdb[4] as usize))),
            MODE_SENSE_10 => Ok(Job::Reply(put(
                reply,
                &[0, 6, 0, 0, 0, 0, 0, 0],
                be16(cdb, 7),
            ))),
            TEST_UNIT_READY
            | VERIFY_10
            | SYNCHRONIZE_CACHE_10
            | READ_CAPACITY_10
            | READ_FORMAT_CAPACITIES
            | READ_10
            | WRITE_10 => self.media_command(cdb, reply),
            _ => Err(Sense::INVALID_COMMAND),
        }
    }

    /// Commands that need the card.
    fn media_command(&self, cdb: &[u8; 16], reply: &mut [u8]) -> Result<Job, Sense> {
        if !self.pc_has_card {
            return Err(Sense::NO_MEDIUM);
        }
        let block_len = (BLOCK_LEN as u32).to_be_bytes();

        match cdb[0] {
            // Every write goes straight to the card, so there's nothing to
            // verify or flush.
            TEST_UNIT_READY | VERIFY_10 | SYNCHRONIZE_CACHE_10 => Ok(Job::None),
            READ_CAPACITY_10 => {
                let mut data = [0; 8];
                data[..4].copy_from_slice(&self.blocks.saturating_sub(1).to_be_bytes());
                data[4..].copy_from_slice(&block_len);
                Ok(Job::Reply(put(reply, &data, data.len())))
            }
            // Windows asks for this. One "formatted media" descriptor.
            READ_FORMAT_CAPACITIES => {
                let mut data = [0, 0, 0, 8, 0, 0, 0, 0, 0x02, 0, 0, 0];
                data[4..8].copy_from_slice(&self.blocks.to_be_bytes());
                data[9..].copy_from_slice(&block_len[1..]);
                Ok(Job::Reply(put(reply, &data, be16(cdb, 7))))
            }
            _ => {
                let lba = u32::from_be_bytes([cdb[2], cdb[3], cdb[4], cdb[5]]);
                let count = be16(cdb, 7) as u32;
                if lba as u64 + count as u64 > self.blocks as u64 {
                    return Err(Sense::LBA_OUT_OF_RANGE);
                }
                Ok(if cdb[0] == READ_10 {
                    Job::Read { lba, count }
                } else {
                    Job::Write { lba, count }
                })
            }
        }
    }

    /// START STOP UNIT. Ejecting the drive on the PC sends this with LoEj
    /// set and Start clear, and that's what hands the card to the firmware.
    fn start_stop(&mut self, flags: u8) {
        let load_eject = flags & 0b10 != 0;
        let start = flags & 0b01 != 0;
        if !load_eject {
            // Only a power state change, which means nothing for a card.
            return;
        }
        if start {
            self.pc_wants_card = true;
        } else {
            self.pc_done("the PC ejected the drive");
        }
    }

    fn take_card_if_wanted<D: BlockDevice>(&mut self, card: Option<&D>) {
        if self.pc_has_card || !self.pc_wants_card {
            return;
        }
        // No card means the firmware is using it. The PC sees an empty
        // drive until it's handed back.
        let Some(card) = card else {
            return;
        };

        // Asking for the size is also what wakes the card up.
        match card.num_blocks() {
            Ok(BlockCount(blocks)) => {
                info!("the SD card is a USB drive now, {} MB", blocks / 2048);
                self.blocks = blocks;
                self.pc_has_card = true;
                self.medium_changed = true;
            }
            Err(e) => {
                // Don't keep trying: with no card, each try holds up the USB
                // interrupt for over a second. Plugging the USB cable in again
                // tries again.
                warn!("no SD card for the USB drive: {:?}", e);
                self.pc_wants_card = false;
            }
        }
    }
}

/// Copies as much of `data` into `reply` as the PC asked for (`alloc_len`).
fn put(reply: &mut [u8], data: &[u8], alloc_len: usize) -> usize {
    let n = data.len().min(alloc_len);
    reply[..n].copy_from_slice(&data[..n]);
    n
}

fn be16(cdb: &[u8; 16], at: usize) -> usize {
    u16::from_be_bytes([cdb[at], cdb[at + 1]]) as usize
}
