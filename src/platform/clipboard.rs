//! Clipboard text (M5): the plain user32 clipboard (not OLE), `CF_UNICODETEXT` only.
//!
//! The first half is pure (UTF-16 conversion, base64, and the decision about an OSC 52
//! request) and tested without a clipboard. The second half talks to Windows:
//! [`set_text`] and [`get_text`]. Another process may hold the clipboard open for a moment
//! (clipboard managers, remote desktop), so opening is retried a few times.

use crate::core::config::Clipboard as ClipboardConfig;
use crate::sys::kernel32::{self, Handle};
use crate::sys::last_error;
use crate::sys::user32::{self, Hwnd};
use std::io;
use std::time::Duration;

// ------------------------------------------------------------------------------ text ---

/// UTF-16 with the terminating NUL the clipboard format requires.
pub fn to_utf16z(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Text up to the first NUL (or all of `units`); unpaired surrogates become U+FFFD.
pub fn from_utf16z(units: &[u16]) -> String {
    let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

// ---------------------------------------------------------------------------- base64 ---

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 with padding (RFC 4648).
pub fn base64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |acc, (i, &b)| acc | u32::from(b) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(B64[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn b64_value(c: u8) -> Option<u32> {
    B64.iter().position(|&x| x == c).map(|v| v as u32)
}

/// Decodes standard base64; padding is optional. `None` for any other character or an
/// impossible length.
pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let body = text.trim_end_matches('=').as_bytes();
    if body.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(body.len() / 4 * 3 + 2);
    for chunk in body.chunks(4) {
        let mut n = 0u32;
        for (i, &c) in chunk.iter().enumerate() {
            n |= b64_value(c)? << (18 - 6 * i);
        }
        for i in 0..chunk.len() - 1 {
            out.push((n >> (16 - 8 * i)) as u8);
        }
    }
    Some(out)
}

// ----------------------------------------------------------------------------- OSC 52 ---

/// What to do with an OSC 52 request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Osc52 {
    /// Put this text on the clipboard.
    Write(String),
    /// Answer with the clipboard text, naming this selection.
    Read(String),
    /// Refused (policy, size, bad data or a selection that is not the clipboard).
    Ignore,
}

/// Decides an OSC 52 request (`selection` is the `Pc` parameter, `data` the base64 payload or
/// `?`). Reading is a separate switch from writing and off by default, and a payload larger
/// than `osc52_max_bytes` is refused before it is decoded.
pub fn plan_osc52(selection: &str, data: &str, policy: &ClipboardConfig) -> Osc52 {
    // Only the system clipboard exists here: `c`, `p` and `s` all mean it; the cut buffers
    // (`0` to `7`) are not supported.
    if !selection.is_empty() && !selection.contains(['c', 'p', 's']) {
        return Osc52::Ignore;
    }
    let max = policy.osc52_max_bytes as usize;
    if data == "?" {
        let name = if selection.is_empty() { "c" } else { selection };
        return if policy.osc52_read {
            Osc52::Read(name.to_string())
        } else {
            Osc52::Ignore
        };
    }
    if !policy.osc52_write || data.is_empty() || data.len() / 4 * 3 > max {
        return Osc52::Ignore;
    }
    match base64_decode(data) {
        Some(bytes) if !bytes.is_empty() && bytes.len() <= max => {
            Osc52::Write(String::from_utf8_lossy(&bytes).into_owned())
        }
        _ => Osc52::Ignore,
    }
}

/// The reply to an OSC 52 query: `OSC 52 ; selection ; base64 ST`. Text larger than
/// `max_bytes` is not sent (the payload is empty), so a huge clipboard cannot flood the program.
pub fn osc52_reply(selection: &str, text: &str, max_bytes: usize) -> Vec<u8> {
    let payload = if text.len() > max_bytes {
        String::new()
    } else {
        base64_encode(text.as_bytes())
    };
    format!("\x1b]52;{selection};{payload}\x1b\\").into_bytes()
}

// ------------------------------------------------------------------------------ Win32 ---

/// Attempts to open the clipboard before giving up, and the pause between them.
const OPEN_TRIES: u32 = 8;
const OPEN_RETRY: Duration = Duration::from_millis(10);

/// The clipboard, open; closed on drop.
struct Open;

impl Open {
    fn new(owner: Hwnd) -> io::Result<Open> {
        for attempt in 0..OPEN_TRIES {
            // SAFETY: plain call; `owner` is a window of ours or null (reading only).
            if unsafe { user32::OpenClipboard(owner) } != 0 {
                return Ok(Open);
            }
            if attempt + 1 < OPEN_TRIES {
                std::thread::sleep(OPEN_RETRY);
            }
        }
        Err(last_error())
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: the clipboard was opened by `Open::new` on this thread.
        unsafe { user32::CloseClipboard() };
    }
}

/// A `GlobalAlloc` block that is freed unless it was handed to the clipboard.
struct Global(Handle);

impl Global {
    /// A movable block holding `units`.
    fn with_utf16(units: &[u16]) -> io::Result<Global> {
        let bytes = std::mem::size_of_val(units);
        // SAFETY: plain call.
        let mem = unsafe { kernel32::GlobalAlloc(kernel32::GMEM_MOVEABLE, bytes) };
        if mem.is_null() {
            return Err(last_error());
        }
        let block = Global(mem);
        // SAFETY: `mem` is a fresh movable block of `bytes` bytes.
        let ptr = unsafe { kernel32::GlobalLock(mem) };
        if ptr.is_null() {
            return Err(last_error());
        }
        // SAFETY: `ptr` points to `bytes` writable bytes, `units` is that long and the blocks
        // cannot overlap; the block was locked above.
        unsafe {
            std::ptr::copy_nonoverlapping(units.as_ptr(), ptr.cast::<u16>(), units.len());
            kernel32::GlobalUnlock(mem);
        }
        Ok(block)
    }

    /// The system owns the block now: do not free it.
    fn release(self) -> Handle {
        let mem = self.0;
        std::mem::forget(self);
        mem
    }
}

impl Drop for Global {
    fn drop(&mut self) {
        // SAFETY: the block is ours (never given to the clipboard) and freed exactly once.
        unsafe { kernel32::GlobalFree(self.0) };
    }
}

/// Replaces the clipboard with `text`. `owner` must be a window of this process (the system
/// refuses to set data for a clipboard without an owner).
pub fn set_text(owner: Hwnd, text: &str) -> io::Result<()> {
    // Built before the clipboard opens, to keep it open as briefly as possible.
    let block = Global::with_utf16(&to_utf16z(text))?;
    let _open = Open::new(owner)?;
    // SAFETY: the clipboard is open.
    unsafe { user32::EmptyClipboard() };
    // SAFETY: the clipboard is open and `block` is a movable block holding NUL-terminated
    // UTF-16, the format `CF_UNICODETEXT` names.
    let set = unsafe { user32::SetClipboardData(user32::CF_UNICODETEXT, block.0) };
    if set.is_null() {
        return Err(last_error());
    }
    block.release();
    Ok(())
}

/// The clipboard text, or `None` when it holds none.
pub fn get_text(owner: Hwnd) -> io::Result<Option<String>> {
    // SAFETY: plain call; needs no open clipboard.
    if unsafe { user32::IsClipboardFormatAvailable(user32::CF_UNICODETEXT) } == 0 {
        return Ok(None);
    }
    let _open = Open::new(owner)?;
    // SAFETY: the clipboard is open; the block stays owned by the system.
    let mem = unsafe { user32::GetClipboardData(user32::CF_UNICODETEXT) };
    if mem.is_null() {
        return Ok(None);
    }
    // SAFETY: `mem` is the clipboard's block.
    let (ptr, bytes) = unsafe { (kernel32::GlobalLock(mem), kernel32::GlobalSize(mem)) };
    if ptr.is_null() {
        return Err(last_error());
    }
    // SAFETY: the block is locked and `bytes` long; the slice is copied before unlocking.
    let text = from_utf16z(unsafe { std::slice::from_raw_parts(ptr.cast::<u16>(), bytes / 2) });
    // SAFETY: matches the GlobalLock above.
    unsafe { kernel32::GlobalUnlock(mem) };
    Ok(Some(text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sys::to_wide;
    use std::ptr::null_mut;

    #[test]
    fn utf16_round_trips_with_the_terminator() {
        let z = to_utf16z("a\u{1F600}b");
        assert_eq!(z.last(), Some(&0));
        assert_eq!(z.len(), 1 + 2 + 1 + 1);
        assert_eq!(from_utf16z(&z), "a\u{1F600}b");
        assert_eq!(to_utf16z(""), [0]);
        // No terminator, an early one and a lone surrogate.
        assert_eq!(from_utf16z(&[0x61, 0x62]), "ab");
        assert_eq!(from_utf16z(&[0x61, 0, 0x62]), "a");
        assert_eq!(from_utf16z(&[0xD83D, 0x61]), "\u{FFFD}a");
    }

    #[test]
    fn base64_matches_the_rfc_vectors() {
        let cases = [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ];
        for (plain, coded) in cases {
            assert_eq!(base64_encode(plain.as_bytes()), coded);
            assert_eq!(base64_decode(coded).as_deref(), Some(plain.as_bytes()));
        }
        // Padding is optional and the whole byte range survives.
        assert_eq!(base64_decode("Zm9vYg").as_deref(), Some(&b"foob"[..]));
        let all: Vec<u8> = (0..=255).collect();
        assert_eq!(base64_decode(&base64_encode(&all)), Some(all));
    }

    #[test]
    fn base64_rejects_garbage() {
        assert_eq!(base64_decode("Zm9v!"), None);
        assert_eq!(base64_decode("Z"), None);
        assert_eq!(base64_decode("Zm 9v"), None);
        assert_eq!(base64_decode("Zm9\u{e9}"), None);
    }

    fn policy() -> ClipboardConfig {
        crate::core::config::Config::default().clipboard
    }

    #[test]
    fn osc52_write_is_allowed_by_default_and_read_is_denied() {
        let p = policy();
        assert_eq!(
            plan_osc52("c", "aGVsbG8=", &p),
            Osc52::Write("hello".to_string())
        );
        assert_eq!(plan_osc52("", "aGVsbG8=", &p), Osc52::Write("hello".into()));
        assert_eq!(plan_osc52("c", "?", &p), Osc52::Ignore);
        let open = ClipboardConfig {
            osc52_read: true,
            ..p.clone()
        };
        assert_eq!(plan_osc52("c", "?", &open), Osc52::Read("c".into()));
        assert_eq!(plan_osc52("", "?", &open), Osc52::Read("c".into()));
        assert_eq!(plan_osc52("p", "?", &open), Osc52::Read("p".into()));
        let closed = ClipboardConfig {
            osc52_write: false,
            ..p
        };
        assert_eq!(plan_osc52("c", "aGVsbG8=", &closed), Osc52::Ignore);
    }

    #[test]
    fn osc52_refuses_bad_selection_data_and_size() {
        let p = ClipboardConfig {
            osc52_max_bytes: 6,
            ..policy()
        };
        assert_eq!(
            plan_osc52("c", "Zm9vYmFy", &p),
            Osc52::Write("foobar".into())
        );
        // Seven bytes: over the cap, refused before decoding.
        assert_eq!(plan_osc52("c", "Zm9vYmFyZw==", &p), Osc52::Ignore);
        assert_eq!(plan_osc52("c", "", &p), Osc52::Ignore);
        assert_eq!(plan_osc52("c", "not base64!", &p), Osc52::Ignore);
        assert_eq!(plan_osc52("0", "aGVsbG8=", &p), Osc52::Ignore);
        assert_eq!(
            plan_osc52("cs", "aGVsbG8=", &p),
            Osc52::Write("hello".into())
        );
        // Text that is not UTF-8 is repaired instead of rejected.
        assert_eq!(plan_osc52("c", "/w==", &p), Osc52::Write("\u{FFFD}".into()));
    }

    #[test]
    fn osc52_reply_is_capped() {
        assert_eq!(osc52_reply("c", "hello", 100), b"\x1b]52;c;aGVsbG8=\x1b\\");
        assert_eq!(osc52_reply("c", "", 100), b"\x1b]52;c;\x1b\\");
        assert_eq!(osc52_reply("c", "toolong", 3), b"\x1b]52;c;\x1b\\");
    }

    /// A window of the predefined STATIC class, to own the clipboard. `None` when windows
    /// cannot be created (Wine without a display).
    fn owner() -> Option<Hwnd> {
        let class = to_wide("STATIC");
        let title = to_wide("clipboard owner");
        // SAFETY: both strings are NUL-terminated UTF-16; STATIC is a system class.
        let hwnd = unsafe {
            user32::CreateWindowExW(
                0,
                class.as_ptr(),
                title.as_ptr(),
                0,
                0,
                0,
                10,
                10,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
            )
        };
        (!hwnd.is_null()).then_some(hwnd)
    }

    #[test]
    fn text_survives_the_system_clipboard() {
        let Some(hwnd) = owner() else {
            eprintln!("NOTE: no window could be created (no display); clipboard test skipped.");
            return;
        };
        let text = "linha 1\r\nlinha 2 \u{4e2d}\u{6587} \u{1F600}";
        set_text(hwnd, text).expect("set the clipboard");
        assert_eq!(get_text(hwnd).expect("read"), Some(text.to_string()));
        // A new copy replaces the old one; reading without an owner window works too.
        set_text(hwnd, "second").expect("set again");
        assert_eq!(get_text(null_mut()).expect("read"), Some("second".into()));
        // SAFETY: the window was created above and is destroyed once.
        unsafe { user32::DestroyWindow(hwnd) };
    }
}
