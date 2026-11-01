//! Input method editors (Chinese, Japanese, Korean, ...).
//!
//! # Where the text comes from
//!
//! The finished text of a composition is taken from `WM_IME_COMPOSITION` (`GCS_RESULTSTR`,
//! read with `ImmGetCompositionStringW`) and from nowhere else:
//!
//! * The message is forwarded to `DefWindowProc` **without** the `GCS_RESULT*` bits. With them
//!   the default procedure turns the result into `WM_IME_CHAR` and then `WM_CHAR` messages, so
//!   the text would arrive a second time. Without them it still updates the system's
//!   composition window, which is what shows the text being composed.
//! * A stray `WM_IME_CHAR` is swallowed, for the same reason.
//! * A plain `WM_CHAR` (touch keyboard, `VK_PACKET`, handwriting) is not IME traffic and is
//!   typed as usual by the keyboard path; an IME key itself arrives as `VK_PROCESSKEY`, which
//!   the keyboard layer leaves to the system, so it never makes a character of its own.
//!
//! Taking the result from the composition message rather than `WM_CHAR` gives one UTF-16
//! string at once (a long phrase is one write to the PTY, not one per unit) and keeps the
//! composed text out of the dead-key and surrogate state of the `WM_CHAR` path.
//!
//! # Where the windows go
//!
//! The composition and candidate windows are anchored to the cursor cell: at the start of a
//! composition, and again whenever the cursor moves while one is open. imm32 is loaded
//! dynamically (`sys::imm32`); without it every call here does nothing.

use crate::platform::keyboard::Utf16Assembler;
use crate::sys::imm32::{self, Imm32Api};
use crate::sys::user32::{Hwnd, Lparam, Point};

/// IME state of the window.
pub struct Ime {
    api: Option<Imm32Api>,
    composing: bool,
}

impl Ime {
    /// Loads imm32 if the system has it.
    pub fn load() -> Ime {
        Ime {
            api: Imm32Api::load(),
            composing: false,
        }
    }

    /// True when finished text is read here (imm32 is available). Otherwise the system's own
    /// `WM_IME_CHAR`/`WM_CHAR` path is the only source and must be left alone.
    pub fn reads_results(&self) -> bool {
        self.api.is_some()
    }

    pub fn is_composing(&self) -> bool {
        self.composing
    }

    /// `WM_IME_STARTCOMPOSITION`.
    pub fn start(&mut self) {
        self.composing = true;
    }

    /// `WM_IME_ENDCOMPOSITION`.
    pub fn end(&mut self) {
        self.composing = false;
    }

    /// Anchors the composition window at `origin` (the cursor cell's top-left corner, client
    /// coordinates) and the candidate window just below it, `cell_height` pixels down.
    pub fn place(&self, hwnd: Hwnd, origin: Point, cell_height: i32) {
        if let Some(api) = self.api {
            let below = Point {
                x: origin.x,
                y: origin.y + cell_height,
            };
            api.place_windows(hwnd, origin, below);
        }
    }

    /// The finished text carried by a `WM_IME_COMPOSITION` with `lparam`, if any.
    pub fn result_text(&self, hwnd: Hwnd, lparam: Lparam) -> Option<String> {
        if lparam as u32 & imm32::GCS_RESULTSTR == 0 {
            return None;
        }
        let units = self.api?.result_string(hwnd)?;
        let text = units_to_text(&units);
        (!text.is_empty()).then_some(text)
    }
}

/// The bits of a `WM_IME_COMPOSITION` `lparam` that carry a finished string.
const RESULT_BITS: u32 = imm32::GCS_RESULTSTR
    | imm32::GCS_RESULTREADSTR
    | imm32::GCS_RESULTCLAUSE
    | imm32::GCS_RESULTREADCLAUSE;

/// `lparam` as it is forwarded to `DefWindowProc`: the same message with the result removed
/// (see the module docs). The composition-in-progress bits are kept.
pub fn without_result(lparam: Lparam) -> Lparam {
    (lparam as u32 & !RESULT_BITS) as Lparam
}

/// UTF-16 units to text; lone surrogates become U+FFFD and NUL is dropped.
fn units_to_text(units: &[u16]) -> String {
    let mut asm = Utf16Assembler::default();
    let mut out = String::new();
    for &unit in units {
        asm.push(unit, &mut out);
    }
    if asm.pending() {
        out.push('\u{FFFD}');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn result_bits_are_removed_and_the_rest_kept() {
        let all = (imm32::GCS_COMPSTR | RESULT_BITS | 0x0001) as Lparam;
        assert_eq!(without_result(all), (imm32::GCS_COMPSTR | 0x0001) as Lparam);
        // A commit with nothing else being composed forwards as 0.
        assert_eq!(without_result(imm32::GCS_RESULTSTR as Lparam), 0);
        // Flags outside the result group survive untouched.
        assert_eq!(without_result(0x0108), 0x0108);
    }

    #[test]
    fn units_become_text() {
        let phrase: Vec<u16> = "日本語\u{1F600}".encode_utf16().collect();
        assert_eq!(units_to_text(&phrase), "日本語\u{1F600}");
        assert_eq!(units_to_text(&[0x0061, 0, 0x0062]), "ab");
        assert_eq!(units_to_text(&[0xD83D]), "\u{FFFD}");
        assert_eq!(units_to_text(&[0xDE00, 0x0063]), "\u{FFFD}c");
        assert_eq!(units_to_text(&[]), "");
    }

    #[test]
    fn composition_without_result_flag_has_no_text() {
        let ime = Ime::load();
        let hwnd = std::ptr::null_mut();
        assert_eq!(ime.result_text(hwnd, imm32::GCS_COMPSTR as Lparam), None);
        // With the flag but no input context (a null window) there is nothing to read.
        assert_eq!(ime.result_text(hwnd, imm32::GCS_RESULTSTR as Lparam), None);
    }

    #[test]
    fn composing_flag_follows_start_and_end() {
        let mut ime = Ime::load();
        assert!(!ime.is_composing());
        ime.start();
        assert!(ime.is_composing());
        ime.end();
        assert!(!ime.is_composing());
    }
}
