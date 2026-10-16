use embedded_hal_1::delay::DelayNs;
use rp_pico::hal::{
    gpio::{DynPinId, FunctionPio0, Pin, PullDown},
    pac::PIO0,
    pio::{
        Buffers, PinDir, PinState, PIOBuilder, Running, Rx, ShiftDirection, StateMachine,
        StateMachineIndex, Tx, UninitStateMachine, PIO,
    },
    timer::Timer,
};

use super::Link;

/// A link-port GPIO handed over to PIO0.
pub type LinkPin = Pin<DynPinId, FunctionPio0, PullDown>;

// SM clock = 125 MHz / 31.25 = 4 MHz; 4 SM cycles per bit -> 1 MHz SC (GBA external clock max is 2 MHz).
const CLOCK_DIV_INT: u16 = 31;
const CLOCK_DIV_FRAC: u8 = 64; // 64/256 = 0.25
// The GBA BIOS handles every word in software, so give it time before the next one.
// Not yet validated on hardware: raise this first if transfers get corrupted.
const INTER_TRANSFER_GAP_US: u32 = 20;

/// 32-bit full-duplex GBA link (SIO normal mode, the Pico supplies the clock),
/// implemented on a PIO0 state machine.
pub struct GbaLink<SM: StateMachineIndex> {
    _sm: StateMachine<(PIO0, SM), Running>,
    rx: Rx<(PIO0, SM)>,
    tx: Tx<(PIO0, SM)>,
    _pins: [LinkPin; 3], // held so the pins stay assigned to PIO0
    timer: Timer,
}

impl<SM: StateMachineIndex> GbaLink<SM> {
    /// `sc` = clock out, `si` = Pico -> GBA data (GBA SI), `so` = GBA -> Pico data (GBA SO).
    pub fn new(
        pio: &mut PIO<PIO0>,
        sm: UninitStateMachine<(PIO0, SM)>,
        sc: LinkPin,
        si: LinkPin,
        so: LinkPin,
        timer: Timer,
    ) -> Self {
        // GBA normal mode: SC idles high, the sender changes data on the falling
        // edge and the receiver samples on the rising edge, MSB first.
        let program = pio_proc::pio_asm!(
            ".side_set 1"
            ".wrap_target"
            "    pull block      side 1"     // idle with SC high until a word is queued
            "    set x, 31       side 1"
            "bitloop:"
            "    out pins, 1     side 0 [1]" // SC low: present our next bit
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
