use super::*;

fn modes() -> InputModes {
    InputModes::default()
}

fn enc(key: Key, mods: Mods, m: &InputModes) -> Vec<u8> {
    let mut v = Vec::new();
    encode_key(key, mods, m, &mut v);
    v
}

fn enc_ev(key: Key, mods: Mods, kind: KeyEventKind, m: &InputModes) -> Vec<u8> {
    let mut v = Vec::new();
    encode_key_event(key, mods, kind, m, &mut v);
    v
}

fn kitty(flags: u8) -> InputModes {
    InputModes {
        kitty_flags: flags,
        ..modes()
    }
}

// ------------------------------------------------------------ literals ---

#[test]
fn literal_table_legacy() {
    use Key::*;
    // (key, mod bits [shift=1 alt=2 ctrl=4 meta=8], decckm, keypad_app, newline_mode, expected)
    #[rustfmt::skip]
    let table: &[(Key, u8, bool, bool, bool, &str)] = &[
        (Up, 0, false, false, false, "\x1b[A"),
        (Up, 0, true, false, false, "\x1bOA"),
        (Down, 0, false, false, false, "\x1b[B"),
        (Right, 0, true, false, false, "\x1bOC"),
        (Left, 0, false, false, false, "\x1b[D"),
        (Home, 0, false, false, false, "\x1b[H"),
        (End, 0, true, false, false, "\x1bOF"),
        (Up, 1, true, false, false, "\x1b[1;2A"),
        (Up, 2, false, false, false, "\x1b[1;3A"),
        (Right, 4, false, false, false, "\x1b[1;5C"),
        (Left, 5, true, false, false, "\x1b[1;6D"),
        (Down, 8, false, false, false, "\x1b[1;9B"),
        (Home, 7, false, false, false, "\x1b[1;8H"),
        (End, 15, false, false, false, "\x1b[1;16F"),
        (Insert, 0, false, false, false, "\x1b[2~"),
        (Delete, 0, true, true, false, "\x1b[3~"),
        (PageUp, 0, false, false, false, "\x1b[5~"),
        (PageDown, 0, false, false, false, "\x1b[6~"),
        (Delete, 4, false, false, false, "\x1b[3;5~"),
        (PageUp, 2, false, false, false, "\x1b[5;3~"),
        (PageDown, 3, false, false, false, "\x1b[6;4~"),
        (Insert, 1, false, false, false, "\x1b[2;2~"),
        (F(1), 0, false, false, false, "\x1bOP"),
        (F(2), 0, true, false, false, "\x1bOQ"),
        (F(3), 0, false, false, false, "\x1bOR"),
        (F(4), 0, false, false, false, "\x1bOS"),
        (F(1), 1, false, false, false, "\x1b[1;2P"),
        (F(4), 4, false, false, false, "\x1b[1;5S"),
        (F(5), 0, false, false, false, "\x1b[15~"),
        (F(6), 0, false, false, false, "\x1b[17~"),
        (F(7), 0, false, false, false, "\x1b[18~"),
        (F(8), 0, false, false, false, "\x1b[19~"),
        (F(9), 0, false, false, false, "\x1b[20~"),
        (F(10), 0, false, false, false, "\x1b[21~"),
        (F(11), 0, false, false, false, "\x1b[23~"),
        (F(12), 0, false, false, false, "\x1b[24~"),
        (F(5), 2, false, false, false, "\x1b[15;3~"),
        (F(12), 6, false, false, false, "\x1b[24;7~"),
        (F(13), 0, false, false, false, "\x1b[1;2P"),
        (F(16), 0, false, false, false, "\x1b[1;2S"),
        (F(17), 0, false, false, false, "\x1b[15;2~"),
        (F(24), 4, false, false, false, "\x1b[24;6~"),
        (Enter, 0, false, false, false, "\r"),
        (Enter, 0, false, false, true, "\r\n"),
        (Enter, 2, false, false, false, "\x1b\r"),
        (Tab, 0, false, false, false, "\t"),
        (Tab, 1, false, false, false, "\x1b[Z"),
        (Tab, 2, false, false, false, "\x1b\t"),
        (Backspace, 0, false, false, false, "\x7f"),
        (Backspace, 4, false, false, false, "\x08"),
        (Backspace, 2, false, false, false, "\x1b\x7f"),
        (Escape, 0, false, false, false, "\x1b"),
        (Escape, 2, false, false, false, "\x1b\x1b"),
        (Kp0, 0, false, false, false, "0"),
        (Kp0, 0, false, true, false, "\x1bOp"),
        (Kp9, 0, false, true, false, "\x1bOy"),
        (KpDecimal, 0, false, true, false, "\x1bOn"),
        (KpDivide, 0, false, true, false, "\x1bOo"),
        (KpMultiply, 0, false, true, false, "\x1bOj"),
        (KpSubtract, 0, false, true, false, "\x1bOm"),
        (KpAdd, 0, false, true, false, "\x1bOk"),
        (KpEnter, 0, false, true, false, "\x1bOM"),
        (KpEqual, 0, false, true, false, "\x1bOX"),
        (KpEnter, 0, false, false, false, "\r"),
        (KpEnter, 0, false, false, true, "\r\n"),
        (KpAdd, 0, false, false, false, "+"),
        (KpEqual, 0, false, false, false, "="),
        (Kp5, 1, false, true, false, "\x1bO2u"),
        (Kp5, 4, false, true, false, "\x1bO5u"),
        (Char('a'), 0, false, false, false, "a"),
        (Char('A'), 1, false, false, false, "A"),
        (Char('é'), 0, false, false, false, "\u{e9}"),
        (Char('€'), 0, false, false, false, "\u{20ac}"),
        (Char('a'), 2, false, false, false, "\x1ba"),
        (Char('a'), 4, false, false, false, "\x01"),
        (Char('c'), 4, false, false, false, "\x03"),
        (Char('z'), 4, false, false, false, "\x1a"),
        (Char('C'), 5, false, false, false, "\x03"),
        (Char('x'), 6, false, false, false, "\x1b\x18"),
        (Char('é'), 2, false, false, false, "\x1b\u{e9}"),
        (Char('a'), 8, false, false, false, "a"),
    ];
    for &(key, bits, ck, kp, nl, want) in table {
        let m = InputModes {
            cursor_keys_app: ck,
            keypad_app: kp,
            newline_mode: nl,
            ..modes()
        };
        let got = enc(key, Mods::from_bits(bits), &m);
        assert_eq!(
            got,
            want.as_bytes(),
            "{key:?} mods={bits} ck={ck} kp={kp} nl={nl}"
        );
    }
}

