//! The short message a mod shows over the terminal (`rusty.notify`, docs/MODS.md, 9.2): how
//! long it stays and what text it shows. Drawing and the timer are the window's.

use super::env;

/// The widest toast, in cells.
pub const CELLS_MAX: usize = 80;
/// The shortest and the longest time a toast stays, in milliseconds.
pub const SHOWN_MIN_MS: u32 = 3000;
pub const SHOWN_MAX_MS: u32 = 8000;

/// The line a toast shows for mod `who`: "who: text", the first line of the text, cut to fit.
pub fn line(who: &str, text: &str) -> String {
    let first = text.lines().next().unwrap_or("").trim();
    let full = format!("{who}: {first}");
    env::truncate(&full, CELLS_MAX, "…")
}

/// How long to show `line`: longer text takes longer to read.
pub fn shown_ms(line: &str) -> u32 {
    let chars = u32::try_from(line.chars().count()).unwrap_or(u32::MAX);
    SHOWN_MIN_MS
        .saturating_add(chars.saturating_mul(40))
        .min(SHOWN_MAX_MS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_toast_shows_the_first_line_with_the_mods_name() {
        assert_eq!(line("clock", "done\nsecond"), "clock: done");
        assert_eq!(line("m", "  spaced  "), "m: spaced");
    }

    #[test]
    fn a_long_text_is_cut_and_stays_a_little_longer() {
        let long = line("m", &"x".repeat(200));
        assert!(env::width(&long) <= CELLS_MAX);
        assert!(long.ends_with('…'));
        assert_eq!(shown_ms("short"), SHOWN_MIN_MS + 5 * 40);
        assert_eq!(shown_ms(&long), SHOWN_MIN_MS + 80 * 40);
        assert_eq!(shown_ms(&"x".repeat(1000)), SHOWN_MAX_MS);
    }
}
