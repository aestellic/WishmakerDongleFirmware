//! Running the SD card at full speed once it's awake.
//!
//! A card has to be initialised with SCK at 400 kHz or less. After that it
//! takes up to 25 MHz in SPI mode. [`SpeedSwitch`] wraps the card driver and
//! sets the clock: slow whenever the card is (re)initialised, full speed for
//! everything after.
//!
//! If an access fails at full speed but works after waking the card up again
//! at 400 kHz, the wiring probably can't take the faster clock. The card then
//! stays at 400 kHz until the Pico is reset, and the log says so.
//!
//! # References
//!
//! - SD Physical Layer Simplified Specification, 4.2 (card initialisation)
//!   and 7 (SPI mode): <https://www.sdcard.org/downloads/pls/>

use core::cell::Cell;

use embedded_sdmmc::{Block, BlockCount, BlockDevice, BlockIdx};
use log::warn;

/// A card driver whose SPI clock can be changed.
pub trait ClockedCard: BlockDevice {
    /// Forgets the card, so the next access initialises it again.
    fn mark_card_uninit(&self);
    /// `true` for full speed, `false` for the 400 kHz init speed.
    fn set_full_speed(&self, on: bool);
}

/// Runs the card at full speed whenever it isn't being initialised.
pub struct SpeedSwitch<C> {
    card: C,
    /// The card has been initialised since the last
    /// [`mark_card_uninit`](Self::mark_card_uninit).
    awake: Cell<bool>,
    full_speed: Cell<bool>,
    /// Full speed failed where 400 kHz worked. Stays set until reset.
    too_fast: Cell<bool>,
}

impl<C: ClockedCard> SpeedSwitch<C> {
    /// Wraps `card` and puts it on the init speed.
    pub fn new(card: C) -> Self {
        card.set_full_speed(false);
        Self {
            card,
            awake: Cell::new(false),
            full_speed: Cell::new(false),
            too_fast: Cell::new(false),
        }
    }

    /// Forgets the card, so the next access wakes it up again at 400 kHz.
    /// Call it whenever the card may have been swapped.
    pub fn mark_card_uninit(&self) {
        self.card.mark_card_uninit();
        self.set_speed(false);
        self.awake.set(false);
    }

    fn set_speed(&self, full: bool) {
        if self.full_speed.get() != full {
            self.card.set_full_speed(full);
            self.full_speed.set(full);
        }
    }

    /// Initialises the card at 400 kHz if needed, then goes to full speed
    /// (unless `full` is false or that's been seen to fail).
    fn wake(&self, full: bool) -> Result<(), C::Error> {
        if !self.awake.get() {
            self.set_speed(false);
            // Any access wakes the card up; asking for the size is the
            // cheapest.
            self.card.num_blocks()?;
            self.awake.set(true);
        }
        self.set_speed(full && !self.too_fast.get());
        Ok(())
    }

    /// Runs `op` on the card, woken up and at full speed. If that fails,
    /// tries once more at 400 kHz from a fresh start.
    fn access<T>(&self, mut op: impl FnMut(&C) -> Result<T, C::Error>) -> Result<T, C::Error> {
        self.wake(true)?;
        let result = op(&self.card);
        if result.is_ok() || !self.full_speed.get() {
            return result;
        }

        self.mark_card_uninit();
        self.wake(false)?;
        let result = op(&self.card);
        if result.is_ok() {
            warn!("the SD card failed at full speed but works at 400 kHz, staying at 400 kHz");
            self.too_fast.set(true);
        }
        result
    }
}

impl<C: ClockedCard> BlockDevice for SpeedSwitch<C> {
    type Error = C::Error;

    fn read(&self, blocks: &mut [Block], start: BlockIdx, reason: &str) -> Result<(), C::Error> {
        self.access(|card| card.read(blocks, start, reason))
    }

    fn write(&self, blocks: &[Block], start: BlockIdx) -> Result<(), C::Error> {
        self.access(|card| card.write(blocks, start))
    }

