use super::*;

fn encoded(ev: KeyEvent) -> String {
    let mut out = Vec::new();
    ev.encode(&mut out);
    String::from_utf8(out).unwrap()
}

fn key(vk: u16, scan: u16, unit: u16, down: bool, state: u16) -> KeyEvent {
    KeyEvent {
        vk,
        scan,
        unit,
        down,
        state,
        repeat: 1,
    }
}

#[test]
fn the_full_form_is_always_written() {
    // PSReadLine-relevant keys, as `(name, event, bytes)`. Scan codes are the set-1 ones the
    // keyboard driver reports; the control-key state is what GetKeyState gives.
    let table: &[(&str, KeyEvent, &str)] = &[
        (
            "a down",
            key(0x41, 0x1E, 'a' as u16, true, 0),
            "\x1b[65;30;97;1;0;1_",
        ),
        (
            "a up",
            key(0x41, 0x1E, 'a' as u16, false, 0),
            "\x1b[65;30;97;0;0;1_",
        ),
        (
            "A (shift)",
            key(0x41, 0x1E, 'A' as u16, true, SHIFT_PRESSED),
            "\x1b[65;30;65;1;16;1_",
        ),
        (
            "enter",
            key(0x0D, 0x1C, 13, true, 0),
            "\x1b[13;28;13;1;0;1_",
        ),
        (
            "shift+enter",
            key(0x0D, 0x1C, 13, true, SHIFT_PRESSED),
            "\x1b[13;28;13;1;16;1_",
        ),
        (
            "numpad enter",
            key(0x0D, 0x1C, 13, true, ENHANCED_KEY),
            "\x1b[13;28;13;1;256;1_",
        ),
        (
            "backspace",
            key(0x08, 0x0E, 8, true, 0),
            "\x1b[8;14;8;1;0;1_",
        ),
        (
            "ctrl+backspace",
            key(0x08, 0x0E, 127, true, LEFT_CTRL_PRESSED),
            "\x1b[8;14;127;1;8;1_",
        ),
        (
            "ctrl+c",
            key(0x43, 0x2E, 3, true, LEFT_CTRL_PRESSED),
            "\x1b[67;46;3;1;8;1_",
        ),
        (
            "ctrl+break",
            key(0x03, 0x46, 0, true, LEFT_CTRL_PRESSED | ENHANCED_KEY),
            "\x1b[3;70;0;1;264;1_",
        ),
        (
            "ctrl+space",
            key(0x20, 0x39, 32, true, LEFT_CTRL_PRESSED),
            "\x1b[32;57;32;1;8;1_",
        ),
        ("tab", key(0x09, 0x0F, 9, true, 0), "\x1b[9;15;9;1;0;1_"),
        (
            "shift+tab",
            key(0x09, 0x0F, 9, true, SHIFT_PRESSED),
            "\x1b[9;15;9;1;16;1_",
        ),
        (
            "escape",
            key(0x1B, 0x01, 27, true, 0),
            "\x1b[27;1;27;1;0;1_",
        ),
        (
            "up",
            key(0x26, 0x48, 0, true, ENHANCED_KEY),
            "\x1b[38;72;0;1;256;1_",
        ),
        (
            "alt+left",
            key(0x25, 0x4B, 0, true, LEFT_ALT_PRESSED | ENHANCED_KEY),
            "\x1b[37;75;0;1;258;1_",
        ),
        (
            "ctrl+right",
            key(0x27, 0x4D, 0, true, LEFT_CTRL_PRESSED | ENHANCED_KEY),
            "\x1b[39;77;0;1;264;1_",
        ),
        ("f1", key(0x70, 0x3B, 0, true, 0), "\x1b[112;59;0;1;0;1_"),
        ("f12", key(0x7B, 0x58, 0, true, 0), "\x1b[123;88;0;1;0;1_"),
        (
            "shift+f5",
            key(0x74, 0x3F, 0, true, SHIFT_PRESSED),
            "\x1b[116;63;0;1;16;1_",
        ),
        // The left shift key itself: Shift is already down when its own message arrives.
        (
            "shift down",
            key(0x10, 0x2A, 0, true, SHIFT_PRESSED),
            "\x1b[16;42;0;1;16;1_",
        ),
        (
            "shift up",
            key(0x10, 0x2A, 0, false, 0),
            "\x1b[16;42;0;0;0;1_",
        ),
        // AltGr is Left Ctrl + Right Alt; '@' on a Portuguese layout is Alt-Gr+2.
        (
            "altgr+2 = @",
            key(
                0x32,
                0x03,
                '@' as u16,
                true,
                LEFT_CTRL_PRESSED | RIGHT_ALT_PRESSED,
            ),
            "\x1b[50;3;64;1;9;1_",
        ),
        (
            "caps lock on",
            key(0x41, 0x1E, 'A' as u16, true, CAPSLOCK_ON | NUMLOCK_ON),
            "\x1b[65;30;65;1;160;1_",
        ),
    ];
    for (name, ev, want) in table {
        assert_eq!(&encoded(*ev), want, "{name}");
    }
}

