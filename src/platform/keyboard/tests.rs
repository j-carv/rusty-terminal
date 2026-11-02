use super::*;
use crate::core::config::{self, KeyChord};
use crate::core::input::encode_key_event;
use crate::core::layout::Direction;

// ----------------------------------------------------------------- test doubles ---

/// A US-like layout whose answers depend on the modifier state the test says is "real".
struct Us {
    mods: Mods,
    /// The layout has an AltGr layer (Ctrl+Alt+Q types `@`, like PT/DE layouts).
    altgr: bool,
    /// The virtual key that is a dead key.
    dead: Option<u32>,
}

impl Us {
    fn new(mods: Mods) -> Us {
        Us {
            mods,
            altgr: false,
            dead: None,
        }
    }

    fn with_altgr(mut self) -> Us {
        self.altgr = true;
        self
    }

    fn with_dead(mut self, vk: u32) -> Us {
        self.dead = Some(vk);
        self
    }
}

/// (unshifted, shifted) character of a key on the fake layout.
fn us_chars(vk: u32) -> Option<(char, char)> {
    const SHIFTED_DIGITS: &[u8; 10] = b")!@#$%^&*(";
    Some(match vk {
        0x41..=0x5A => ((vk as u8 + 32) as char, vk as u8 as char),
        0x30..=0x39 => (
            vk as u8 as char,
            SHIFTED_DIGITS[(vk - 0x30) as usize] as char,
        ),
        vk::SPACE => (' ', ' '),
        vk::OEM_1 => (';', ':'),
        vk::OEM_PLUS => ('=', '+'),
        vk::OEM_COMMA => (',', '<'),
        vk::OEM_MINUS => ('-', '_'),
        vk::OEM_PERIOD => ('.', '>'),
        0xBF => ('/', '?'),
        vk::OEM_3 => ('`', '~'),
        vk::OEM_4 => ('[', '{'),
        0xDC => ('\\', '|'),
        0xDD => (']', '}'),
        0xDE => ('\'', '"'),
        vk::NUMPAD0..=vk::NUMPAD9 => {
            let d = (b'0' + (vk - vk::NUMPAD0) as u8) as char;
            (d, d)
        }
        vk::DECIMAL => ('.', '.'),
        vk::ADD => ('+', '+'),
        _ => return None,
    })
}

impl Layout for Us {
    fn produced(&self, vk: u32, _scancode: u32) -> Produced {
        let m = self.mods;
        if self.dead == Some(vk) && !m.ctrl && !m.alt {
            return Produced::Dead;
        }
        if m.ctrl && m.alt && self.altgr {
            return if vk == 0x51 {
                Produced::Text('@')
            } else {
                Produced::Nothing
            };
        }
        if m.ctrl || m.alt {
            return Produced::Nothing;
        }
        match us_chars(vk) {
            Some((plain, shifted)) => Produced::Text(if m.shift { shifted } else { plain }),
            None => Produced::Nothing,
        }
    }

    fn char_for(&self, vk: u32, _scancode: u32, shift: bool) -> Option<char> {
        us_chars(vk).map(|(plain, shifted)| if shift { shifted } else { plain })
    }
}

fn mods(bits: u8) -> Mods {
    Mods::from_bits(bits)
}

fn ctrl_shift() -> Mods {
    Mods {
        ctrl: true,
        shift: true,
        ..Mods::NONE
    }
}

fn ctrl_alt() -> Mods {
    Mods {
        ctrl: true,
        alt: true,
        ..Mods::NONE
    }
}

fn alt_shift() -> Mods {
    Mods {
        alt: true,
        shift: true,
        ..Mods::NONE
    }
}

fn press(vk: u32, m: Mods) -> KeyEvent {
    KeyEvent {
        vk,
        flags: KeyFlags {
            scancode: 0,
            extended: false,
            was_down: false,
            released: false,
        },
        // Alt held: the system reports WM_SYSKEYDOWN.
        sys: m.alt,
        mods: m,
    }
}

fn release(mut ev: KeyEvent) -> KeyEvent {
    ev.flags.released = true;
    ev.flags.was_down = true;
    ev
}

fn repeat(mut ev: KeyEvent) -> KeyEvent {
    ev.flags.was_down = true;
    ev
}

fn extended(mut ev: KeyEvent) -> KeyEvent {
    ev.flags.extended = true;
    ev
}

fn kitty(flags: u8) -> InputModes {
    InputModes {
        kitty_flags: flags,
        ..InputModes::default()
    }
}

fn app_cursor() -> InputModes {
    InputModes {
        cursor_keys_app: true,
        ..InputModes::default()
    }
}

fn keypad_app() -> InputModes {
    InputModes {
        keypad_app: true,
        ..InputModes::default()
    }
}

fn no_keys() -> Config {
    Config {
        keys: Default::default(),
        ..Config::default()
    }
}

/// The decision of a key with no bindings on the plain US layout.
fn decide_us(ev: &KeyEvent, modes: &InputModes) -> KeyResult {
    decide(ev, modes, &Us::new(ev.mods))
}

fn bytes(s: &[u8]) -> KeyResult {
    KeyResult::Send(s.to_vec())
}

fn encoded(key: Key, m: Mods, kind: KeyEventKind, modes: &InputModes) -> KeyResult {
    let mut out = Vec::new();
    encode_key_event(key, m, kind, modes, &mut out);
    if out.is_empty() {
        KeyResult::Ignore
    } else {
        KeyResult::Send(out)
    }
}

const NAMED: &[(u32, Key)] = &[
    (vk::BACK, Key::Backspace),
    (vk::TAB, Key::Tab),
    (vk::RETURN, Key::Enter),
    (vk::ESCAPE, Key::Escape),
    (vk::PRIOR, Key::PageUp),
    (vk::NEXT, Key::PageDown),
    (vk::END, Key::End),
    (vk::HOME, Key::Home),
    (vk::LEFT, Key::Left),
    (vk::UP, Key::Up),
    (vk::RIGHT, Key::Right),
    (vk::DOWN, Key::Down),
    (vk::INSERT, Key::Insert),
    (vk::DELETE, Key::Delete),
    (vk::CLEAR, Key::KpBegin),
];

