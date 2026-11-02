//! Keyboard: Win32 key messages to terminal input.
//!
//! # Who produces the bytes
//!
//! `WM_KEYDOWN`/`WM_SYSKEYDOWN`/`WM_KEYUP`/`WM_SYSKEYUP` are decided by [`process_key`], a pure
//! function (no Win32 calls; the keyboard layout is a [`Layout`] argument) so every table in
//! the tests below runs without a window. It answers one of:
//!
//! * [`KeyResult::Send`]: the key is special (arrows, F-keys, Enter, Ctrl/Alt chords, ...). The
//!   bytes come from `core::input` and the key must **not** be translated into `WM_CHAR`.
//! * [`KeyResult::Text`]: a plain text key. `TranslateMessage` turns it into `WM_CHAR`
//!   (or `WM_DEADCHAR`), which carries the layout's text; the `WM_CHAR` handler sends it.
//!   This keeps dead keys, AltGr, Shift and Caps Lock exactly as the layout defines them.
//! * [`KeyResult::Action`]: a key binding from `core::config` matched.
//! * [`KeyResult::Default`] / [`KeyResult::Ignore`]: leave it to the system (Alt+F4, Alt+Space,
//!   IME keys, the Windows keys) or drop it (lone Shift/Ctrl/Alt, Caps Lock).
//!
//! This file is pure: it makes no Win32 call and has no `unsafe`. The system pieces it needs
//! (the keyboard layout, the modifier state) live in `keylayout.rs` behind the [`Layout`] trait.
//!
//! # No double sending
//!
//! Windows Terminal peeks the queue for the `WM_CHAR` a key press produced and removes it. A
//! queue holds the characters of earlier key presses too, so with fast typing that cannot tell
//! whose character it found. Here the decision is taken **before** `TranslateMessage`
//! (see `window::message_loop`): a key that is [`Send`](KeyResult::Send)/[`Action`](KeyResult::Action)/
//! [`Ignore`](KeyResult::Ignore) is not translated at all, so it never produces a `WM_CHAR`; a
//! [`Text`](KeyResult::Text) key is translated and sent only through its `WM_CHAR`.
//!
//! # AltGr
//!
//! Windows reports AltGr as Ctrl+Alt (a fake Left Ctrl, then Right Alt). When Ctrl and Alt are
//! both down and the layout would produce a printable character for the key, that character
//! is the text (`@` on a PT/DE layout), so the key is [`Text`](KeyResult::Text) and no
//! Ctrl+Alt combination is sent. Ctrl+Alt without a character (or on a layout without AltGr)
//! is the Ctrl+Alt chord.
//!
//! # Key event mode (`?9001`)
//!
//! When the program turned that mode on, [`process_key_win32`] replaces [`process_key`]: bindings
//! still win, a few keys still belong to the system, and every other key message (modifiers,
//! releases and keys without text included) becomes a [`win32_input`] event built by
//! [`win32_event`]. The text of the key is not decided here: the window translates the message
//! and puts the resulting character into the event. `docs/KEYS.md` has the whole picture.
//!
//! # Other decisions
//!
//!
//! * Numpad keys are text (the layout decides, e.g. the decimal comma of pt-BR) unless the
//!   keypad is in application mode, kitty keyboard flags are active, or Ctrl/Alt is held.
//!   NumLock is already resolved by Windows: with NumLock on the numpad sends `VK_NUMPAD0..9`
//!   and `VK_DECIMAL`; off, it sends the navigation keys (`VK_HOME`, ..., `VK_CLEAR` for 5).
//!   Alt + numpad digit is left to the system (Alt codes).
//! * The numpad Enter is `VK_RETURN` with the extended-key bit (lParam bit 24).
//! * Releases are reported only under the kitty "event types" flag; repeats (lParam bit 30)
//!   are [`KeyEventKind::Repeat`].
//! * Chords of `Config::keys` are consulted first; a chord with no binding is never
//!   intercepted. The window runs the action; one it cannot run (not implemented yet, or a
//!   scroll key on the alternate screen) falls back to [`decide`], i.e. goes to the program.

use crate::core::config::{Action, Config, KeyChord, KeyName};
use crate::core::input::win32_input::{self, KeyState};
use crate::core::input::{self, InputModes, Key, KeyEventKind, Mods};

