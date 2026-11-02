//! Key events for DECSET `?9001` (the "key event" input mode of the console host).
//!
//! With the mode on, the host does not turn keys into text and escape sequences itself: it
//! reports the key *event*, the way a console `KEY_EVENT_RECORD` describes it, and the console
//! host on the other side of the pty rebuilds the record. That is what lets PSReadLine tell
//! Ctrl+C from Ctrl+Break, `Shift+Enter` from `Enter`, `Ctrl+Backspace` from `Backspace`, key
//! releases, and so on, which a byte stream cannot carry.
//!
//! The sequence is `CSI Vk ; Sc ; Uc ; Kd ; Cs ; Rc _`:
//!
//! | field | meaning |
//! | --- | --- |
//! | `Vk` | virtual-key code (`0` for text that has no key, e.g. an IME result) |
//! | `Sc` | scan code (`0` when unknown) |
//! | `Uc` | UTF-16 code unit of the character the key produced, `0` if none |
//! | `Kd` | `1` key down, `0` key up |
//! | `Cs` | control-key state, the `*_PRESSED`/`*_ON`/`ENHANCED_KEY` bits below |
//! | `Rc` | repeat count (at least 1) |
//!
//! The format allows leaving default-valued fields out (`0` for all but `Rc`, which is `1`);
//! this encoder always writes the full form, which every reader accepts. A character outside
//! the Basic Multilingual Plane is two events, one per UTF-16 unit.
//!
//! This module is only the encoder. Where the numbers come from (the key message, the keyboard
//! state, the character message that goes with the key) is the platform layer's business.

use std::io::Write;

pub const RIGHT_ALT_PRESSED: u16 = 0x0001;
pub const LEFT_ALT_PRESSED: u16 = 0x0002;
pub const RIGHT_CTRL_PRESSED: u16 = 0x0004;
pub const LEFT_CTRL_PRESSED: u16 = 0x0008;
pub const SHIFT_PRESSED: u16 = 0x0010;
pub const NUMLOCK_ON: u16 = 0x0020;
pub const SCROLLLOCK_ON: u16 = 0x0040;
pub const CAPSLOCK_ON: u16 = 0x0080;
pub const ENHANCED_KEY: u16 = 0x0100;

/// The keyboard state at a key event, as the host reads it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyState {
    pub left_alt: bool,
    pub right_alt: bool,
    pub left_ctrl: bool,
    pub right_ctrl: bool,
    pub shift: bool,
    pub num_lock: bool,
    pub scroll_lock: bool,
    pub caps_lock: bool,
    /// The key itself is an "enhanced" one (grey navigation block, right Ctrl/Alt, numpad
    /// `/` and Enter).
    pub enhanced: bool,
}

impl KeyState {
    /// The `Cs` field.
    pub fn bits(self) -> u16 {
        [
            (self.right_alt, RIGHT_ALT_PRESSED),
            (self.left_alt, LEFT_ALT_PRESSED),
            (self.right_ctrl, RIGHT_CTRL_PRESSED),
            (self.left_ctrl, LEFT_CTRL_PRESSED),
            (self.shift, SHIFT_PRESSED),
            (self.num_lock, NUMLOCK_ON),
            (self.scroll_lock, SCROLLLOCK_ON),
            (self.caps_lock, CAPSLOCK_ON),
            (self.enhanced, ENHANCED_KEY),
        ]
        .iter()
        .filter(|(on, _)| *on)
        .fold(0, |acc, (_, bit)| acc | bit)
    }
}

/// One key event.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyEvent {
    pub vk: u16,
    pub scan: u16,
    pub unit: u16,
    pub down: bool,
    /// Control-key state: [`KeyState::bits`].
    pub state: u16,
    pub repeat: u16,
}

impl KeyEvent {
    /// Appends `CSI Vk ; Sc ; Uc ; Kd ; Cs ; Rc _`.
    pub fn encode(&self, out: &mut Vec<u8>) {
        let _ = write!(
            out,
            "\x1b[{};{};{};{};{};{}_",
            self.vk,
            self.scan,
            self.unit,
            u8::from(self.down),
            self.state,
            self.repeat.max(1)
        );
    }
}

/// Text that did not come from a key (an IME result, a character that a key press produced
/// besides its own): each UTF-16 unit as a key-down immediately followed by a key-up, with no
/// virtual key and no scan code.
pub fn encode_text(units: &[u16], out: &mut Vec<u8>) {
    for &unit in units {
        for down in [true, false] {
            KeyEvent {
                unit,
                down,
                ..KeyEvent::default()
            }
            .encode(out);
        }
    }
}

#[cfg(test)]
mod tests;