#[test]
fn ctrl_char_table() {
    let cases: &[(char, u8)] = &[
        ('@', 0x00),
        (' ', 0x00),
        ('2', 0x00),
        ('[', 0x1b),
        ('3', 0x1b),
        ('\\', 0x1c),
        ('4', 0x1c),
        (']', 0x1d),
        ('5', 0x1d),
        ('^', 0x1e),
        ('6', 0x1e),
        ('_', 0x1f),
        ('/', 0x1f),
        ('7', 0x1f),
        ('?', 0x7f),
        ('8', 0x7f),
    ];
    for &(c, b) in cases {
        assert_eq!(
            enc(Key::Char(c), Mods::CTRL, &modes()),
            vec![b],
            "ctrl+{c:?}"
        );
        assert_eq!(
            enc(Key::Char(c), Mods::from_bits(6), &modes()),
            vec![0x1b, b],
            "ctrl+alt+{c:?}"
        );
    }
    for (i, c) in ('a'..='z').enumerate() {
        let b = i as u8 + 1;
        assert_eq!(enc(Key::Char(c), Mods::CTRL, &modes()), vec![b]);
        assert_eq!(
            enc(
                Key::Char(c.to_ascii_uppercase()),
                Mods::from_bits(5),
                &modes()
            ),
            vec![b]
        );
    }
    // No C0 mapping: the char itself.
    assert_eq!(enc(Key::Char('.'), Mods::CTRL, &modes()), b".");
    assert_eq!(enc(Key::Char('9'), Mods::CTRL, &modes()), b"9");
}

#[test]
fn altgr_resolved_text_is_plain() {
    // The caller already resolved AltGr+Q = '@' and passes no ctrl/alt.
    assert_eq!(enc(Key::Char('@'), Mods::NONE, &modes()), b"@");
    assert_eq!(enc(Key::Char('€'), Mods::NONE, &modes()), "€".as_bytes());
    // Whereas a literal Ctrl+Alt+@ is a real combo.
    assert_eq!(
        enc(Key::Char('@'), Mods::from_bits(6), &modes()),
        b"\x1b\x00"
    );
}

// ---------------------------------------------------------- exhaustive ---

/// Independent reference model written from the xterm rules.
fn expected(key: Key, bits: u8, ck: bool) -> String {
    let p = 1 + bits as u32;
    let shift = bits & 1 != 0;
    let alt = bits & 2 != 0;
    let ctrl = bits & 4 != 0;
    let esc = if alt { "\x1b" } else { "" };
    let csi_letter = |l: char| {
        if bits == 0 {
            format!("{}{l}", if ck { "\x1bO" } else { "\x1b[" })
        } else {
            format!("\x1b[1;{p}{l}")
        }
    };
    let tilde = |n: u32| {
        if bits == 0 {
            format!("\x1b[{n}~")
        } else {
            format!("\x1b[{n};{p}~")
        }
    };
    let fkey = |n: u32, p: u32, plain: bool| -> String {
        match n {
            1..=4 => {
                let l = ['P', 'Q', 'R', 'S'][n as usize - 1];
                if plain {
                    format!("\x1bO{l}")
                } else {
                    format!("\x1b[1;{p}{l}")
                }
            }
            _ => {
                let num = [15, 17, 18, 19, 20, 21, 23, 24][n as usize - 5];
                if plain {
                    format!("\x1b[{num}~")
                } else {
                    format!("\x1b[{num};{p}~")
                }
            }
        }
    };
    match key {
        Key::Up => csi_letter('A'),
        Key::Down => csi_letter('B'),
        Key::Right => csi_letter('C'),
        Key::Left => csi_letter('D'),
        Key::Home => csi_letter('H'),
        Key::End => csi_letter('F'),
        Key::Insert => tilde(2),
        Key::Delete => tilde(3),
        Key::PageUp => tilde(5),
        Key::PageDown => tilde(6),
        Key::F(n) if n <= 12 => fkey(n as u32, p, bits == 0),
        Key::F(n) => fkey(n as u32 - 12, 1 + (bits | 1) as u32, false),
        Key::Enter => format!("{esc}\r"),
        Key::Tab => {
            if shift {
                format!("{esc}\x1b[Z")
            } else {
                format!("{esc}\t")
            }
        }
        Key::Backspace => format!("{esc}{}", if ctrl { "\x08" } else { "\x7f" }),
        Key::Escape => format!("{esc}\x1b"),
        _ => unreachable!(),
    }
}

