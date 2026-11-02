//! State machines of the controls, free of drawing: a one-line text input, a list cursor with
//! scrolling, and the arithmetic of sliders.

use super::event::{Key, KeyEvent};

/// A one-line text field with a cursor.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextInput {
    chars: Vec<char>,
    cursor: usize,
}

impl TextInput {
    /// A field holding `text`, cursor at the end.
    pub fn new(text: &str) -> TextInput {
        let chars: Vec<char> = text.chars().collect();
        TextInput {
            cursor: chars.len(),
            chars,
        }
    }

    pub fn text(&self) -> String {
        self.chars.iter().collect()
    }

    pub fn is_empty(&self) -> bool {
        self.chars.is_empty()
    }

    /// Cursor position in characters.
    #[cfg(test)]
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn set(&mut self, text: &str) {
        *self = TextInput::new(text);
    }

    pub fn insert(&mut self, c: char) {
        self.chars.insert(self.cursor, c);
        self.cursor += 1;
    }

    fn word_start(&self) -> usize {
        let mut i = self.cursor;
        while i > 0 && self.chars[i - 1].is_whitespace() {
            i -= 1;
        }
        while i > 0 && !self.chars[i - 1].is_whitespace() {
            i -= 1;
        }
        i
    }

    fn word_end(&self) -> usize {
        let mut i = self.cursor;
        while i < self.chars.len() && self.chars[i].is_whitespace() {
            i += 1;
        }
        while i < self.chars.len() && !self.chars[i].is_whitespace() {
            i += 1;
        }
        i
    }

    /// Applies an editing key. Returns false for keys the field does not use (Enter, Esc, Tab,
    /// Up, Down), which the owner handles.
    pub fn handle(&mut self, event: &KeyEvent) -> bool {
        let m = event.mods;
        match event.key {
            Key::Char(c) if m.ctrl && !m.alt => match c {
                'a' => self.cursor = 0,
                'e' => self.cursor = self.chars.len(),
                'u' => {
                    self.chars.drain(..self.cursor);
                    self.cursor = 0;
                }
                'k' => self.chars.truncate(self.cursor),
                'w' => {
                    let start = self.word_start();
                    self.chars.drain(start..self.cursor);
                    self.cursor = start;
                }
                _ => return false,
            },
            Key::Char(c) if !m.ctrl && !m.alt => self.insert(c),
            Key::Backspace if self.cursor > 0 => {
                self.cursor -= 1;
                self.chars.remove(self.cursor);
            }
            Key::Delete if self.cursor < self.chars.len() => {
                self.chars.remove(self.cursor);
            }
            Key::Backspace | Key::Delete => {}
            Key::Left if m.ctrl => self.cursor = self.word_start(),
            Key::Right if m.ctrl => self.cursor = self.word_end(),
            Key::Left => self.cursor = self.cursor.saturating_sub(1),
            Key::Right => self.cursor = (self.cursor + 1).min(self.chars.len()),
            Key::Home => self.cursor = 0,
            Key::End => self.cursor = self.chars.len(),
            _ => return false,
        }
        true
    }

    /// The part of the text that fits in `width` columns while keeping the cursor visible:
    /// `(visible text, cursor column inside it)`.
    pub fn window(&self, width: usize) -> (String, usize) {
        let width = width.max(1);
        let start = (self.cursor + 1).saturating_sub(width);
        let shown: String = self.chars.iter().skip(start).take(width).collect();
        (shown, self.cursor - start)
    }
}

/// The selected item of a list and the first visible one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ListNav {
    pub sel: usize,
    pub offset: usize,
}

impl ListNav {
    pub fn at(sel: usize) -> ListNav {
        ListNav { sel, offset: 0 }
    }

    /// Moves the selection by `delta`, clamped to `0..len`.
    pub fn move_by(&mut self, delta: isize, len: usize) {
        let last = len.saturating_sub(1) as isize;
        self.sel = (self.sel as isize + delta).clamp(0, last) as usize;
    }

    pub fn set(&mut self, sel: usize, len: usize) {
        self.sel = sel.min(len.saturating_sub(1));
    }

    /// Scrolls just enough to show the selection in a window of `visible` items.
    pub fn reveal(&mut self, len: usize, visible: usize) {
        let visible = visible.max(1);
        self.sel = self.sel.min(len.saturating_sub(1));
        if self.sel < self.offset {
            self.offset = self.sel;
        } else if self.sel >= self.offset + visible {
            self.offset = self.sel + 1 - visible;
        }
        self.offset = self.offset.min(len.saturating_sub(visible));
    }
}

/// Numeric range of a slider.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub big: f64,
}

impl Span {
    /// Where `value` sits between the ends, from 0 to 1.
    pub fn fraction(&self, value: f64) -> f64 {
        if self.max <= self.min {
            return 0.0;
        }
        ((value - self.min) / (self.max - self.min)).clamp(0.0, 1.0)
    }

    /// Snaps to the step grid and keeps the value inside the range.
    pub fn snap(&self, value: f64) -> f64 {
        let steps = ((value - self.min) / self.step).round();
        (self.min + steps * self.step).clamp(self.min, self.max)
    }

    /// One step (or a big step) up or down.
    pub fn nudge(&self, value: f64, direction: i32, big: bool) -> f64 {
        let amount = if big { self.big } else { self.step };
        (value + f64::from(direction) * amount).clamp(self.min, self.max)
    }

