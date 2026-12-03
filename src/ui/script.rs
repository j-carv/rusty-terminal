//! Scripted input for `--script` and `--demo`: a comma-separated list of events.
//!
//! - keys: `up`, `down`, `left`, `right`, `enter`, `esc`, `tab`, `space`, `backspace`, `delete`,
//!   `home`, `end`, `pageup`, `pagedown`, `comma`, `f1`..`f24`, one character (`a`, `/`, `?`),
//!   optionally with `ctrl+`, `alt+` and `shift+` in front (`ctrl+s`, `shift+tab`)
//! - `text:abc` types the characters one by one
//! - mouse (column, row): `click:10;5`, `drag:12;5`, `release:12;5`, `wheel:up:10;5`,
//!   `wheel:down:10;5`
//! - `resize:80x24`

use super::event::{Button, Event, Key, KeyEvent, Mods, MouseEvent, MouseKind};

/// Parses a script into events.
pub fn parse(script: &str) -> Result<Vec<Event>, String> {
    let mut events = Vec::new();
    for token in script.split(',').map(str::trim).filter(|t| !t.is_empty()) {
        parse_token(token, &mut events).map_err(|e| format!("{token:?}: {e}"))?;
    }
    Ok(events)
}

fn parse_token(token: &str, out: &mut Vec<Event>) -> Result<(), String> {
    if let Some(text) = token.strip_prefix("text:") {
        out.extend(text.chars().map(|c| Event::Key(KeyEvent::ch(c))));
        return Ok(());
    }
    if let Some(size) = token.strip_prefix("resize:") {
        let (w, h) = parse_pair(size, 'x')?;
        out.push(Event::Resize(w, h));
        return Ok(());
    }
    if let Some(event) = parse_mouse(token)? {
        out.push(event);
        return Ok(());
    }
    out.push(Event::Key(parse_key(token)?));
    Ok(())
}

fn parse_pair(text: &str, separator: char) -> Result<(usize, usize), String> {
    let (a, b) = text
        .split_once(separator)
        .ok_or_else(|| format!("expected A{separator}B"))?;
    let number = |s: &str| s.trim().parse::<usize>().map_err(|e| e.to_string());
    Ok((number(a)?, number(b)?))
}

fn parse_mouse(token: &str) -> Result<Option<Event>, String> {
    let at = |kind: MouseKind, position: &str| -> Result<Option<Event>, String> {
        // Positions use `;` inside a comma-separated script: `click:10;5`.
        let (col, row) = parse_pair(position, ';')?;
        Ok(Some(Event::Mouse(MouseEvent { kind, col, row })))
    };
    if let Some(p) = token.strip_prefix("click:") {
        return at(MouseKind::Down(Button::Left), p);
    }
    if let Some(p) = token.strip_prefix("drag:") {
        return at(MouseKind::Drag(Button::Left), p);
    }
    if let Some(p) = token.strip_prefix("release:") {
        return at(MouseKind::Up(Button::Left), p);
    }
    if let Some(p) = token.strip_prefix("wheel:up:") {
        return at(MouseKind::ScrollUp, p);
    }
    if let Some(p) = token.strip_prefix("wheel:down:") {
        return at(MouseKind::ScrollDown, p);
    }
    Ok(None)
}

fn parse_key(token: &str) -> Result<KeyEvent, String> {
    let mut mods = Mods::NONE;
    let mut rest = token;
    loop {
        if let Some(r) = rest.strip_prefix("ctrl+") {
            mods.ctrl = true;
            rest = r;
        } else if let Some(r) = rest.strip_prefix("alt+") {
            mods.alt = true;
            rest = r;
        } else if let Some(r) = rest.strip_prefix("shift+") {
            mods.shift = true;
            rest = r;
        } else {
            break;
        }
    }
    let key = match rest {
        "up" => Key::Up,
        "down" => Key::Down,
        "left" => Key::Left,
        "right" => Key::Right,
        "enter" => Key::Enter,
        "esc" | "escape" => Key::Esc,
        "tab" => Key::Tab,
        "space" => Key::Char(' '),
        "comma" => Key::Char(','),
        "backspace" => Key::Backspace,
        "delete" => Key::Delete,
        "insert" => Key::Insert,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" => Key::PageUp,
        "pagedown" => Key::PageDown,
        _ => named_or_char(rest)?,
    };
    Ok(KeyEvent::new(key, mods))
}