#[test]
fn the_repeat_count_is_at_least_one() {
    let mut ev = key(0x41, 0x1E, 'a' as u16, true, 0);
    ev.repeat = 0;
    assert_eq!(encoded(ev), "\x1b[65;30;97;1;0;1_");
    ev.repeat = 7;
    assert_eq!(encoded(ev), "\x1b[65;30;97;1;0;7_");
}

#[test]
fn control_key_state_bits() {
    assert_eq!(KeyState::default().bits(), 0);
    let all = KeyState {
        left_alt: true,
        right_alt: true,
        left_ctrl: true,
        right_ctrl: true,
        shift: true,
        num_lock: true,
        scroll_lock: true,
        caps_lock: true,
        enhanced: true,
    };
    assert_eq!(all.bits(), 0x1FF);
    for (state, want) in [
        (
            KeyState {
                right_alt: true,
                ..KeyState::default()
            },
            0x1,
        ),
        (
            KeyState {
                left_alt: true,
                ..KeyState::default()
            },
            0x2,
        ),
        (
            KeyState {
                right_ctrl: true,
                ..KeyState::default()
            },
            0x4,
        ),
        (
            KeyState {
                left_ctrl: true,
                ..KeyState::default()
            },
            0x8,
        ),
        (
            KeyState {
                shift: true,
                ..KeyState::default()
            },
            0x10,
        ),
        (
            KeyState {
                num_lock: true,
                ..KeyState::default()
            },
            0x20,
        ),
        (
            KeyState {
                scroll_lock: true,
                ..KeyState::default()
            },
            0x40,
        ),
        (
            KeyState {
                caps_lock: true,
                ..KeyState::default()
            },
            0x80,
        ),
        (
            KeyState {
                enhanced: true,
                ..KeyState::default()
            },
            0x100,
        ),
    ] {
        assert_eq!(state.bits(), want, "{state:?}");
    }
}

#[test]
fn text_without_a_key_is_a_down_up_pair_per_utf16_unit() {
    let mut out = Vec::new();
    encode_text(&[0x00E9], &mut out);
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "\x1b[0;0;233;1;0;1_\x1b[0;0;233;0;0;1_"
    );
    // U+1F600 is a surrogate pair: two units, two pairs, in order.
    let units: Vec<u16> = "\u{1F600}".encode_utf16().collect();
    let mut out = Vec::new();
    encode_text(&units, &mut out);
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "\x1b[0;0;55357;1;0;1_\x1b[0;0;55357;0;0;1_\x1b[0;0;56832;1;0;1_\x1b[0;0;56832;0;0;1_"
    );
    let mut out = Vec::new();
    encode_text(&[], &mut out);
    assert!(out.is_empty());
}

#[test]
fn every_sequence_is_a_well_formed_csi() {
    // Six numeric fields, `;`-separated, ended by `_`, for any field value.
    for ev in [
        KeyEvent::default(),
        key(u16::MAX, u16::MAX, u16::MAX, true, u16::MAX),
        KeyEvent {
            repeat: u16::MAX,
            ..key(1, 2, 3, false, 4)
        },
    ] {
        let s = encoded(ev);
        let body = s
            .strip_prefix("\x1b[")
            .and_then(|b| b.strip_suffix('_'))
            .unwrap();
        let fields: Vec<&str> = body.split(';').collect();
        assert_eq!(fields.len(), 6, "{s:?}");
        assert!(fields.iter().all(|f| f.parse::<u32>().is_ok()), "{s:?}");
    }
}
