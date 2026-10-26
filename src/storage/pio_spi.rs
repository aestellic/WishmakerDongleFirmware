//! SPI master for the SD card on a PIO1 state machine.
//!
//! The board has the SD card's DI and DO lines on GP20 and GP7. The RP2040's
//! hardware SPI0 can only send on GP7 and receive on GP20, which is the wrong
//! way round, so the card gets its own little SPI on PIO instead. PIO can use
//! any pins.
//!
//! SPI mode 0, 8 bits, MSB first: SCK idles low, we change MOSI while SCK is
//! low and sample MISO on the rising edge.
//!
//! # References
//!
//! - RP2040 datasheet, chapter 3 (PIO):
//!   <https://datasheets.raspberrypi.com/rp2040/rp2040-datasheet.pdf>
//! - `embedded_hal::spi::SpiBus`:
//!   <https://docs.rs/embedded-hal/1.0.0/embedded_hal/spi/trait.SpiBus.html>

use core::convert::Infallible;

use embedded_hal_1::spi::{ErrorType, SpiBus};
use rp_pico::hal::{
    gpio::{DynPinId, FunctionPio1, Pin, PullUp},
    pac::PIO1,
    pio::{
        Buffers, PIOBuilder, PinDir, PinState, Running, Rx, ShiftDirection, StateMachine,
        StateMachineIndex, Tx, UninitStateMachine, PIO,
    },
};

// =============================================================================
// TIMING
// =============================================================================

// State machine clock = 125 MHz / 62.5 = 2 MHz. Each bit takes 5 cycles, so
// SCK runs at 400 kHz, the speed SD cards must be initialised at.
const CLOCK_DIV_INT: u16 = 62;
const CLOCK_DIV_FRAC: u8 = 128; // 128/256 = 0.5

// =============================================================================
// DRIVER
// =============================================================================

/// An SD card GPIO handed over to PIO1.
///
/// The pull-up matters on MISO: before the card starts driving it, the line
/// has to read as 0xFF. With a pull-down it reads 0x00, which the SD driver
/// takes as a reply, so the card is never found.
pub type SpiPin = Pin<DynPinId, FunctionPio1, PullUp>;

/// One-byte-at-a-time SPI master on a PIO1 state machine.
pub struct PioSpi<SM: StateMachineIndex> {
    _sm: StateMachine<(PIO1, SM), Running>,
    rx: Rx<(PIO1, SM)>,
    tx: Tx<(PIO1, SM)>,
    _pins: [SpiPin; 3], // kept so the pins stay assigned to PIO1
}

impl<SM: StateMachineIndex> PioSpi<SM> {
    /// Loads the shift program into `pio` and starts it on `sm`.
    ///
    /// - `sck`: clock out
    /// - `mosi`: data to the card (the card's DI)
    /// - `miso`: data from the card (the card's DO)
    pub fn new(
        pio: &mut PIO<PIO1>,
        sm: UninitStateMachine<(PIO1, SM)>,
        sck: SpiPin,
        mosi: SpiPin,
        miso: SpiPin,
    ) -> Self {
        let program = pio_proc::pio_asm!(
            ".side_set 1"
            ".wrap_target"
            "    pull block      side 0"     // wait for a byte, SCK low
            "    set x, 7        side 0"
            "bitloop:"
            "    out pins, 1     side 0 [1]" // SCK low: put our next bit out
            "    in pins, 1      side 1 [1]" // SCK high: card latches ours, we sample its bit
            "    jmp x-- bitloop side 0"
            "    push block      side 0"     // hand the received byte to the CPU
            ".wrap"
        );
        let installed = pio.install(&program.program).unwrap();

        let (sck_num, mosi_num, miso_num) = (sck.id().num, mosi.id().num, miso.id().num);
        let (mut sm, rx, tx) = PIOBuilder::from_installed_program(installed)
            .side_set_pin_base(sck_num)
            .out_pins(mosi_num, 1)
            .in_pin_base(miso_num)
            .out_shift_direction(ShiftDirection::Left)
            .in_shift_direction(ShiftDirection::Left)
            .clock_divisor_fixed_point(CLOCK_DIV_INT, CLOCK_DIV_FRAC)
            .buffers(Buffers::RxTx)
            .build(sm);

        // SCK idles low in mode 0. MOSI idles high, which is what the card
        // expects between commands.
        sm.set_pins([(sck_num, PinState::Low), (mosi_num, PinState::High)]);
        sm.set_pindirs([
            (sck_num, PinDir::Output),
            (mosi_num, PinDir::Output),
            (miso_num, PinDir::Input),
        ]);

        Self {
            _sm: sm.start(),
            rx,
            tx,
            _pins: [sck, mosi, miso],
        }
    }

    /// Sends one byte and returns the byte the card sent back.
    fn transfer_byte(&mut self, out: u8) -> u8 {
        // The program shifts out from the top of the word.
        while !self.tx.write((out as u32) << 24) {
            core::hint::spin_loop();
        }
        loop {
            if let Some(word) = self.rx.read() {
                return word as u8;
            }
            core::hint::spin_loop();
        }
    }
}

impl<SM: StateMachineIndex> ErrorType for PioSpi<SM> {
    type Error = Infallible;
}

impl<SM: StateMachineIndex> SpiBus<u8> for PioSpi<SM> {
    fn read(&mut self, words: &mut [u8]) -> Result<(), Self::Error> {
        // SD cards want MOSI held high while they're sending.
        for word in words {
            *word = self.transfer_byte(0xFF);
        }
        Ok(())
    }

    fn write(&mut self, words: &[u8]) -> Result<(), Self::Error> {
        for &word in words {
            self.transfer_byte(word);
        }
        Ok(())
    }

    fn transfer(&mut self, read: &mut [u8], write: &[u8]) -> Result<(), Self::Error> {
        for i in 0..read.len().max(write.len()) {
            let byte = self.transfer_byte(write.get(i).copied().unwrap_or(0xFF));
            if let Some(slot) = read.get_mut(i) {
                *slot = byte;
            }
        }
        Ok(())
    }

    fn transfer_in_place(&mut self, words: &mut [u8]) -> Result<(), Self::Error> {
        for word in words {
            *word = self.transfer_byte(*word);
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<(), Self::Error> {
        // Every transfer waits for its reply, so nothing is ever in flight.
        Ok(())
    }
}
