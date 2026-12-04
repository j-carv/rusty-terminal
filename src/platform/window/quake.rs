//! The quake key (the chord bound to `toggle_quake` in `[keys]`): one key that works from any
//! program. Pressed while the
//! window is away (hidden, or behind another), it brings the window down from the top of the
//! screen (the part of the work area `[window] quake_*` asks for: all of the width and half
//! the height of the main screen unless changed), with the keyboard;
//! pressed while the window is in front, it hides the window. The shells keep running.
//!
//! The key is a hot key of the system (`RegisterHotKey`), so nothing polls and no timer runs:
//! the window hears `WM_HOTKEY`. With no chord bound (the default) no key is grabbed. Run from
//! the command palette, or when the key could not be grabbed, the action does the same.

use crate::core::config::{quake_rect, KeyChord, Quake, QuakeMonitor};
use crate::platform::keyboard::chord_key;
use crate::sys::user32::{self as u32api, Hwnd, Rect};
use std::ptr::null_mut;

/// The id of the hot key (any number: the window has only this one).
const HOTKEY_ID: i32 = 1;

/// Grabs `chord` for the window, in place of the key it had; `None` only lets that one go.
/// A key another program holds cannot be grabbed: that is logged and the window stays without.
pub(super) fn register(hwnd: Hwnd, chord: Option<KeyChord>) {
    // SAFETY: valid window handle; letting go of a key that was never grabbed just fails.
    unsafe { u32api::UnregisterHotKey(hwnd, HOTKEY_ID) };
    let Some(chord) = chord else {
        return;
    };
    let Some(vk) = (0..=0xFFu32).find(|&vk| chord_key(vk) == Some(chord.key)) else {
        return;
    };
    let held = |on: bool, bit: u32| if on { bit } else { 0 };
    let modifiers = held(chord.ctrl, u32api::MOD_CONTROL)
        | held(chord.alt, u32api::MOD_ALT)
        | held(chord.shift, u32api::MOD_SHIFT)
        | u32api::MOD_NOREPEAT;
    // SAFETY: valid window handle; plain values.
    let ok = unsafe { u32api::RegisterHotKey(hwnd, HOTKEY_ID, modifiers, vk) } != 0;
    if !ok {
        eprintln!("rterm: the quake key is taken by another program");
    } else if cfg!(debug_assertions) {
        eprintln!("rterm: quake key registered");
    }
}

/// `WM_HOTKEY`: hides the window when it is in front, else brings it down from the top. Call
/// it with the state borrow released (moving the window sends it messages).
pub(super) fn toggle(hwnd: Hwnd, place: Quake) {
    // SAFETY: valid window handle; plain queries.
    let (visible, front) = unsafe {
        (
            u32api::IsWindowVisible(hwnd) != 0,
            u32api::GetForegroundWindow() == hwnd,
        )
    };
    if cfg!(debug_assertions) {
        eprintln!("rterm: quake toggle visible={visible} front={front}");
    }
    // SAFETY: valid window handle; a plain query.
    let minimized = unsafe { u32api::IsIconic(hwnd) } != 0;
    if visible && front && !minimized {
        // SAFETY: valid window handle.
        unsafe { u32api::ShowWindow(hwnd, u32api::SW_HIDE) };
        return;
    }
    if !visible {
        dock(hwnd, place);
    }
    // SAFETY: valid window handle; the hot key gives this process the right to take the front.
    unsafe {
        let show = if minimized {
            u32api::SW_RESTORE
        } else {
            u32api::SW_SHOW
        };
        u32api::ShowWindow(hwnd, show);
        u32api::SetForegroundWindow(hwnd);
    }
}

/// The work area of the screen the mouse pointer is on.
fn pointer_area() -> Option<Rect> {
    let mut at = u32api::Point::default();
    let mut info = u32api::MonitorInfo {
        size: std::mem::size_of::<u32api::MonitorInfo>() as u32,
        ..Default::default()
    };
    // SAFETY: `at` and `info` are live and of the types the calls fill in; `info.size` is set.
    // `MonitorFromPoint` with this flag always answers a monitor.
    let ok = unsafe {
        u32api::GetCursorPos(&mut at) != 0
            && u32api::GetMonitorInfoW(
                u32api::MonitorFromPoint(at, u32api::MONITOR_DEFAULTTONEAREST),
                &mut info,
            ) != 0
    };
    ok.then_some(info.work)
}

/// The work area of the main screen.
fn primary_area() -> Option<Rect> {
    let mut area = Rect::default();
    // SAFETY: for this action the pointer is a RECT the call fills in; `area` is live.
    let ok = unsafe {
        u32api::SystemParametersInfoW(
            u32api::SPI_GETWORKAREA,
            0,
            (&mut area as *mut Rect).cast(),
            0,
        )
    } != 0;
    ok.then_some(area)
}

/// Puts the hidden window at the top of the work area `place` names.
fn dock(hwnd: Hwnd, place: Quake) {
    let area = match place.monitor {
        QuakeMonitor::Pointer => pointer_area().or_else(primary_area),
        QuakeMonitor::Primary => primary_area(),
    };
    let Some(area) = area.filter(|a| a.width() > 0 && a.height() > 0) else {
        return;
    };
    let (x, y, w, h) = quake_rect((area.left, area.top, area.width(), area.height()), place);
    // SAFETY: valid window handle; the window gets WM_SIZE synchronously (no state borrow is
    // held by the caller).
    unsafe {
        u32api::SetWindowPos(
            hwnd,
            null_mut(),
            x,
            y,
            w,
            h,
            u32api::SWP_NOZORDER | u32api::SWP_NOACTIVATE,
        )
    };
}
