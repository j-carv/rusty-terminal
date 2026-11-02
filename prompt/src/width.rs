//! Display width of text in terminal cells (CJK and emoji count as two, combining marks as zero).

include!(concat!(env!("OUT_DIR"), "/width_tables.rs"));

fn in_table(table: &[(u32, u32)], c: u32) -> bool {
    table
        .binary_search_by(|&(lo, hi)| {
            if c < lo {
                std::cmp::Ordering::Greater
            } else if c > hi {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

const ZWJ: char = '\u{200D}';

fn is_regional_indicator(c: char) -> bool {
    ('\u{1F1E6}'..='\u{1F1FF}').contains(&c)
}

fn is_skin_tone(c: char) -> bool {
    ('\u{1F3FB}'..='\u{1F3FF}').contains(&c)
}

/// Width of one character in isolation: 0, 1 or 2 cells.
pub fn char_width(c: char) -> usize {
    let u = c as u32;
    if u < 0x20 || (0x7F..0xA0).contains(&u) {
        0
    } else if u < 0x300 {
        1
    } else if in_table(&ZERO, u) {
        0
    } else if in_table(&WIDE, u) {
        2
    } else {
        1
    }
}

/// Width of a string without escape sequences. Understands ZWJ sequences, skin-tone modifiers and
/// flags (two regional indicators take two cells in total).
pub fn str_width(s: &str) -> usize {
    let mut total = 0;
    let mut prev: Option<char> = None;
    let mut open_flag = false;
    for c in s.chars() {
        let w = if prev == Some(ZWJ) {
            0
        } else if is_regional_indicator(c) {
            let w = if open_flag { 0 } else { 2 };
            open_flag = !open_flag;
            w
        } else if is_skin_tone(c) && prev.is_some_and(|p| char_width(p) == 2) {
            0
        } else {
            open_flag = false;
            char_width(c)
        };
        total += w;
        prev = Some(c);
    }
    total
}

/// Width of text that may contain ANSI escape sequences (CSI and OSC), which take no space.
pub fn visible_width(s: &str) -> usize {
    str_width(&strip_ansi(s))
}

/// Removes CSI (`ESC [ ... final`) and OSC (`ESC ] ... BEL|ST`) sequences.
pub fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('[') => {
                for n in it.by_ref() {
                    if ('\u{40}'..='\u{7e}').contains(&n) {
                        break;
                    }
                }
            }
            Some(']') => {
                while let Some(n) = it.next() {
                    if n == '\u{7}' {
                        break;
                    }
                    if n == '\u{1b}' {
                        it.next();
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_and_latin() {
        assert_eq!(str_width("rusty"), 5);
        assert_eq!(str_width("coração"), 7);
    }

    #[test]
    fn cjk_is_double() {
        assert_eq!(str_width("日本語"), 6);
        assert_eq!(str_width("한글"), 4);
        assert_eq!(str_width("ｱ"), 1);
        assert_eq!(str_width("Ａ"), 2);
    }

    #[test]
    fn emoji_widths() {
        assert_eq!(str_width("🚀"), 2);
        assert_eq!(str_width("👍🏽"), 2);
        assert_eq!(str_width("👨\u{200D}👩\u{200D}👧"), 2);
        assert_eq!(str_width("🇧🇷"), 2);
        assert_eq!(str_width("🇧🇷🇺🇸"), 4);
    }

    #[test]
    fn combining_marks_take_no_space() {
        assert_eq!(str_width("e\u{301}"), 1);
        assert_eq!(str_width("a\u{FE0F}"), 1);
    }

    #[test]
    fn glyphs_used_by_themes_are_single_cell() {
        for c in [
            '❯', '✓', '✗', '⇡', '⇣', '≡', '●', '…', '\u{E0B0}', '\u{E0B6}', '▌', '█',
        ] {
            assert_eq!(char_width(c), 1, "{c:?}");
        }
    }

    #[test]
    fn ansi_sequences_are_invisible() {
        let s = "\u{1b}[38;2;1;2;3mab\u{1b}[0m\u{1b}]133;A\u{7}日";
        assert_eq!(visible_width(s), 4);
        assert_eq!(visible_width("\u{1b}]9;9;\"C:\\x\"\u{1b}\\z"), 1);
    }
}
