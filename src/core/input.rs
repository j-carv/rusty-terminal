//! Keyboard and mouse events to escape sequences (M4/M5).
//!
//! Pure module: the platform layer translates native key codes into [`Key`] +
//! [`Mods`] and native pointer events into [`MouseEvent`]; this module only
//! produces the bytes to send to the child process.
//!
//! # AltGr
//! The OS reports AltGr as Ctrl+Alt. When the keyboard layout already produced
//! a printable character through AltGr (e.g. `@` on a PT/DE layout), the caller
//! must pass `Key::Char('@')` with `Mods` **without** ctrl/alt, so the text is
//! sent as-is instead of becoming `ESC ^@`.
//!
//! # Function keys F13-F24
//! There is no universal standard. We follow xterm's default
//! (`modifyFunctionKeys`) convention: F13-F24 are Shift+F1-F12, so F13 is
//! `CSI 1;2 P` and F17 is `CSI 15;2 ~`; extra modifiers combine with Shift.
//! With the kitty protocol active they use the dedicated code points
//! 57376.. instead.

use std::io::Write;

pub mod win32_input;

/// Terminal modes that influence input encoding.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InputModes {
    /// DECCKM: cursor keys send SS3 instead of CSI.
    pub cursor_keys_app: bool,
    /// DECKPAM: keypad sends application sequences.
    pub keypad_app: bool,
    /// Mode 2004.
    pub bracketed_paste: bool,
    pub mouse_tracking: MouseTracking,
    pub mouse_encoding: MouseEncoding,
    /// Mode 1004.
    pub focus_events: bool,
    /// Kitty keyboard progressive enhancement flags (1, 2, 4, 8, 16).
    pub kitty_flags: u8,
    /// LNM: Enter sends CR LF.
    pub newline_mode: bool,
    /// Mode 9001: the host reports keys with [`win32_input`]; the key encoders of this file
    /// are not used for them.
    pub win32_input: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum MouseTracking {
    #[default]
    Off,
    /// Mode 9.
    X10,
    /// Mode 1000.
    Normal,
    /// Mode 1002.
    ButtonEvent,
    /// Mode 1003.
    AnyEvent,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MouseEncoding {
    #[default]
    Default,
    /// Mode 1005.
    Utf8,
    /// Mode 1006.
    Sgr,
    /// Mode 1015 (urxvt): `CSI Cb ; Cx ; Cy M` with decimal, 1-based numbers.
    Urxvt,
    /// Mode 1016 (SGR with pixel coordinates).
    SgrPixels,
}

/// Modifier keys. `meta` is the Super/Win key (xterm "meta" bit 8, kitty "super").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
    pub meta: bool,
}

impl Mods {
    pub const NONE: Mods = Mods {
        shift: false,
        alt: false,
        ctrl: false,
        meta: false,
    };
    pub const SHIFT: Mods = Mods {
        shift: true,
        ..Mods::NONE
    };
    pub const ALT: Mods = Mods {
        alt: true,
        ..Mods::NONE
    };
    pub const CTRL: Mods = Mods {
        ctrl: true,
        ..Mods::NONE
    };
    pub const META: Mods = Mods {
        meta: true,
        ..Mods::NONE
    };

    /// Bits: shift=1, alt=2, ctrl=4, meta=8.
    pub fn from_bits(b: u8) -> Mods {
        Mods {
            shift: b & 1 != 0,
            alt: b & 2 != 0,
            ctrl: b & 4 != 0,
            meta: b & 8 != 0,
        }
    }

    pub fn bits(self) -> u8 {
        self.shift as u8 | (self.alt as u8) << 1 | (self.ctrl as u8) << 2 | (self.meta as u8) << 3
    }

    /// xterm modifier parameter: `1 + bits` (1 means no modifier).
    pub fn param(self) -> u8 {
        1 + self.bits()
    }