    fn num_blocks(&self) -> Result<BlockCount, C::Error> {
        self.access(|card| card.num_blocks())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gba::mock::{test_rom, MockGba};
    use crate::storage::mount;
    use crate::storage::ram_disk::{card_with, RamDisk};
    use std::cell::RefCell;

    /// A card driver that wakes up on first access like `SdCard`, and
    /// remembers the clock speed every time it did.
    struct Clocked {
        disk: RamDisk,
        initialised: Cell<bool>,
        full_speed: Cell<bool>,
        /// The speed at each initialisation.
        inits: RefCell<Vec<bool>>,
        /// Every access after init at full speed, like bad wiring.
        fails_at_full_speed: Cell<bool>,
        accesses_at_full_speed: Cell<usize>,
    }

    impl Clocked {
        fn new(disk: RamDisk) -> Self {
            Self {
                disk,
                initialised: Cell::new(false),
                full_speed: Cell::new(true),
                inits: RefCell::new(Vec::new()),
                fails_at_full_speed: Cell::new(false),
                accesses_at_full_speed: Cell::new(0),
            }
        }

        fn check(&self) -> Result<(), ()> {
            if !self.initialised.get() {
                self.inits.borrow_mut().push(self.full_speed.get());
                self.disk.num_blocks()?;
                self.initialised.set(true);
            }
            if self.full_speed.get() {
                self.accesses_at_full_speed
                    .set(self.accesses_at_full_speed.get() + 1);
                if self.fails_at_full_speed.get() {
                    return Err(());
                }
            }
            Ok(())
        }
    }

    impl BlockDevice for Clocked {
        type Error = ();

        fn read(&self, blocks: &mut [Block], start: BlockIdx, reason: &str) -> Result<(), ()> {
            self.check()?;
            self.disk.read(blocks, start, reason)
        }

        fn write(&self, blocks: &[Block], start: BlockIdx) -> Result<(), ()> {
            self.check()?;
            self.disk.write(blocks, start)
        }

        fn num_blocks(&self) -> Result<BlockCount, ()> {
            self.check()?;
            self.disk.num_blocks()
        }
    }

    impl ClockedCard for Clocked {
        fn mark_card_uninit(&self) {
            self.initialised.set(false);
        }

        fn set_full_speed(&self, on: bool) {
            self.full_speed.set(on);
        }
    }

    fn read_block(card: &SpeedSwitch<Clocked>, idx: u32) -> Result<(), ()> {
        card.read(&mut [Block::new()], BlockIdx(idx), "test")
    }

    #[test]
    fn wakes_the_card_slowly_then_runs_at_full_speed() {
        let card = SpeedSwitch::new(Clocked::new(RamDisk::new(16)));
        assert!(!card.card.full_speed.get(), "should start slow");

        for i in 0..4 {
            read_block(&card, i).unwrap();
        }
        assert_eq!(*card.card.inits.borrow(), [false]);
        assert_eq!(card.card.accesses_at_full_speed.get(), 4);
    }

    #[test]
    fn goes_back_to_400_khz_for_every_new_card() {
        let card = SpeedSwitch::new(Clocked::new(RamDisk::new(16)));
        read_block(&card, 0).unwrap();

        card.mark_card_uninit();
        assert!(!card.card.full_speed.get());
        read_block(&card, 0).unwrap();
        card.mark_card_uninit();
        card.num_blocks().unwrap();

        assert_eq!(*card.card.inits.borrow(), [false, false, false]);
        assert!(card.card.full_speed.get());
    }

    #[test]
    fn missing_card_is_tried_slowly_again_next_time() {
        let disk = RamDisk::new(16);
        disk.inserted.set(false);
        let card = SpeedSwitch::new(Clocked::new(disk.clone()));
        assert!(card.num_blocks().is_err());
        assert!(!card.card.full_speed.get());

        disk.inserted.set(true);
        card.mark_card_uninit();
        read_block(&card, 0).unwrap();
        assert_eq!(*card.card.inits.borrow(), [false, false]);
        assert!(card.card.full_speed.get());
    }

    #[test]
    fn stays_at_400_khz_if_full_speed_fails() {
        let card = SpeedSwitch::new(Clocked::new(RamDisk::new(16)));
        card.card.fails_at_full_speed.set(true);

        // The first read fails at full speed, then works from a fresh start
        // at 400 kHz. Nobody above sees the failure.
        read_block(&card, 0).unwrap();
        assert_eq!(card.card.accesses_at_full_speed.get(), 1);

        // From then on, even after a new card, it never tries full speed.
        for i in 0..4 {
            read_block(&card, i).unwrap();
        }
        card.mark_card_uninit();
        card.write(&[Block::new()], BlockIdx(3)).unwrap();
        assert_eq!(card.card.accesses_at_full_speed.get(), 1);
        assert_eq!(*card.card.inits.borrow(), [false, false, false]);
    }

    #[test]
    fn card_pulled_out_doesnt_count_as_too_fast() {
        let disk = RamDisk::new(16);
        let card = SpeedSwitch::new(Clocked::new(disk.clone()));
        read_block(&card, 0).unwrap();

        // Fails at full speed and at 400 kHz: the card is gone, not too fast.
        disk.inserted.set(false);
        assert!(read_block(&card, 0).is_err());
        assert!(!card.too_fast.get());

        disk.inserted.set(true);
        card.mark_card_uninit();
        read_block(&card, 0).unwrap();
        assert!(card.card.full_speed.get());
    }

    #[test]
    fn upload_through_the_speed_switch() {
        let rom = test_rom(0x2345);
        let card = SpeedSwitch::new(Clocked::new(card_with(&[("mb_3.gba", &rom)])));
        card.mark_card_uninit();

        let fs = mount(&card).unwrap();
        let mut file = fs.root_dir().open_file("mb_3.gba").unwrap();
        let mut gba = MockGba::new();
        assert_eq!(crate::gba::upload(&mut gba, &mut file), Ok(()));
        assert_eq!(gba.program[..rom.len() - 0xC0], rom[0xC0..]);
        assert_eq!(*card.card.inits.borrow(), [false]);
        assert!(card.card.accesses_at_full_speed.get() > 10);
    }
}
