//! Input events shared by every backend (console records, VT bytes, scripts) and the mapping of
//! a key press onto the key chords `config.rs` knows.

use rterm::core::config::{KeyChord, KeyName};

/// Modifier keys held during an event.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

impl Mods {
    pub const NONE: Mods = Mods {
        ctrl: false,
        alt: false,
        shift: false,
    };
    pub const CTRL: Mods = Mods {
        ctrl: true,
        alt: false,
        shift: false,
    };
    pub const SHIFT: Mods = Mods {
        ctrl: false,
        alt: false,
        shift: true,
    };

    pub fn any(self) -> bool {
        self.ctrl || self.alt || self.shift
    }
}

/// A key, independent of modifiers. `Char` holds the typed character, or the unshifted base
/// character when Ctrl or Alt is held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Enter,
    Esc,
    Tab,
    Backspace,
    Delete,
    Insert,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    F(u8),
}

/// A key press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyEvent {
    pub key: Key,
    pub mods: Mods,
}

impl KeyEvent {
    pub fn new(key: Key, mods: Mods) -> KeyEvent {
        KeyEvent { key, mods }
    }

    pub fn plain(key: Key) -> KeyEvent {
        KeyEvent::new(key, Mods::NONE)
    }

    pub fn ch(c: char) -> KeyEvent {
        KeyEvent::plain(Key::Char(c))
    }

    #[cfg(test)]
    pub fn ctrl(c: char) -> KeyEvent {
        KeyEvent::new(Key::Char(c), Mods::CTRL)
    }

    /// The chord this press would bind in `[keys]`.
    pub fn chord(&self) -> Option<KeyChord> {
        let key = match self.key {
            Key::Char(c) => char_key(c)?,
            Key::Enter => KeyName::Enter,
            Key::Esc => KeyName::Escape,
            Key::Tab => KeyName::Tab,
            Key::Backspace => KeyName::Backspace,
            Key::Delete => KeyName::Delete,
            Key::Insert => KeyName::Insert,
            Key::Up => KeyName::Up,
            Key::Down => KeyName::Down,
            Key::Left => KeyName::Left,
            Key::Right => KeyName::Right,
            Key::Home => KeyName::Home,
            Key::End => KeyName::End,
            Key::PageUp => KeyName::PageUp,
            Key::PageDown => KeyName::PageDown,
            Key::F(n) if (1..=24).contains(&n) => KeyName::F(n),
            Key::F(_) => return None,
        };
        Some(KeyChord {
            ctrl: self.mods.ctrl,
            alt: self.mods.alt,
            shift: self.mods.shift,
            key,
        })
    }
}

fn char_key(c: char) -> Option<KeyName> {
    Some(match c {
        ' ' => KeyName::Space,
        '+' | '=' => KeyName::Plus,
        '-' | '_' => KeyName::Minus,
        ',' | '<' => KeyName::Comma,
        '.' | '>' => KeyName::Period,
        c if c.is_ascii_alphabetic() => KeyName::Char(c.to_ascii_lowercase()),
        c if c.is_ascii_digit() => KeyName::Char(c),
        _ => return None,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseKind {
    Down(Button),
    Up(Button),
    Drag(Button),
    Moved,
    ScrollUp,
    ScrollDown,
}

/// A mouse event at a cell (0-based).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MouseEvent {
    pub kind: MouseKind,
    pub col: usize,
    pub row: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Key(KeyEvent),
    Mouse(MouseEvent),
    /// The terminal changed size: columns, rows.
    Resize(usize, usize),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chord(event: KeyEvent) -> Option<String> {
        use rterm::core::settings::chords::chord_text;
        event.chord().map(|c| chord_text(&c))
    }

    #[test]
    fn letters_digits_and_punctuation_map_to_config_keys() {
        assert_eq!(chord(KeyEvent::ctrl('t')).as_deref(), Some("ctrl+t"));
        assert_eq!(chord(KeyEvent::ch('T')).as_deref(), Some("t"));
        assert_eq!(chord(KeyEvent::ctrl('0')).as_deref(), Some("ctrl+0"));
        assert_eq!(chord(KeyEvent::ctrl('=')).as_deref(), Some("ctrl+plus"));
        assert_eq!(chord(KeyEvent::ctrl('-')).as_deref(), Some("ctrl+minus"));
        assert_eq!(chord(KeyEvent::ctrl(',')).as_deref(), Some("ctrl+comma"));
        assert_eq!(chord(KeyEvent::ch(' ')).as_deref(), Some("space"));
        assert_eq!(chord(KeyEvent::ch('é')), None);
    }

    #[test]
    fn named_keys_and_modifiers_map_to_config_keys() {
        let ctrl_shift = Mods {
            ctrl: true,
            alt: false,
            shift: true,
        };
        assert_eq!(
            chord(KeyEvent::new(Key::PageUp, ctrl_shift)).as_deref(),
            Some("ctrl+shift+pageup")
        );
        assert_eq!(chord(KeyEvent::plain(Key::F(5))).as_deref(), Some("f5"));
        assert_eq!(chord(KeyEvent::plain(Key::F(30))), None);
        assert_eq!(chord(KeyEvent::plain(Key::Esc)).as_deref(), Some("escape"));
    }
}