#[test]
fn exhaustive_named_keys_all_mods_all_modes() {
    let mut keys = vec![
        Key::Up,
        Key::Down,
        Key::Left,
        Key::Right,
        Key::Home,
        Key::End,
        Key::Insert,
        Key::Delete,
        Key::PageUp,
        Key::PageDown,
        Key::Enter,
        Key::Tab,
        Key::Backspace,
        Key::Escape,
    ];
    keys.extend((1..=24).map(Key::F));
    let mut n = 0;
    for &key in &keys {
        for bits in 0..16u8 {
            for ck in [false, true] {
                for kp in [false, true] {
                    let m = InputModes {
                        cursor_keys_app: ck,
                        keypad_app: kp,
                        ..modes()
                    };
                    let got = enc(key, Mods::from_bits(bits), &m);
                    let want = expected(key, bits, ck);
                    assert_eq!(got, want.as_bytes(), "{key:?} bits={bits} ck={ck} kp={kp}");
                    n += 1;
                }
            }
        }
    }
    assert_eq!(n, keys.len() * 64);
}

#[test]
fn exhaustive_keypad() {
    let kp: &[(Key, char, char)] = &[
        (Key::Kp0, '0', 'p'),
        (Key::Kp1, '1', 'q'),
        (Key::Kp2, '2', 'r'),
        (Key::Kp3, '3', 's'),
        (Key::Kp4, '4', 't'),
        (Key::Kp5, '5', 'u'),
        (Key::Kp6, '6', 'v'),
        (Key::Kp7, '7', 'w'),
        (Key::Kp8, '8', 'x'),
        (Key::Kp9, '9', 'y'),
        (Key::KpDecimal, '.', 'n'),
        (Key::KpDivide, '/', 'o'),
        (Key::KpMultiply, '*', 'j'),
        (Key::KpSubtract, '-', 'm'),
        (Key::KpAdd, '+', 'k'),
        (Key::KpEqual, '=', 'X'),
        (Key::KpSeparator, ',', 'l'),
    ];
    for &(key, ch, fin) in kp {
        for bits in 0..16u8 {
            let app = InputModes {
                keypad_app: true,
                cursor_keys_app: true,
                ..modes()
            };
            let want = if bits == 0 {
                format!("\x1bO{fin}")
            } else {
                format!("\x1bO{}{fin}", 1 + bits)
            };
            assert_eq!(enc(key, Mods::from_bits(bits), &app), want.as_bytes());
            // Numeric mode: same as the character key.
            let num = enc(key, Mods::from_bits(bits), &modes());
            assert_eq!(num, enc(Key::Char(ch), Mods::from_bits(bits), &modes()));
        }
    }
}

#[test]
fn out_of_range_function_keys_emit_nothing() {
    assert!(enc(Key::F(0), Mods::NONE, &modes()).is_empty());
    assert!(enc(Key::F(25), Mods::NONE, &modes()).is_empty());
    assert!(enc(Key::F(25), Mods::NONE, &kitty(1)).is_empty());
}

#[test]
fn release_and_repeat_legacy() {
    assert!(enc_ev(Key::Up, Mods::NONE, KeyEventKind::Release, &modes()).is_empty());
    assert_eq!(
        enc_ev(Key::Up, Mods::NONE, KeyEventKind::Repeat, &modes()),
        b"\x1b[A"
    );
}

// --------------------------------------------------------------- kitty ---

#[test]
fn kitty_query() {
    assert_eq!(kitty_query_response(0), b"\x1b[?0u");
    assert_eq!(kitty_query_response(11), b"\x1b[?11u");
}