fn all_modes() -> Vec<InputModes> {
    vec![
        InputModes::default(),
        app_cursor(),
        keypad_app(),
        kitty(1),
        kitty(1 | 2),
        kitty(1 | 2 | 8),
        kitty(1 | 2 | 8 | 16),
    ]
}

// ------------------------------------------------------------------------ lParam ---

#[test]
fn lparam_bits_are_decoded() {
    // scancode 0x48 (Up), extended, previously down, being released.
    let lparam = (0x48u32 << 16 | 1 << 24 | 1 << 30 | 1 << 31) as i32 as isize;
    let f = KeyFlags::from_lparam(lparam);
    assert_eq!(f.scancode, 0x48);
    assert!(f.extended && f.was_down && f.released);
    assert_eq!(f.kind(), KeyEventKind::Release);

    let f = KeyFlags::from_lparam((0x1E << 16) | 1);
    assert_eq!(
        (f.scancode, f.extended, f.was_down, f.released),
        (0x1E, false, false, false)
    );
    assert_eq!(f.kind(), KeyEventKind::Press);

    let f = KeyFlags::from_lparam((0x1E << 16) | (1 << 30));
    assert_eq!(f.kind(), KeyEventKind::Repeat);
}

// ---------------------------------------------------------------------- classify ---

#[test]
fn classify_table() {
    use VkClass::*;
    let cases: &[(u32, bool, VkClass)] = &[
        (vk::RETURN, false, Named(Key::Enter)),
        (vk::RETURN, true, Named(Key::KpEnter)),
        (vk::CLEAR, false, Named(Key::KpBegin)),
        (vk::F1, false, Named(Key::F(1))),
        (0x7B, false, Named(Key::F(12))),
        (vk::F24, false, Named(Key::F(24))),
        (vk::NUMPAD0, false, Keypad(Key::Kp0)),
        (vk::NUMPAD9, false, Keypad(Key::Kp9)),
        (vk::MULTIPLY, false, Keypad(Key::KpMultiply)),
        (vk::ADD, false, Keypad(Key::KpAdd)),
        (vk::SEPARATOR, false, Keypad(Key::KpSeparator)),
        (vk::ABNT_C2, false, Keypad(Key::KpSeparator)),
        (vk::SUBTRACT, false, Keypad(Key::KpSubtract)),
        (vk::DECIMAL, false, Keypad(Key::KpDecimal)),
        (vk::DIVIDE, false, Keypad(Key::KpDivide)),
        (b'A' as u32, false, Text),
        (b'Z' as u32, false, Text),
        (b'0' as u32, false, Text),
        (vk::SPACE, false, Text),
        (vk::OEM_1, false, Text),
        (vk::OEM_102, false, Text),
        (vk::ABNT_C1, false, Text),
        (vk::OEM_8, false, Text),
        (vk::PACKET, false, Text),
        (vk::SHIFT, false, Modifier),
        (vk::LSHIFT, false, Modifier),
        (vk::RSHIFT, false, Modifier),
        (vk::CONTROL, false, Modifier),
        (vk::LCONTROL, false, Modifier),
        (vk::RCONTROL, false, Modifier),
        (vk::MENU, false, Modifier),
        (vk::LMENU, false, Modifier),
        (vk::RMENU, true, Modifier),
        (vk::CAPITAL, false, Modifier),
        (vk::NUMLOCK, false, Modifier),
        (vk::SCROLL, false, Modifier),
        (vk::LWIN, false, System),
        (vk::RWIN, false, System),
        (vk::APPS, false, System),
        (vk::BROWSER_BACK, false, System),
        (vk::LAUNCH_APP2, false, System),
        (vk::PROCESSKEY, false, System),
        (vk::PAUSE, false, Other),
        (0x2C, false, Other),
        (0xFF, false, Other),
        (0x00, false, Other),
    ];
    for &(code, ext, want) in cases {
        assert_eq!(classify(code, ext), want, "vk {code:#04x} ext {ext}");
    }
}

#[test]
fn function_and_text_ranges_have_no_gaps() {
    for n in 1..=24u32 {
        assert_eq!(
            classify(vk::F1 + n - 1, false),
            VkClass::Named(Key::F(n as u8))
        );
    }
    for code in (0x30..=0x39).chain(0x41..=0x5A) {
        assert_eq!(classify(code, false), VkClass::Text, "{code:#x}");
    }
    // Every code classifies without panicking, extended or not.
    for code in 0..=0xFFu32 {
        let _ = classify(code, false);
        let _ = classify(code, true);
    }
}

// -------------------------------------------------------------------- chord names ---

#[test]
fn chord_key_table() {
    use KeyName as K;
    let cases: &[(u32, Option<KeyName>)] = &[
        (b'A' as u32, Some(K::Char('a'))),
        (b'Z' as u32, Some(K::Char('z'))),
        (b'0' as u32, Some(K::Char('0'))),
        (b'9' as u32, Some(K::Char('9'))),
        (vk::F1, Some(K::F(1))),
        (vk::F24, Some(K::F(24))),
        (vk::UP, Some(K::Up)),
        (vk::DOWN, Some(K::Down)),
        (vk::LEFT, Some(K::Left)),
        (vk::RIGHT, Some(K::Right)),
        (vk::TAB, Some(K::Tab)),
        (vk::RETURN, Some(K::Enter)),
        (vk::ESCAPE, Some(K::Escape)),
        (vk::SPACE, Some(K::Space)),
        (vk::BACK, Some(K::Backspace)),
        (vk::HOME, Some(K::Home)),
        (vk::END, Some(K::End)),
        (vk::PRIOR, Some(K::PageUp)),
        (vk::NEXT, Some(K::PageDown)),
        (vk::INSERT, Some(K::Insert)),
        (vk::DELETE, Some(K::Delete)),
        (vk::OEM_PLUS, Some(K::Plus)),
        (vk::ADD, Some(K::Plus)),
        (vk::OEM_MINUS, Some(K::Minus)),
        (vk::SUBTRACT, Some(K::Minus)),
        (vk::OEM_COMMA, Some(K::Comma)),
        (vk::OEM_PERIOD, Some(K::Period)),
        // Numpad digits are not the digit keys.
        (vk::NUMPAD0, None),
        (vk::SHIFT, None),
        (vk::OEM_1, None),
        (vk::CLEAR, None),
    ];
    for &(code, want) in cases {
        assert_eq!(chord_key(code), want, "vk {code:#04x}");
    }
}

