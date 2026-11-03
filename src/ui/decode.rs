//! Decoder from raw VT input bytes to events: UTF-8 text, control keys, CSI/SS3 keys with
//! modifiers, kitty `CSI u` keys and SGR mouse reports. Used by the Linux backend (Windows
//! delivers console input records instead) and by tests.
//!
//! A lone ESC is ambiguous (the Esc key, or the start of a sequence), so it stays buffered until
//! more bytes arrive or [`Decoder::flush`] is called after a short silence.

// Windows reads console records instead; the decoder is still built and tested there.
#![cfg_attr(windows, allow(dead_code))]

use super::event::{Button, Event, Key, KeyEvent, Mods, MouseEvent, MouseKind};

#[derive(Default)]
pub struct Decoder {
    buf: Vec<u8>,
}

/// Result of looking at the start of the buffer.
enum Step {
    /// Consumed `n` bytes, producing at most one event.
    Done(usize, Option<Event>),
    /// More bytes are needed.
    Incomplete,
}

impl Decoder {
    pub fn new() -> Decoder {
        Decoder::default()
    }

    /// Adds bytes and appends every complete event to `out`.
    pub fn push(&mut self, bytes: &[u8], out: &mut Vec<Event>) {
        self.buf.extend_from_slice(bytes);
        loop {
            if self.buf.is_empty() {
                return;
            }
            match parse(&self.buf) {
                Step::Done(n, event) => {
                    self.buf.drain(..n);
                    out.extend(event);
                }
                Step::Incomplete => return,
            }
        }
    }

    /// True while an ESC (or a partial sequence) waits for more bytes.
    pub fn has_pending(&self) -> bool {
        !self.buf.is_empty()
    }

    /// Gives up waiting: a lone ESC is the Esc key, anything longer is dropped.
    pub fn flush(&mut self, out: &mut Vec<Event>) {
        if self.buf == [0x1B] {
            out.push(key(Key::Esc, Mods::NONE));
        }
        self.buf.clear();
    }
}

fn key(key: Key, mods: Mods) -> Event {
    Event::Key(KeyEvent::new(key, mods))
}

fn parse(buf: &[u8]) -> Step {
    match buf[0] {
        0x1B => parse_escape(buf),
        b => parse_plain(b, buf),
    }
}

fn parse_plain(first: u8, buf: &[u8]) -> Step {
    let event = match first {
        0x00 => key(Key::Char(' '), Mods::CTRL),
        0x08 | 0x7F => key(Key::Backspace, Mods::NONE),
        0x09 => key(Key::Tab, Mods::NONE),
        0x0A | 0x0D => key(Key::Enter, Mods::NONE),
        0x01..=0x1A => key(Key::Char((b'a' + first - 1) as char), Mods::CTRL),
        0x1B..=0x1F => return Step::Done(1, None),
        _ => return parse_utf8(buf),
    };
    Step::Done(1, Some(event))
}

fn parse_utf8(buf: &[u8]) -> Step {
    let len = match buf[0] {
        0x20..=0x7E => 1,
        0xC2..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF4 => 4,
        _ => return Step::Done(1, None),
    };
    if buf.len() < len {
        return Step::Incomplete;
    }
    match std::str::from_utf8(&buf[..len])
        .ok()
        .and_then(|s| s.chars().next())
    {
        Some(c) => Step::Done(len, Some(key(Key::Char(c), Mods::NONE))),
        None => Step::Done(1, None),
    }
}

fn parse_escape(buf: &[u8]) -> Step {
    let Some(&second) = buf.get(1) else {
        return Step::Incomplete;
    };
    match second {
        b'[' => parse_csi(buf),
        b'O' => parse_ss3(buf),
        0x1B => Step::Done(1, Some(key(Key::Esc, Mods::NONE))),
        _ => match parse(&buf[1..]) {
            Step::Done(n, Some(Event::Key(mut k))) => {
                k.mods.alt = true;
                Step::Done(n + 1, Some(Event::Key(k)))
            }
            Step::Done(n, _) => Step::Done(n + 1, None),
            Step::Incomplete => Step::Incomplete,
        },
    }
}

/// Modifier parameter of a CSI sequence (`1 + shift + 2 alt + 4 ctrl`).
fn mods_from(param: Option<u32>) -> Mods {
    let bits = param.unwrap_or(1).saturating_sub(1);
    Mods {
        shift: bits & 1 != 0,
        alt: bits & 2 != 0,
        ctrl: bits & 4 != 0,
    }
}

fn parse_ss3(buf: &[u8]) -> Step {
    let Some(&final_byte) = buf.get(2) else {
        return Step::Incomplete;
    };
    let event = match final_byte {
        b'A' => Some(Key::Up),
        b'B' => Some(Key::Down),
        b'C' => Some(Key::Right),
        b'D' => Some(Key::Left),
        b'H' => Some(Key::Home),
        b'F' => Some(Key::End),
        b'M' => Some(Key::Enter),
        b'P'..=b'S' => Some(Key::F(final_byte - b'P' + 1)),
        _ => None,
    };
    Step::Done(3, event.map(|k| key(k, Mods::NONE)))
}