#[test]
fn kitty_literal_table() {
    use Key::*;
    use KeyEventKind::*;
    // (flags, key, mod bits, kind, expected)
    #[rustfmt::skip]
    let table: &[(u8, Key, u8, KeyEventKind, &str)] = &[
        // flag 1: disambiguate
        (1, Escape, 0, Press, "\x1b[27u"),
        (1, Escape, 2, Press, "\x1b[27;3u"),
        (1, Enter, 0, Press, "\r"),
        (1, Tab, 0, Press, "\t"),
        (1, Backspace, 0, Press, "\x7f"),
        (1, Char('a'), 0, Press, "a"),
        (1, Char('A'), 1, Press, "A"),
        (1, Char('a'), 4, Press, "\x1b[97;5u"),
        (1, Char('a'), 2, Press, "\x1b[97;3u"),
        (1, Char('A'), 5, Press, "\x1b[97;6u"),
        (1, Char('a'), 8, Press, "\x1b[97;9u"),
        (1, Char('['), 4, Press, "\x1b[91;5u"),
        (1, Enter, 1, Press, "\x1b[13;2u"),
        (1, Enter, 4, Press, "\x1b[13;5u"),
        (1, Tab, 1, Press, "\x1b[9;2u"),
        (1, Backspace, 4, Press, "\x1b[127;5u"),
        (1, Up, 0, Press, "\x1b[A"),
        (1, Up, 1, Press, "\x1b[1;2A"),
        (1, Delete, 4, Press, "\x1b[3;5~"),
        (1, F(1), 2, Press, "\x1b[1;3P"),
        (1, F(3), 1, Press, "\x1b[13;2~"),
        (1, F(5), 0, Press, "\x1b[15~"),
        (1, F(13), 0, Press, "\x1b[57376u"),
        (1, F(13), 1, Press, "\x1b[57376;2u"),
        (1, F(24), 0, Press, "\x1b[57387u"),
        (1, Kp5, 0, Press, "5"),
        // flags 1|2: event types
        (3, Up, 0, Release, "\x1b[1;1:3A"),
        (3, Up, 0, Repeat, "\x1b[1;1:2A"),
        (3, Up, 4, Release, "\x1b[1;5:3A"),
        (3, Delete, 0, Release, "\x1b[3;1:3~"),
        (3, Char('a'), 4, Release, "\x1b[97;5:3u"),
        (3, Char('a'), 4, Repeat, "\x1b[97;5:2u"),
        (3, Char('a'), 0, Release, ""),
        (3, Char('a'), 0, Repeat, "a"),
        (3, Enter, 0, Release, ""),
        (3, Enter, 4, Release, ""),
        (3, Escape, 0, Release, "\x1b[27;1:3u"),
        (3, Escape, 0, Press, "\x1b[27u"),
        // flag 2 alone: only functional keys carry events
        (2, Up, 0, Release, "\x1b[1;1:3A"),
        (2, Char('a'), 0, Release, ""),
        (2, Char('a'), 0, Press, "a"),
        (2, Escape, 0, Release, ""),
        // flag 8: all keys as escape codes
        (9, Char('a'), 0, Press, "\x1b[97u"),
        (9, Char('A'), 1, Press, "\x1b[97;2u"),
        (9, Char('€'), 0, Press, "\x1b[8364u"),
        (9, Enter, 0, Press, "\x1b[13u"),
        (9, Tab, 0, Press, "\x1b[9u"),
        (9, Backspace, 0, Press, "\x1b[127u"),
        (9, Kp5, 0, Press, "\x1b[57404u"),
        (9, KpEnter, 0, Press, "\x1b[57414u"),
        (9, KpEqual, 0, Press, "\x1b[57415u"),
        (9, Up, 0, Press, "\x1b[A"),
        (9, F(5), 0, Press, "\x1b[15~"),
        (11, Enter, 0, Release, "\x1b[13;1:3u"),
        (11, Char('a'), 0, Release, "\x1b[97;1:3u"),
        (11, Char('a'), 1, Repeat, "\x1b[97;2:2u"),
        // flags 8|16: associated text
        (24, Char('a'), 0, Press, "\x1b[97;;97u"),
        (24, Char('A'), 1, Press, "\x1b[97;2;65u"),
        (24, Char('a'), 4, Press, "\x1b[97;5u"),
        // flag 4 alone: legacy
        (4, Char('a'), 4, Press, "\x01"),
        (4, Escape, 0, Press, "\x1b"),
    ];
    for &(flags, key, bits, kind, want) in table {
        let got = enc_ev(key, Mods::from_bits(bits), kind, &kitty(flags));
        assert_eq!(
            String::from_utf8_lossy(&got),
            want,
            "flags={flags} {key:?} bits={bits} {kind:?}"
        );
    }
}

#[test]
fn kitty_keypad_app_mode_unchanged_without_flag8() {
    let m = InputModes {
        kitty_flags: 1,
        keypad_app: true,
        ..modes()
    };
    assert_eq!(enc(Key::Kp5, Mods::NONE, &m), b"\x1bOu");
}

// --------------------------------------------------------------- paste ---

#[test]
fn paste_cases() {
    let plain = modes();
    let br = InputModes {
        bracketed_paste: true,
        ..modes()
    };
    let p = |t: &str, m: &InputModes| {
        let mut v = Vec::new();
        encode_paste(t, m, &mut v);
        v
    };
    assert_eq!(p("hi", &plain), b"hi");
    assert_eq!(p("a\r\nb\nc\rd", &plain), b"a\rb\rc\rd");
    assert_eq!(p("hi", &br), b"\x1b[200~hi\x1b[201~");
    assert_eq!(p("a\r\nb", &br), b"\x1b[200~a\rb\x1b[201~");
    assert_eq!(p("x\x1b[201~y", &br), b"\x1b[200~xy\x1b[201~");
    // Splicing attempt: removing the inner sequence must not rebuild a new one.
    assert_eq!(p("\x1b[2\x1b[201~01~", &br), b"\x1b[200~\x1b[201~");
    assert_eq!(p("", &br), b"\x1b[200~\x1b[201~");
    assert_eq!(p("é€", &br), "\x1b[200~é€\x1b[201~".as_bytes());
    assert_eq!(p("\r\n\r\n", &plain), b"\r\r");
}

#[test]
fn focus_cases() {
    let on = InputModes {
        focus_events: true,
        ..modes()
    };
    let mut v = Vec::new();
    encode_focus(true, &on, &mut v);
    encode_focus(false, &on, &mut v);
    assert_eq!(v, b"\x1b[I\x1b[O");
    let mut v = Vec::new();
    encode_focus(true, &modes(), &mut v);
    assert!(v.is_empty());
}

// --------------------------------------------------------------- mouse ---

