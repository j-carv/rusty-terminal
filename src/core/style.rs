//! Colors, SGR attributes and the interned style table.
//!
//! A grid cell does not carry colors itself: it holds a `u32` index into the
//! grid's [`StyleTable`]. Real terminals use few distinct styles at a time, so
//! this keeps a cell at 8 bytes while still allowing truecolor and hyperlinks.

use std::collections::HashMap;

/// A foreground, background or underline color.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Color {
    #[default]
    Default,
    /// Palette index: 0-7 normal, 8-15 bright, 16-255 cube and gray ramp.
    Indexed(u8),
    Rgb(u8, u8, u8),
}

/// Bit flags for [`Style::attrs`].
pub mod attr {
    pub const BOLD: u16 = 1 << 0;
    pub const DIM: u16 = 1 << 1;
    pub const ITALIC: u16 = 1 << 2;
    pub const BLINK: u16 = 1 << 3;
    pub const INVERSE: u16 = 1 << 4;
    pub const HIDDEN: u16 = 1 << 5;
    pub const STRIKE: u16 = 1 << 6;
    pub const OVERLINE: u16 = 1 << 7;
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Underline {
    #[default]
    None,
    Single,
    Double,
    Curly,
    Dotted,
    Dashed,
}

/// Everything SGR can set, plus the active OSC 8 hyperlink.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct Style {
    pub fg: Color,
    pub bg: Color,
    /// Underline color (SGR 58/59).
    pub ul_color: Color,
    pub attrs: u16,
    pub underline: Underline,
    /// 1-based index into the grid's hyperlink table; 0 means no link.
    pub link: u32,
}

impl Style {
    pub fn has(&self, flag: u16) -> bool {
        self.attrs & flag != 0
    }

    pub fn set(&mut self, flag: u16, on: bool) {
        if on {
            self.attrs |= flag;
        } else {
            self.attrs &= !flag;
        }
    }
}

/// Interning table: equal styles share one id. Id 0 is always the default style.
#[derive(Clone, Debug)]
pub struct StyleTable {
    styles: Vec<Style>,
    map: HashMap<Style, u32>,
}

impl Default for StyleTable {
    fn default() -> Self {
        Self::new()
    }
}

impl StyleTable {
    pub fn new() -> Self {
        Self::from_styles(vec![Style::default()])
    }

    /// Builds a table whose ids are the positions in `styles` (`styles[0]` must be the default).
    pub fn from_styles(styles: Vec<Style>) -> Self {
        let map = styles
            .iter()
            .enumerate()
            .map(|(i, s)| (*s, i as u32))
            .collect();
        StyleTable { styles, map }
    }

    pub fn intern(&mut self, style: Style) -> u32 {
        if let Some(&id) = self.map.get(&style) {
            return id;
        }
        let id = self.styles.len() as u32;
        self.styles.push(style);
        self.map.insert(style, id);
        id
    }

    /// Looks a style up; an out-of-range id yields the default style.
    pub fn get(&self, id: u32) -> &Style {
        self.styles.get(id as usize).unwrap_or(&self.styles[0])
    }

    pub fn len(&self) -> usize {
        self.styles.len()
    }

    pub fn is_empty(&self) -> bool {
        self.styles.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interning_dedups_and_default_is_zero() {
        let mut t = StyleTable::new();
        assert_eq!(t.intern(Style::default()), 0);
        let red = Style {
            fg: Color::Indexed(1),
            ..Style::default()
        };
        let a = t.intern(red);
        assert_eq!(a, 1);
        assert_eq!(t.intern(red), a);
        assert_eq!(t.len(), 2);
        assert_eq!(*t.get(a), red);
        assert_eq!(*t.get(999), Style::default());
    }

    #[test]
    fn attr_flags() {
        let mut s = Style::default();
        s.set(attr::BOLD, true);
        s.set(attr::ITALIC, true);
        s.set(attr::BOLD, false);
        assert!(!s.has(attr::BOLD) && s.has(attr::ITALIC));
    }
}
