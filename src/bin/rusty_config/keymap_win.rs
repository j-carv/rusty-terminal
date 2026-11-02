//! Maps Windows console input record fields (virtual key, character, control-key state, mouse
//! button bits) onto [`Event`]s. Pure integer logic, so it is tested on every host even though
//! only the Windows backend calls it.

// Only the Windows backend calls this; the logic is plain integers so every host tests it.
#![cfg_attr(not(windows), allow(dead_code))]

use super::event::{Button, Event, Key, KeyEvent, Mods, MouseEvent, MouseKind};

const RIGHT_ALT: u32 = 0x0001;
const LEFT_ALT: u32 = 0x0002;
const RIGHT_CTRL: u32 = 0x0004;
const LEFT_CTRL: u32 = 0x0008;
const SHIFT: u32 = 0x0010;

const LEFT_BUTTON: u32 = 0x0001;
const RIGHT_BUTTON: u32 = 0x0002;
const MIDDLE_BUTTON: u32 = 0x0004;

const MOUSE_MOVED: u32 = 0x0001;
const MOUSE_WHEELED: u32 = 0x0004;

/// Translates a key record. Releases and lone modifier presses produce nothing.
pub fn key_event(down: bool, vk: u16, ch: u16, state: u32) -> Option<KeyEvent> {
    if !down {
        return None;
    }
    let mut mods = Mods {
        ctrl: state & (LEFT_CTRL | RIGHT_CTRL) != 0,
        alt: state & (LEFT_ALT | RIGHT_ALT) != 0,
        shift: state & SHIFT != 0,
    };
    // AltGr is reported as Ctrl+Alt together with the character it produced.
    if mods.ctrl && mods.alt && ch >= 0x20 {
        mods.ctrl = false;
        mods.alt = false;
    }
    let key = match vk {
        // Shift, Control, Menu, CapsLock, Win keys, NumLock, ScrollLock, left/right modifiers.
        0x10..=0x12 | 0x14 | 0x5B | 0x5C | 0x90 | 0x91 | 0xA0..=0xA5 => return None,
        0x08 => Key::Backspace,
        0x09 => Key::Tab,
        0x0D => Key::Enter,
        0x1B => Key::Esc,
        0x21 => Key::PageUp,
        0x22 => Key::PageDown,
        0x23 => Key::End,
        0x24 => Key::Home,
        0x25 => Key::Left,
        0x26 => Key::Up,
        0x27 => Key::Right,
        0x28 => Key::Down,
        0x2D => Key::Insert,
        0x2E => Key::Delete,
        0x70..=0x87 => Key::F((vk - 0x70 + 1) as u8),
        _ => character_key(vk, ch, mods)?,
    };
    Some(KeyEvent::new(key, mods))
}

fn character_key(vk: u16, ch: u16, mods: Mods) -> Option<Key> {
    if !mods.ctrl && !mods.alt {
        let c = char::from_u32(u32::from(ch)).filter(|c| !c.is_control())?;
        return Some(Key::Char(c));
    }
    // With Ctrl or Alt the character may be a control code: use the key itself.
    let base = match vk {
        0x30..=0x39 => char::from(vk as u8),
        0x41..=0x5A => char::from(vk as u8).to_ascii_lowercase(),
        0x60..=0x69 => char::from(b'0' + (vk - 0x60) as u8),
        0x20 => ' ',
        0x6B => '+',
        0x6D => '-',
        0xBA => ';',
        0xBB => '=',
        0xBC => ',',
        0xBD => '-',
        0xBE => '.',
        0xBF => '/',
        0xC0 => '`',
        0xDB => '[',
        0xDC => '\\',
        0xDD => ']',
        0xDE => '\'',
        _ => {
            return char::from_u32(u32::from(ch))
                .filter(|c| !c.is_control())
                .map(Key::Char)
        }
    };
    Some(Key::Char(base))
}

/// Turns mouse records into press/release/drag events by remembering the previous button state.
#[derive(Default)]
pub struct MouseTracker {
    buttons: u32,
}

impl MouseTracker {
    pub fn event(&mut self, x: i16, y: i16, buttons: u32, flags: u32) -> Option<Event> {
        let (col, row) = (x.max(0) as usize, y.max(0) as usize);
        let previous = std::mem::replace(&mut self.buttons, buttons & 0xFFFF);
        let kind = if flags & MOUSE_WHEELED != 0 {
            // The wheel delta is the signed high word of the button state.
            if (buttons as i32) > 0 {
                MouseKind::ScrollUp
            } else {
                MouseKind::ScrollDown
            }
        } else if flags & MOUSE_MOVED != 0 {
            match first_button(buttons) {
                Some(button) => MouseKind::Drag(button),
                None => MouseKind::Moved,
            }
        } else {
            let changed = (buttons & 0xFFFF) ^ previous;
            let button = first_button(changed)?;
            if buttons & changed != 0 {
                MouseKind::Down(button)
            } else {
                MouseKind::Up(button)
            }
        };
        Some(Event::Mouse(MouseEvent { kind, col, row }))
    }
}