fn mm(t: MouseTracking, e: MouseEncoding) -> InputModes {
    InputModes {
        mouse_tracking: t,
        mouse_encoding: e,
        ..modes()
    }
}

fn ev(kind: MouseKind, col: u32, row: u32, mods: Mods) -> MouseEvent {
    MouseEvent {
        kind,
        col,
        row,
        pixel: None,
        mods,
    }
}

fn menc(e: &MouseEvent, m: &InputModes, last: &mut Option<(u32, u32)>) -> Option<Vec<u8>> {
    let mut v = Vec::new();
    encode_mouse(e, m, last, &mut v).then_some(v)
}

fn menc1(e: &MouseEvent, m: &InputModes) -> Option<Vec<u8>> {
    menc(e, m, &mut None)
}

use MouseEncoding as E;
use MouseKind as K;
use MouseTracking as T;

#[test]
fn mouse_off_reports_nothing() {
    let m = mm(T::Off, E::Sgr);
    assert_eq!(
        menc1(&ev(K::Press(Button::Left), 0, 0, Mods::NONE), &m),
        None
    );
    assert!(!should_app_receive_mouse(&m, false));
}

#[test]
fn mouse_default_encoding() {
    let m = mm(T::Normal, E::Default);
    let n = Mods::NONE;
    let c = |e| menc1(&e, &m);
    assert_eq!(
        c(ev(K::Press(Button::Left), 0, 0, n)),
        Some(b"\x1b[M !!".to_vec())
    );
    assert_eq!(
        c(ev(K::Press(Button::Middle), 0, 0, n)),
        Some(b"\x1b[M!!!".to_vec())
    );
    assert_eq!(
        c(ev(K::Press(Button::Right), 0, 0, n)),
        Some(b"\x1b[M\"!!".to_vec())
    );
    assert_eq!(
        c(ev(K::Release(Button::Left), 0, 0, n)),
        Some(b"\x1b[M#!!".to_vec())
    );
    assert_eq!(
        c(ev(K::Release(Button::Right), 0, 0, n)),
        Some(b"\x1b[M#!!".to_vec())
    );
    assert_eq!(
        c(ev(K::Press(Button::WheelUp), 9, 4, n)),
        Some(b"\x1b[M`*%".to_vec())
    );
    assert_eq!(
        c(ev(K::Press(Button::WheelDown), 9, 4, n)),
        Some(b"\x1b[Ma*%".to_vec())
    );
    assert_eq!(
        c(ev(K::Press(Button::WheelLeft), 0, 0, n)),
        Some(b"\x1b[Mb!!".to_vec())
    );
    assert_eq!(
        c(ev(K::Press(Button::WheelRight), 0, 0, n)),
        Some(b"\x1b[Mc!!".to_vec())
    );
    // shift=4, alt=8, ctrl=16, meta counts as alt.
    let all = Mods::from_bits(7);
    assert_eq!(
        c(ev(K::Press(Button::Left), 0, 0, all)),
        Some(vec![0x1b, b'[', b'M', 32 + 28, 33, 33])
    );
    assert_eq!(
        c(ev(K::Press(Button::Left), 0, 0, Mods::META)),
        Some(vec![0x1b, b'[', b'M', 32 + 8, 33, 33])
    );
    // Normal mode: no motion, no drag. Wheel release ignored.
    assert_eq!(c(ev(K::Move, 1, 1, n)), None);
    assert_eq!(c(ev(K::Drag(Button::Left), 1, 1, n)), None);
    assert_eq!(c(ev(K::Release(Button::WheelUp), 1, 1, n)), None);
}

#[test]
fn mouse_default_boundaries() {
    let m = mm(T::Normal, E::Default);
    let p = |c, r| menc1(&ev(K::Press(Button::Left), c, r, Mods::NONE), &m);
    assert_eq!(p(222, 222), Some(vec![0x1b, b'[', b'M', 32, 255, 255]));
    assert_eq!(p(223, 0), None);
    assert_eq!(p(0, 223), None);
    assert_eq!(p(u32::MAX - 1, 0), None);
}

#[test]
fn mouse_x10() {
    let m = mm(T::X10, E::Default);
    let all = Mods::from_bits(15);
    assert_eq!(
        menc1(&ev(K::Press(Button::Left), 0, 0, all), &m),
        Some(b"\x1b[M !!".to_vec())
    );
    assert_eq!(
        menc1(&ev(K::Release(Button::Left), 0, 0, Mods::NONE), &m),
        None
    );
    assert_eq!(
        menc1(&ev(K::Press(Button::WheelUp), 0, 0, Mods::NONE), &m),
        None
    );
    assert_eq!(
        menc1(&ev(K::Drag(Button::Left), 0, 0, Mods::NONE), &m),
        None
    );
    assert_eq!(menc1(&ev(K::Move, 0, 0, Mods::NONE), &m), None);
}