/// Virtual-key codes (winuser.h). Only the ones the keyboard layer names.
pub mod vk {
    pub const BACK: u32 = 0x08;
    pub const TAB: u32 = 0x09;
    pub const CLEAR: u32 = 0x0C;
    pub const RETURN: u32 = 0x0D;
    pub const SHIFT: u32 = 0x10;
    pub const CONTROL: u32 = 0x11;
    pub const MENU: u32 = 0x12;
    pub const PAUSE: u32 = 0x13;
    pub const CAPITAL: u32 = 0x14;
    pub const ESCAPE: u32 = 0x1B;
    pub const SPACE: u32 = 0x20;
    pub const PRIOR: u32 = 0x21;
    pub const NEXT: u32 = 0x22;
    pub const END: u32 = 0x23;
    pub const HOME: u32 = 0x24;
    pub const LEFT: u32 = 0x25;
    pub const UP: u32 = 0x26;
    pub const RIGHT: u32 = 0x27;
    pub const DOWN: u32 = 0x28;
    pub const INSERT: u32 = 0x2D;
    pub const DELETE: u32 = 0x2E;
    pub const LWIN: u32 = 0x5B;
    pub const RWIN: u32 = 0x5C;
    pub const APPS: u32 = 0x5D;
    pub const SLEEP: u32 = 0x5F;
    pub const NUMPAD0: u32 = 0x60;
    pub const NUMPAD9: u32 = 0x69;
    pub const MULTIPLY: u32 = 0x6A;
    pub const ADD: u32 = 0x6B;
    pub const SEPARATOR: u32 = 0x6C;
    pub const SUBTRACT: u32 = 0x6D;
    pub const DECIMAL: u32 = 0x6E;
    pub const DIVIDE: u32 = 0x6F;
    pub const F1: u32 = 0x70;
    pub const F4: u32 = 0x73;
    pub const F24: u32 = 0x87;
    pub const NUMLOCK: u32 = 0x90;
    pub const SCROLL: u32 = 0x91;
    pub const LSHIFT: u32 = 0xA0;
    pub const RSHIFT: u32 = 0xA1;
    pub const LCONTROL: u32 = 0xA2;
    pub const RCONTROL: u32 = 0xA3;
    pub const LMENU: u32 = 0xA4;
    pub const RMENU: u32 = 0xA5;
    pub const BROWSER_BACK: u32 = 0xA6;
    pub const LAUNCH_APP2: u32 = 0xB7;
    pub const OEM_1: u32 = 0xBA;
    pub const OEM_PLUS: u32 = 0xBB;
    pub const OEM_COMMA: u32 = 0xBC;
    pub const OEM_MINUS: u32 = 0xBD;
    pub const OEM_PERIOD: u32 = 0xBE;
    pub const OEM_3: u32 = 0xC0;
    pub const ABNT_C1: u32 = 0xC1;
    pub const ABNT_C2: u32 = 0xC2;
    pub const OEM_4: u32 = 0xDB;
    pub const OEM_8: u32 = 0xDF;
    pub const OEM_102: u32 = 0xE2;
    pub const PROCESSKEY: u32 = 0xE5;
    pub const PACKET: u32 = 0xE7;
}

// ----------------------------------------------------------------------- lParam ---

/// The packed `lParam` of a key message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyFlags {
    pub scancode: u32,
    /// Extended-key bit (bit 24): right Ctrl/Alt, the grey navigation keys, numpad `/` and Enter.
    pub extended: bool,
    /// Previous key state (bit 30): the key was already down (auto-repeat).
    pub was_down: bool,
    /// Transition state (bit 31): the key is being released.
    pub released: bool,
}

impl KeyFlags {
    pub fn from_lparam(lparam: isize) -> KeyFlags {
        let bits = lparam as u32;
        KeyFlags {
            scancode: (bits >> 16) & 0xFF,
            extended: bits & (1 << 24) != 0,
            was_down: bits & (1 << 30) != 0,
            released: bits & (1 << 31) != 0,
        }
    }

    pub fn kind(&self) -> KeyEventKind {
        if self.released {
            KeyEventKind::Release
        } else if self.was_down {
            KeyEventKind::Repeat
        } else {
            KeyEventKind::Press
        }
    }
}

// --------------------------------------------------------------- VK to key (pure) ---