fn first_button(bits: u32) -> Option<Button> {
    if bits & LEFT_BUTTON != 0 {
        Some(Button::Left)
    } else if bits & RIGHT_BUTTON != 0 {
        Some(Button::Right)
    } else if bits & MIDDLE_BUTTON != 0 {
        Some(Button::Middle)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_keys() {
        assert_eq!(
            key_event(true, 0x41, 'a' as u16, 0),
            Some(KeyEvent::ch('a'))
        );
        assert_eq!(
            key_event(true, 0x41, 'A' as u16, SHIFT),
            Some(KeyEvent::new(Key::Char('A'), Mods::SHIFT))
        );
        assert_eq!(
            key_event(true, 0x20, ' ' as u16, 0),
            Some(KeyEvent::ch(' '))
        );
        assert_eq!(
            key_event(true, 0xC7, 'ç' as u16, 0),
            Some(KeyEvent::ch('ç'))
        );
    }

    #[test]
    fn releases_and_modifier_keys_are_ignored() {
        assert_eq!(key_event(false, 0x41, 'a' as u16, 0), None);
        for vk in [0x10, 0x11, 0x12, 0x14, 0x5B, 0xA0, 0xA3, 0xA5] {
            assert_eq!(key_event(true, vk, 0, 0), None, "vk {vk:#x}");
        }
    }

    #[test]
    fn control_letters_use_the_virtual_key_not_the_control_code() {
        assert_eq!(
            key_event(true, 0x53, 0x13, LEFT_CTRL),
            Some(KeyEvent::ctrl('s'))
        );
        let ctrl_shift = Mods {
            ctrl: true,
            alt: false,
            shift: true,
        };
        assert_eq!(
            key_event(true, 0x54, 0x14, LEFT_CTRL | SHIFT),
            Some(KeyEvent::new(Key::Char('t'), ctrl_shift))
        );
        assert_eq!(
            key_event(true, 0xBB, '=' as u16, RIGHT_CTRL),
            Some(KeyEvent::ctrl('='))
        );
        assert_eq!(
            key_event(true, 0x30, '0' as u16, LEFT_CTRL),
            Some(KeyEvent::ctrl('0'))
        );
    }

    #[test]
    fn altgr_characters_are_plain_text() {
        assert_eq!(
            key_event(true, 0x32, '@' as u16, LEFT_CTRL | RIGHT_ALT),
            Some(KeyEvent::ch('@'))
        );
    }

    #[test]
    fn navigation_and_function_keys() {
        let alt = Mods {
            ctrl: false,
            alt: true,
            shift: false,
        };
        assert_eq!(
            key_event(true, 0x25, 0, LEFT_ALT),
            Some(KeyEvent::new(Key::Left, alt))
        );
        assert_eq!(
            key_event(true, 0x0D, 13, 0),
            Some(KeyEvent::plain(Key::Enter))
        );
        assert_eq!(
            key_event(true, 0x1B, 27, 0),
            Some(KeyEvent::plain(Key::Esc))
        );
        assert_eq!(
            key_event(true, 0x2E, 0, 0),
            Some(KeyEvent::plain(Key::Delete))
        );
        assert_eq!(
            key_event(true, 0x22, 0, 0),
            Some(KeyEvent::plain(Key::PageDown))
        );
        assert_eq!(
            key_event(true, 0x70, 0, 0),
            Some(KeyEvent::plain(Key::F(1)))
        );
        assert_eq!(
            key_event(true, 0x87, 0, 0),
            Some(KeyEvent::plain(Key::F(24)))
        );
        assert_eq!(
            key_event(true, 0x09, 9, SHIFT),
            Some(KeyEvent::new(Key::Tab, Mods::SHIFT))
        );
    }

    #[test]
    fn mouse_transitions_come_from_button_state_changes() {
        let mut tracker = MouseTracker::default();
        let kind = |e: Option<Event>| match e {
            Some(Event::Mouse(m)) => Some(m.kind),
            _ => None,
        };
        assert_eq!(
            kind(tracker.event(3, 4, LEFT_BUTTON, 0)),
            Some(MouseKind::Down(Button::Left))
        );
        assert_eq!(
            kind(tracker.event(4, 4, LEFT_BUTTON, MOUSE_MOVED)),
            Some(MouseKind::Drag(Button::Left))
        );
        assert_eq!(
            kind(tracker.event(4, 4, 0, 0)),
            Some(MouseKind::Up(Button::Left))
        );
        assert_eq!(
            kind(tracker.event(5, 4, 0, MOUSE_MOVED)),
            Some(MouseKind::Moved)
        );
        assert_eq!(
            kind(tracker.event(5, 4, RIGHT_BUTTON, 0)),
            Some(MouseKind::Down(Button::Right))
        );
        assert_eq!(kind(tracker.event(5, 4, RIGHT_BUTTON, 0)), None);
    }

    #[test]
    fn wheel_direction_is_the_sign_of_the_delta() {
        let mut tracker = MouseTracker::default();
        let up = tracker.event(1, 1, 120 << 16, MOUSE_WHEELED);
        let down = tracker.event(1, 1, (-120i32 as u32) & 0xFFFF_0000, MOUSE_WHEELED);
        assert!(matches!(
            up,
            Some(Event::Mouse(MouseEvent {
                kind: MouseKind::ScrollUp,
                ..
            }))
        ));
        assert!(matches!(
            down,
            Some(Event::Mouse(MouseEvent {
                kind: MouseKind::ScrollDown,
                ..
            }))
        ));
    }
}