fn parse_csi(buf: &[u8]) -> Step {
    let Some(end) = buf[2..].iter().position(|b| (0x40..=0x7E).contains(b)) else {
        return if buf.len() > 32 {
            Step::Done(buf.len(), None)
        } else {
            Step::Incomplete
        };
    };
    let end = end + 2;
    let body = &buf[2..end];
    let final_byte = buf[end];
    let event = if body.first() == Some(&b'<') {
        parse_sgr_mouse(&body[1..], final_byte)
    } else {
        parse_csi_key(body, final_byte)
    };
    Step::Done(end + 1, event)
}

fn params(body: &[u8]) -> Vec<Option<u32>> {
    String::from_utf8_lossy(body)
        .split(';')
        .map(|p| p.split(':').next().unwrap_or("").parse().ok())
        .collect()
}

fn parse_csi_key(body: &[u8], final_byte: u8) -> Option<Event> {
    let p = params(body);
    let first = p.first().copied().flatten();
    let mods = mods_from(p.get(1).copied().flatten());
    let named = match final_byte {
        b'A' => Key::Up,
        b'B' => Key::Down,
        b'C' => Key::Right,
        b'D' => Key::Left,
        b'H' => Key::Home,
        b'F' => Key::End,
        b'P'..=b'S' => Key::F(final_byte - b'P' + 1),
        b'Z' => return Some(key(Key::Tab, Mods::SHIFT)),
        b'~' => tilde_key(first?)?,
        b'u' => return kitty_key(first?, mods),
        _ => return None,
    };
    Some(key(named, mods))
}

fn tilde_key(code: u32) -> Option<Key> {
    Some(match code {
        1 | 7 => Key::Home,
        2 => Key::Insert,
        3 => Key::Delete,
        4 | 8 => Key::End,
        5 => Key::PageUp,
        6 => Key::PageDown,
        11..=15 => Key::F((code - 10) as u8),
        17..=21 => Key::F((code - 11) as u8),
        23 | 24 => Key::F((code - 12) as u8),
        _ => return None,
    })
}

/// `CSI code ; mods u` (kitty keyboard protocol).
fn kitty_key(code: u32, mods: Mods) -> Option<Event> {
    let named = match code {
        9 => Key::Tab,
        13 => Key::Enter,
        27 => Key::Esc,
        127 => Key::Backspace,
        _ => Key::Char(char::from_u32(code)?),
    };
    Some(key(named, mods))
}