/// How a virtual key is treated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VkClass {
    /// A non-text key with a terminal encoding (arrows, F-keys, Enter, ...).
    Named(Key),
    /// A numpad key: text through the layout, or the keypad encoding in application mode.
    Keypad(Key),
    /// Letters, digits, Space and OEM punctuation: the layout decides the text.
    Text,
    /// Shift, Ctrl, Alt, Caps Lock, ...: nothing to send.
    Modifier,
    /// Keys the system must see: the Windows keys, IME and media keys.
    System,
    /// Anything else (Pause, Print Screen, unassigned codes).
    Other,
}

/// Classifies a virtual key. `extended` is the lParam extended-key bit.
pub fn classify(vk: u32, extended: bool) -> VkClass {
    use VkClass::*;
    match vk {
        vk::BACK => Named(Key::Backspace),
        vk::TAB => Named(Key::Tab),
        vk::RETURN if extended => Named(Key::KpEnter),
        vk::RETURN => Named(Key::Enter),
        vk::ESCAPE => Named(Key::Escape),
        vk::PRIOR => Named(Key::PageUp),
        vk::NEXT => Named(Key::PageDown),
        vk::END => Named(Key::End),
        vk::HOME => Named(Key::Home),
        vk::LEFT => Named(Key::Left),
        vk::UP => Named(Key::Up),
        vk::RIGHT => Named(Key::Right),
        vk::DOWN => Named(Key::Down),
        vk::INSERT => Named(Key::Insert),
        vk::DELETE => Named(Key::Delete),
        // Numpad 5 with NumLock off.
        vk::CLEAR => Named(Key::KpBegin),
        vk::F1..=vk::F24 => Named(Key::F((vk - vk::F1 + 1) as u8)),
        0x60..=0x69 => Keypad(KP_DIGITS[(vk - vk::NUMPAD0) as usize]),
        vk::MULTIPLY => Keypad(Key::KpMultiply),
        vk::ADD => Keypad(Key::KpAdd),
        vk::SEPARATOR | vk::ABNT_C2 => Keypad(Key::KpSeparator),
        vk::SUBTRACT => Keypad(Key::KpSubtract),
        vk::DECIMAL => Keypad(Key::KpDecimal),
        vk::DIVIDE => Keypad(Key::KpDivide),
        vk::SPACE | 0x30..=0x39 | 0x41..=0x5A => Text,
        vk::OEM_1..=vk::OEM_3 | vk::ABNT_C1 | vk::OEM_4..=vk::OEM_8 | vk::OEM_102 => Text,
        vk::PACKET => Text,
        vk::SHIFT | vk::CONTROL | vk::MENU | vk::CAPITAL | vk::NUMLOCK | vk::SCROLL => Modifier,
        vk::LSHIFT..=vk::RMENU => Modifier,
        vk::LWIN | vk::RWIN | vk::APPS | vk::SLEEP => System,
        vk::BROWSER_BACK..=vk::LAUNCH_APP2 | vk::PROCESSKEY => System,
        _ => Other,
    }
}

const KP_DIGITS: [Key; 10] = [
    Key::Kp0,
    Key::Kp1,
    Key::Kp2,
    Key::Kp3,
    Key::Kp4,
    Key::Kp5,
    Key::Kp6,
    Key::Kp7,
    Key::Kp8,
    Key::Kp9,
];

/// The layout-independent name of a key for `Config::keys` chords.
pub fn chord_key(vk: u32) -> Option<KeyName> {
    Some(match vk {
        0x41..=0x5A => KeyName::Char((vk as u8 + 32) as char),
        0x30..=0x39 => KeyName::Char(vk as u8 as char),
        vk::F1..=vk::F24 => KeyName::F((vk - vk::F1 + 1) as u8),
        vk::UP => KeyName::Up,
        vk::DOWN => KeyName::Down,
        vk::LEFT => KeyName::Left,
        vk::RIGHT => KeyName::Right,
        vk::TAB => KeyName::Tab,
        vk::RETURN => KeyName::Enter,
        vk::ESCAPE => KeyName::Escape,
        vk::SPACE => KeyName::Space,
        vk::BACK => KeyName::Backspace,
        vk::HOME => KeyName::Home,
        vk::END => KeyName::End,
        vk::PRIOR => KeyName::PageUp,
        vk::NEXT => KeyName::PageDown,
        vk::INSERT => KeyName::Insert,
        vk::DELETE => KeyName::Delete,
        vk::OEM_PLUS | vk::ADD => KeyName::Plus,
        vk::OEM_MINUS | vk::SUBTRACT => KeyName::Minus,
        vk::OEM_COMMA => KeyName::Comma,
        vk::OEM_PERIOD => KeyName::Period,
        _ => return None,
    })
}

