//! Built-in ROMs sent when the real one can't be loaded, so the GBA shows
//! what went wrong instead of sitting at the boot logo.
//!
//! The sources are in `default_mb/`. Rebuild them there and the new `.gba`
//! files get picked up on the next firmware build.

static MB_1: &[u8] = include_bytes!(env!("MB_1"));
static MB_2: &[u8] = include_bytes!(env!("MB_2"));
static MB_3: &[u8] = include_bytes!(env!("MB_3"));

pub fn get_rom(filename: &str) -> Option<&'static [u8]> {
    match filename {
        "mb_1.gba" => Some(MB_1),
        "mb_2.gba" => Some(MB_2),
        "mb_3.gba" => Some(MB_3),
        _ => None,
    }
}
