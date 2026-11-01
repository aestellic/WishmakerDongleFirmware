// AUTHOR: Aestellic, Faariq and NAK

//! Firmware entry point for the mb_adv board.
//!
//! The protocol and storage code lives in the `mb_adv_firmware` library
//! (`src/lib.rs`), which also has the overview and pin map. This file only
//! wires it to the Pico's hardware.
//!

#![no_std]
#![no_main]

mod usb;
mod utils;

use cortex_m::delay::Delay;
use embedded_hal::digital::v2::OutputPin;
use embedded_sdmmc::BlockDevice;
use log::{debug, error, info, warn};
use mb_adv_firmware::{
    gba::{
        self,
        fallback::{self, RomSlice},
        pio::GbaLink,
        Link, UploadError,
    },
    storage::{self, SdCard},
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
    info!("mb_adv firmware {}", env!("CARGO_PKG_VERSION"));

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
    // STORAGE STACK (SPI & SD CARD)
    // =========================================================================
    // Nothing is sent to the card yet; it's woken up and mounted per GBA.
    // Until then it's left with the USB side, which shows it to a PC as a
    // drive.
    usb::give_sd_card(mb_adv_firmware::init_sd_card!(pins, pac, timer));

    // =========================================================================
    // MAIN EXECUTION LOOP
    // =========================================================================
    loop {
        info!("waiting for a GBA");
        gba::wait_for_gba(&mut link);
        let _ = status_led.set_low();

        // Read the switch and the card now rather than at boot, so both can
        // change while the Pico is powered from the PC.
        let target_filename = read_switch();
        info!("GBA found, switch selects {}", target_filename);

        let sd_card = take_sd_card(&mut status_led, &mut delay);
        sd_card.mark_card_uninit();
        let outcome = send_rom(&mut link, &sd_card, target_filename);
        // The PC can have it back now; the GBA doesn't need it any more.
        usb::give_sd_card(sd_card);

        match outcome {
            Outcome::RomSent => {
                let _ = status_led.set_high();
                gba::wait_for_gba_to_leave(&mut link);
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
    /// Start over without reporting anything: the GBA went away, or the
    /// transfer got garbled.
    Retry,
}

/// Takes the SD card from the USB side. While the PC is using it as a
/// drive, waits for it to be ejected and blinks the SD card code.
fn take_sd_card<PIN: OutputPin>(led: &mut PIN, delay: &mut Delay) -> SdCard {
    let mut told = false;
    loop {
        if let Some(card) = usb::take_sd_card() {
            return card;
        }
        if !told {
            warn!("the SD card is in use as a USB drive, eject it on the PC to carry on");
            told = true;
        }
        blink_code(led, delay, blink::SD_CARD);
    }
}

/// Mounts the card and sends the selected ROM, or the matching error screen
/// if the card or the file is missing.
fn send_rom<L: Link, D: BlockDevice>(link: &mut L, card: &D, filename: &str) -> Outcome {
    let Ok(fs) = storage::mount(card) else {
        return Outcome::Problem {
            blink: blink::SD_CARD,
            screen_sent: send_fallback(link, fallback::NO_SD),
        };
    };

    let mut rom = match fs.root_dir().open_file(filename) {
        Ok(rom) => rom,
        Err(e) => {
            error!("can't open {}: {:?}", filename, e);
            return Outcome::Problem {
                blink: blink::NO_ROM,
                screen_sent: fallback::missing_rom(filename)
                    .is_some_and(|screen| send_fallback(link, screen)),
            };
        }
    };

    match gba::upload(link, &mut rom) {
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
            Outcome::Retry
        }
        Err(UploadError::Fs) => {
            error!("reading {} from the SD card failed", filename);
            Outcome::Problem {
                blink: blink::SD_CARD,
                screen_sent: false,
            }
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

/// Sends one of the built-in error screens. Returns false if the GBA went
/// away before it could be sent.
fn send_fallback<L: Link>(link: &mut L, rom: &'static [u8]) -> bool {
    info!("sending the error screen to the GBA");
    loop {
        match gba::upload(link, &mut RomSlice::new(rom)) {
            Ok(()) => return true,
            Err(UploadError::NoGba) => return false,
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