    /// The value under column `x` of a track that spans `first..=last`.
    pub fn at_column(&self, x: usize, first: usize, last: usize) -> f64 {
        if last <= first {
            return self.min;
        }
        let t = (x.clamp(first, last) - first) as f64 / (last - first) as f64;
        self.snap(self.min + t * (self.max - self.min))
    }
}

#[cfg(test)]
mod tests {
    use super::super::event::Mods;
    use super::*;

    fn press(input: &mut TextInput, key: Key) {
        input.handle(&KeyEvent::plain(key));
    }

    fn type_text(input: &mut TextInput, text: &str) {
        for c in text.chars() {
            press(input, Key::Char(c));
        }
    }

    #[test]
    fn typing_inserts_at_the_cursor() {
        let mut input = TextInput::new("ac");
        press(&mut input, Key::Left);
        type_text(&mut input, "b");
        assert_eq!(input.text(), "abc");
        assert_eq!(input.cursor(), 2);
        type_text(&mut input, "ção");
        assert_eq!(input.text(), "abçãoc");
    }

    #[test]
    fn deleting_and_moving() {
        let mut input = TextInput::new("hello");
        press(&mut input, Key::Backspace);
        assert_eq!(input.text(), "hell");
        press(&mut input, Key::Home);
        press(&mut input, Key::Delete);
        assert_eq!(input.text(), "ell");
        press(&mut input, Key::Backspace);
        assert_eq!(input.text(), "ell");
        press(&mut input, Key::End);
        press(&mut input, Key::Delete);
        assert_eq!(input.text(), "ell");
        assert_eq!(input.cursor(), 3);
        press(&mut input, Key::Right);
        assert_eq!(input.cursor(), 3);
    }

    #[test]
    fn control_shortcuts_edit_by_words_and_lines() {
        let mut input = TextInput::new("one two three");
        input.handle(&KeyEvent::ctrl('w'));
        assert_eq!(input.text(), "one two ");
        input.handle(&KeyEvent::new(Key::Left, Mods::CTRL));
        assert_eq!(input.cursor(), 4);
        input.handle(&KeyEvent::new(Key::Right, Mods::CTRL));
        assert_eq!(input.cursor(), 7);
        input.handle(&KeyEvent::ctrl('a'));
        input.handle(&KeyEvent::ctrl('k'));
        assert!(input.is_empty());
        let mut input = TextInput::new("abc");
        press(&mut input, Key::Left);
        input.handle(&KeyEvent::ctrl('u'));
        assert_eq!(input.text(), "c");
        assert_eq!(input.cursor(), 0);
    }

    #[test]
    fn keys_for_the_owner_are_not_consumed() {
        let mut input = TextInput::new("x");
        for key in [
            Key::Enter,
            Key::Esc,
            Key::Tab,
            Key::Up,
            Key::Down,
            Key::PageUp,
        ] {
            assert!(!input.handle(&KeyEvent::plain(key)), "{key:?}");
        }
        assert!(!input.handle(&KeyEvent::ctrl('s')));
        assert!(!input.handle(&KeyEvent::new(
            Key::Char('x'),
            Mods {
                ctrl: false,
                alt: true,
                shift: false
            }
        )));
        assert_eq!(input.text(), "x");
    }

    #[test]
    fn window_keeps_the_cursor_visible() {
        let input = TextInput::new("abcdefghij");
        assert_eq!(input.window(20), ("abcdefghij".to_string(), 10));
        assert_eq!(input.window(5), ("ghij".to_string(), 4));
        let mut input = TextInput::new("abcdefghij");
        input.handle(&KeyEvent::plain(Key::Home));
        assert_eq!(input.window(4), ("abcd".to_string(), 0));
    }

    #[test]
    fn list_navigation_clamps_and_scrolls() {
        let mut nav = ListNav::default();
        nav.move_by(-3, 10);
        assert_eq!(nav.sel, 0);
        nav.move_by(7, 10);
        nav.reveal(10, 4);
        assert_eq!((nav.sel, nav.offset), (7, 4));
        nav.move_by(50, 10);
        nav.reveal(10, 4);
        assert_eq!((nav.sel, nav.offset), (9, 6));
        nav.set(1, 10);
        nav.reveal(10, 4);
        assert_eq!((nav.sel, nav.offset), (1, 1));
        let mut empty = ListNav::default();
        empty.move_by(5, 0);
        empty.reveal(0, 4);
        assert_eq!((empty.sel, empty.offset), (0, 0));
    }

    #[test]
    fn sliders_snap_nudge_and_map_columns() {
        let size = Span {
            min: 4.0,
            max: 100.0,
            step: 0.5,
            big: 2.0,
        };
        assert_eq!(size.fraction(4.0), 0.0);
        assert_eq!(size.fraction(100.0), 1.0);
        assert_eq!(size.nudge(12.0, 1, false), 12.5);
        assert_eq!(size.nudge(12.0, -1, true), 10.0);
        assert_eq!(size.nudge(4.0, -1, false), 4.0);
        assert_eq!(size.snap(12.3), 12.5);
        assert_eq!(size.at_column(0, 10, 25), 4.0);
        assert_eq!(size.at_column(99, 10, 25), 100.0);
        assert_eq!(size.at_column(5, 10, 25), 4.0);
        let lines = Span {
            min: 0.0,
            max: 1_000_000.0,
            step: 1000.0,
            big: 10_000.0,
        };
        assert_eq!(lines.at_column(17, 10, 20), 700_000.0);
        assert_eq!(lines.nudge(10_000.0, 1, false), 11_000.0);
    }
}
