//! Firmware entry point for the mb_adv board.
//!
//! The protocol and storage code lives in the `mb_adv_firmware` library
//! (`src/lib.rs`), which also has the overview and pin map. This file only
//! wires it to the Pico's hardware.

#![no_std]
#![no_main]

mod utils;

use cortex_m::delay::Delay;
use embedded_hal::digital::v2::OutputPin;
use mb_adv_firmware::gba::{self, pio::GbaLink, UploadError};
use panic_halt as _;
use rp_pico::entry;
use rp_pico::hal::{
    clocks::init_clocks_and_plls, gpio::FunctionPio0, pac, pio::PIOExt, sio::Sio, timer::Timer,
    watchdog::Watchdog, Clock,
};

use utils::blink_error_and_halt;

/// Called by `cortex-m-rt` after reset.
#[entry]
fn main() -> ! {
    // =========================================================================
    // CORE SYSTEM INITIALIZATION
    // =========================================================================
    let mut pac = pac::Peripherals::take().unwrap();
    let core = pac::CorePeripherals::take().unwrap();
    let mut watchdog = Watchdog::new(pac.WATCHDOG);
    let sio = Sio::new(pac.SIO);

    // The Pico has a 12 MHz crystal; this brings the system clock up to 125 MHz.
    let clocks = init_clocks_and_plls(
        rp_pico::XOSC_CRYSTAL_FREQ,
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
    let timer = Timer::new(pac.TIMER, &mut pac.RESETS, &clocks);
    let pins = rp_pico::Pins::new(
        pac.IO_BANK0,
        pac.PADS_BANK0,
        sio.gpio_bank0,
        &mut pac.RESETS,
    );

    // =========================================================================
    // DIAGNOSTICS & SWITCH HARDWARE
    // =========================================================================
    let (mut status_led, target_filename) = crate::init_diagnostics_and_switches!(pins);

    // =========================================================================
    // STORAGE STACK (SPI & FATFS)
    // =========================================================================
    let fs = mb_adv_firmware::init_storage_stack!(pins, pac, clocks, timer);
    let root_dir = fs.root_dir();

    // =========================================================================
    // GBA MULTIBOOT LINK (PIO)
    // =========================================================================
    let (mut pio0, sm0, _, _, _) = pac.PIO0.split(&mut pac.RESETS);
    let mut link = GbaLink::new(
        &mut pio0,
        sm0,
        pins.gpio10.into_function::<FunctionPio0>().into_dyn_pin(),
        pins.gpio11.into_function::<FunctionPio0>().into_dyn_pin(),
        pins.gpio12.into_function::<FunctionPio0>().into_dyn_pin(),
        timer,
    );

    // =========================================================================
    // MAIN EXECUTION LOOP
    // =========================================================================
    loop {
        // Reopen the file on every attempt so each upload starts from offset 0.
        let Ok(mut rom) = root_dir.open_file(target_filename) else {
            blink_error_and_halt(&mut status_led, &mut delay);
        };

        match gba::upload(&mut link, &mut rom) {
            Ok(()) => {
                let _ = status_led.set_high();
                // Done. Nothing has interrupts enabled, so this sleeps for good.
                loop {
                    cortex_m::asm::wfi();
                }
            }
            Err(UploadError::NoGba | UploadError::Protocol | UploadError::CrcMismatch) => {
                // GBA not there yet, or the link glitched: just try again.
            }
            Err(
                UploadError::Fs
                | UploadError::TooSmall
                | UploadError::TooBig
                | UploadError::BadHeader,
            ) => {
                // Retrying won't fix a bad file.
                blink_error_and_halt(&mut status_led, &mut delay);
            }
        }
    }
}