// --------------------------------------------------------------------- bindings ---

fn bound(vkey: u32, m: Mods) -> Option<Action> {
    binding_for(&Config::default(), vkey, m)
}

#[test]
fn default_bindings_resolve_from_virtual_keys() {
    assert_eq!(bound(b'C' as u32, ctrl_shift()), Some(Action::Copy));
    assert_eq!(bound(b'V' as u32, ctrl_shift()), Some(Action::Paste));
    assert_eq!(bound(b'F' as u32, ctrl_shift()), Some(Action::Search));
    assert_eq!(bound(b'T' as u32, ctrl_shift()), Some(Action::NewTab));
    assert_eq!(bound(vk::TAB, Mods::CTRL), Some(Action::NextTab));
    assert_eq!(bound(vk::TAB, ctrl_shift()), Some(Action::PrevTab));
    assert_eq!(bound(vk::UP, Mods::ALT), Some(Action::Focus(Direction::Up)));
    assert_eq!(bound(vk::PRIOR, Mods::SHIFT), Some(Action::ScrollPageUp));
    assert_eq!(bound(vk::NEXT, Mods::SHIFT), Some(Action::ScrollPageDown));
    assert_eq!(bound(vk::HOME, ctrl_shift()), Some(Action::ScrollToTop));
    assert_eq!(bound(vk::END, ctrl_shift()), Some(Action::ScrollToBottom));
    assert_eq!(
        bound(vk::UP, ctrl_shift()),
        Some(Action::ScrollToPrevPrompt)
    );
    assert_eq!(
        bound(vk::DOWN, ctrl_shift()),
        Some(Action::ScrollToNextPrompt)
    );
    assert_eq!(
        bound(b'O' as u32, ctrl_shift()),
        Some(Action::CopyLastOutput)
    );
    // Ctrl+Up / Ctrl+Down and Alt+Shift+Up (resize) are not the prompt keys.
    assert_eq!(bound(vk::UP, Mods::CTRL), None);
    // Shift+Home / Shift+End belong to the program (selection in line editors).
    assert_eq!(bound(vk::HOME, Mods::SHIFT), None);
    assert_eq!(bound(vk::END, Mods::SHIFT), None);
    // Unbound keys.
    assert_eq!(bound(b'C' as u32, Mods::CTRL), None);
    assert_eq!(bound(b'A' as u32, Mods::NONE), None);
    assert_eq!(bound(vk::PRIOR, Mods::NONE), None);
    assert_eq!(bound(vk::LSHIFT, Mods::SHIFT), None);
}

#[test]
fn font_bindings_tolerate_shift_for_plus_and_minus() {
    assert_eq!(bound(vk::OEM_PLUS, Mods::CTRL), Some(Action::FontIncrease));
    assert_eq!(
        bound(vk::OEM_PLUS, ctrl_shift()),
        Some(Action::FontIncrease)
    );
    assert_eq!(bound(vk::ADD, Mods::CTRL), Some(Action::FontIncrease));
    assert_eq!(bound(vk::OEM_MINUS, Mods::CTRL), Some(Action::FontDecrease));
    assert_eq!(
        bound(vk::OEM_MINUS, ctrl_shift()),
        Some(Action::FontDecrease)
    );
    assert_eq!(bound(vk::SUBTRACT, Mods::CTRL), Some(Action::FontDecrease));
    assert_eq!(bound(b'0' as u32, Mods::CTRL), Some(Action::FontReset));
    // The numpad 0 is not the 0 key.
    assert_eq!(bound(vk::NUMPAD0, Mods::CTRL), None);
    // Plain `=` and `-` are text.
    assert_eq!(bound(vk::OEM_PLUS, Mods::NONE), None);
    // An explicit Shift chord wins over the Shift-tolerant match.
    assert_eq!(
        bound(vk::OEM_PLUS, alt_shift()),
        Some(Action::SplitVertical)
    );
    assert_eq!(
        bound(vk::OEM_MINUS, alt_shift()),
        Some(Action::SplitHorizontal)
    );
    assert_eq!(bound(vk::OEM_PLUS, Mods::ALT), None);
}

#[test]
fn windows_key_never_matches_a_binding() {
    let m = Mods {
        ctrl: true,
        meta: true,
        ..Mods::NONE
    };
    assert_eq!(bound(vk::OEM_PLUS, m), None);
}

#[test]
fn user_bindings_replace_the_defaults() {
    let cfg = config::parse("[keys]\nctrl+k = font_reset\nctrl+shift+c = scroll_to_top\n").unwrap();
    assert_eq!(
        binding_for(&cfg, b'K' as u32, Mods::CTRL),
        Some(Action::FontReset)
    );
    assert_eq!(
        binding_for(&cfg, b'C' as u32, ctrl_shift()),
        Some(Action::ScrollToTop)
    );
}

#[test]
fn process_key_puts_bindings_before_the_program() {
    let cfg = Config::default();
    let ev = press(b'C' as u32, ctrl_shift());
    let layout = Us::new(ctrl_shift());
    assert_eq!(
        process_key(&ev, &InputModes::default(), &cfg, &layout),
        KeyResult::Action(Action::Copy)
    );
    // The release of a bound key is swallowed, not reported to the program.
    assert_eq!(
        process_key(&release(ev), &kitty(1 | 2), &cfg, &layout),
        KeyResult::Ignore
    );
    // Auto-repeat fires the action again (holding Shift+PageUp keeps scrolling).
    let up = repeat(press(vk::PRIOR, Mods::SHIFT));
    assert_eq!(
        process_key(&up, &InputModes::default(), &cfg, &Us::new(Mods::SHIFT)),
        KeyResult::Action(Action::ScrollPageUp)
    );
    // The same key with no binding falls through to the encoding.
    assert_eq!(
        process_key(&ev, &InputModes::default(), &no_keys(), &layout),
        bytes(&[0x03])
    );
    // Unbound text still goes through the layout.
    let a = press(b'A' as u32, Mods::NONE);
    assert_eq!(
        process_key(&a, &InputModes::default(), &cfg, &Us::new(Mods::NONE)),
        KeyResult::Text
    );
}