    pub fn is_none(self) -> bool {
        self.bits() == 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// Text already produced by the keyboard layout (shift and AltGr applied).
    Char(char),
    Enter,
    Tab,
    Backspace,
    Escape,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    Insert,
    Delete,
    PageUp,
    PageDown,
    /// F1..=F24.
    F(u8),
    Kp0,
    Kp1,
    Kp2,
    Kp3,
    Kp4,
    Kp5,
    Kp6,
    Kp7,
    Kp8,
    Kp9,
    KpDecimal,
    KpDivide,
    KpMultiply,
    KpSubtract,
    KpAdd,
    KpEnter,
    KpEqual,
    /// Keypad separator (comma) key, where the keyboard has one.
    KpSeparator,
    /// Keypad 5 with NumLock off (xterm `KP_Begin`).
    KpBegin,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeyEventKind {
    #[default]
    Press,
    Repeat,
    Release,
}

const ESC: u8 = 0x1b;

/// Encodes a key press. Equivalent to [`encode_key_event`] with `Press`.
pub fn encode_key(key: Key, mods: Mods, modes: &InputModes, out: &mut Vec<u8>) {
    encode_key_event(key, mods, KeyEventKind::Press, modes, out);
}

/// Encodes a key event (press, repeat or release). Appends nothing when the
/// event is not reportable in the current mode (e.g. release without kitty flag 2).
pub fn encode_key_event(
    key: Key,
    mods: Mods,
    kind: KeyEventKind,
    modes: &InputModes,
    out: &mut Vec<u8>,
) {
    encode_key_event_text(key, mods, kind, None, modes, out);
}

/// Like [`encode_key_event`] for a `Key::Char` whose text differs from the key itself: `key`
/// is the unshifted key (`/`) and `text` what the layout produced with the current modifiers
/// (`?` with Shift). The kitty encodings report `key` as the code (and `text` as the associated
/// text under flag 16); the legacy encoding, which has no notion of a base key, uses `text`.
pub fn encode_key_event_text(
    key: Key,
    mods: Mods,
    kind: KeyEventKind,
    text: Option<char>,
    modes: &InputModes,
    out: &mut Vec<u8>,
) {
    if modes.kitty_flags != 0 {
        encode_kitty(key, mods, kind, text, modes, out);
    } else if kind != KeyEventKind::Release {
        encode_legacy(with_text(key, text), mods, modes, out);
    }
}

/// `Key::Char(c)` becomes `Key::Char(text)` when the layout produced a different character.
fn with_text(key: Key, text: Option<char>) -> Key {
    match (key, text) {
        (Key::Char(_), Some(t)) => Key::Char(t),
        _ => key,
    }
}

// ---------------------------------------------------------------- legacy ---

fn keypad_info(key: Key) -> Option<(char, u8)> {
    // (numeric-mode char, application-mode SS3 final)
    Some(match key {
        Key::Kp0 => ('0', b'p'),
        Key::Kp1 => ('1', b'q'),
        Key::Kp2 => ('2', b'r'),
        Key::Kp3 => ('3', b's'),
        Key::Kp4 => ('4', b't'),
        Key::Kp5 => ('5', b'u'),
        Key::Kp6 => ('6', b'v'),
        Key::Kp7 => ('7', b'w'),
        Key::Kp8 => ('8', b'x'),
        Key::Kp9 => ('9', b'y'),
        Key::KpDecimal => ('.', b'n'),
        Key::KpDivide => ('/', b'o'),
        Key::KpMultiply => ('*', b'j'),
        Key::KpSubtract => ('-', b'm'),
        Key::KpAdd => ('+', b'k'),
        Key::KpEqual => ('=', b'X'),
        Key::KpSeparator => (',', b'l'),
        _ => return None,
    })
}

fn cursor_final(key: Key) -> Option<u8> {
    Some(match key {
        Key::Up => b'A',
        Key::Down => b'B',
        Key::Right => b'C',
        Key::Left => b'D',
        Key::KpBegin => b'E',
        Key::Home => b'H',
        Key::End => b'F',
        _ => return None,
    })
}

fn tilde_number(key: Key) -> Option<u8> {
    Some(match key {
        Key::Insert => 2,
        Key::Delete => 3,
        Key::PageUp => 5,
        Key::PageDown => 6,
        Key::F(n @ 5..=12) => [15, 17, 18, 19, 20, 21, 23, 24][(n - 5) as usize],
        _ => return None,
    })
}

fn ctrl_byte(c: char) -> Option<u8> {
    Some(match c {
        'a'..='z' => c as u8 - b'a' + 1,
        'A'..='Z' => c as u8 - b'A' + 1,
        '@' | ' ' | '2' => 0x00,
        '[' | '3' => 0x1b,
        '\\' | '4' => 0x1c,
        ']' | '5' => 0x1d,
        '^' | '6' => 0x1e,
        '_' | '/' | '7' => 0x1f,
        '?' | '8' => 0x7f,
        _ => return None,
    })
}

fn legacy_char(c: char, mods: Mods, out: &mut Vec<u8>) {
    if mods.alt {
        out.push(ESC);
    }
    let ctrl = if mods.ctrl { ctrl_byte(c) } else { None };
    match ctrl {
        Some(b) => out.push(b),
        None => {
            let mut buf = [0u8; 4];
            out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
        }
    }
}

fn legacy_enter(mods: Mods, modes: &InputModes, out: &mut Vec<u8>) {
    if mods.alt {
        out.push(ESC);
    }
    out.push(b'\r');
    if modes.newline_mode {
        out.push(b'\n');
    }
}

/// `CSI [num;mod] final`: with a number (`CSI num~`, `CSI num;mod~`) or without
/// (`CSI final`, `CSI 1;mod final`).
fn csi_mod(out: &mut Vec<u8>, num: Option<u32>, mods: Mods, fin: u8) {
    out.extend_from_slice(b"\x1b[");
    match (num, mods.is_none()) {
        (Some(n), true) => {
            let _ = write!(out, "{n}");
        }
        (Some(n), false) => {
            let _ = write!(out, "{n};{}", mods.param());
        }
        (None, true) => {}
        (None, false) => {
            let _ = write!(out, "1;{}", mods.param());
        }
    }
    out.push(fin);
}

fn ss3_mod(out: &mut Vec<u8>, mods: Mods, fin: u8) {
    out.extend_from_slice(b"\x1bO");
    if !mods.is_none() {
        let _ = write!(out, "{}", mods.param());
    }
    out.push(fin);
}

fn encode_legacy(key: Key, mods: Mods, modes: &InputModes, out: &mut Vec<u8>) {
    match key {
        Key::Char(c) => legacy_char(c, mods, out),
        Key::Enter => legacy_enter(mods, modes, out),
        Key::Tab => {
            if mods.alt {
                out.push(ESC);
            }
            if mods.shift {
                out.extend_from_slice(b"\x1b[Z");
            } else {
                out.push(b'\t');
            }
        }
        Key::Backspace => {
            if mods.alt {
                out.push(ESC);
            }
            out.push(if mods.ctrl { 0x08 } else { 0x7f });
        }
        Key::Escape => {
            if mods.alt {
                out.push(ESC);
            }
            out.push(ESC);
        }
        Key::KpEnter if modes.keypad_app => ss3_mod(out, mods, b'M'),
        Key::KpEnter => legacy_enter(mods, modes, out),
        Key::F(n) => legacy_fkey(n, mods, out),
        _ => {
            if let Some(f) = cursor_final(key) {
                if mods.is_none() {
                    out.extend_from_slice(if modes.cursor_keys_app {
                        b"\x1bO"
                    } else {
                        b"\x1b["
                    });
                    out.push(f);
                } else {
                    csi_mod(out, None, mods, f);
                }
            } else if let Some(n) = tilde_number(key) {
                csi_mod(out, Some(n as u32), mods, b'~');
            } else if let Some((ch, fin)) = keypad_info(key) {
                if modes.keypad_app {
                    ss3_mod(out, mods, fin);
                } else {
                    legacy_char(ch, mods, out);
                }
            }
        }
    }
}

fn legacy_fkey(n: u8, mut mods: Mods, out: &mut Vec<u8>) {
    let n = match n {
        13..=24 => {
            mods.shift = true;
            n - 12
        }
        1..=12 => n,
        _ => return,
    };
    match n {
        1..=4 => {
            let fin = b'P' + (n - 1);
            if mods.is_none() {
                out.extend_from_slice(&[ESC, b'O', fin]);
            } else {
                csi_mod(out, None, mods, fin);
            }
        }
        _ => {
            let num = tilde_number(Key::F(n)).unwrap_or(0);
            csi_mod(out, Some(num as u32), mods, b'~');
        }
    }
}

// ----------------------------------------------------------------- kitty ---

const KITTY_DISAMBIGUATE: u8 = 1;
const KITTY_EVENTS: u8 = 2;
const KITTY_ALL_KEYS: u8 = 8;
const KITTY_TEXT: u8 = 16;

/// Response to the `CSI ? u` query: `CSI ? flags u`.
pub fn kitty_query_response(flags: u8) -> Vec<u8> {
    format!("\x1b[?{flags}u").into_bytes()
}

/// Kitty `CSI u` code point for keys that use the `u` form.
fn kitty_u_code(key: Key) -> Option<u32> {
    Some(match key {
        Key::Escape => 27,
        Key::Enter => 13,
        Key::Tab => 9,
        Key::Backspace => 127,
        Key::F(n @ 13..=24) => 57376 + (n as u32 - 13),
        Key::Kp0 => 57399,
        Key::Kp1 => 57400,
        Key::Kp2 => 57401,
        Key::Kp3 => 57402,
        Key::Kp4 => 57403,
        Key::Kp5 => 57404,
        Key::Kp6 => 57405,
        Key::Kp7 => 57406,
        Key::Kp8 => 57407,
        Key::Kp9 => 57408,
        Key::KpDecimal => 57409,
        Key::KpDivide => 57410,
        Key::KpMultiply => 57411,
        Key::KpSubtract => 57412,
        Key::KpAdd => 57413,
        Key::KpEnter => 57414,
        Key::KpEqual => 57415,
        Key::KpSeparator => 57416,
        _ => return None,
    })
}

/// Kitty CSI-style functional keys: (number, final). A `None` number means 1
/// when a modifier/event field must follow.
fn kitty_csi_form(key: Key) -> Option<(Option<u32>, u8)> {
    if let Some(f) = cursor_final(key) {
        return Some((None, f));
    }
    Some(match key {
        Key::F(1) => (None, b'P'),
        Key::F(2) => (None, b'Q'),
        Key::F(3) => (Some(13), b'~'),
        Key::F(4) => (None, b'S'),
        _ => (Some(tilde_number(key)? as u32), b'~'),
    })
}

fn encode_kitty(
    key: Key,
    mods: Mods,
    kind: KeyEventKind,
    text_override: Option<char>,
    modes: &InputModes,
    out: &mut Vec<u8>,
) {
    let flags = modes.kitty_flags;
    let all = flags & KITTY_ALL_KEYS != 0;
    let disamb = all || flags & KITTY_DISAMBIGUATE != 0;
    // Without the event-types flag only presses (and repeats, as presses) are reported.
    if kind == KeyEventKind::Release && flags & KITTY_EVENTS == 0 {
        return;
    }
    let kind = if flags & KITTY_EVENTS != 0 {
        kind
    } else {
        KeyEventKind::Press
    };
    let ev = match kind {
        KeyEventKind::Press => 1,
        KeyEventKind::Repeat => 2,
        KeyEventKind::Release => 3,
    };
    let released = kind == KeyEventKind::Release;
    let non_shift = mods.alt || mods.ctrl || mods.meta;
    let is_keypad = keypad_info(key).is_some() || key == Key::KpEnter;

    // Is this key sent as an escape code under the active flags?
    let coded = match key {
        Key::F(0) | Key::F(25..) => return,
        Key::Char(_) => all || (disamb && non_shift),
        // Enter/Tab/Backspace never report release unless all keys are coded.
        Key::Enter | Key::Tab | Key::Backspace => all || (disamb && !mods.is_none() && !released),
        Key::Escape => disamb,
        Key::F(n) if n >= 13 => disamb,
        _ if is_keypad => all,
        _ => all || !mods.is_none() || kind != KeyEventKind::Press,
    };
    if !coded {
        if !released {
            encode_legacy(with_text(key, text_override), mods, modes, out);
        }
        return;
    }

    let mp = mods.param();
    let with_event = mp > 1 || ev > 1;
    if let Some((num, fin)) = kitty_csi_form(key) {
        out.extend_from_slice(b"\x1b[");
        if num.is_some() || with_event {
            let _ = write!(out, "{}", num.unwrap_or(1));
        }
        if with_event {
            out.push(b';');
            push_mods_event(out, mp, ev);
        }
        out.push(fin);
        return;
    }
    let (code, text) = match key {
        Key::Char(c) => {
            let mut lower = c.to_lowercase();
            let code = match (lower.next(), lower.next()) {
                (Some(l), None) => l,
                _ => c,
            };
            let text = (flags & KITTY_TEXT != 0 && !non_shift && !released)
                .then_some(text_override.unwrap_or(c));
            (code as u32, text)
        }
        k => match kitty_u_code(k) {
            Some(code) => (code, None),
            None => return,
        },
    };
    let _ = write!(out, "\x1b[{code}");
    if with_event || text.is_some() {
        out.push(b';');
        if with_event {
            push_mods_event(out, mp, ev);
        }
    }
    if let Some(t) = text {
        let _ = write!(out, ";{}", t as u32);
    }
    out.push(b'u');
}

/// Writes `mods[:event]`.
fn push_mods_event(out: &mut Vec<u8>, mp: u8, ev: u8) {
    let _ = write!(out, "{mp}");
    if ev > 1 {
        let _ = write!(out, ":{ev}");
    }
}

// ----------------------------------------------------------------- paste ---

const PASTE_END: &[u8] = b"\x1b[201~";

fn find_sub(hay: &[u8], needle: &[u8]) -> Option<usize> {
    (0..=hay.len().checked_sub(needle.len())?).find(|&i| hay[i..].starts_with(needle))
}

/// Encodes pasted text: newlines (CRLF/LF) become CR; in bracketed mode the
/// text is wrapped in `ESC[200~ … ESC[201~` after removing any embedded
/// `ESC[201~` (repeatedly, so splicing tricks cannot rebuild it).
pub fn encode_paste(text: &str, modes: &InputModes, out: &mut Vec<u8>) {
    let bytes = text.as_bytes();
    let mut data: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\r' => {
                data.push(b'\r');
                if bytes.get(i + 1) == Some(&b'\n') {
                    i += 1;
                }
            }
            b'\n' => data.push(b'\r'),
            b => data.push(b),
        }
        i += 1;
    }
    if modes.bracketed_paste {
        while let Some(p) = find_sub(&data, PASTE_END) {
            data.drain(p..p + PASTE_END.len());
        }
        out.extend_from_slice(b"\x1b[200~");
        out.extend_from_slice(&data);
        out.extend_from_slice(PASTE_END);
    } else {
        out.extend_from_slice(&data);
    }
}

