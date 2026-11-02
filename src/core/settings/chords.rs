//! Key chords as text (`ctrl+shift+t`) and as keycap labels (`Ctrl`, `Shift`, `T`), plus the
//! action names used in `[keys]`. Mirrors the rules of `config.rs`; `tests/settings_sync.rs`
//! checks that both read every spelling the same way.

use crate::core::config::{Action, KeyChord, KeyName};

/// Parses `ctrl+shift+t` and similar. Case-insensitive, modifiers in any order, each at most once.
pub fn parse_chord(text: &str) -> Option<KeyChord> {
    let lower = text.to_ascii_lowercase();
    let parts: Vec<&str> = lower.split('+').map(str::trim).collect();
    let (key_part, modifiers) = parts.split_last()?;
    let (mut ctrl, mut alt, mut shift) = (false, false, false);
    for &modifier in modifiers {
        let flag = match modifier {
            "ctrl" => &mut ctrl,
            "alt" => &mut alt,
            "shift" => &mut shift,
            _ => return None,
        };
        if *flag {
            return None;
        }
        *flag = true;
    }
    Some(KeyChord {
        ctrl,
        alt,
        shift,
        key: parse_key(key_part)?,
    })
}

fn parse_key(name: &str) -> Option<KeyName> {
    let named = match name {
        "up" => KeyName::Up,
        "down" => KeyName::Down,
        "left" => KeyName::Left,
        "right" => KeyName::Right,
        "tab" => KeyName::Tab,
        "enter" => KeyName::Enter,
        "esc" | "escape" => KeyName::Escape,
        "space" => KeyName::Space,
        "backspace" => KeyName::Backspace,
        "home" => KeyName::Home,
        "end" => KeyName::End,
        "pageup" => KeyName::PageUp,
        "pagedown" => KeyName::PageDown,
        "insert" => KeyName::Insert,
        "delete" => KeyName::Delete,
        "plus" => KeyName::Plus,
        "minus" => KeyName::Minus,
        "comma" => KeyName::Comma,
        "period" => KeyName::Period,
        _ => return parse_char_or_function(name),
    };
    Some(named)
}

fn parse_char_or_function(name: &str) -> Option<KeyName> {
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        return (c.is_ascii_lowercase() || c.is_ascii_digit()).then_some(KeyName::Char(c));
    }
    let digits = name.strip_prefix('f')?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: u8 = digits.parse().ok()?;
    (1..=24).contains(&n).then_some(KeyName::F(n))
}

/// The key as written in the file: `t`, `f5`, `pageup`, `plus`.
fn key_text(key: KeyName) -> String {
    match key {
        KeyName::Char(c) => c.to_string(),
        KeyName::F(n) => format!("f{n}"),
        KeyName::Up => "up".into(),
        KeyName::Down => "down".into(),
        KeyName::Left => "left".into(),
        KeyName::Right => "right".into(),
        KeyName::Tab => "tab".into(),
        KeyName::Enter => "enter".into(),
        KeyName::Escape => "escape".into(),
        KeyName::Space => "space".into(),
        KeyName::Backspace => "backspace".into(),
        KeyName::Home => "home".into(),
        KeyName::End => "end".into(),
        KeyName::PageUp => "pageup".into(),
        KeyName::PageDown => "pagedown".into(),
        KeyName::Insert => "insert".into(),
        KeyName::Delete => "delete".into(),
        KeyName::Plus => "plus".into(),
        KeyName::Minus => "minus".into(),
        KeyName::Comma => "comma".into(),
        KeyName::Period => "period".into(),
    }
}

/// The chord as written to the file, modifiers in the order `ctrl`, `alt`, `shift`.
pub fn chord_text(chord: &KeyChord) -> String {
    let mut parts: Vec<String> = Vec::new();
    for (on, name) in [
        (chord.ctrl, "ctrl"),
        (chord.alt, "alt"),
        (chord.shift, "shift"),
    ] {
        if on {
            parts.push(name.into());
        }
    }
    parts.push(key_text(chord.key));
    parts.join("+")
}