#[test]
fn altgr_text_is_never_a_ctrl_alt_binding() {
    let mut cfg = no_keys();
    cfg.keys.insert(
        KeyChord {
            ctrl: true,
            alt: true,
            shift: false,
            key: KeyName::Char('q'),
        },
        Action::NewTab,
    );
    let ev = press(b'Q' as u32, ctrl_alt());
    // PT/DE layout: Ctrl+Alt+Q is `@`.
    let altgr = Us::new(ctrl_alt()).with_altgr();
    assert_eq!(
        process_key(&ev, &InputModes::default(), &cfg, &altgr),
        KeyResult::Text
    );
    // US layout: it is a real Ctrl+Alt chord and the binding applies.
    let us = Us::new(ctrl_alt());
    assert_eq!(
        process_key(&ev, &InputModes::default(), &cfg, &us),
        KeyResult::Action(Action::NewTab)
    );
}

// ------------------------------------------------------------------------- text ---

#[test]
fn plain_and_shifted_text_keys_are_translated() {
    let text_keys: Vec<u32> = (0x30..=0x39)
        .chain(0x41..=0x5A)
        .chain([vk::SPACE, vk::OEM_1, vk::OEM_PLUS, vk::OEM_COMMA])
        .chain([vk::OEM_MINUS, vk::OEM_PERIOD, vk::OEM_3, vk::OEM_4])
        .chain([vk::OEM_102, vk::ABNT_C1])
        .collect();
    for code in text_keys {
        for m in [Mods::NONE, Mods::SHIFT] {
            for modes in all_modes().iter().filter(|m| m.kitty_flags & 8 == 0) {
                let ev = press(code, m);
                assert_eq!(decide_us(&ev, modes), KeyResult::Text, "{code:#x} {m:?}");
                assert_eq!(decide_us(&repeat(ev), modes), KeyResult::Text);
                // A release carries no character.
                assert_eq!(decide_us(&release(ev), modes), KeyResult::Ignore);
            }
        }
    }
}

#[test]
fn ctrl_letters_give_control_bytes() {
    let plain = InputModes::default();
    for (i, code) in (0x41..=0x5Au32).enumerate() {
        let want = bytes(&[i as u8 + 1]);
        assert_eq!(decide_us(&press(code, Mods::CTRL), &plain), want);
        assert_eq!(decide_us(&press(code, ctrl_shift()), &plain), want);
    }
}

#[test]
fn ctrl_punctuation_and_digits() {
    let plain = InputModes::default();
    let table: &[(u32, &[u8])] = &[
        (vk::SPACE, &[0x00]),
        (vk::OEM_4, &[0x1b]),
        (0xDC, &[0x1c]),
        (0xDD, &[0x1d]),
        (0xBF, &[0x1f]),
        (b'2' as u32, &[0x00]),
        (b'8' as u32, &[0x7f]),
        // No control code for these: the character itself.
        (b'1' as u32, b"1"),
        (vk::OEM_1, b";"),
    ];
    for &(code, want) in table {
        assert_eq!(
            decide_us(&press(code, Mods::CTRL), &plain),
            bytes(want),
            "{code:#x}"
        );
    }
}

#[test]
fn alt_chords_send_escape_prefixed_text() {
    let plain = InputModes::default();
    let alt = |code| decide_us(&press(code, Mods::ALT), &plain);
    assert_eq!(alt(b'A' as u32), bytes(b"\x1ba"));
    assert_eq!(alt(b'1' as u32), bytes(b"\x1b1"));
    assert_eq!(alt(vk::OEM_PERIOD), bytes(b"\x1b."));
    assert_eq!(
        decide_us(&press(b'A' as u32, alt_shift()), &plain),
        bytes(b"\x1bA")
    );
    assert_eq!(
        decide_us(&press(b'1' as u32, alt_shift()), &plain),
        bytes(b"\x1b!")
    );
    // Ctrl+Alt without an AltGr character is the plain Ctrl+Alt chord.
    assert_eq!(
        decide_us(&press(b'Q' as u32, ctrl_alt()), &plain),
        bytes(b"\x1b\x11")
    );
    assert_eq!(
        decide_us(&press(vk::SPACE, ctrl_alt()), &plain),
        bytes(b"\x1b\x00")
    );
    assert_eq!(
        decide_us(&release(press(b'A' as u32, Mods::ALT)), &plain),
        KeyResult::Ignore
    );
}

#[test]
fn system_chords_stay_with_the_system() {
    for modes in all_modes() {
        let f4 = press(vk::F4, Mods::ALT);
        let space = press(vk::SPACE, Mods::ALT);
        assert_eq!(decide_us(&f4, &modes), KeyResult::Default);
        assert_eq!(decide_us(&release(f4), &modes), KeyResult::Default);
        assert_eq!(decide_us(&space, &modes), KeyResult::Default);
        assert_eq!(decide_us(&release(space), &modes), KeyResult::Default);
    }
    let plain = InputModes::default();
    // Ctrl+Alt+Space is not the system menu.
    assert_ne!(
        decide_us(&press(vk::SPACE, ctrl_alt()), &plain),
        KeyResult::Default
    );
    // Ctrl+F4 and Shift+F4 are the program's.
    assert_eq!(
        decide_us(&press(vk::F4, Mods::CTRL), &plain),
        bytes(b"\x1b[1;5S")
    );
    assert_eq!(
        decide_us(&press(vk::F4, Mods::SHIFT), &plain),
        bytes(b"\x1b[1;2S")
    );
}

