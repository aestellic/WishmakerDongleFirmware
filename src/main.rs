// AUTHOR: aestellic, Faariq and NAK

//! Firmware entry point for the WishmakerDongle board.
//!
//! The protocol code lives in the `wishmaker_dongle_firmware` library
//! (`src/lib.rs`), which also has the overview and pin map. This file only
//! wires it to the Pico's hardware.
//!

#![no_std]
#![no_main]

mod usb;
mod utils;

use cortex_m::delay::Delay;
use embedded_hal::digital::v2::OutputPin;
use log::{debug, error, info, warn};
use wishmaker_dongle_firmware::{
    gba::{self, fallback, pio::GbaLink, Link, UploadError},
};
use rp_pico::entry;
use rp_pico::hal::{
    clocks::init_clocks_and_plls, gpio::FunctionPio0, pac, pio::PIOExt, sio::Sio, timer::Timer,
    watchdog::Watchdog, Clock,
};

use utils::{blink, blink_code};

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
    // USB (LOG & DRIVE)
    // =========================================================================
    // First, so everything after this can be seen in a serial terminal.
    usb::init(
        pac.USBCTRL_REGS,
        pac.USBCTRL_DPRAM,
        clocks.usb_clock,
        &mut pac.RESETS,
    );
    info!("WishmakerDongle firmware {}", env!("CARGO_PKG_VERSION"));

    // =========================================================================
    // DIAGNOSTICS & SWITCH HARDWARE
    // =========================================================================
    let (mut status_led, read_switch) = crate::init_diagnostics_and_switches!(pins);

    // =========================================================================
    // GBA MULTIBOOT LINK (PIO)
    // =========================================================================
    let (mut pio0, sm0, _, _, _) = pac.PIO0.split(&mut pac.RESETS);
    let mut link = GbaLink::new(
        &mut pio0,
        sm0,
        pins.gpio0.into_function::<FunctionPio0>().into_dyn_pin(),
        pins.gpio2.into_function::<FunctionPio0>().into_dyn_pin(),
        pins.gpio1.into_function::<FunctionPio0>().into_dyn_pin(),
        timer,
    );

    // =========================================================================
    // MAIN EXECUTION LOOP
    // =========================================================================
    let mut link_failures: u8 = 0; // uploads in a row that failed on the link
    loop {
        info!("waiting for a GBA");
        gba::wait_for_gba(&mut link);
        let _ = status_led.set_low();

        // Read the switch now rather than at boot, so it can
        // change while the Pico is powered from the PC.
        let target_filename = read_switch();
        info!("GBA found, switch selects {}", target_filename);
        let outcome = send_rom(&mut link, target_filename);

        match outcome {
            Outcome::RomSent => {
                link_failures = 0;
                let _ = status_led.set_high();
                gba::wait_for_gba_to_leave(&mut link);
            }
            Outcome::LinkFailed => {
                link_failures += 1;
                if link_failures >= MAX_LINK_FAILURES {
                    // Don't retry silently forever: say so on the LED, then
                    // keep trying (the GBA may just have been bumped).
                    error!("upload failed {} times in a row", link_failures);
                    link_failures = 0;
                    blink_code(&mut status_led, &mut delay, blink::UPLOAD_FAILED);
                }
            }
            Outcome::Problem { blink, screen_sent } => {
                if screen_sent {
                    gba::wait_for_gba_to_leave(&mut link);
                }
                blink_code(&mut status_led, &mut delay, blink);
            }
            Outcome::Retry => {}
        }
    }
}

/// How serving one GBA went.
enum Outcome {
    /// The GBA is running the ROM.
    RomSent,
    /// Something's wrong; blink the code. If `screen_sent`, the GBA is
    /// showing an error screen.
    Problem { blink: u32, screen_sent: bool },
    /// Start over without reporting anything: the GBA went away.
    Retry,
    /// The transfer got garbled or the GBA stopped answering partway
    /// through. Start over, but blink a code after
    /// [`MAX_LINK_FAILURES`] of these in a row.
    LinkFailed,
}

/// How many link failures in a row before the LED reports them.
const MAX_LINK_FAILURES: u8 = 3;

/// Sends the ROM the switch selected straight from flash.
fn send_rom<L: Link>(link: &mut L, filename: &str) -> Outcome {
    let Some(rom) = fallback::get_rom(filename) else {
        // The switch only ever selects mb_1..mb_3, so this shouldn't happen.
        error!("no ROM called {}", filename);
        return Outcome::Problem {
            blink: blink::BAD_ROM,
            screen_sent: false,
        };
    };

    match gba::upload(link, rom) {
        Ok(()) => {
            info!("done, the GBA should be running {}", filename);
            Outcome::RomSent
        }
        Err(UploadError::NoGba) => {
            debug!("the GBA went away before the upload started");
            Outcome::Retry
        }
        Err(e @ (UploadError::Protocol | UploadError::CrcMismatch)) => {
            warn!("upload failed ({:?}), starting over", e);
            Outcome::LinkFailed
        }
        Err(e @ (UploadError::TooSmall | UploadError::TooBig | UploadError::BadHeader)) => {
            // No error screen for this one. The GBA is still waiting, so
            // the next round lands straight back here and keeps blinking.
            error!("{} isn't a usable multiboot ROM ({:?})", filename, e);
            Outcome::Problem {
                blink: blink::BAD_ROM,
                screen_sent: false,
            }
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