/// The action bound to this key press, if any. `+` and `-` need Shift on many layouts, so a
/// chord for them also matches with Shift added (`ctrl+plus` fires for Ctrl+Shift+`=`).
pub fn binding_for(config: &Config, vk: u32, mods: Mods) -> Option<Action> {
    if mods.meta {
        return None;
    }
    let key = chord_key(vk)?;
    let chord = |shift| KeyChord {
        ctrl: mods.ctrl,
        alt: mods.alt,
        shift,
        key,
    };
    if let Some(action) = config.action_for(&chord(mods.shift)) {
        return Some(action);
    }
    if matches!(key, KeyName::Plus | KeyName::Minus) && mods.shift {
        return config.action_for(&chord(false));
    }
    None
}

// ---------------------------------------------------------------------- layout ---

/// What the layout would type for a key in the current keyboard state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Produced {
    /// A printable character.
    Text(char),
    /// A dead key (accent waiting for the next letter).
    Dead,
    /// Nothing, or only a control character.
    Nothing,
}

/// Questions the pure decision code asks of the keyboard layout.
pub trait Layout {
    /// Text the key would produce with the real, current modifier state (Ctrl+Alt = AltGr).
    fn produced(&self, vk: u32, scancode: u32) -> Produced;
    /// Character of the key with only Shift applied, ignoring Ctrl, Alt and Caps Lock (so the
    /// unshifted one is the key's base character); `None` for dead keys and keys without one.
    fn char_for(&self, vk: u32, scancode: u32, shift: bool) -> Option<char>;
}

// ------------------------------------------------------------------- the decision ---

/// One key message, decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyEvent {
    pub vk: u32,
    pub flags: KeyFlags,
    /// `WM_SYSKEYDOWN`/`WM_SYSKEYUP` (Alt held, or F10).
    pub sys: bool,
    pub mods: Mods,
}

/// What to do with a key message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyResult {
    /// Not ours: translate and dispatch for the system (Alt+F4, Alt+Space, IME keys, ...).
    Default,
    /// Consumed: send nothing and do not translate.
    Ignore,
    /// Text key: translate it; the `WM_CHAR` that follows carries the text.
    Text,
    /// Bytes for the child; the key is not translated.
    Send(Vec<u8>),
    /// A key binding matched. If the window cannot run the action it calls [`decide`] and
    /// treats the key as if it had no binding.
    Action(Action),
}

/// Decides a key message: key bindings first, then the terminal encoding.
pub fn process_key(
    ev: &KeyEvent,
    modes: &InputModes,
    config: &Config,
    layout: &dyn Layout,
) -> KeyResult {
    bound(ev, config, layout).unwrap_or_else(|| decide(ev, modes, layout))
}

/// The result of a key that has a binding: the action, or `Ignore` for its release.
fn bound(ev: &KeyEvent, config: &Config, layout: &dyn Layout) -> Option<KeyResult> {
    // AltGr text must never be taken for a Ctrl+Alt chord.
    let altgr_text = ev.mods.ctrl
        && ev.mods.alt
        && matches!(layout.produced(ev.vk, ev.flags.scancode), Produced::Text(_));
    if altgr_text {
        return None;
    }
    let action = binding_for(config, ev.vk, ev.mods)?;
    // A bound key is consumed on release too, or the program would see a lone release.
    Some(if ev.flags.released {
        KeyResult::Ignore
    } else {
        KeyResult::Action(action)
    })
}

fn send(
    key: Key,
    mods: Mods,
    kind: KeyEventKind,
    text: Option<char>,
    modes: &InputModes,
) -> KeyResult {
    let mut out = Vec::new();
    input::encode_key_event_text(key, mods, kind, text, modes, &mut out);
    if out.is_empty() {
        KeyResult::Ignore
    } else {
        KeyResult::Send(out)
    }
}