#[test]
fn lone_modifiers_are_dropped_and_system_keys_are_left_alone() {
    for code in [
        vk::SHIFT,
        vk::LSHIFT,
        vk::RSHIFT,
        vk::CONTROL,
        vk::LCONTROL,
        vk::RCONTROL,
        vk::MENU,
        vk::LMENU,
        vk::RMENU,
        vk::CAPITAL,
        vk::NUMLOCK,
        vk::SCROLL,
    ] {
        for modes in all_modes() {
            let ev = press(code, Mods::NONE);
            assert_eq!(decide_us(&ev, &modes), KeyResult::Ignore);
            assert_eq!(decide_us(&release(ev), &modes), KeyResult::Ignore);
        }
    }
    let plain = InputModes::default();
    for code in [
        vk::LWIN,
        vk::RWIN,
        vk::APPS,
        vk::BROWSER_BACK,
        vk::PROCESSKEY,
    ] {
        assert_eq!(
            decide_us(&press(code, Mods::NONE), &plain),
            KeyResult::Default
        );
    }
    // VK_PACKET (injected Unicode) arrives as text.
    assert_eq!(
        decide_us(&press(vk::PACKET, Mods::NONE), &plain),
        KeyResult::Text
    );
    // A key the table does not know: text if the layout types something, else the system's.
    assert_eq!(
        decide_us(&press(0xFF, Mods::NONE), &plain),
        KeyResult::Default
    );
}

#[test]
fn windows_key_chords_are_not_terminal_input() {
    let m = Mods::META;
    assert_eq!(
        decide_us(&press(b'E' as u32, m), &InputModes::default()),
        KeyResult::Ignore
    );
    // The kitty protocol can report the super modifier.
    assert_eq!(
        decide_us(&press(b'E' as u32, m), &kitty(1)),
        bytes(b"\x1b[101;9u")
    );
}

// --------------------------------------------------------------------- dead keys ---

#[test]
fn dead_keys_are_translated_so_the_layout_composes_them() {
    let layout = Us::new(Mods::NONE).with_dead(0xDE);
    let ev = press(0xDE, Mods::NONE);
    for modes in [InputModes::default(), kitty(1), kitty(1 | 8 | 16)] {
        assert_eq!(decide(&ev, &modes, &layout), KeyResult::Text);
    }
    // With Alt held the dead key is just a chord: ESC and the base character.
    let layout = Us::new(Mods::ALT).with_dead(0xDE);
    assert_eq!(
        decide(&press(0xDE, Mods::ALT), &InputModes::default(), &layout),
        bytes(b"\x1b'")
    );
}

// ------------------------------------------------------------------------ AltGr ---

#[test]
fn altgr_characters_are_text() {
    let layout = Us::new(ctrl_alt()).with_altgr();
    let ev = press(b'Q' as u32, ctrl_alt());
    let plain = InputModes::default();
    assert_eq!(decide(&ev, &plain, &layout), KeyResult::Text);
    // A release has no character.
    assert_eq!(decide(&release(ev), &plain, &layout), KeyResult::Ignore);
    // The kitty "all keys" mode reports the produced text itself, without Ctrl/Alt (that is
    // AltGr, not a chord); otherwise the character is plain text.
    assert_eq!(decide(&ev, &kitty(1 | 8), &layout), bytes(b"\x1b[64u"));
    assert_eq!(decide(&ev, &kitty(1), &layout), KeyResult::Text);
    // A key with no AltGr character is the ordinary chord.
    assert_eq!(
        decide(&press(b'W' as u32, ctrl_alt()), &plain, &layout),
        bytes(b"\x1b\x17")
    );
}

// ----------------------------------------------------------------------- named ---

#[test]
fn named_keys_match_the_core_encoding_for_every_modifier_combination() {
    for &(code, key) in NAMED {
        for bits in 0..16u8 {
            let m = mods(bits);
            for modes in all_modes() {
                for kind in [
                    KeyEventKind::Press,
                    KeyEventKind::Repeat,
                    KeyEventKind::Release,
                ] {
                    let mut ev = press(code, m);
                    ev.flags.was_down = kind != KeyEventKind::Press;
                    ev.flags.released = kind == KeyEventKind::Release;
                    assert_eq!(
                        decide_us(&ev, &modes),
                        encoded(key, m, kind, &modes),
                        "{key:?} {m:?} {kind:?} flags {}",
                        modes.kitty_flags
                    );
                }
            }
        }
    }
}

#[test]
fn function_keys_match_the_core_encoding() {
    for n in 1..=24u8 {
        let code = vk::F1 + n as u32 - 1;
        for bits in 0..16u8 {
            let m = mods(bits);
            // Alt+F4 is the system's close command.
            if n == 4 && m.alt {
                continue;
            }
            for modes in all_modes() {
                assert_eq!(
                    decide_us(&press(code, m), &modes),
                    encoded(Key::F(n), m, KeyEventKind::Press, &modes),
                    "F{n} {m:?}"
                );
            }
        }
    }
}

#[test]
fn legacy_byte_table() {
    let plain = InputModes::default();
    let table: &[(u32, Mods, &[u8])] = &[
        (vk::RETURN, Mods::NONE, b"\r"),
        (vk::RETURN, Mods::ALT, b"\x1b\r"),
        (vk::TAB, Mods::NONE, b"\t"),
        (vk::TAB, Mods::SHIFT, b"\x1b[Z"),
        (vk::BACK, Mods::NONE, b"\x7f"),
        (vk::BACK, Mods::CTRL, b"\x08"),
        (vk::BACK, Mods::ALT, b"\x1b\x7f"),
        (vk::ESCAPE, Mods::NONE, b"\x1b"),
        (vk::UP, Mods::NONE, b"\x1b[A"),
        (vk::UP, Mods::CTRL, b"\x1b[1;5A"),
        (vk::LEFT, Mods::ALT, b"\x1b[1;3D"),
        (vk::HOME, Mods::NONE, b"\x1b[H"),
        (vk::END, Mods::SHIFT, b"\x1b[1;2F"),
        (vk::INSERT, Mods::NONE, b"\x1b[2~"),
        (vk::DELETE, Mods::NONE, b"\x1b[3~"),
        (vk::PRIOR, Mods::NONE, b"\x1b[5~"),
        (vk::NEXT, Mods::CTRL, b"\x1b[6;5~"),
        (vk::CLEAR, Mods::NONE, b"\x1b[E"),
        (vk::F1, Mods::NONE, b"\x1bOP"),
        (vk::F1, Mods::SHIFT, b"\x1b[1;2P"),
        (vk::F1 + 4, Mods::NONE, b"\x1b[15~"),
        (vk::F1 + 11, Mods::NONE, b"\x1b[24~"),
    ];
    for &(code, m, want) in table {
        assert_eq!(
            decide_us(&press(code, m), &plain),
            bytes(want),
            "{code:#x} {m:?}"
        );
    }
    let app = app_cursor();
    assert_eq!(
        decide_us(&press(vk::UP, Mods::NONE), &app),
        bytes(b"\x1bOA")
    );
    assert_eq!(
        decide_us(&press(vk::HOME, Mods::NONE), &app),
        bytes(b"\x1bOH")
    );
    let nl = InputModes {
        newline_mode: true,
        ..InputModes::default()
    };
    assert_eq!(
        decide_us(&press(vk::RETURN, Mods::NONE), &nl),
        bytes(b"\r\n")
    );
}