/// Label of the key itself on a keycap.
fn key_label(key: KeyName) -> String {
    match key {
        KeyName::Char(c) => c.to_ascii_uppercase().to_string(),
        KeyName::F(n) => format!("F{n}"),
        KeyName::Up => "↑".into(),
        KeyName::Down => "↓".into(),
        KeyName::Left => "←".into(),
        KeyName::Right => "→".into(),
        KeyName::Tab => "Tab".into(),
        KeyName::Enter => "Enter".into(),
        KeyName::Escape => "Esc".into(),
        KeyName::Space => "Espaço".into(),
        KeyName::Backspace => "Backspace".into(),
        KeyName::Home => "Home".into(),
        KeyName::End => "End".into(),
        KeyName::PageUp => "PgUp".into(),
        KeyName::PageDown => "PgDn".into(),
        KeyName::Insert => "Ins".into(),
        KeyName::Delete => "Del".into(),
        KeyName::Plus => "+".into(),
        KeyName::Minus => "-".into(),
        KeyName::Comma => ",".into(),
        KeyName::Period => ".".into(),
    }
}

/// Keycap labels in display order: `["Ctrl", "Shift", "T"]`.
pub fn chord_caps(chord: &KeyChord) -> Vec<String> {
    let mut caps: Vec<String> = Vec::new();
    for (on, name) in [
        (chord.ctrl, "Ctrl"),
        (chord.alt, "Alt"),
        (chord.shift, "Shift"),
    ] {
        if on {
            caps.push(name.into());
        }
    }
    caps.push(key_label(chord.key));
    caps
}

/// The `[keys]` name of an action (`new_tab`, `focus_left`), derived from its `Debug` form so a
/// new variant in `config.rs` is named without touching this file.
pub fn action_name(action: Action) -> String {
    let debug = format!("{action:?}");
    let mut out = String::new();
    for c in debug.chars() {
        match c {
            '(' => out.push('_'),
            ')' => {}
            c if c.is_ascii_uppercase() => {
                if !out.is_empty() && !out.ends_with('_') {
                    out.push('_');
                }
                out.push(c.to_ascii_lowercase());
            }
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::layout::Direction;

    #[test]
    fn parse_and_format_round_trip() {
        for text in [
            "ctrl+shift+t",
            "alt+shift+plus",
            "ctrl+0",
            "f12",
            "alt+left",
            "shift+pageup",
            "ctrl+comma",
            "escape",
        ] {
            assert_eq!(chord_text(&parse_chord(text).unwrap()), text);
        }
    }

    #[test]
    fn parse_accepts_any_case_order_and_the_esc_alias() {
        assert_eq!(parse_chord("Shift+CTRL+T"), parse_chord("ctrl+shift+t"));
        assert_eq!(parse_chord("esc"), parse_chord("escape"));
    }

    #[test]
    fn parse_rejects_what_config_rejects() {
        for text in [
            "",
            "+",
            "ctrl+",
            "ctrl+ctrl+a",
            "super+a",
            "ab",
            "f0",
            "f25",
        ] {
            let result = parse_chord(text);
            assert!(result.is_none(), "{text:?} parsed as {result:?}");
        }
        assert!(parse_chord("f24").is_some());
    }

    #[test]
    fn caps_are_ordered_and_readable() {
        let chord = parse_chord("ctrl+shift+pageup").unwrap();
        assert_eq!(chord_caps(&chord), ["Ctrl", "Shift", "PgUp"]);
        let chord = parse_chord("alt+up").unwrap();
        assert_eq!(chord_caps(&chord), ["Alt", "↑"]);
    }

    #[test]
    fn action_names_follow_the_config_spelling() {
        assert_eq!(action_name(Action::NewTab), "new_tab");
        assert_eq!(action_name(Action::ScrollToTop), "scroll_to_top");
        assert_eq!(action_name(Action::Focus(Direction::Left)), "focus_left");
        assert_eq!(action_name(Action::Resize(Direction::Down)), "resize_down");
        assert_eq!(action_name(Action::FontReset), "font_reset");
    }
}
