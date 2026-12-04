//! Safe paste: what happens to clipboard text before it reaches a program.
//!
//! Text copied from a page often ends in a line end, and may hide more lines than it shows.
//! Pasted at a prompt, every line end runs what came before it. So, unless the program asked
//! for bracketed paste (then it tells pasted text from typed text by itself):
//!
//! * the line ends after the last line are dropped ([`trimmed`]): a single line waits for
//!   `Enter` instead of running;
//! * text with more than one line is shown first and pasted only when confirmed ([`asks`],
//!   [`question`]).
//!
//! Control characters other than tab and line ends always ask, in any mode: they are never
//! what one meant to paste.

/// Lines of the text shown in the question.
pub const PREVIEW_LINES: usize = 5;
/// Cells of a line shown in the question.
const PREVIEW_COLS: usize = 68;
const KEYS: &str = "   Enter: paste   Esc: cancel";

/// `text` without the line ends after its last line.
pub fn trimmed(text: &str) -> &str {
    text.trim_end_matches(['\r', '\n'])
}

/// Whether pasting `text` needs a confirmation: it has control characters, or it has several
/// lines and the program did not ask for bracketed paste.
pub fn asks(text: &str, bracketed: bool) -> bool {
    let odd = |c: char| c.is_control() && !matches!(c, '\t' | '\r' | '\n');
    text.chars().any(odd) || (!bracketed && trimmed(text).contains(['\r', '\n']))
}

/// The lines of the question: what is about to be pasted with the two keys (first, so that
/// they show in a list cut short), then its first lines.
pub fn question(text: &str) -> Vec<String> {
    let body = trimmed(text);
    let total = body.lines().count();
    let mut out = vec![match total {
        0 | 1 => format!("Paste control characters?{KEYS}"),
        n => format!("Paste {n} lines?{KEYS}"),
    }];
    out.extend(body.lines().take(PREVIEW_LINES).map(shown));
    if total > PREVIEW_LINES {
        out.push(format!("… {} more", total - PREVIEW_LINES));
    }
    out
}

/// A line as the question shows it: one cell per character, control characters as a dot.
fn shown(line: &str) -> String {
    let cell = |c: char| match c {
        '\t' => ' ',
        c if c.is_control() => '·',
        c => c,
    };
    line.chars().take(PREVIEW_COLS).map(cell).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_ends_after_the_last_line_are_dropped() {
        assert_eq!(trimmed("git status\r\n"), "git status");
        assert_eq!(trimmed("a\nb\n\n"), "a\nb");
        assert_eq!(trimmed("  spaces stay  "), "  spaces stay  ");
        assert_eq!(trimmed("\n"), "");
    }

    #[test]
    fn one_line_pastes_and_several_lines_ask() {
        assert!(!asks("git status", false));
        assert!(!asks("git status\r\n", false), "the line end is dropped");
        assert!(!asks("a\tb", false));
        assert!(asks("cd /tmp\nrm -rf x", false));
        assert!(asks("one\r\ntwo\r\n", false));
        // A program that asked for bracketed paste gets the lines as they are.
        assert!(!asks("cd /tmp\nrm -rf x", true));
    }

    #[test]
    fn control_characters_always_ask() {
        assert!(asks("echo \x1b[31mhi", false));
        assert!(asks("echo \x1b[201~", true));
        assert!(asks("a\x08b", true));
    }

    #[test]
    fn the_question_shows_the_first_lines_and_the_keys() {
        let q = question("cd /tmp\n\tls\x07\n");
        assert_eq!(
            q,
            [
                "Paste 2 lines?   Enter: paste   Esc: cancel",
                "cd /tmp",
                " ls·"
            ]
        );
        let long: String = (1..=8).map(|n| format!("line {n}\n")).collect();
        let q = question(&long);
        assert_eq!(q.len(), 1 + PREVIEW_LINES + 1);
        assert!(q[0].starts_with("Paste 8 lines?"));
        assert_eq!(q[PREVIEW_LINES + 1], "… 3 more");
        assert!(question("x\x1by")[0].starts_with("Paste control characters?"));
        let wide = "é".repeat(200);
        assert_eq!(question(&format!("{wide}\nb"))[1].chars().count(), 68);
    }
}
