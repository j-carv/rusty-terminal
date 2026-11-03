//! Display width of a code point in terminal cells, via generated range tables.

use std::sync::OnceLock;

include!(concat!(env!("OUT_DIR"), "/width_table.rs"));

/// Number of terminal cells `c` occupies: 0 (controls, combining marks,
/// format characters), 1 (most characters) or 2 (East Asian wide, emoji).
#[inline(always)]
pub fn char_width(c: char) -> u8 {
    let cp = c as u32;
    if cp < 0x20 || (0x7F..0xA0).contains(&cp) {
        return 0;
    }
    if cp < 0x300 {
        // Fast path: Latin text. U+00AD is the only zero-width exception removed
        // from Cf, and there are no wide chars below U+0300.
        return 1;
    }
    if cp < LUT_END {
        return lut_width(cp);
    }
    table_width(cp)
}

/// Width by binary search of the range tables.
fn table_width(cp: u32) -> u8 {
    if in_table(&ZERO_WIDTH, cp) {
        0
    } else if in_table(&WIDE, cp) {
        2
    } else {
        1
    }
}

/// Code points below this are looked up in a table of 2-bit widths (32 KiB, built on
/// first use): CJK, symbols and emoji of the first planes are common in real output and
/// two binary searches per character were a measurable part of the print cost.
const LUT_END: u32 = 0x20000;

fn lut_width(cp: u32) -> u8 {
    static LUT: OnceLock<Vec<u8>> = OnceLock::new();
    let lut = LUT.get_or_init(build_lut);
    (lut[(cp >> 2) as usize] >> ((cp & 3) * 2)) & 3
}

fn build_lut() -> Vec<u8> {
    let mut lut = vec![0x55u8; (LUT_END / 4) as usize];
    // Zero width wins over wide, as in `table_width`, so it is applied last.
    for (table, w) in [(&WIDE[..], 2u8), (&ZERO_WIDTH[..], 0u8)] {
        for &entry in table {
            let (lo, hi) = unpack(entry);
            for cp in lo..=hi.min(LUT_END - 1) {
                let shift = (cp & 3) * 2;
                let byte = &mut lut[(cp >> 2) as usize];
                *byte = (*byte & !(3 << shift)) | (w << shift);
            }
        }
    }
    lut
}

/// The inclusive range of a table entry (see `pack` in `build.rs`).
fn unpack(entry: u32) -> (u32, u32) {
    let lo = entry >> 11;
    (lo, lo + (entry & 0x7FF))
}

/// Whether `cp` lies in one of the sorted, disjoint entries of `table`.
fn in_table(table: &[u32], cp: u32) -> bool {
    let at = table.partition_point(|&entry| entry >> 11 <= cp);
    at > 0 && cp <= unpack(table[at - 1]).1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_is_one() {
        for c in ' '..='~' {
            assert_eq!(char_width(c), 1, "{c:?}");
        }
    }

    #[test]
    fn controls_are_zero() {
        for cp in (0..0x20).chain(0x7F..0xA0) {
            assert_eq!(char_width(char::from_u32(cp).unwrap()), 0, "U+{cp:04X}");
        }
    }

    #[test]
    fn latin_is_one() {
        assert_eq!(char_width('\u{E9}'), 1); // precomposed e-acute
        assert_eq!(char_width('\u{AD}'), 1); // soft hyphen stays visible
    }

    #[test]
    fn combining_marks_are_zero() {
        assert_eq!(char_width('\u{301}'), 0); // combining acute
        assert_eq!(char_width('\u{20DD}'), 0); // enclosing circle (Me)
    }

    #[test]
    fn format_chars_are_zero() {
        assert_eq!(char_width('\u{200B}'), 0);
        assert_eq!(char_width('\u{200D}'), 0);
        assert_eq!(char_width('\u{FE0F}'), 0);
    }

    #[test]
    fn hangul_jamo_medial_is_zero() {
        assert_eq!(char_width('\u{1160}'), 0);
        assert_eq!(char_width('\u{11A7}'), 0);
        assert_eq!(char_width('\u{1100}'), 2); // choseong is wide
    }

    #[test]
    fn east_asian_wide_is_two() {
        assert_eq!(char_width('\u{4E2D}'), 2);
        assert_eq!(char_width('\u{FF21}'), 2); // fullwidth A
        assert_eq!(char_width('\u{3042}'), 2); // hiragana
        assert_eq!(char_width('\u{AC00}'), 2); // hangul syllable
    }

    #[test]
    fn emoji_is_two() {
        assert_eq!(char_width('\u{1F600}'), 2);
        assert_eq!(char_width('\u{1F680}'), 2);
    }

    #[test]
    fn narrow_symbols_stay_one() {
        assert_eq!(char_width('\u{2603}'), 1); // snowman: text presentation
        assert_eq!(char_width('\u{FF71}'), 1); // halfwidth katakana
    }

    #[test]
    fn lookup_table_agrees_with_the_range_tables() {
        for cp in 0x300..LUT_END {
            assert_eq!(lut_width(cp), table_width(cp), "U+{cp:04X}");
        }
    }

    #[test]
    fn tables_are_sorted_and_disjoint() {
        for t in [&ZERO_WIDTH[..], &WIDE[..]] {
            for (a, b) in t.iter().zip(&t[1..]) {
                let ((alo, ahi), (blo, _)) = (unpack(*a), unpack(*b));
                // Ranges are merged, except where build.rs cut a long one into pieces.
                let cut = ahi - alo == 0x7FF;
                assert!(
                    ahi + 1 < blo || (cut && ahi < blo),
                    "{a:#x} {b:#x} not merged/sorted"
                );
            }
        }
    }
}
