//! The 3-position ROM select switch.
//!
//! The switch common is wired to ground and GP21/GP22 have pull-ups, so a
//! low pin means "selected":
//!
//! | GP21 | GP22 | File       |
//! |------|------|------------|
//! | high | high | `mb_3.gba` |
//! | high | low  | `mb_1.gba` |
//! | low  | -    | `mb_2.gba` |

/// The ROM file picked by the switch, given which of its two pins are low.
pub fn selected_rom(pos1_low: bool, pos2_low: bool) -> &'static str {
    if pos1_low {
        "mb_2.gba"
    } else if pos2_low {
        "mb_1.gba"
    } else {
        "mb_3.gba"
    }
}