/// Focus in/out report (`CSI I` / `CSI O`) when mode 1004 is on.
pub fn encode_focus(focused: bool, modes: &InputModes, out: &mut Vec<u8>) {
    if modes.focus_events {
        out.extend_from_slice(if focused { b"\x1b[I" } else { b"\x1b[O" });
    }
}

// ----------------------------------------------------------------- mouse ---

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
    WheelUp,
    WheelDown,
    WheelLeft,
    WheelRight,
}

impl Button {
    fn is_wheel(self) -> bool {
        !matches!(self, Button::Left | Button::Middle | Button::Right)
    }

    fn code(self) -> u32 {
        match self {
            Button::Left => 0,
            Button::Middle => 1,
            Button::Right => 2,
            Button::WheelUp => 64,
            Button::WheelDown => 65,
            Button::WheelLeft => 66,
            Button::WheelRight => 67,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseKind {
    /// Wheel events are always `Press` of a wheel button.
    Press(Button),
    Release(Button),
    /// Motion with no button held.
    Move,
    /// Motion with a button held.
    Drag(Button),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MouseEvent {
    pub kind: MouseKind,
    /// 0-based cell.
    pub col: u32,
    pub row: u32,
    /// Pixel position, used only by `MouseEncoding::SgrPixels` (falls back to the cell).
    pub pixel: Option<(u32, u32)>,
    pub mods: Mods,
}

/// Whether the application (rather than local selection) should get mouse
/// events: tracking is on and Shift is not forcing local selection.
pub fn should_app_receive_mouse(modes: &InputModes, shift_held: bool) -> bool {
    modes.mouse_tracking != MouseTracking::Off && !shift_held
}

/// Encodes a mouse event. Returns whether bytes were written. Motion in the
/// same cell as `last_reported` is dropped; the position is updated on every
/// reported event.
pub fn encode_mouse(
    ev: &MouseEvent,
    modes: &InputModes,
    last_reported: &mut Option<(u32, u32)>,
    out: &mut Vec<u8>,
) -> bool {
    let tracking = modes.mouse_tracking;
    if tracking == MouseTracking::Off {
        return false;
    }
    let sgr = matches!(
        modes.mouse_encoding,
        MouseEncoding::Sgr | MouseEncoding::SgrPixels
    );
    let (base, release, motion) = match ev.kind {
        MouseKind::Press(b) => {
            if tracking == MouseTracking::X10 && b.is_wheel() {
                return false;
            }
            (b.code(), false, false)
        }
        MouseKind::Release(b) => {
            if b.is_wheel() || tracking == MouseTracking::X10 {
                return false;
            }
            (if sgr { b.code() } else { 3 }, true, false)
        }
        MouseKind::Drag(b) => {
            if b.is_wheel() || tracking < MouseTracking::ButtonEvent {
                return false;
            }
            (b.code() + 32, false, true)
        }
        MouseKind::Move => {
            if tracking != MouseTracking::AnyEvent {
                return false;
            }
            (3 + 32, false, true)
        }
    };
    let pos = match modes.mouse_encoding {
        MouseEncoding::SgrPixels => ev.pixel.unwrap_or((ev.col, ev.row)),
        _ => (ev.col, ev.row),
    };
    if motion && *last_reported == Some(pos) {
        return false;
    }
    let mut cb = base;
    if tracking != MouseTracking::X10 {
        cb += ev.mods.shift as u32 * 4
            + (ev.mods.alt || ev.mods.meta) as u32 * 8
            + ev.mods.ctrl as u32 * 16;
    }
    let (x, y) = (pos.0.saturating_add(1), pos.1.saturating_add(1));
    match modes.mouse_encoding {
        MouseEncoding::Sgr | MouseEncoding::SgrPixels => {
            let fin = if release { 'm' } else { 'M' };
            let _ = write!(out, "\x1b[<{cb};{x};{y}{fin}");
        }
        MouseEncoding::Utf8 => {
            if x.saturating_add(32) > 2047 || y.saturating_add(32) > 2047 {
                return false;
            }
            out.extend_from_slice(b"\x1b[M");
            let mut buf = [0u8; 4];
            for v in [cb + 32, x + 32, y + 32] {
                let c = char::from_u32(v).unwrap_or(' ');
                out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            }
        }
        MouseEncoding::Urxvt => {
            // Same button byte as the default format, but written in decimal.
            let _ = write!(out, "\x1b[{};{x};{y}M", cb + 32);
        }
        MouseEncoding::Default => {
            if x.saturating_add(32) > 255 || y.saturating_add(32) > 255 || cb + 32 > 255 {
                return false;
            }
            out.extend_from_slice(&[
                ESC,
                b'[',
                b'M',
                (cb + 32) as u8,
                (x + 32) as u8,
                (y + 32) as u8,
            ]);
        }
    }
    *last_reported = Some(pos);
    true
}

#[cfg(test)]
mod tests;
