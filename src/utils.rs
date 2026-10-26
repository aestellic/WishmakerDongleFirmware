/*
 * Copyright (c) 2026
 *
 * Permission is hereby granted, free of charge, to any person obtaining a copy
 * of this software and associated documentation files (the "Software"), to deal
 * in the Software without restriction, including without limitation the rights
 * to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
 * copies of the Software, and to permit persons to whom the Software is
 * furnished to do so, subject to the following conditions:
 *
 * The above copyright notice and this permission notice shall be included in all
 * copies or substantial portions of the Software.
 *
 * THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
 * IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
 * FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
 * AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
 * LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
 * OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
 * SOFTWARE.
 */

//! Board helpers: the status LED and the ROM select switch.

use cortex_m::delay::Delay;
use embedded_hal::digital::v2::OutputPin;

// =============================================================================
// STATUS LED
// =============================================================================

/// Blink codes, so a failure can be told apart without a PC attached.
pub mod blink {
    /// The SD card doesn't answer, or has no FAT filesystem on it.
    pub const SD_CARD: u32 = 2;
    /// The selected `mb_N.gba` isn't on the card.
    pub const NO_ROM: u32 = 3;
    /// The ROM is there but isn't a usable multiboot image.
    pub const BAD_ROM: u32 = 4;
}

/// Blinks `led` `count` times, then pauses, so codes shown back to back can
/// be told apart.
pub fn blink_code<PIN: OutputPin>(led: &mut PIN, delay: &mut Delay, count: u32) {
    for _ in 0..count {
        let _ = led.set_high();
        delay.delay_ms(200);
        let _ = led.set_low();
        delay.delay_ms(200);
    }
    delay.delay_ms(1200);
}

// =============================================================================
// DIAGNOSTICS & SWITCH
// =============================================================================

/// Sets up the status LED (off) and the 3-position ROM select switch.
///
/// Evaluates to `(status_led, read_switch)`. `read_switch()` reads the switch
/// there and then and returns the file it picks (see
/// [`selected_rom`](mb_adv_firmware::switch::selected_rom)). It's called each
/// time a GBA shows up, so the switch can be moved while the Pico stays on.
#[macro_export]
macro_rules! init_diagnostics_and_switches {
    ($pins:expr) => {{
        use embedded_hal::digital::v2::{InputPin, OutputPin};

        let mut status_led = $pins.led.into_push_pull_output();
        let _ = status_led.set_low();

        let sw_pos1 = $pins.gpio17.into_pull_up_input();
        let sw_pos2 = $pins.gpio21.into_pull_up_input();
        let read_switch = move || {
            mb_adv_firmware::switch::selected_rom(
                sw_pos1.is_low().unwrap_or(false),
                sw_pos2.is_low().unwrap_or(false),
            )
        };

        (status_led, read_switch)
    }};
}
