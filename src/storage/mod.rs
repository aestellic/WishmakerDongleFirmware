//! microSD card storage: SPI bus, then the SD block driver, then FAT.
//!
//! ```text
//! fatfs::FileSystem            FAT12/16/32, files and directories
//!         |
//! SdCardFatfsBridge            byte stream <-> 512-byte blocks
//!         |
//! embedded_sdmmc::SdCard       SD protocol over SPI (block driver only)
//!         |
//! PioSpi                       SPI on PIO1: GP5 CS, GP6 SCK, GP20 MOSI, GP7 MISO
//! ```
//!
//! `embedded-sdmmc` has its own FAT implementation, but we don't use it. We
//! only use its block driver and let `rust-fatfs` handle the filesystem.
//!
//! The same card driver also backs the USB drive ([`usb_drive`]), which
//! hands the PC raw blocks and leaves the FAT to the PC.
//!
//! # References
//!
//! - `rust-fatfs`: <https://github.com/rafalh/rust-fatfs>
//! - `embedded-sdmmc` 0.7: <https://docs.rs/embedded-sdmmc/0.7.0/embedded_sdmmc/>
//! - SD Physical Layer Simplified Specification, SPI mode:
//!   <https://www.sdcard.org/downloads/pls/>

pub mod fatfs_disk;
// Pico only, for the same reason as `gba::pio`.
#[cfg(target_os = "none")]
pub mod pio_spi;
#[cfg(test)]
pub(crate) mod ram_disk;
mod scsi;
pub mod speed;
pub mod usb_drive;

use embedded_sdmmc::BlockDevice;
use fatfs::{FileSystem, FsOptions};

use fatfs_disk::{CardRef, SdCardFatfsBridge};

/// How many times to try waking the card up before giving up.
///
/// Each try takes about 0.3 s when no card answers. The library's default of
/// 50 meant a missing card took around 15 s to report, and a card that's
/// there almost always answers on the first or second try.
pub const ACQUIRE_RETRIES: u32 = 5;

/// A mounted SD card, borrowing the card driver.
pub type Fs<'a, D> = FileSystem<SdCardFatfsBridge<CardRef<'a, D>>>;

/// Why [`mount`] failed.
#[derive(Debug, PartialEq, Eq)]
pub enum MountError {
    /// No card answered: missing, badly seated, or not getting power.
    NoCard,
    /// A card answered, but there's no FAT filesystem on it.
    NotFat,
}

/// Wakes the card up and mounts its FAT filesystem.
///
/// Called once per GBA, so a card that was swapped or put in after power-on
/// is picked up. For an `SdCard`, call `mark_card_uninit()` first so it's
/// really initialised again. The reason for a failure is also logged.
pub fn mount<D: BlockDevice>(card: &D) -> Result<Fs<'_, D>, MountError> {
    // Asking for the size is what wakes the card up.
    match card.num_blocks() {
        Ok(blocks) => log::info!("SD card found, {} MB", blocks.0 / 2048),
        Err(e) => {
            log::error!("SD card not responding: {:?}", e);
            return Err(MountError::NoCard);
        }
    }

    FileSystem::new(SdCardFatfsBridge::new(CardRef(card)), FsOptions::new()).map_err(|e| {
        log::error!("can't mount the SD card: {:?}", e);
        MountError::NotFat
    })
}

/// An [`OutputPin`](embedded_hal_1::digital::OutputPin) that does nothing.
///
/// `embedded_sdmmc::SdCard` drives the real CS pin itself, but
/// [`ExclusiveDevice`](embedded_hal_bus::spi::ExclusiveDevice) still needs
/// one. See [`init_sd_card!`](crate::init_sd_card).
pub struct DummyCsPin;

impl embedded_hal_1::digital::ErrorType for DummyCsPin {
    type Error = core::convert::Infallible;
}

impl embedded_hal_1::digital::OutputPin for DummyCsPin {
    fn set_low(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }

    fn set_high(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
}

/// The card, as [`init_sd_card!`](crate::init_sd_card) builds it: the
/// driver behind a [`SpeedSwitch`](speed::SpeedSwitch).
#[cfg(target_os = "none")]
pub type SdCard = speed::SpeedSwitch<SdCardDriver>;

/// `embedded-sdmmc`'s card driver on our SPI.
#[cfg(target_os = "none")]
pub type SdCardDriver = embedded_sdmmc::SdCard<
    embedded_hal_bus::spi::ExclusiveDevice<
        pio_spi::PioSpi<rp_pico::hal::pio::SM0>,
        DummyCsPin,
        rp_pico::hal::Timer,
    >,
    rp_pico::hal::gpio::Pin<
        rp_pico::hal::gpio::bank0::Gpio5,
        rp_pico::hal::gpio::FunctionSioOutput,
        rp_pico::hal::gpio::PullDown,
    >,
    rp_pico::hal::Timer,
>;

#[cfg(target_os = "none")]
impl speed::ClockedCard for SdCardDriver {
    fn mark_card_uninit(&self) {
        embedded_sdmmc::SdCard::mark_card_uninit(self);
    }

    fn set_full_speed(&self, on: bool) {
        self.spi(|device| device.bus_mut().set_full_speed(on));
    }
}

/// Sets up the SD card's SPI on PIO1 and the card driver, and evaluates to
/// an [`SdCard`]. Nothing is sent to the card yet; [`mount`] does that.
///
/// It's a macro rather than a function because it takes single pins and
/// peripherals out of `pins` and `pac` without moving the whole structs.
///
/// Takes `pins` (`rp_pico::Pins`), `pac` (`pac::Peripherals`) and a `Timer`.
/// Uses GP5 (CS), GP6 (SCK), GP20 (MOSI, to the card's DI) and GP7 (MISO,
/// from the card's DO).
#[macro_export]
macro_rules! init_sd_card {
    ($pins:expr, $pac:expr, $timer:expr) => {{
        use embedded_hal::digital::v2::OutputPin;
        use embedded_hal_bus::spi::ExclusiveDevice;
        use embedded_sdmmc::{sdcard::AcquireOpts, SdCard};
        use rp_pico::hal::{
            gpio::{FunctionPio1, PullUp},
            pio::PIOExt,
        };
        use $crate::storage::{pio_spi::PioSpi, speed::SpeedSwitch, DummyCsPin, ACQUIRE_RETRIES};

        let mut spi_cs = $pins.gpio5.into_push_pull_output();
        let _ = spi_cs.set_high();

        // Starts at 400 kHz, the speed cards must be initialised at. The
        // SpeedSwitch below raises it once the card is awake.
        let (mut pio1, sm0, _, _, _) = $pac.PIO1.split(&mut $pac.RESETS);
        let spi = PioSpi::new(
            &mut pio1,
            sm0,
            $pins
                .gpio6
                .into_function::<FunctionPio1>()
                .into_pull_type::<PullUp>()
                .into_dyn_pin(),
            $pins
                .gpio20
                .into_function::<FunctionPio1>()
                .into_pull_type::<PullUp>()
                .into_dyn_pin(),
            $pins
                .gpio7
                .into_function::<FunctionPio1>()
                .into_pull_type::<PullUp>()
                .into_dyn_pin(),
        );

        // SdCard drives CS itself (it needs to clock with CS high during
        // init), so the SpiDevice gets a CS pin that does nothing.
        let spi_device = ExclusiveDevice::new(spi, DummyCsPin, $timer);
        let options = AcquireOpts {
            use_crc: true,
            acquire_retries: ACQUIRE_RETRIES,
        };
        SpeedSwitch::new(SdCard::new_with_options(
            spi_device, spi_cs, $timer, options,
        ))
    }};
}
