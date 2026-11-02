//! The system side of keyboard input: the real keyboard layout and the modifier state.
//!
//! `keyboard.rs` is pure and asks these questions through the [`Layout`] trait; this file
//! answers them with `ToUnicodeEx` and `GetKeyState`. Both only make sense while a key message
//! is being processed, because they report the keyboard state as of that message.

use crate::core::input::win32_input::KeyState;
use crate::core::input::Mods;
use crate::platform::keyboard::{vk, Layout, Produced};
use crate::sys::user32 as u32api;

/// Flag of `ToUnicodeEx` (Windows 10 1607+): do not change the layout's dead-key state, so
/// asking does not disturb what `TranslateMessage` produces afterwards.
const TO_UNICODE_KEEP_STATE: u32 = 4;

/// Current modifier state (`GetKeyState`: the state at the message being processed).
pub fn current_mods() -> Mods {
    let down = |vk: u32| {
        // SAFETY: GetKeyState has no preconditions.
        unsafe { u32api::GetKeyState(vk as i32) < 0 }
    };
    Mods {
        shift: down(vk::SHIFT),
        ctrl: down(vk::CONTROL),
        alt: down(vk::MENU),
        meta: down(vk::LWIN) || down(vk::RWIN),
    }
}

/// The full keyboard state for a key event: each side of Ctrl and Alt (AltGr is Left Ctrl plus
/// Right Alt, as `GetKeyState` reports it) and the lock keys (the toggle bit). `enhanced` is
/// left for the key message to fill in.
pub fn key_state() -> KeyState {
    let (down, on) = (
        // SAFETY: GetKeyState has no preconditions.
        |vk: u32| unsafe { u32api::GetKeyState(vk as i32) < 0 },
        // SAFETY: as above.
        |vk: u32| unsafe { u32api::GetKeyState(vk as i32) & 1 != 0 },
    );
    KeyState {
        left_alt: down(vk::LMENU),
        right_alt: down(vk::RMENU),
        left_ctrl: down(vk::LCONTROL),
        right_ctrl: down(vk::RCONTROL),
        shift: down(vk::SHIFT),
        num_lock: on(vk::NUMLOCK),
        scroll_lock: on(vk::SCROLL),
        caps_lock: on(vk::CAPITAL),
        enhanced: false,
    }
}

/// The real keyboard layout of the calling thread.
pub struct SystemLayout;

impl SystemLayout {
    /// What `ToUnicodeEx` makes of `vk` under `state`. For a dead key the accent character is
    /// returned too (the call reports it with a negative count).
    fn to_unicode(vk: u32, scancode: u32, state: &[u8; 256]) -> (Produced, Option<char>) {
        let mut buf = [0u16; 8];
        // SAFETY: `state` is 256 bytes and `buf` has room for 8 units, as the call requires;
        // the layout handle is the calling thread's.
        let n = unsafe {
            u32api::ToUnicodeEx(
                vk,
                scancode,
                state.as_ptr(),
                buf.as_mut_ptr(),
                buf.len() as i32,
                TO_UNICODE_KEEP_STATE,
                u32api::GetKeyboardLayout(0),
            )
        };
        let first = char::decode_utf16(buf[..n.unsigned_abs().min(8) as usize].iter().copied())
            .next()
            .and_then(|r| r.ok());
        match n {
            n if n < 0 => (Produced::Dead, first),
            0 => (Produced::Nothing, None),
            _ => {
                let text = first.filter(|c| !c.is_control());
                (text.map_or(Produced::Nothing, Produced::Text), text)
            }
        }
    }
}

impl Layout for SystemLayout {
    fn produced(&self, vk: u32, scancode: u32) -> Produced {
        let mut state = [0u8; 256];
        // SAFETY: `state` is the 256-byte buffer GetKeyboardState fills.
        if unsafe { u32api::GetKeyboardState(state.as_mut_ptr()) } == 0 {
            return Produced::Nothing;
        }
        SystemLayout::to_unicode(vk, scancode, &state).0
    }

    fn char_for(&self, vk: u32, scancode: u32, shift: bool) -> Option<char> {
        let mut state = [0u8; 256];
        if shift {
            state[vk::SHIFT as usize] = 0x80;
            state[vk::LSHIFT as usize] = 0x80;
        }
        SystemLayout::to_unicode(vk, scancode, &state).1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Under Wine the layout is whatever the X server gives (US in Xvfb); the checks below hold
    // for any layout that has Latin letters on the letter keys.

    #[test]
    fn no_modifier_is_down_when_nobody_presses_keys() {
        assert_eq!(current_mods(), Mods::NONE);
    }

    #[test]
    fn key_state_has_no_key_down_when_nobody_presses_keys() {
        let s = key_state();
        assert!(!(s.left_alt || s.right_alt || s.left_ctrl || s.right_ctrl || s.shift));
        assert!(!s.enhanced);
    }

    #[test]
    fn letters_have_a_base_character() {
        let layout = SystemLayout;
        assert_eq!(layout.char_for(b'A' as u32, 0x1E, false), Some('a'));
        assert_eq!(layout.char_for(b'A' as u32, 0x1E, true), Some('A'));
    }

    #[test]
    fn nothing_is_produced_without_a_key() {
        let state = [0u8; 256];
        assert_eq!(
            SystemLayout::to_unicode(0xFF, 0, &state).0,
            Produced::Nothing
        );
    }
}