/// The terminal encoding of a key, without key bindings.
pub fn decide(ev: &KeyEvent, modes: &InputModes, layout: &dyn Layout) -> KeyResult {
    let mods = ev.mods;
    let kind = ev.flags.kind();
    match classify(ev.vk, ev.flags.extended) {
        VkClass::System => KeyResult::Default,
        VkClass::Modifier => KeyResult::Ignore,
        VkClass::Named(_) if ev.sys && mods.alt && ev.vk == vk::F4 => KeyResult::Default,
        VkClass::Named(key) => send(key, mods, kind, None, modes),
        VkClass::Keypad(key) => decide_keypad(ev, key, modes),
        VkClass::Text if ev.sys && mods.alt && !mods.ctrl && ev.vk == vk::SPACE => {
            KeyResult::Default
        }
        VkClass::Text => decide_text(ev, modes, layout),
        VkClass::Other => match layout.produced(ev.vk, ev.flags.scancode) {
            Produced::Nothing => KeyResult::Default,
            _ => KeyResult::Text,
        },
    }
}

fn decide_keypad(ev: &KeyEvent, key: Key, modes: &InputModes) -> KeyResult {
    let mods = ev.mods;
    let digit = (vk::NUMPAD0..=vk::NUMPAD9).contains(&ev.vk);
    // Alt + numpad digits is the Windows "Alt code" entry; the system assembles the character.
    if digit && mods.alt && !mods.ctrl && modes.kitty_flags == 0 {
        return KeyResult::Default;
    }
    let coded = modes.keypad_app || modes.kitty_flags != 0 || mods.ctrl || mods.alt;
    if coded {
        send(key, mods, ev.flags.kind(), None, modes)
    } else if ev.flags.released {
        KeyResult::Ignore
    } else {
        KeyResult::Text
    }
}

fn decide_text(ev: &KeyEvent, modes: &InputModes, layout: &dyn Layout) -> KeyResult {
    let mods = ev.mods;
    let kind = ev.flags.kind();
    let scan = ev.flags.scancode;
    let all_keys = modes.kitty_flags & 8 != 0;
    // The text path: the WM_CHAR of the press carries the character; a release has none.
    let typed = || {
        if kind == KeyEventKind::Release {
            KeyResult::Ignore
        } else {
            KeyResult::Text
        }
    };
    // The kitty protocol can report the Win key; otherwise Win+key is not terminal input.
    if mods.meta && modes.kitty_flags == 0 {
        return KeyResult::Ignore;
    }
    let chord = mods.ctrl || mods.alt || mods.meta;
    if !chord && !all_keys {
        return typed();
    }
    // Only now is the layout worth asking (it is a system call).
    let produced = layout.produced(ev.vk, scan);
    // AltGr: the layout made text out of Ctrl+Alt.
    if mods.ctrl && mods.alt {
        if let Produced::Text(c) = produced {
            return if all_keys {
                send(Key::Char(c), Mods::NONE, kind, None, modes)
            } else {
                typed()
            };
        }
    }
    if !chord && produced == Produced::Dead {
        return typed();
    }
    // A chord (or a kitty "all keys" report): the key is encoded, never typed.
    let base_of = |shift| {
        layout
            .char_for(ev.vk, scan, shift)
            .or_else(|| vk_fallback(ev.vk))
    };
    let Some(base) = base_of(false) else {
        return KeyResult::Ignore;
    };
    let text = match produced {
        Produced::Text(c) if !chord => c,
        _ => base_of(mods.shift).unwrap_or(base),
    };
    send(Key::Char(base), mods, kind, Some(text), modes)
}

/// Character of a text key when the layout could not say (letters and digits only).
fn vk_fallback(vk: u32) -> Option<char> {
    match vk {
        0x41..=0x5A => Some((vk as u8 + 32) as char),
        0x30..=0x39 => Some(vk as u8 as char),
        vk::SPACE => Some(' '),
        _ => None,
    }
}

// ------------------------------------------------------------- key events (?9001) ---

/// What to do with a key message while the program wants key events.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Win32Route {
    /// A key binding matched (as [`KeyResult::Action`]).
    Action(Action),
    /// Consumed: the release of a bound key.
    Ignore,
    /// Not ours: translate and dispatch for the system (Alt+F4, Alt+Space, Alt codes, the
    /// Windows and IME keys).
    Default,
    /// Report it: [`win32_event`] plus the character the key produced.
    Event,
}