#[test]
fn numpad_enter_is_its_own_key() {
    let ev = extended(press(vk::RETURN, Mods::NONE));
    assert_eq!(decide_us(&ev, &InputModes::default()), bytes(b"\r"));
    assert_eq!(decide_us(&ev, &keypad_app()), bytes(b"\x1bOM"));
    assert_eq!(decide_us(&ev, &kitty(1 | 8)), bytes(b"\x1b[57414u"));
    // The main Enter key is not the keypad one.
    assert_eq!(
        decide_us(&press(vk::RETURN, Mods::NONE), &kitty(1 | 8)),
        bytes(b"\x1b[13u")
    );
}

// ------------------------------------------------------------------------ numpad ---

const KEYPAD: &[(u32, Key, u8)] = &[
    (0x60, Key::Kp0, b'p'),
    (0x61, Key::Kp1, b'q'),
    (0x62, Key::Kp2, b'r'),
    (0x63, Key::Kp3, b's'),
    (0x64, Key::Kp4, b't'),
    (0x65, Key::Kp5, b'u'),
    (0x66, Key::Kp6, b'v'),
    (0x67, Key::Kp7, b'w'),
    (0x68, Key::Kp8, b'x'),
    (0x69, Key::Kp9, b'y'),
    (vk::MULTIPLY, Key::KpMultiply, b'j'),
    (vk::ADD, Key::KpAdd, b'k'),
    (vk::SEPARATOR, Key::KpSeparator, b'l'),
    (vk::ABNT_C2, Key::KpSeparator, b'l'),
    (vk::SUBTRACT, Key::KpSubtract, b'm'),
    (vk::DECIMAL, Key::KpDecimal, b'n'),
    (vk::DIVIDE, Key::KpDivide, b'o'),
];

#[test]
fn numpad_with_numlock_is_text_unless_the_program_asked_otherwise() {
    let all_keys = kitty(1 | 8);
    for &(code, key, fin) in KEYPAD {
        let ev = press(code, Mods::NONE);
        // The layout decides (decimal comma on pt-BR): the WM_CHAR carries it.
        assert_eq!(
            decide_us(&ev, &InputModes::default()),
            KeyResult::Text,
            "{key:?}"
        );
        assert_eq!(
            decide_us(&release(ev), &InputModes::default()),
            KeyResult::Ignore
        );
        // Application keypad mode: SS3 sequences.
        assert_eq!(
            decide_us(&ev, &keypad_app()),
            bytes(&[0x1b, b'O', fin]),
            "{key:?}"
        );
        // Kitty flags: the keypad key codes.
        let want = encoded(key, Mods::NONE, KeyEventKind::Press, &all_keys);
        assert_ne!(want, KeyResult::Ignore);
        assert_eq!(decide_us(&ev, &all_keys), want, "{key:?}");
    }
}

#[test]
fn numpad_with_ctrl_or_alt_is_encoded() {
    let plain = InputModes::default();
    // Alt + a numpad digit is the Windows Alt-code entry.
    for code in 0x60..=0x69 {
        assert_eq!(
            decide_us(&press(code, Mods::ALT), &plain),
            KeyResult::Default
        );
    }
    // Other numpad keys with Alt are chords.
    assert_eq!(
        decide_us(&press(vk::ADD, Mods::ALT), &plain),
        bytes(b"\x1b+")
    );
    for &(code, key, _) in KEYPAD {
        assert_eq!(
            decide_us(&press(code, Mods::CTRL), &plain),
            encoded(key, Mods::CTRL, KeyEventKind::Press, &plain),
            "{key:?}"
        );
    }
}

#[test]
fn numpad_with_numlock_off_sends_the_navigation_keys() {
    // Windows reports VK_HOME, VK_UP, ... (and VK_CLEAR for 5), not VK_NUMPADn.
    let plain = InputModes::default();
    assert_eq!(
        decide_us(&press(vk::HOME, Mods::NONE), &plain),
        bytes(b"\x1b[H")
    );
    assert_eq!(
        decide_us(&press(vk::CLEAR, Mods::NONE), &plain),
        bytes(b"\x1b[E")
    );
    assert_eq!(
        decide_us(&press(vk::CLEAR, Mods::CTRL), &plain),
        bytes(b"\x1b[1;5E")
    );
}

// ------------------------------------------------------------------------ kitty ---

#[test]
fn kitty_disambiguate_reports_chords_and_escape() {
    let k = kitty(1);
    assert_eq!(
        decide_us(&press(vk::ESCAPE, Mods::NONE), &k),
        bytes(b"\x1b[27u")
    );
    assert_eq!(
        decide_us(&press(b'A' as u32, Mods::CTRL), &k),
        bytes(b"\x1b[97;5u")
    );
    assert_eq!(
        decide_us(&press(b'A' as u32, Mods::ALT), &k),
        bytes(b"\x1b[97;3u")
    );
    // The base key is reported, not the shifted character.
    assert_eq!(
        decide_us(&press(b'1' as u32, ctrl_shift()), &k),
        bytes(b"\x1b[49;6u")
    );
    // Plain text is still text.
    assert_eq!(
        decide_us(&press(b'A' as u32, Mods::NONE), &k),
        KeyResult::Text
    );
    assert_eq!(
        decide_us(&press(b'A' as u32, Mods::SHIFT), &k),
        KeyResult::Text
    );
}

