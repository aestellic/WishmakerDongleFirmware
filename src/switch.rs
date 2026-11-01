//! The 3-position ROM select switch.
//!
//! The switch common is wired to ground and GP17/GP21 have pull-ups, so a
//! low pin means "selected":
//!
//! | GP17 | GP21 | File       |
//! |------|------|------------|
//! | high | high | `mb_1.gba` |
//! | high | low  | `mb_2.gba` |
//! | low  | -    | `mb_3.gba` |

/// The ROM file picked by the switch, given which of its two pins are low.
pub fn selected_rom(pos1_low: bool, pos2_low: bool) -> &'static str {
    if pos1_low {
        "mb_3.gba"
    } else if pos2_low {
        "mb_2.gba"
    } else {
        "mb_1.gba"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_position_picks_its_file() {
        assert_eq!(selected_rom(true, false), "mb_3.gba");
        assert_eq!(selected_rom(false, true), "mb_2.gba");
        assert_eq!(selected_rom(false, false), "mb_1.gba");
    }

    #[test]
    fn first_position_wins_if_both_read_low() {
        assert_eq!(selected_rom(true, true), "mb_3.gba");
    }
}
