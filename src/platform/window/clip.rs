//! Copy, paste and OSC 52 for the terminal window (a child module of `window`).
//!
//! * Copy puts the selection on the clipboard with CRLF line ends (`Selection::text`).
//! * Paste goes through `core::input::encode_paste` (bracketed when the program asked for it,
//!   line ends turned into CR), clears the selection and returns the view to the live screen.
//! * Safe paste (`[clipboard] safe_paste`, rules in `core::paste`): the line end after the
//!   last line is not sent, and text with several lines is shown first (`suggest.rs`).
//! * Smart `Ctrl+C`: with a selection it copies and clears it, otherwise the key reaches the
//!   program (an interrupt). `Ctrl+V` pastes. Both can be turned off (`[clipboard]`), and a
//!   binding of the same chord in `[keys]` wins over them.
//! * Right click: copy-and-clear when something is selected, otherwise paste (`[mouse]`).
//! * OSC 52: the grid queues the requests; `plan_osc52` applies the policy (writing allowed,
//!   reading denied unless configured, size capped).

use super::{Outcome, State};
use crate::core::chan;
use crate::core::config::{Config, RightClick};
use crate::core::input::{self, Mods};
use crate::core::paste;
use crate::core::selection::LineEnding;
use crate::platform::clipboard::{self, Osc52};
use crate::platform::keyboard::{self, KeyEvent};
use crate::sys::user32::{self as u32api, Hwnd};
use std::sync::Mutex;

const VK_C: u32 = 0x43;
const VK_V: u32 = 0x56;
/// OSC 52 requests handled per batch of output: a program that floods them must not freeze
/// the window in clipboard retries.
const MAX_OSC52_PER_BATCH: usize = 8;

/// Held by the thread that reads the clipboard for a paste.
static READING: Mutex<()> = Mutex::new(());
/// Text of a paste that asks first, on its way from the reading thread to the window.
static ASKED: Mutex<Option<String>> = Mutex::new(None);

/// What the smart `Ctrl+C` / `Ctrl+V` keys remember between messages.
#[derive(Default)]
pub(super) struct ClipState {
    /// Virtual key of a press that was consumed here; its repeats and its release are too.
    swallowed: Option<u32>,
}

/// What a key message means for the smart clipboard keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SmartKey {
    /// Not ours: the normal key handling goes on.
    Pass,
    /// A repeat or the release of a press that was consumed: drop it.
    Swallow,
    /// `Ctrl+C` with a selection: copy it and clear it.
    Copy,
    /// `Ctrl+V`: paste.
    Paste,
}

/// Pure decision for the smart keys. `swallowed` is the virtual key of the last consumed press.
fn smart_key(
    ev: &KeyEvent,
    config: &Config,
    has_selection: bool,
    swallowed: Option<u32>,
) -> SmartKey {
    // A consumed press owns its repeats and its release, even if Ctrl is up by then.
    if swallowed == Some(ev.vk) && (ev.flags.released || ev.flags.was_down) {
        return SmartKey::Swallow;
    }
    if ev.sys || ev.flags.released || ev.mods != Mods::CTRL {
        return SmartKey::Pass;
    }
    // An explicit binding of the chord is the user's choice.
    if keyboard::binding_for(config, ev.vk, ev.mods).is_some() {
        return SmartKey::Pass;
    }
    match ev.vk {
        VK_C if config.clipboard.smart_ctrl_c && has_selection => SmartKey::Copy,
        VK_V if config.clipboard.ctrl_v_paste => SmartKey::Paste,
        _ => SmartKey::Pass,
    }
}

impl State {
    /// The selected text, `None` when nothing is selected.
    pub(super) fn selection_text(&self) -> Option<String> {
        if self.selection.is_empty() {
            return None;
        }
        let text = self
            .selection
            .text(&self.session.term.grid, LineEnding::CrLf);
        (!text.is_empty()).then_some(text)
    }

    /// Copies the selection to the clipboard, and drops the selection when `clear` is set.
    /// False when there is nothing to copy or the clipboard could not be set.
    pub(super) fn copy_selection(&mut self, clear: bool) -> bool {
        let Some(text) = self.selection_text() else {
            return false;
        };
        if let Err(e) = clipboard::set_text(self.hwnd, &text) {
            if cfg!(debug_assertions) {
                eprintln!("rterm: copy failed: {e}");
            }
            return false;
        }
        if clear {
            self.selection.clear();
        }
        true
    }