#[test]
fn mouse_sgr() {
    let m = mm(T::Normal, E::Sgr);
    let n = Mods::NONE;
    let c = |e| menc1(&e, &m).map(|v| String::from_utf8(v).unwrap());
    assert_eq!(
        c(ev(K::Press(Button::Left), 9, 4, n)).as_deref(),
        Some("\x1b[<0;10;5M")
    );
    assert_eq!(
        c(ev(K::Release(Button::Left), 9, 4, n)).as_deref(),
        Some("\x1b[<0;10;5m")
    );
    assert_eq!(
        c(ev(K::Release(Button::Right), 0, 0, Mods::ALT)).as_deref(),
        Some("\x1b[<10;1;1m")
    );
    assert_eq!(
        c(ev(K::Press(Button::Middle), 0, 0, Mods::CTRL)).as_deref(),
        Some("\x1b[<17;1;1M")
    );
    assert_eq!(
        c(ev(K::Press(Button::WheelUp), 0, 0, n)).as_deref(),
        Some("\x1b[<64;1;1M")
    );
    assert_eq!(
        c(ev(K::Press(Button::WheelDown), 0, 0, n)).as_deref(),
        Some("\x1b[<65;1;1M")
    );
    assert_eq!(
        c(ev(K::Press(Button::WheelLeft), 0, 0, n)).as_deref(),
        Some("\x1b[<66;1;1M")
    );
    assert_eq!(
        c(ev(K::Press(Button::WheelRight), 0, 0, Mods::SHIFT)).as_deref(),
        Some("\x1b[<71;1;1M")
    );
    // Large coordinates are fine in SGR.
    assert_eq!(
        c(ev(K::Press(Button::Left), 9999, 4999, n)).as_deref(),
        Some("\x1b[<0;10000;5000M")
    );
}

#[test]
fn mouse_motion_modes() {
    let n = Mods::NONE;
    let drag = ev(K::Drag(Button::Left), 3, 3, n);
    let mv = ev(K::Move, 3, 3, n);
    let sgr = |t| mm(t, E::Sgr);
    assert_eq!(menc1(&drag, &sgr(T::Normal)), None);
    assert_eq!(
        menc1(&drag, &sgr(T::ButtonEvent)),
        Some(b"\x1b[<32;4;4M".to_vec())
    );
    assert_eq!(menc1(&mv, &sgr(T::ButtonEvent)), None);
    assert_eq!(
        menc1(&mv, &sgr(T::AnyEvent)),
        Some(b"\x1b[<35;4;4M".to_vec())
    );
    assert_eq!(
        menc1(&drag, &sgr(T::AnyEvent)),
        Some(b"\x1b[<32;4;4M".to_vec())
    );
    assert_eq!(
        menc1(
            &ev(K::Drag(Button::Right), 0, 0, Mods::CTRL),
            &sgr(T::AnyEvent)
        ),
        Some(b"\x1b[<50;1;1M".to_vec())
    );
    assert_eq!(
        menc1(&ev(K::Drag(Button::WheelUp), 0, 0, n), &sgr(T::AnyEvent)),
        None
    );
    // Default encoding motion: Cb = 32 + 32 (+3 for no button).
    let d = mm(T::AnyEvent, E::Default);
    assert_eq!(
        menc1(&mv, &d),
        Some(vec![0x1b, b'[', b'M', 32 + 35, 36, 36])
    );
}

#[test]
fn mouse_motion_dedupe() {
    let m = mm(T::AnyEvent, E::Sgr);
    let mut last = None;
    let n = Mods::NONE;
    assert!(menc(&ev(K::Move, 1, 1, n), &m, &mut last).is_some());
    assert_eq!(last, Some((1, 1)));
    assert!(menc(&ev(K::Move, 1, 1, n), &m, &mut last).is_none());
    assert!(menc(&ev(K::Drag(Button::Left), 1, 1, n), &m, &mut last).is_none());
    assert!(menc(&ev(K::Move, 2, 1, n), &m, &mut last).is_some());
    assert!(menc(&ev(K::Move, 2, 2, n), &m, &mut last).is_some());
    // Presses and releases are never deduped.
    assert!(menc(&ev(K::Press(Button::Left), 2, 2, n), &m, &mut last).is_some());
    assert!(menc(&ev(K::Press(Button::Left), 2, 2, n), &m, &mut last).is_some());
    assert!(menc(&ev(K::Release(Button::Left), 2, 2, n), &m, &mut last).is_some());
    // Unreported (unencodable) events do not touch the dedupe state.
    let d = mm(T::AnyEvent, E::Default);
    let mut last = Some((5, 5));
    assert!(menc(&ev(K::Move, 300, 0, n), &d, &mut last).is_none());
    assert_eq!(last, Some((5, 5)));
}

#[test]
fn mouse_utf8_encoding() {
    let m = mm(T::Normal, E::Utf8);
    let n = Mods::NONE;
    assert_eq!(
        menc1(&ev(K::Press(Button::Left), 0, 0, n), &m),
        Some(b"\x1b[M !!".to_vec())
    );
    // col 222 -> 223+32 = 255 -> U+00FF in two bytes.
    assert_eq!(
        menc1(&ev(K::Press(Button::Left), 222, 0, n), &m),
        Some(b"\x1b[M \xc3\xbf!".to_vec())
    );
    // col 2014 -> 2015+32 = 2047 = U+07FF (max two-byte).
    assert_eq!(
        menc1(&ev(K::Press(Button::Left), 2014, 0, n), &m),
        Some(b"\x1b[M \xdf\xbf!".to_vec())
    );
    assert_eq!(menc1(&ev(K::Press(Button::Left), 2015, 0, n), &m), None);
    assert_eq!(menc1(&ev(K::Press(Button::Left), 0, 2015, n), &m), None);
}