/// `CSI < b ; x ; y M|m`.
fn parse_sgr_mouse(body: &[u8], final_byte: u8) -> Option<Event> {
    let p = params(body);
    let (code, x, y) = (
        p.first()?.as_ref()?,
        p.get(1)?.as_ref()?,
        p.get(2)?.as_ref()?,
    );
    let button = match code & 3 {
        0 => Button::Left,
        1 => Button::Middle,
        _ => Button::Right,
    };
    let kind = if code & 64 != 0 {
        if code & 1 == 0 {
            MouseKind::ScrollUp
        } else {
            MouseKind::ScrollDown
        }
    } else if final_byte == b'm' {
        MouseKind::Up(button)
    } else if code & 32 != 0 {
        if code & 3 == 3 {
            MouseKind::Moved
        } else {
            MouseKind::Drag(button)
        }
    } else {
        MouseKind::Down(button)
    };
    Some(Event::Mouse(MouseEvent {
        kind,
        col: x.saturating_sub(1) as usize,
        row: y.saturating_sub(1) as usize,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(bytes: &[u8]) -> Vec<Event> {
        let mut decoder = Decoder::new();
        let mut out = Vec::new();
        decoder.push(bytes, &mut out);
        decoder.flush(&mut out);
        out
    }

    fn keys(bytes: &[u8]) -> Vec<KeyEvent> {
        decode(bytes)
            .into_iter()
            .filter_map(|e| match e {
                Event::Key(k) => Some(k),
                _ => None,
            })
            .collect()
    }

    fn mods(ctrl: bool, alt: bool, shift: bool) -> Mods {
        Mods { ctrl, alt, shift }
    }

    #[test]
    fn text_and_control_keys() {
        assert_eq!(
            keys(b"aZ1 "),
            [
                KeyEvent::ch('a'),
                KeyEvent::ch('Z'),
                KeyEvent::ch('1'),
                KeyEvent::ch(' ')
            ]
        );
        assert_eq!(keys(b"\r"), [KeyEvent::plain(Key::Enter)]);
        assert_eq!(keys(b"\t"), [KeyEvent::plain(Key::Tab)]);
        assert_eq!(keys(b"\x7f"), [KeyEvent::plain(Key::Backspace)]);
        assert_eq!(keys(b"\x13"), [KeyEvent::ctrl('s')]);
        assert_eq!(keys(b"\x03"), [KeyEvent::ctrl('c')]);
        assert_eq!(keys(b"\x00"), [KeyEvent::ctrl(' ')]);
    }

    #[test]
    fn utf8_text_in_pieces() {
        assert_eq!(keys("çã€😀".as_bytes()).len(), 4);
        let mut decoder = Decoder::new();
        let mut out = Vec::new();
        let bytes = "ç".as_bytes();
        decoder.push(&bytes[..1], &mut out);
        assert!(out.is_empty() && decoder.has_pending());
        decoder.push(&bytes[1..], &mut out);
        assert_eq!(out, [Event::Key(KeyEvent::ch('ç'))]);
        assert!(!decoder.has_pending());
    }

    #[test]
    fn invalid_utf8_is_skipped_without_hanging() {
        assert_eq!(keys(b"\xffa"), [KeyEvent::ch('a')]);
        assert_eq!(keys(b"\xc2a"), [KeyEvent::ch('a')]);
    }

    #[test]
    fn lone_escape_needs_a_flush() {
        let mut decoder = Decoder::new();
        let mut out = Vec::new();
        decoder.push(b"\x1b", &mut out);
        assert!(out.is_empty() && decoder.has_pending());
        decoder.flush(&mut out);
        assert_eq!(out, [Event::Key(KeyEvent::plain(Key::Esc))]);
        assert!(!decoder.has_pending());
    }

    #[test]
    fn arrows_with_and_without_modifiers() {
        assert_eq!(keys(b"\x1b[A"), [KeyEvent::plain(Key::Up)]);
        assert_eq!(keys(b"\x1bOB"), [KeyEvent::plain(Key::Down)]);
        assert_eq!(
            keys(b"\x1b[1;5C"),
            [KeyEvent::new(Key::Right, mods(true, false, false))]
        );
        assert_eq!(
            keys(b"\x1b[1;4D"),
            [KeyEvent::new(Key::Left, mods(false, true, true))]
        );
        assert_eq!(keys(b"\x1b[Z"), [KeyEvent::new(Key::Tab, Mods::SHIFT)]);
    }

    #[test]
    fn editing_and_function_keys() {
        assert_eq!(keys(b"\x1b[3~"), [KeyEvent::plain(Key::Delete)]);
        assert_eq!(
            keys(b"\x1b[5~\x1b[6~"),
            [KeyEvent::plain(Key::PageUp), KeyEvent::plain(Key::PageDown)]
        );
        assert_eq!(
            keys(b"\x1b[H\x1b[F"),
            [KeyEvent::plain(Key::Home), KeyEvent::plain(Key::End)]
        );
        assert_eq!(keys(b"\x1bOP"), [KeyEvent::plain(Key::F(1))]);
        assert_eq!(keys(b"\x1b[15~"), [KeyEvent::plain(Key::F(5))]);
        assert_eq!(keys(b"\x1b[24~"), [KeyEvent::plain(Key::F(12))]);
        assert_eq!(
            keys(b"\x1b[3;5~"),
            [KeyEvent::new(Key::Delete, mods(true, false, false))]
        );
    }

    #[test]
    fn alt_prefix_and_kitty_keys() {
        assert_eq!(
            keys(b"\x1bx"),
            [KeyEvent::new(Key::Char('x'), mods(false, true, false))]
        );
        assert_eq!(
            keys(b"\x1b[116;6u"),
            [KeyEvent::new(Key::Char('t'), mods(true, false, true))]
        );
        assert_eq!(keys(b"\x1b[27u"), [KeyEvent::plain(Key::Esc)]);
    }

    #[test]
    fn sgr_mouse_reports() {
        let m = |kind, col, row| Event::Mouse(MouseEvent { kind, col, row });
        assert_eq!(
            decode(b"\x1b[<0;10;5M"),
            [m(MouseKind::Down(Button::Left), 9, 4)]
        );
        assert_eq!(
            decode(b"\x1b[<0;10;5m"),
            [m(MouseKind::Up(Button::Left), 9, 4)]
        );
        assert_eq!(
            decode(b"\x1b[<2;1;1M"),
            [m(MouseKind::Down(Button::Right), 0, 0)]
        );
        assert_eq!(
            decode(b"\x1b[<32;7;3M"),
            [m(MouseKind::Drag(Button::Left), 6, 2)]
        );
        assert_eq!(decode(b"\x1b[<64;7;3M"), [m(MouseKind::ScrollUp, 6, 2)]);
        assert_eq!(decode(b"\x1b[<65;7;3M"), [m(MouseKind::ScrollDown, 6, 2)]);
        assert_eq!(decode(b"\x1b[<35;7;3M"), [m(MouseKind::Moved, 6, 2)]);
    }

    #[test]
    fn sequences_split_across_reads_and_unknown_ones_are_dropped() {
        let mut decoder = Decoder::new();
        let mut out = Vec::new();
        for byte in b"\x1b[<0;10;5Mx\x1b[99~y" {
            decoder.push(&[*byte], &mut out);
        }
        assert_eq!(out.len(), 3, "{out:?}");
        assert_eq!(out[1], Event::Key(KeyEvent::ch('x')));
        assert_eq!(out[2], Event::Key(KeyEvent::ch('y')));
    }
}