#[test]
fn kitty_all_keys_reports_text_keys_with_their_base_key() {
    let k = kitty(1 | 8);
    let a = |m| press(b'A' as u32, m);
    assert_eq!(decide_us(&a(Mods::NONE), &k), bytes(b"\x1b[97u"));
    assert_eq!(decide_us(&a(Mods::SHIFT), &k), bytes(b"\x1b[97;2u"));
    // `/` with Shift is `?`: the key code stays 47.
    assert_eq!(
        decide_us(&press(0xBF, Mods::SHIFT), &k),
        bytes(b"\x1b[47;2u")
    );
    // Flag 16: the associated text is the shifted character.
    let kt = kitty(1 | 8 | 16);
    assert_eq!(decide_us(&a(Mods::NONE), &kt), bytes(b"\x1b[97;;97u"));
    assert_eq!(decide_us(&a(Mods::SHIFT), &kt), bytes(b"\x1b[97;2;65u"));
    assert_eq!(
        decide_us(&press(0xBF, Mods::SHIFT), &kt),
        bytes(b"\x1b[47;2;63u")
    );
}

#[test]
fn kitty_event_types() {
    let k = kitty(1 | 2);
    let esc = press(vk::ESCAPE, Mods::NONE);
    assert_eq!(decide_us(&release(esc), &k), bytes(b"\x1b[27;1:3u"));
    assert_eq!(decide_us(&repeat(esc), &k), bytes(b"\x1b[27;1:2u"));
    let up = press(vk::UP, Mods::NONE);
    assert_eq!(decide_us(&repeat(up), &k), bytes(b"\x1b[1;1:2A"));
    assert_eq!(decide_us(&release(up), &k), bytes(b"\x1b[1;1:3A"));
    // Without flag 2 releases vanish and repeats look like presses.
    assert_eq!(decide_us(&release(up), &kitty(1)), KeyResult::Ignore);
    assert_eq!(decide_us(&repeat(up), &kitty(1)), bytes(b"\x1b[A"));
    // Text keys do not report releases unless all keys are coded.
    let a = press(b'A' as u32, Mods::NONE);
    assert_eq!(decide_us(&release(a), &k), KeyResult::Ignore);
    assert_eq!(
        decide_us(&release(a), &kitty(1 | 2 | 8)),
        bytes(b"\x1b[97;1:3u")
    );
    // Ctrl+A release.
    let ca = press(b'A' as u32, Mods::CTRL);
    assert_eq!(decide_us(&release(ca), &k), bytes(b"\x1b[97;5:3u"));
}

// -------------------------------------------------------------------- UTF-16 text ---

fn feed(asm: &mut Utf16Assembler, units: &[u16]) -> String {
    let mut out = String::new();
    for &u in units {
        asm.push(u, &mut out);
    }
    out
}

#[test]
fn utf16_assembler_handles_plain_text_and_pairs() {
    let mut asm = Utf16Assembler::default();
    assert_eq!(
        feed(&mut asm, &[b'a' as u16, 0xE9, 0x20AC]),
        "a\u{e9}\u{20ac}"
    );
    // U+1F600 as a pair, in two messages.
    let mut out = String::new();
    asm.push(0xD83D, &mut out);
    assert!(asm.pending());
    assert_eq!(out, "");
    asm.push(0xDE00, &mut out);
    assert!(!asm.pending());
    assert_eq!(out, "\u{1F600}");
    // Control characters pass; NUL is dropped.
    assert_eq!(feed(&mut asm, &[0x0D, 0x00, 0x1B]), "\r\x1b");
}

#[test]
fn utf16_assembler_replaces_lone_surrogates() {
    let mut asm = Utf16Assembler::default();
    // Low surrogate alone.
    assert_eq!(feed(&mut asm, &[0xDE00]), "\u{FFFD}");
    // High followed by a normal character: the high one is replaced, the character kept.
    assert_eq!(feed(&mut asm, &[0xD83D, b'x' as u16]), "\u{FFFD}x");
    // High followed by another high: the first is replaced, the second waits.
    assert_eq!(feed(&mut asm, &[0xD83D, 0xD83D]), "\u{FFFD}");
    assert!(asm.pending());
    assert_eq!(feed(&mut asm, &[0xDE00]), "\u{1F600}");
    assert!(!asm.pending());
    // High at the end of input stays pending.
    assert_eq!(feed(&mut asm, &[0xD800]), "");
    assert!(asm.pending());
}

// ------------------------------------------------------------- key events (?9001) ---

fn route_win32(ev: &KeyEvent, cfg: &Config, layout: &Us) -> Win32Route {
    process_key_win32(ev, cfg, layout)
}

#[test]
fn win32_mode_reports_every_key_the_legacy_path_would_drop_or_merge() {
    let cfg = no_keys();
    let none = Us::new(Mods::NONE);
    let ctrl = Us::new(Mods::CTRL);
    let shift = Us::new(Mods::SHIFT);
    let alt = Us::new(Mods::ALT);
    let both = Us::new(ctrl_alt());
    for (what, ev, layout) in [
        ("plain text", press(b'A' as u32, Mods::NONE), &none),
        (
            "release of text",
            release(press(b'A' as u32, Mods::NONE)),
            &none,
        ),
        ("lone shift", press(vk::SHIFT, Mods::SHIFT), &shift),
        ("lone ctrl", press(vk::CONTROL, Mods::CTRL), &ctrl),
        ("caps lock", press(vk::CAPITAL, Mods::NONE), &none),
        ("ctrl+c", press(b'C' as u32, Mods::CTRL), &ctrl),
        ("ctrl+break", press(0x03, Mods::CTRL), &ctrl),
        ("pause", press(vk::PAUSE, Mods::NONE), &none),
        ("ctrl+space", press(vk::SPACE, Mods::CTRL), &ctrl),
        ("shift+enter", press(vk::RETURN, Mods::SHIFT), &shift),
        ("ctrl+backspace", press(vk::BACK, Mods::CTRL), &ctrl),
        ("alt+left", press(vk::LEFT, Mods::ALT), &alt),
        ("alt+letter", press(b'B' as u32, Mods::ALT), &alt),
        ("f10", press(vk::F1 + 9, Mods::NONE), &none),
        ("numpad digit", press(vk::NUMPAD0, Mods::NONE), &none),
        ("ctrl+alt+numpad", press(vk::NUMPAD0, ctrl_alt()), &both),
        ("text packet", press(vk::PACKET, Mods::NONE), &none),
    ] {
        assert_eq!(route_win32(&ev, &cfg, layout), Win32Route::Event, "{what}");
    }
}

