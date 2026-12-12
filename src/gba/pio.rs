//! [`Link`] for the RP2040, using a PIO state machine as the link-port server.
//!
//! The GBA link port in "normal mode" is basically SPI. The server drives
//! SC (clock), sends on the GBA's SI and receives on its SO. A single PIO
//! state machine shifts all 32 bits, so the CPU only has to push one word and
//! pop the reply.
//!
//! # References
//!
//! - GBATEK, "SIO Normal Mode", for timing and signal levels:
//!   <https://problemkaputt.de/gbatek.htm#sionormalmode>
//! - RP2040 datasheet, chapter 3 (PIO):
//!   <https://datasheets.raspberrypi.com/rp2040/rp2040-datasheet.pdf>
//! - `rp2040-hal` PIO API: <https://docs.rs/rp2040-hal/latest/rp2040_hal/pio/>

use embedded_hal_1::delay::DelayNs;
use rp_pico::hal::{
    gpio::{DynPinId, FunctionPio0, Pin, PullDown},
    pac::PIO0,
    pio::{
        Buffers, PIOBuilder, PinDir, PinState, Running, Rx, ShiftDirection, StateMachine,
        StateMachineIndex, Tx, UninitStateMachine, PIO,
    },
    timer::Timer,
};

use super::Link;

// =============================================================================
// TIMING
// =============================================================================

// State machine clock = 125 MHz / 31.25 = 4 MHz. Each bit takes 4 cycles, so
// SC runs at 1 MHz. The GBA can take an external clock of up to 2 MHz.
const CLOCK_DIV_INT: u16 = 31;
const CLOCK_DIV_FRAC: u8 = 64; // 64/256 = 0.25

// The BIOS handles each word in software, so leave it a gap before the next.
// Not checked on hardware yet: if transfers get corrupted, raise this first.
const INTER_TRANSFER_GAP_US: u32 = 20;

// =============================================================================
// DRIVER
// =============================================================================

/// A link-port GPIO handed over to PIO0.
pub type LinkPin = Pin<DynPinId, FunctionPio0, PullDown>;

/// 32-bit full-duplex GBA link (SIO normal mode, with the Pico as clock
/// server), running on one PIO0 state machine.
pub struct GbaLink<SM: StateMachineIndex> {
    _sm: StateMachine<(PIO0, SM), Running>,
    rx: Rx<(PIO0, SM)>,
    tx: Tx<(PIO0, SM)>,
    _pins: [LinkPin; 3], // kept so the pins stay assigned to PIO0
    timer: Timer,
}

impl<SM: StateMachineIndex> GbaLink<SM> {
    /// Loads the shift program into `pio` and starts it on `sm`.
    ///
    /// - `sc`: clock out
    /// - `si`: data from the Pico to the GBA (the GBA's SI)
    /// - `so`: data from the GBA to the Pico (the GBA's SO)
    ///
    /// `timer` is used for the gap between words and for
    /// [`Link::delay_ms`].
    pub fn new(
        pio: &mut PIO<PIO0>,
        sm: UninitStateMachine<(PIO0, SM)>,
        sc: LinkPin,
        si: LinkPin,
        so: LinkPin,
        timer: Timer,
    ) -> Self {
        // In normal mode SC idles high. The sender changes its data on the
        // falling edge and the receiver samples on the rising edge, MSB first.
        let program = pio_proc::pio_asm!(
            ".side_set 1"
            ".wrap_target"
            "    pull block      side 1"     // idle with SC high until a word is queued
            "    set x, 31       side 1"
            "bitloop:"
            "    out pins, 1     side 0 [1]" // SC low: put our next bit out
            "    in pins, 1      side 1"     // SC high: GBA latches our bit, we sample its bit
            "    jmp x-- bitloop side 1"
            "    push block      side 1"     // hand the GBA's 32-bit reply to the CPU
            ".wrap"
        );
        let installed = pio.install(&program.program).unwrap();

        let (sc_num, si_num, so_num) = (sc.id().num, si.id().num, so.id().num);
        let (mut sm, rx, tx) = PIOBuilder::from_installed_program(installed)
            .side_set_pin_base(sc_num)
            .out_pins(si_num, 1)
            .in_pin_base(so_num)
            .out_shift_direction(ShiftDirection::Left)
            .in_shift_direction(ShiftDirection::Left)
            .clock_divisor_fixed_point(CLOCK_DIV_INT, CLOCK_DIV_FRAC)
            .buffers(Buffers::RxTx)
            .build(sm);

        // Start with SC and SI high (idle) before the outputs are enabled.
        sm.set_pins([(sc_num, PinState::High), (si_num, PinState::High)]);
        sm.set_pindirs([
            (sc_num, PinDir::Output),
            (si_num, PinDir::Output),
            (so_num, PinDir::Input),
        ]);

        Self {
            _sm: sm.start(),
            rx,
            tx,
            _pins: [sc, si, so],
            timer,
        }
    }
}

impl<SM: StateMachineIndex> Link for GbaLink<SM> {
    /// Pushes `tx` into the TX FIFO, spins until the reply shows up in the RX
    /// FIFO, then waits `INTER_TRANSFER_GAP_US` so the GBA can keep up.
    fn transfer(&mut self, tx: u32) -> u32 {
        while !self.tx.write(tx) {
            core::hint::spin_loop();
        }
        let reply = loop {
            if let Some(word) = self.rx.read() {
                break word;
            }
            core::hint::spin_loop();
        };
        self.timer.delay_us(INTER_TRANSFER_GAP_US);
        reply
    }

    fn delay_ms(&mut self, ms: u32) {
        DelayNs::delay_ms(&mut self.timer, ms);
    }
}
