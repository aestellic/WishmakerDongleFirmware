//! Firmware entry point for the mb_adv board.
//!
//! The protocol and storage code lives in the `mb_adv_firmware` library
//! (`src/lib.rs`), which also has the overview and pin map. This file only
//! wires it to the Pico's hardware.

#![no_std]
#![no_main]

mod usb_log;
mod utils;

use cortex_m::delay::Delay;
use embedded_hal::digital::v2::OutputPin;
use log::{debug, error, info, warn};
use mb_adv_firmware::gba::{
    self,
    fallback::{self, RomSlice},
    pio::GbaLink,
    Link, UploadError,
};
use rp_pico::entry;
use rp_pico::hal::{
    clocks::init_clocks_and_plls, gpio::FunctionPio0, pac, pio::PIOExt, sio::Sio, timer::Timer,
    watchdog::Watchdog, Clock,
};

use utils::{blink, blink_error_and_halt};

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
    // USB LOG
    // =========================================================================
    // First, so everything after this can be seen in a serial terminal.
    usb_log::init(
        pac.USBCTRL_REGS,
        pac.USBCTRL_DPRAM,
        clocks.usb_clock,
        &mut pac.RESETS,
    );
    info!("mb_adv firmware {}", env!("CARGO_PKG_VERSION"));

    // =========================================================================
    // DIAGNOSTICS & SWITCH HARDWARE
    // =========================================================================
    let (mut status_led, target_filename) = crate::init_diagnostics_and_switches!(pins);
    info!("switch selects {}", target_filename);

    // =========================================================================
    // GBA MULTIBOOT LINK (PIO)
    // =========================================================================
    // Before the SD card, so an error screen can still be sent if it fails.
    let (mut pio0, sm0, _, _, _) = pac.PIO0.split(&mut pac.RESETS);
    let mut link = GbaLink::new(
        &mut pio0,
        sm0,
        pins.gpio0.into_function::<FunctionPio0>().into_dyn_pin(),
        pins.gpio1.into_function::<FunctionPio0>().into_dyn_pin(),
        pins.gpio2.into_function::<FunctionPio0>().into_dyn_pin(),
        timer,
    );

    // =========================================================================
    // STORAGE STACK (SPI & FATFS)
    // =========================================================================
    let fs = match mb_adv_firmware::init_storage_stack!(pins, pac, timer) {
        Ok(fs) => fs,
        Err(e) => {
            error!("can't mount the SD card: {:?}", e);
            send_fallback(&mut link, fallback::NO_SD);
            blink_error_and_halt(&mut status_led, &mut delay, blink::SD_CARD);
        }
    };
    let root_dir = fs.root_dir();

    // =========================================================================
    // MAIN EXECUTION LOOP
    // =========================================================================
    loop {
        // Reopen the file on every attempt so each upload starts from offset 0.
        let mut rom = match root_dir.open_file(target_filename) {
            Ok(rom) => rom,
            Err(e) => {
                error!("can't open {}: {:?}", target_filename, e);
                if let Some(screen) = fallback::missing_rom(target_filename) {
                    send_fallback(&mut link, screen);
                }
                blink_error_and_halt(&mut status_led, &mut delay, blink::NO_ROM);
            }
        };

        match gba::upload(&mut link, &mut rom) {
            Ok(()) => {
                let _ = status_led.set_high();
                info!("done, the GBA should be running {}", target_filename);
                // Only the USB interrupt is left running.
                loop {
                    cortex_m::asm::wfi();
                }
            }
            Err(UploadError::NoGba) => {
                debug!("no GBA yet, still trying");
            }
            Err(e @ (UploadError::Protocol | UploadError::CrcMismatch)) => {
                warn!("upload failed ({:?}), starting over", e);
            }
            Err(UploadError::Fs) => {
                error!("reading {} from the SD card failed", target_filename);
                blink_error_and_halt(&mut status_led, &mut delay, blink::SD_CARD);
            }
            Err(e @ (UploadError::TooSmall | UploadError::TooBig | UploadError::BadHeader)) => {
                error!("{} isn't a usable multiboot ROM ({:?})", target_filename, e);
                blink_error_and_halt(&mut status_led, &mut delay, blink::BAD_ROM);
            }
        }
    }
}

/// Sends one of the built-in error screens, retrying until a GBA takes it.
fn send_fallback<L: Link>(link: &mut L, rom: &'static [u8]) {
    info!("sending the error screen to the GBA");
    loop {
        match gba::upload(link, &mut RomSlice::new(rom)) {
            Ok(()) => return,
            Err(UploadError::NoGba) => debug!("no GBA yet, still trying"),
            Err(e) => warn!("error screen upload failed ({:?}), starting over", e),
        }
    }
}

/// Logs the panic message over USB, then stops. The USB interrupt keeps
/// running, so the message still reaches the terminal.
#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    error!("{}", info);
    loop {
        cortex_m::asm::wfi();
    }
}