#[test]
fn win32_mode_leaves_the_system_keys_to_the_system() {
    let cfg = no_keys();
    for (what, ev, mods) in [
        ("left win", press(vk::LWIN, Mods::META), Mods::META),
        ("apps key", press(vk::APPS, Mods::NONE), Mods::NONE),
        (
            "ime process key",
            press(vk::PROCESSKEY, Mods::NONE),
            Mods::NONE,
        ),
        ("alt+f4", press(vk::F1 + 3, Mods::ALT), Mods::ALT),
        ("alt+space", press(vk::SPACE, Mods::ALT), Mods::ALT),
        (
            "alt code digit",
            press(vk::NUMPAD0 + 5, Mods::ALT),
            Mods::ALT,
        ),
    ] {
        assert_eq!(
            route_win32(&ev, &cfg, &Us::new(mods)),
            Win32Route::Default,
            "{what}"
        );
    }
    // Ctrl+Alt+Space is not the window menu.
    assert_eq!(
        route_win32(&press(vk::SPACE, ctrl_alt()), &cfg, &Us::new(ctrl_alt())),
        Win32Route::Event
    );
}

#[test]
fn win32_mode_keeps_key_bindings_first() {
    let cfg = Config::default();
    let ev = press(b'C' as u32, ctrl_shift());
    let layout = Us::new(ctrl_shift());
    assert_eq!(
        route_win32(&ev, &cfg, &layout),
        Win32Route::Action(Action::Copy)
    );
    // The release of a bound key is swallowed, not reported.
    assert_eq!(route_win32(&release(ev), &cfg, &layout), Win32Route::Ignore);
    // Without the binding the same key is an event.
    assert_eq!(route_win32(&ev, &no_keys(), &layout), Win32Route::Event);
}

#[test]
fn win32_mode_altgr_text_is_not_a_ctrl_alt_binding() {
    let mut cfg = no_keys();
    cfg.keys.insert(
        KeyChord {
            ctrl: true,
            alt: true,
            shift: false,
            key: KeyName::Char('q'),
        },
        Action::NewTab,
    );
    let ev = press(b'Q' as u32, ctrl_alt());
    assert_eq!(
        route_win32(&ev, &cfg, &Us::new(ctrl_alt()).with_altgr()),
        Win32Route::Event
    );
    assert_eq!(
        route_win32(&ev, &cfg, &Us::new(ctrl_alt())),
        Win32Route::Action(Action::NewTab)
    );
}

/// `lParam` of a key message: repeat count, scan code, extended, previous state, transition.
fn lparam(repeat: u32, scan: u32, extended: bool, was_down: bool, released: bool) -> isize {
    (repeat
        | scan << 16
        | u32::from(extended) << 24
        | u32::from(was_down) << 30
        | u32::from(released) << 31) as i32 as isize
}

#[test]
fn win32_event_reads_the_fields_of_the_message() {
    let up_arrow = win32_event(
        0x26,
        lparam(1, 0x48, true, false, false),
        KeyState::default(),
        false,
    );
    assert_eq!(
        up_arrow,
        win32_input::KeyEvent {
            vk: 0x26,
            scan: 0x48,
            unit: 0,
            down: true,
            state: win32_input::ENHANCED_KEY,
            repeat: 1,
        }
    );
    // Auto-repeat: the count is the message's, and the previous-state bit changes nothing.
    let held = win32_event(
        b'A' as usize,
        lparam(3, 0x1E, false, true, false),
        KeyState {
            shift: true,
            ..KeyState::default()
        },
        false,
    );
    assert_eq!((held.repeat, held.state, held.down), (3, 0x10, true));
    // A release is a key-up; the extended bit of the message wins over the state's.
    let up = win32_event(
        0x0D,
        lparam(1, 0x1C, false, true, true),
        KeyState {
            enhanced: true,
            ..KeyState::default()
        },
        true,
    );
    assert_eq!((up.down, up.state, up.scan), (false, 0, 0x1C));
}

#[test]
fn win32_event_takes_the_character_of_a_text_packet_from_wparam() {
    // VK_PACKET: the low word is the pseudo key, the high word the UTF-16 unit.
    let wparam = (0x00E9usize << 16) | vk::PACKET as usize;
    // The scan code field of such a message holds the character's low byte; it is not a scan code.
    let ev = win32_event(
        wparam,
        lparam(1, 0xE9, false, false, false),
        KeyState::default(),
        false,
    );
    assert_eq!((ev.vk, ev.scan, ev.unit), (0xE7, 0, 0xE9));
    // Any other key leaves the unit for the window to fill from the character message.
    let other = win32_event(
        (0x1234usize << 16) | 0x41,
        lparam(1, 0x1E, false, false, false),
        KeyState::default(),
        false,
    );
    assert_eq!((other.vk, other.unit), (0x41, 0));
}

#[test]
fn pressed_units_give_a_release_the_character_of_its_press() {
    let mut units = PressedUnits::default();
    assert!(!units.is_down(0x41));
    assert_eq!(units.released(0x41), 0);
    units.pressed(0x41, 'A' as u16);
    units.pressed(0x26, 0);
    assert!(units.is_down(0x41) && units.is_down(0x26));
    assert_eq!(units.released(0x41), 'A' as u16);
    assert_eq!(units.released(0x26), 0);
    // A release ends the press: a second one finds nothing.
    assert!(!units.is_down(0x41));
    assert_eq!(units.released(0x41), 0);
    // The next press replaces it, also with "no character".
    units.pressed(0x41, 'A' as u16);
    units.pressed(0x41, 0);
    assert_eq!(units.released(0x41), 0);
}
