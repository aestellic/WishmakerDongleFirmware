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

/// An [`OutputPin`](embedded_hal_1::digital::OutputPin) that does nothing.
///
/// `embedded_sdmmc::SdCard` drives the real CS pin itself, but
/// [`ExclusiveDevice`](embedded_hal_bus::spi::ExclusiveDevice) still needs
/// one. See [`init_storage_stack!`](crate::init_storage_stack).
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

/// Sets up the SD card's SPI on PIO1, the card and the FAT filesystem, and
/// evaluates to a `Result<fatfs::FileSystem, fatfs::Error<()>>`.
///
/// It's a macro rather than a function so the long HAL type of the SPI/SD
/// stack never has to be written out in `main.rs`.
///
/// Takes `pins` (`rp_pico::Pins`), `pac` (`pac::Peripherals`) and a `Timer`.
/// Uses GP5 (CS), GP6 (SCK), GP20 (MOSI, to the card's DI) and GP7 (MISO,
/// from the card's DO).
///
/// Fails if the card doesn't answer or holds no FAT filesystem. The reason
/// is logged.
#[macro_export]
macro_rules! init_storage_stack {
    ($pins:expr, $pac:expr, $timer:expr) => {{
        use embedded_hal::digital::v2::OutputPin;
        use embedded_hal_bus::spi::ExclusiveDevice;
        use embedded_sdmmc::SdCard;
        use fatfs::{FileSystem, FsOptions};
        use rp_pico::hal::{
            gpio::{FunctionPio1, PullUp},
            pio::PIOExt,
        };
        use $crate::storage::{fatfs_disk::SdCardFatfsBridge, pio_spi::PioSpi, DummyCsPin};

        let mut spi_cs = $pins.gpio5.into_push_pull_output();
        let _ = spi_cs.set_high();

        // Runs at 400 kHz, the speed cards must be initialised at. We stay at
        // that speed afterwards too, which is slow but fine for ROMs up to
        // 256 KB.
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
        let sd_card = SdCard::new(spi_device, spi_cs, $timer);

        // The card is only initialised on first use, so ask for its size now
        // to find out early whether it's there at all.
        match sd_card.num_bytes() {
            Ok(bytes) => log::info!("SD card found, {} MB", bytes / (1024 * 1024)),
            Err(e) => log::error!("SD card not responding: {:?}", e),
        }

        FileSystem::new(SdCardFatfsBridge::new(sd_card), FsOptions::new())
    }};
}
