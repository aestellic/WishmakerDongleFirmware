#![no_std]
#![no_main]

mod gba; // GBA multiboot protocol (gba.rs) + PIO link driver (pio.rs)
mod storage; // Includes your fatfs_disk.rs module

use cortex_m::delay::Delay;
use embedded_hal::digital::v2::{InputPin, OutputPin};
use embedded_hal_bus::spi::ExclusiveDevice;
use embedded_sdmmc::SdCard;
use fugit::RateExtU32;
use gba::{pio::GbaLink, UploadError};
use panic_halt as _;
use rp_pico::entry;
use rp_pico::hal::{
    clocks::init_clocks_and_plls,
    gpio::{FunctionPio0, FunctionSpi},
    pac,
    pio::PIOExt,
    sio::Sio,
    spi::Spi,
    timer::Timer,
    watchdog::Watchdog,
    Clock,
};

/// Placeholder CS for the SpiDevice wrapper. `SdCard` drives the real CS pin
/// itself so it can clock bytes with CS deasserted, as the SD spec requires.
struct DummyCsPin;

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

/// Helper function to blink the LED 3 times and abort SPI transfer
fn blink_error_and_halt<PIN: OutputPin>(led: &mut PIN, delay: &mut Delay) -> ! {
    // If one or more of the files is not present, blink the led 3 times and don't try sending it over SPI[cite: 6]
    for _ in 0..3 {
        let _ = led.set_high();
        delay.delay_ms(150);
        let _ = led.set_low();
        delay.delay_ms(150);
    }
    loop {} // Halt execution to safely prevent SPI transmission
}

#[entry]
fn main() -> ! {
    let mut pac = pac::Peripherals::take().unwrap();
    let core = pac::CorePeripherals::take().unwrap();
    let mut watchdog = Watchdog::new(pac.WATCHDOG);
    let sio = Sio::new(pac.SIO);

    let clocks = init_clocks_and_plls(
        12_000_000,
        pac.XOSC,
        pac.CLOCKS,
        pac.PLL_SYS,
        pac.PLL_USB,
        &mut pac.RESETS,
        &mut watchdog,
    )
    .ok()
    .unwrap();

    let mut delay = Delay::new(core.SYST, clocks.system_clock.freq().to_Hz());

    let pins = rp_pico::Pins::new(
        pac.IO_BANK0,
        pac.PADS_BANK0,
        sio.gpio_bank0,
        &mut pac.RESETS,
    );

    let mut status_led = pins.led.into_push_pull_output();
    let _ = status_led.set_low();

    // 1. SP3T Switch polling to determine the payload file
    let sw_pos1 = pins.gpio14.into_pull_up_input();
    let sw_pos2 = pins.gpio15.into_pull_up_input();

    // The user will be instructed to copy up to three files onto the drive, labeled mb_1.gba, mb_2.gba, and mb_3.gba[cite: 6]
    let target_filename = if sw_pos1.is_low().unwrap_or(false) {
        "mb_1.gba"
    } else if sw_pos2.is_low().unwrap_or(false) {
        "mb_2.gba"
    } else {
        "mb_3.gba"
    };

    // 2. Hardware SPI0 Initialization for the MicroSD Card
    let spi_miso = pins.gpio4.into_function::<FunctionSpi>();
    let mut spi_cs = pins.gpio5.into_push_pull_output();
    let spi_sclk = pins.gpio6.into_function::<FunctionSpi>();
    let spi_mosi = pins.gpio7.into_function::<FunctionSpi>();
    let _ = spi_cs.set_high();

    let spi = Spi::<_, _, _, 8>::new(pac.SPI0, (spi_mosi, spi_miso, spi_sclk));
    let spi = spi.init(
        &mut pac.RESETS,
        clocks.peripheral_clock.freq(),
        400_000u32.Hz(),
        &embedded_hal::spi::MODE_0,
    );

    // 3. Storage Stack Initialization
    let timer = Timer::new(pac.TIMER, &mut pac.RESETS, &clocks);
    let spi_device = ExclusiveDevice::new(spi, DummyCsPin, timer).unwrap();
    let sd_card = SdCard::new(spi_device, spi_cs, timer);

    // Initialize the FAT file system over our custom 512-byte bridge
    let fs = storage::mount_fatfs(sd_card).unwrap();
    let root_dir = fs.root_dir();

    // 4. GBA link port on PIO0
    // TODO: confirm these GPIOs against the current PCB revision.
    let (mut pio0, sm0, _, _, _) = pac.PIO0.split(&mut pac.RESETS);
    let mut link = GbaLink::new(
        &mut pio0,
        sm0,
        pins.gpio10.into_function::<FunctionPio0>().into_dyn_pin(), // SC
        pins.gpio11.into_function::<FunctionPio0>().into_dyn_pin(), // GBA SI (Pico -> GBA)
        pins.gpio12.into_function::<FunctionPio0>().into_dyn_pin(), // GBA SO (GBA -> Pico)
        timer,
    );

    // 5. Stream the selected ROM to the GBA, retrying until a console accepts it
    loop {
        // If the file is not present, blink the led 3 times and don't try sending it[cite: 6]
        let Ok(mut rom) = root_dir.open_file(target_filename) else {
            blink_error_and_halt(&mut status_led, &mut delay);
        };

        match gba::upload(&mut link, &mut rom) {
            Ok(()) => {
                let _ = status_led.set_high(); // solid LED: game booted
                loop {}
            }
            // No console yet, or a transfer glitch: start over
            Err(UploadError::NoGba | UploadError::Protocol | UploadError::CrcMismatch) => {}
            // Unreadable, malformed, or over the 256 KB limit: retrying won't help
            Err(UploadError::Fs | UploadError::TooSmall | UploadError::TooBig | UploadError::BadHeader) => {
                blink_error_and_halt(&mut status_led, &mut delay);
            }
        }
    }
}