    /// Pastes the clipboard text into the program.
    pub(super) fn paste(&mut self) {
        self.selection.clear();
        self.session.term.grid.scroll_to_bottom();
        // The clipboard is read, and the text encoded, on a thread of its own: its owner may take
        // seconds to hand the data over, and the window must stay alive meanwhile. The writer of
        // the session holds what is typed after the paste back until the paste is sent.
        let (tx, rx) = chan::channel();
        let (hwnd, modes) = (self.hwnd as usize, self.input_modes());
        let (safe, pane) = (self.config.clipboard.safe_paste, self.cur);
        let reader = std::thread::Builder::new()
            .name("paste".into())
            .spawn(move || {
                let mut bytes = Vec::new();
                // Even asking what the clipboard holds can wait for its owner. One reader at a
                // time: the system hands out the clipboard's memory to one of them.
                let _one = READING.lock().unwrap_or_else(|e| e.into_inner());
                match clipboard::get_text(hwnd as Hwnd) {
                    Ok(Some(text)) if safe && paste::asks(&text, modes.bracketed_paste) => {
                        *ASKED.lock().unwrap_or_else(|e| e.into_inner()) = Some(text);
                        // SAFETY: PostMessageW is thread-safe; a destroyed window just fails.
                        unsafe {
                            u32api::PostMessageW(
                                hwnd as Hwnd,
                                super::WM_PASTE_ASK,
                                pane as usize,
                                0,
                            )
                        };
                    }
                    Ok(Some(text)) => {
                        let text = match safe {
                            true => super::suggest::paste_text(&text, &modes),
                            false => &text,
                        };
                        bytes.reserve(text.len());
                        input::encode_paste(text, &modes, &mut bytes);
                    }
                    _ => {}
                }
                let _ = tx.send(bytes);
            });
        if reader.is_ok() {
            // A write error means the child is gone; the exit notification closes the window.
            let _ = self.session.pty.write_input_later(rx);
        }
    }

    /// The reading thread found a paste that asks first: pane `id` shows the question.
    pub(super) fn on_paste_ask(&mut self, id: u32) -> Outcome {
        let text = ASKED.lock().unwrap_or_else(|e| e.into_inner()).take();
        match text {
            Some(text) => self.paste_ask(id, text),
            None => Outcome::handled(),
        }
    }

    /// A repaint after a clipboard action (the selection may have been cleared).
    pub(super) fn refreshed(&mut self) -> Outcome {
        Outcome {
            update: self.invalidate_dirty(),
            ..Outcome::handled()
        }
    }

    /// Right click, as `[mouse] right_click` says (the menu is `popup.rs`).
    pub(super) fn right_click(&mut self) {
        match self.config.mouse.right_click {
            RightClick::Menu => {}
            RightClick::CopyOrPaste if self.selection_text().is_some() => {
                self.copy_selection(true);
            }
            RightClick::CopyOrPaste | RightClick::Paste => self.paste(),
            RightClick::Nothing => {}
        }
    }

    /// The smart `Ctrl+C` and `Ctrl+V`. `Some` when the key was consumed here.
    pub(super) fn smart_clipboard_key(&mut self, ev: &KeyEvent) -> Option<Outcome> {
        let has_selection = ev.vk == VK_C && self.selection_text().is_some();
        match smart_key(ev, &self.config, has_selection, self.clip.swallowed) {
            SmartKey::Pass => return None,
            SmartKey::Swallow => {
                if ev.flags.released {
                    self.clip.swallowed = None;
                }
                return Some(Outcome::handled());
            }
            // With a selection the key is never an interrupt, even when the clipboard is busy.
            SmartKey::Copy => {
                self.copy_selection(true);
            }
            SmartKey::Paste => self.paste(),
        }
        self.clip.swallowed = Some(ev.vk);
        Some(self.refreshed())
    }