fn named_or_char(name: &str) -> Result<Key, String> {
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        return Ok(Key::Char(c));
    }
    name.strip_prefix('f')
        .and_then(|n| n.parse::<u8>().ok())
        .filter(|n| (1..=24).contains(n))
        .map(Key::F)
        .ok_or_else(|| "unknown key".to_string())
}

/// The scripts behind `--demo <name>`: each reaches one screen from a fresh start.
pub fn demo(name: &str) -> Option<&'static str> {
    Some(match name {
        "main" => "3,down,down",
        "theme" => "",
        "themes" => "enter",
        "color" => "down,enter",
        "font" => "3,enter",
        "edit" => "5,enter",
        "capture" => "9,enter",
        "conflict" => "9,enter,ctrl+shift+w",
        "search" => "/,text:col",
        "confirm" => "4,right,esc",
        "help" => "?",
        "light" => "enter,down,enter",
        "shortcuts" => "9",
        "profiles" => "tab,end,tab",
        "profile" => "tab,end,tab,end,enter",
        "keys" => "6,right,right,right",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(script: &str) -> Vec<Event> {
        parse(script).unwrap()
    }

    #[test]
    fn keys_with_modifiers() {
        assert_eq!(
            keys("ctrl+s,shift+tab,alt+left"),
            [
                Event::Key(KeyEvent::ctrl('s')),
                Event::Key(KeyEvent::new(Key::Tab, Mods::SHIFT)),
                Event::Key(KeyEvent::new(
                    Key::Left,
                    Mods {
                        ctrl: false,
                        alt: true,
                        shift: false
                    }
                )),
            ]
        );
    }

    #[test]
    fn characters_text_and_named_keys() {
        assert_eq!(
            keys("/,text:ab,comma,f5,esc"),
            [
                Event::Key(KeyEvent::ch('/')),
                Event::Key(KeyEvent::ch('a')),
                Event::Key(KeyEvent::ch('b')),
                Event::Key(KeyEvent::ch(',')),
                Event::Key(KeyEvent::plain(Key::F(5))),
                Event::Key(KeyEvent::plain(Key::Esc)),
            ]
        );
    }

    #[test]
    fn mouse_and_resize() {
        assert_eq!(
            keys("click:10;5,drag:12;5,release:12;5,wheel:down:3;4,resize:80x24"),
            [
                Event::Mouse(MouseEvent {
                    kind: MouseKind::Down(Button::Left),
                    col: 10,
                    row: 5
                }),
                Event::Mouse(MouseEvent {
                    kind: MouseKind::Drag(Button::Left),
                    col: 12,
                    row: 5
                }),
                Event::Mouse(MouseEvent {
                    kind: MouseKind::Up(Button::Left),
                    col: 12,
                    row: 5
                }),
                Event::Mouse(MouseEvent {
                    kind: MouseKind::ScrollDown,
                    col: 3,
                    row: 4
                }),
                Event::Resize(80, 24),
            ]
        );
    }

    #[test]
    fn mistakes_name_the_token() {
        assert!(parse("wibble").unwrap_err().contains("wibble"));
        assert!(parse("click:1").is_err());
        assert!(parse("f99").is_err());
        assert!(parse("").unwrap().is_empty());
    }

    #[test]
    fn every_demo_script_parses() {
        for name in [
            "main",
            "theme",
            "themes",
            "color",
            "font",
            "edit",
            "capture",
            "conflict",
            "search",
            "confirm",
            "help",
            "light",
            "shortcuts",
            "keys",
        ] {
            parse(demo(name).unwrap()).unwrap();
        }
        assert!(demo("nope").is_none());
    }
}