/// Decides a key message in key event mode. Precedence: key bindings, then the keys that
/// belong to the system, then the event. The kitty flags and the legacy encodings are not
/// consulted at all.
pub fn process_key_win32(ev: &KeyEvent, config: &Config, layout: &dyn Layout) -> Win32Route {
    match bound(ev, config, layout) {
        Some(KeyResult::Action(action)) => return Win32Route::Action(action),
        Some(_) => return Win32Route::Ignore,
        None => {}
    }
    let mods = ev.mods;
    let digit = (vk::NUMPAD0..=vk::NUMPAD9).contains(&ev.vk);
    let system = classify(ev.vk, ev.flags.extended) == VkClass::System
        || (ev.sys && mods.alt && ev.vk == vk::F4)
        || (ev.sys && mods.alt && !mods.ctrl && ev.vk == vk::SPACE)
        // Alt + numpad digits is the "Alt code" entry; the system assembles the character.
        || (digit && mods.alt && !mods.ctrl);
    if system {
        Win32Route::Default
    } else {
        Win32Route::Event
    }
}

/// The repeat count of a key message (`lParam` bits 0 to 15).
pub fn repeat_count(lparam: isize) -> u16 {
    lparam as u16
}

/// The event of a key message, without its character (`unit` is 0): `wparam` and `lparam`
/// are the message's, `state` the keyboard state, `released` the transition. For `VK_PACKET`
/// (text injected by an IME or a touch keyboard) the character is in the high word of `wparam`
/// and there is no scan code.
pub fn win32_event(
    wparam: usize,
    lparam: isize,
    mut state: KeyState,
    released: bool,
) -> win32_input::KeyEvent {
    let flags = KeyFlags::from_lparam(lparam);
    let code = wparam as u16;
    let packet = u32::from(code) == vk::PACKET;
    state.enhanced = flags.extended;
    win32_input::KeyEvent {
        vk: code,
        // A text packet has no key: the scan code field of its message holds the character.
        scan: if packet { 0 } else { flags.scancode as u16 },
        unit: if packet { (wparam >> 16) as u16 } else { 0 },
        down: !released,
        state: state.bits(),
        repeat: repeat_count(lparam),
    }
}

/// The keys whose press was reported and not released yet, with the character of the press. A
/// release carries the character its press produced (as a console key record does), but the
/// message for it has none; and the release of a key that was reported must be reported too,
/// even if the key has a binding that did not run.
pub struct PressedUnits([Option<u16>; 256]);

impl Default for PressedUnits {
    fn default() -> Self {
        PressedUnits([None; 256])
    }
}

impl PressedUnits {
    /// Remembers a reported press (`unit` is 0 for a key without a character).
    pub fn pressed(&mut self, vk: u16, unit: u16) {
        self.0[usize::from(vk & 0xFF)] = Some(unit);
    }

    /// The character of the press being released (0 when it was not reported).
    pub fn released(&mut self, vk: u16) -> u16 {
        self.0[usize::from(vk & 0xFF)].take().unwrap_or(0)
    }

    /// Whether the press of `vk` was reported and the key not released since.
    pub fn is_down(&self, vk: u32) -> bool {
        self.0[(vk & 0xFF) as usize].is_some()
    }
}

// ----------------------------------------------------------------- text (WM_CHAR) ---

/// Joins the UTF-16 units of `WM_CHAR` messages into text; a surrogate pair arrives as two
/// messages.
#[derive(Debug, Default)]
pub struct Utf16Assembler {
    high: Option<u16>,
}

impl Utf16Assembler {
    /// Appends what `unit` completes to `out`. Lone surrogates become U+FFFD; NUL is dropped.
    pub fn push(&mut self, unit: u16, out: &mut String) {
        if let Some(high) = self.high.take() {
            if (0xDC00..=0xDFFF).contains(&unit) {
                let ch = char::decode_utf16([high, unit]).next().and_then(|r| r.ok());
                out.push(ch.unwrap_or('\u{FFFD}'));
                return;
            }
            out.push('\u{FFFD}');
        }
        match unit {
            0 => {}
            0xD800..=0xDBFF => self.high = Some(unit),
            0xDC00..=0xDFFF => out.push('\u{FFFD}'),
            _ => out.push(char::from_u32(unit as u32).unwrap_or('\u{FFFD}')),
        }
    }

    /// True while the first half of a pair is waiting.
    pub fn pending(&self) -> bool {
        self.high.is_some()
    }
}

#[cfg(test)]
mod tests;