    /// Applies the OSC 52 requests the grid queued (see the module docs).
    pub(super) fn handle_clipboard_requests(&mut self) {
        if self.session.term.grid.clipboard_requests.is_empty() {
            return;
        }
        let requests = std::mem::take(&mut self.session.term.grid.clipboard_requests);
        for request in requests.iter().take(MAX_OSC52_PER_BATCH) {
            let policy = &self.config.clipboard;
            match clipboard::plan_osc52(&request.selection, &request.data, policy) {
                Osc52::Write(text) => {
                    // A busy clipboard just drops the request.
                    let _ = clipboard::set_text(self.hwnd, &text);
                }
                Osc52::Read(selection) => {
                    let max = policy.osc52_max_bytes as usize;
                    let text = clipboard::get_text(self.hwnd).ok().flatten();
                    let reply = clipboard::osc52_reply(&selection, &text.unwrap_or_default(), max);
                    self.send(&reply);
                }
                Osc52::Ignore => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::keyboard::KeyFlags;

    fn press(vk: u32, mods: Mods) -> KeyEvent {
        KeyEvent {
            vk,
            flags: KeyFlags {
                scancode: 0,
                extended: false,
                was_down: false,
                released: false,
            },
            sys: false,
            mods,
        }
    }

    fn decide(ev: &KeyEvent, config: &Config, selected: bool) -> SmartKey {
        smart_key(ev, config, selected, None)
    }

    #[test]
    fn ctrl_c_copies_only_with_a_selection() {
        let cfg = Config::default();
        let ctrl_c = press(VK_C, Mods::CTRL);
        assert_eq!(decide(&ctrl_c, &cfg, true), SmartKey::Copy);
        // Without one it is the interrupt the program expects.
        assert_eq!(decide(&ctrl_c, &cfg, false), SmartKey::Pass);
    }

    #[test]
    fn ctrl_v_always_pastes() {
        let cfg = Config::default();
        assert_eq!(
            decide(&press(VK_V, Mods::CTRL), &cfg, false),
            SmartKey::Paste
        );
        assert_eq!(
            decide(&press(VK_V, Mods::CTRL), &cfg, true),
            SmartKey::Paste
        );
    }

    #[test]
    fn only_the_plain_ctrl_chord_is_taken() {
        let cfg = Config::default();
        let ctrl_shift = Mods {
            shift: true,
            ctrl: true,
            ..Mods::NONE
        };
        let ctrl_alt = Mods {
            alt: true,
            ctrl: true,
            ..Mods::NONE
        };
        for mods in [Mods::NONE, Mods::SHIFT, Mods::ALT, ctrl_shift, ctrl_alt] {
            assert_eq!(
                decide(&press(VK_C, mods), &cfg, true),
                SmartKey::Pass,
                "{mods:?}"
            );
            assert_eq!(
                decide(&press(VK_V, mods), &cfg, true),
                SmartKey::Pass,
                "{mods:?}"
            );
        }
        // Other Ctrl keys are not ours, and neither are system (Alt) key messages.
        assert_eq!(decide(&press(0x58, Mods::CTRL), &cfg, true), SmartKey::Pass);
        let sys = KeyEvent {
            sys: true,
            ..press(VK_V, Mods::CTRL)
        };
        assert_eq!(decide(&sys, &cfg, true), SmartKey::Pass);
    }

    #[test]
    fn the_options_turn_the_keys_off() {
        let mut cfg = Config::default();
        cfg.clipboard.smart_ctrl_c = false;
        cfg.clipboard.ctrl_v_paste = false;
        assert_eq!(decide(&press(VK_C, Mods::CTRL), &cfg, true), SmartKey::Pass);
        assert_eq!(decide(&press(VK_V, Mods::CTRL), &cfg, true), SmartKey::Pass);
    }

    #[test]
    fn an_explicit_binding_wins() {
        use crate::core::config::{Action, KeyChord, KeyName};
        let mut cfg = Config::default();
        let chord = |c| KeyChord {
            ctrl: true,
            alt: false,
            shift: false,
            key: KeyName::Char(c),
        };
        cfg.keys.insert(chord('c'), Action::Search);
        cfg.keys.insert(chord('v'), Action::Search);
        assert_eq!(decide(&press(VK_C, Mods::CTRL), &cfg, true), SmartKey::Pass);
        assert_eq!(decide(&press(VK_V, Mods::CTRL), &cfg, true), SmartKey::Pass);
    }

    #[test]
    fn repeats_and_the_release_of_a_consumed_press_are_swallowed() {
        let cfg = Config::default();
        let mut repeat = press(VK_V, Mods::CTRL);
        repeat.flags.was_down = true;
        assert_eq!(
            smart_key(&repeat, &cfg, false, Some(VK_V)),
            SmartKey::Swallow
        );
        // The release comes even after Ctrl was let go first.
        let mut release = press(VK_V, Mods::NONE);
        release.flags.released = true;
        assert_eq!(
            smart_key(&release, &cfg, false, Some(VK_V)),
            SmartKey::Swallow
        );
        // Another key's release, or the same one with nothing consumed, is not.
        assert_eq!(smart_key(&release, &cfg, false, Some(VK_C)), SmartKey::Pass);
        assert_eq!(smart_key(&release, &cfg, false, None), SmartKey::Pass);
        // A fresh press while one is remembered is handled normally.
        let fresh = press(VK_V, Mods::CTRL);
        assert_eq!(smart_key(&fresh, &cfg, false, Some(VK_V)), SmartKey::Paste);
    }
}