#[test]
fn mouse_sgr_pixels() {
    let m = mm(T::AnyEvent, E::SgrPixels);
    let mut e = ev(K::Press(Button::Left), 3, 2, Mods::NONE);
    assert_eq!(menc1(&e, &m), Some(b"\x1b[<0;4;3M".to_vec()));
    e.pixel = Some((100, 50));
    assert_eq!(menc1(&e, &m), Some(b"\x1b[<0;101;51M".to_vec()));
    e.kind = K::Release(Button::Left);
    assert_eq!(menc1(&e, &m), Some(b"\x1b[<0;101;51m".to_vec()));
    // Dedupe works on pixels in this mode.
    let mut last = None;
    let mut mv = ev(K::Move, 3, 2, Mods::NONE);
    mv.pixel = Some((10, 10));
    assert!(menc(&mv, &m, &mut last).is_some());
    assert!(menc(&mv, &m, &mut last).is_none());
    mv.pixel = Some((11, 10));
    assert!(menc(&mv, &m, &mut last).is_some());
}

#[test]
fn mouse_all_tracking_x_encoding_matrix_does_not_panic() {
    let kinds = [
        K::Press(Button::Left),
        K::Release(Button::Middle),
        K::Move,
        K::Drag(Button::Right),
        K::Press(Button::WheelUp),
        K::Release(Button::WheelDown),
    ];
    for t in [T::Off, T::X10, T::Normal, T::ButtonEvent, T::AnyEvent] {
        for e in [E::Default, E::Utf8, E::Sgr, E::SgrPixels] {
            for k in kinds {
                for bits in 0..16 {
                    for col in [0, 222, 223, 2014, 2015, u32::MAX - 1] {
                        let m = mm(t, e);
                        let mut out = Vec::new();
                        let wrote = encode_mouse(
                            &ev(k, col, col, Mods::from_bits(bits)),
                            &m,
                            &mut None,
                            &mut out,
                        );
                        assert_eq!(wrote, !out.is_empty());
                    }
                }
            }
        }
    }
}

#[test]
fn shift_forces_local_selection() {
    let m = mm(T::Normal, E::Sgr);
    assert!(should_app_receive_mouse(&m, false));
    assert!(!should_app_receive_mouse(&m, true));
    assert!(!should_app_receive_mouse(&modes(), false));
}

// -------------------------------------------- base key + produced text (M4) ---

fn enc_text(key: Key, mods: Mods, text: char, flags: u8) -> String {
    let mut v = Vec::new();
    encode_key_event_text(
        key,
        mods,
        KeyEventKind::Press,
        Some(text),
        &kitty(flags),
        &mut v,
    );
    String::from_utf8_lossy(&v).into_owned()
}

#[test]
fn produced_text_is_used_by_legacy_paths_and_kept_as_text_by_kitty() {
    // Legacy: Alt+Shift+/ is ESC ? and Ctrl+Shift+/ is DEL (xterm), never the unshifted key.
    assert_eq!(
        enc_text(Key::Char('/'), Mods::from_bits(3), '?', 0),
        "\x1b?"
    );
    assert_eq!(enc_text(Key::Char('/'), Mods::from_bits(5), '?', 0), "\x7f");
    // Kitty flags without "all keys": still the legacy bytes for the same chords.
    assert_eq!(
        enc_text(Key::Char('/'), Mods::from_bits(3), '?', 2),
        "\x1b?"
    );
    // Kitty all keys: the code is the base key, the text appears with flag 16.
    assert_eq!(enc_text(Key::Char('/'), Mods::SHIFT, '?', 8), "\x1b[47;2u");
    assert_eq!(
        enc_text(Key::Char('/'), Mods::SHIFT, '?', 24),
        "\x1b[47;2;63u"
    );
    assert_eq!(enc_text(Key::Char('/'), Mods::CTRL, '/', 24), "\x1b[47;5u");
}

#[test]
fn keypad_begin_follows_the_cursor_keys() {
    let mut app = modes();
    assert_eq!(enc(Key::KpBegin, Mods::NONE, &app), b"\x1b[E");
    assert_eq!(enc(Key::KpBegin, Mods::CTRL, &app), b"\x1b[1;5E");
    app.cursor_keys_app = true;
    assert_eq!(enc(Key::KpBegin, Mods::NONE, &app), b"\x1bOE");
    assert_eq!(
        enc_ev(Key::KpBegin, Mods::NONE, KeyEventKind::Press, &kitty(1)),
        b"\x1b[E"
    );
    assert_eq!(
        enc_ev(Key::KpBegin, Mods::NONE, KeyEventKind::Release, &kitty(3)),
        b"\x1b[1;1:3E"
    );
}

#[test]
fn kitty_release_without_the_event_types_flag_sends_nothing() {
    // Only flag 2 makes releases reportable; without it a release must not look like a
    // second press (it used to re-send the legacy sequence of arrows, F-keys and the like).
    let keys = [
        Key::Up,
        Key::F(5),
        Key::Delete,
        Key::Char('a'),
        Key::Enter,
        Key::Escape,
        Key::Kp1,
        Key::KpBegin,
    ];
    for flags in [1u8, 4, 8, 16, 1 | 8 | 16] {
        for key in keys {
            for bits in 0..16u8 {
                let m = Mods::from_bits(bits);
                let got = enc_ev(key, m, KeyEventKind::Release, &kitty(flags));
                assert!(got.is_empty(), "flags={flags} {key:?} {m:?}: {got:?}");
            }
        }
    }
    // A repeat is a press.
    assert_eq!(
        enc_ev(Key::Up, Mods::NONE, KeyEventKind::Repeat, &kitty(1)),
        b"\x1b[A"
    );
}

// ------------------------------------------------- mouse: urxvt (1015) ---

#[test]
fn mouse_urxvt_encoding() {
    let m = mm(T::AnyEvent, E::Urxvt);
    let n = Mods::NONE;
    let c = |e| menc1(&e, &m);
    // Button byte as in the default format (code + 32) but in decimal; 1-based cell.
    assert_eq!(
        c(ev(K::Press(Button::Left), 0, 0, n)),
        Some(b"\x1b[32;1;1M".to_vec())
    );
    assert_eq!(
        c(ev(K::Press(Button::Middle), 4, 9, n)),
        Some(b"\x1b[33;5;10M".to_vec())
    );
    assert_eq!(
        c(ev(K::Press(Button::Right), 79, 23, n)),
        Some(b"\x1b[34;80;24M".to_vec())
    );
    // A release does not say which button (code 3), and it still ends in M.
    assert_eq!(
        c(ev(K::Release(Button::Right), 1, 2, n)),
        Some(b"\x1b[35;2;3M".to_vec())
    );
    // Wheel, motion (+32), modifiers (+4, +8, +16).
    assert_eq!(
        c(ev(K::Press(Button::WheelUp), 0, 0, n)),
        Some(b"\x1b[96;1;1M".to_vec())
    );
    assert_eq!(
        c(ev(K::Press(Button::WheelDown), 0, 0, n)),
        Some(b"\x1b[97;1;1M".to_vec())
    );
    assert_eq!(c(ev(K::Move, 2, 2, n)), Some(b"\x1b[67;3;3M".to_vec()));
    assert_eq!(
        c(ev(K::Drag(Button::Left), 2, 2, n)),
        Some(b"\x1b[64;3;3M".to_vec())
    );
    assert_eq!(
        c(ev(K::Press(Button::Left), 0, 0, Mods::SHIFT)),
        Some(b"\x1b[36;1;1M".to_vec())
    );
    assert_eq!(
        c(ev(K::Press(Button::Left), 0, 0, Mods::ALT)),
        Some(b"\x1b[40;1;1M".to_vec())
    );
    assert_eq!(
        c(ev(K::Press(Button::Left), 0, 0, Mods::CTRL)),
        Some(b"\x1b[48;1;1M".to_vec())
    );
}

#[test]
fn mouse_urxvt_has_no_coordinate_limit_and_follows_the_tracking_rules() {
    let m = mm(T::Normal, E::Urxvt);
    let n = Mods::NONE;
    // Past the 223 / 2015 limits of the other formats.
    assert_eq!(
        menc1(&ev(K::Press(Button::Left), 299, 1999, n), &m),
        Some(b"\x1b[32;300;2000M".to_vec())
    );
    assert_eq!(
        menc1(&ev(K::Press(Button::Left), 99_999, 4_000_000, n), &m),
        Some(b"\x1b[32;100000;4000001M".to_vec())
    );
    // Tracking levels decide what is reported, as with the other formats.
    assert_eq!(menc1(&ev(K::Move, 1, 1, n), &m), None);
    assert_eq!(menc1(&ev(K::Drag(Button::Left), 1, 1, n), &m), None);
    let off = mm(T::Off, E::Urxvt);
    assert_eq!(menc1(&ev(K::Press(Button::Left), 0, 0, n), &off), None);
    let x10 = mm(T::X10, E::Urxvt);
    assert_eq!(
        menc1(&ev(K::Press(Button::Left), 0, 0, Mods::CTRL), &x10),
        Some(b"\x1b[32;1;1M".to_vec())
    );
    assert_eq!(menc1(&ev(K::Release(Button::Left), 0, 0, n), &x10), None);
    assert_eq!(menc1(&ev(K::Press(Button::WheelUp), 0, 0, n), &x10), None);
}

#[test]
fn mouse_urxvt_motion_dedupe_uses_cells() {
    let m = mm(T::AnyEvent, E::Urxvt);
    let mut last = None;
    let mut mv = ev(K::Move, 3, 2, Mods::NONE);
    mv.pixel = Some((10, 10));
    assert!(menc(&mv, &m, &mut last).is_some());
    mv.pixel = Some((11, 10));
    assert!(menc(&mv, &m, &mut last).is_none());
    mv.col = 4;
    assert!(menc(&mv, &m, &mut last).is_some());
}

#[test]
fn mouse_urxvt_matrix_does_not_panic() {
    let kinds = [
        K::Press(Button::Left),
        K::Release(Button::Middle),
        K::Move,
        K::Drag(Button::Right),
        K::Press(Button::WheelUp),
        K::Release(Button::WheelDown),
    ];
    for t in [T::Off, T::X10, T::Normal, T::ButtonEvent, T::AnyEvent] {
        for k in kinds {
            for bits in 0..16 {
                for col in [0, 222, 2014, u32::MAX - 1, u32::MAX] {
                    let m = mm(t, E::Urxvt);
                    let mut out = Vec::new();
                    let ev = ev(k, col, col, Mods::from_bits(bits));
                    let wrote = encode_mouse(&ev, &m, &mut None, &mut out);
                    assert_eq!(wrote, !out.is_empty());
                }
            }
        }
    }
}
