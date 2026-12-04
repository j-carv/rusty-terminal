//! Command suggestions under the command line (a child module of `window`, so it shares the
//! state). `core::suggest` has the rules; this is what the window does with them.
//!
//! While a command is being typed at a prompt of a shell that sends OSC 133 (the Rusty
//! prompt), the focused pane shows the rest of the most likely command dimmed after the
//! cursor, and under the line the commands already used that look like the text (over it
//! when there is no room below). The commands come from the history file of PSReadLine, read
//! once when the first command is typed, and from what runs in the panes of this window.
//!
//! Keys, only while something is shown: `Down`/`Up` choose from the list (`Up` with nothing
//! chosen stays the shell's), `Tab` takes the chosen one, `Right`/`End` take the dimmed text,
//! `Enter` runs the chosen one and `Esc` closes the list until the text changes. Everything
//! else goes to the shell, which never hears of the list: taking a suggestion types its text.
//!
//! Every pane has its own [`Suggest`] (it travels with the pane's other fields). It is
//! brought up to date before the dirty rows are collected ([`State::suggest_refresh`]), so
//! the rows the list covered or covers are redrawn with it, and it is painted over the rows
//! like the search box. No timer.
//!
//! The same list asks before a paste of several lines (`core::paste`, `clip.rs`): while it
//! asks, `Enter` pastes, `Esc` gives up and every other key is dropped.
//!
//! Debug builds log what is shown (`rterm: suggest: ...`) and
//! what is taken (`rterm: suggest take: ...`); the tests read it.

use super::{KeyRoute, Outcome, State};
use crate::core::input::{encode_paste, win32_input, InputModes};
use crate::core::paste::{question, trimmed};
use crate::core::suggest::{place, rest, History, Place};
use crate::platform::keyboard::{vk, KeyEvent};
use std::io::{Read, Seek, SeekFrom};

/// Most bytes read from the end of the history file.
const HISTORY_TAIL: u64 = 512 * 1024;

/// The commands known to the window; the history file is read at the first use.
#[derive(Default)]
pub(super) struct Known {
    history: History,
    loaded: bool,
}

impl Known {
    fn history(&mut self) -> &mut History {
        if !self.loaded {
            self.loaded = true;
            if let Some(text) = history_file() {
                self.history.load(&text);
            }
        }
        &mut self.history
    }
}

/// The end of PSReadLine's history file, from its first whole line.
fn history_file() -> Option<String> {
    let mut path = std::path::PathBuf::from(std::env::var_os("APPDATA")?);
    path.push(r"Microsoft\Windows\PowerShell\PSReadLine\ConsoleHost_history.txt");
    let mut file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let skip = len.saturating_sub(HISTORY_TAIL);
    file.seek(SeekFrom::Start(skip)).ok()?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let whole = match skip {
        0 => &text[..],
        _ => text.split_once('\n').map_or("", |(_, rest)| rest),
    };
    Some(whole.to_string())
}

/// What a pane suggests for the command being typed.
#[derive(Default)]
pub(super) struct Suggest {
    typed: String,
    items: Vec<String>,
    selected: Option<usize>,
    /// `Esc` closed the list for this text.
    closed: bool,
    /// Changes with what is shown.
    version: u32,
    /// What is on the screen.
    drawn: Option<Drawn>,
    /// Text waiting for the answer to "paste this?"; `items` is the question meanwhile.
    paste: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
struct Drawn {
    version: u32,
    cursor: (usize, usize),
    place: Option<Place>,
}

impl Drawn {
    /// The screen rows it covers: the cursor's and the list's.
    fn rows(&self) -> impl Iterator<Item = usize> {
        let list = self.place.map_or(0..0, |p| p.top..p.top + p.height);
        std::iter::once(self.cursor.0).chain(list)
    }
}

impl Suggest {
    /// The dimmed text after the cursor: what is left of the chosen (or first) suggestion.
    fn ghost(&self) -> &str {
        let item = self.items.get(self.selected.unwrap_or(0));
        item.filter(|_| !self.closed && self.paste.is_none())
            .and_then(|item| rest(&self.typed, item))
            .unwrap_or("")
    }

    fn set(&mut self, typed: Option<String>, known: &mut Known) {
        let typed = typed.filter(|t| !t.trim().is_empty()).unwrap_or_default();
        if typed == self.typed || self.paste.is_some() {
            return;
        }
        self.items.clear();
        if !typed.is_empty() {
            let found = known.history().matches(&typed);
            self.items.extend(found.into_iter().map(str::to_string));
        }
        self.typed = typed;
        self.selected = None;
        self.closed = false;
        self.version = self.version.wrapping_add(1);
    }
}

impl Suggest {
    /// Shows the question for `text`, or goes back to the suggestions (`None`).
    fn ask(&mut self, text: Option<String>) {
        self.items = text.as_deref().map(question).unwrap_or_default();
        self.selected = text.is_some().then_some(0);
        self.paste = text;
        self.typed.clear();
        self.closed = false;
        self.version = self.version.wrapping_add(1);
    }
}

/// What of `text` a safe paste sends: a program that did not ask for bracketed paste does not
/// get the line ends after the last line.
pub(super) fn paste_text<'a>(text: &'a str, modes: &InputModes) -> &'a str {
    match modes.bracketed_paste {
        true => text,
        false => trimmed(text),
    }
}

/// What a key means to the list.
enum Key {
    Move(bool),
    Take { run: bool },
    Close,
}

impl State {
    /// Brings the suggestions of the pane in the fields up to date with its command line and
    /// marks the rows where what is shown changed.
    pub(super) fn suggest_refresh(&mut self) {
        let on = self.config.shell.suggestions;
        let focused = self.focused && self.cur == self.active_id();
        let grid = &mut self.session.term.grid;
        if let Some(command) = grid.take_command().filter(|_| on) {
            self.known.history().push(&command);
        }
        let here =
            on && focused && grid.display_offset() == 0 && !(self.search.open && self.search.focus);
        let typed = if here { grid.input_line() } else { None };
        self.suggest.set(typed, &mut self.known);
        self.suggest_mark_rows();
    }

    /// Where the list goes, when there is one to show.
    fn suggest_place(&self) -> Option<Place> {
        let s = &self.suggest;
        let grid = &self.session.term.grid;
        let cursor = grid.cursor();
        let start = cursor.col.saturating_sub(s.typed.chars().count());
        let shown = !s.closed && !s.items.is_empty();
        shown
            .then(|| place(&s.items, start, cursor.row, (grid.cols(), grid.rows())))
            .flatten()
    }

    /// Marks dirty the rows of what was drawn and of what is to be drawn, when they differ.
    fn suggest_mark_rows(&mut self) {
        let place = self.suggest_place();
        let cursor = self.session.term.grid.cursor();
        let visible = place.is_some() || !self.suggest.ghost().is_empty();
        let now = visible.then_some(Drawn {
            version: self.suggest.version,
            cursor: (cursor.row, cursor.col),
            place,
        });
        let before = std::mem::replace(&mut self.suggest.drawn, now);
        if before == now {
            return;
        }
        if cfg!(debug_assertions) {
            let s = &self.suggest;
            let chosen = s.selected.map_or("-".to_string(), |i| i.to_string());
            let items = place.map_or(0, |p| p.height);
            eprintln!(
                "rterm: suggest: items={items} chosen={chosen} ghost={}",
                s.ghost()
            );
        }
        let grid = &mut self.session.term.grid;
        for row in before.iter().chain(now.iter()).flat_map(Drawn::rows) {
            grid.mark_dirty(row);
        }
    }

    /// Paints the dimmed text and the list over the pane (after its rows).
    pub(super) fn suggest_paint(&mut self) {
        let Some(drawn) = self.suggest.drawn else {
            return;
        };
        let s = &self.suggest;
        self.renderer
            .paint_suggest(drawn.cursor, s.ghost(), drawn.place, &s.items, s.selected);
    }

    fn suggest_key(&self, ev: &KeyEvent) -> Option<Key> {
        let s = &self.suggest;
        let drawn = s.drawn?;
        if ev.mods.ctrl || ev.mods.alt || ev.mods.shift || ev.sys {
            return None;
        }
        let chosen = s.selected.is_some();
        let ghost = !s.ghost().is_empty();
        match ev.vk {
            vk::DOWN if drawn.place.is_some() => Some(Key::Move(true)),
            vk::UP if chosen => Some(Key::Move(false)),
            vk::TAB if chosen => Some(Key::Take { run: false }),
            vk::RIGHT | vk::END if ghost => Some(Key::Take { run: false }),
            vk::RETURN if chosen => Some(Key::Take { run: true }),
            vk::ESCAPE => Some(Key::Close),
            _ => None,
        }
    }

    /// A paste that needs an answer (`clip.rs`): pane `id` shows the question.
    pub(super) fn paste_ask(&mut self, id: u32, text: String) -> Outcome {
        if cfg!(debug_assertions) {
            eprintln!("rterm: paste ask: lines={}", text.lines().count());
        }
        self.with_pane(id, |s| {
            s.suggest.ask(Some(text));
            s.suggest_mark_rows();
        });
        self.refreshed()
    }

    /// The keys while a paste waits for its answer.
    fn paste_route(&mut self, ev: &KeyEvent) -> Option<KeyRoute> {
        let yes = ev.vk == vk::RETURN;
        if ev.flags.released || !(yes || ev.vk == vk::ESCAPE) {
            return Some(KeyRoute::Consumed(Outcome::handled()));
        }
        let text = self.suggest.paste.take()?;
        self.suggest.ask(None);
        let modes = self.input_modes();
        let mut bytes = Vec::new();
        if yes {
            encode_paste(paste_text(&text, &modes), &modes, &mut bytes);
        }
        if cfg!(debug_assertions) {
            eprintln!("rterm: paste answer: {yes} bytes={}", bytes.len());
        }
        self.send(&bytes);
        Some(KeyRoute::Consumed(self.refreshed()))
    }

    /// The keys of the list (see the module docs). `None`: the key is not for it.
    pub(super) fn suggest_route(&mut self, ev: &KeyEvent) -> Option<KeyRoute> {
        if self.suggest.paste.is_some() {
            return self.paste_route(ev);
        }
        let key = self.suggest_key(ev)?;
        if ev.flags.released {
            return Some(KeyRoute::Consumed(Outcome::handled()));
        }
        let s = &mut self.suggest;
        let shown = s.drawn.and_then(|d| d.place).map_or(0, |p| p.height);
        match key {
            Key::Move(down) => {
                s.selected = match (s.selected, down) {
                    (None, _) => Some(0),
                    (Some(i), true) => Some((i + 1).min(shown.saturating_sub(1))),
                    (Some(0), false) => None,
                    (Some(i), false) => Some(i - 1),
                }
            }
            Key::Close => s.closed = true,
            Key::Take { run } => {
                self.suggest_take(run);
                return Some(KeyRoute::Consumed(Outcome::handled()));
            }
        }
        self.suggest.version = self.suggest.version.wrapping_add(1);
        self.invalidate_dirty();
        Some(KeyRoute::Consumed(Outcome {
            update: true,
            ..Outcome::handled()
        }))
    }

    /// Types the chosen (or first) suggestion: what is left of it when it starts with the
    /// typed text, else the line is emptied first. `run` presses Enter after it.
    fn suggest_take(&mut self, run: bool) {
        let s = &self.suggest;
        let Some(item) = s.items.get(s.selected.unwrap_or(0)).cloned() else {
            return;
        };
        let left = rest(&s.typed, &item);
        if cfg!(debug_assertions) {
            let text = left.unwrap_or(&item);
            eprintln!(
                "rterm: suggest take: whole={} run={run} text={text}",
                left.is_none()
            );
        }
        match left {
            Some(left) => self.send_text(left),
            None => {
                // Esc empties the line in PSReadLine and cmd; Ctrl+U in a readline shell.
                self.suggest_press(0x1B, 0x01, b"\x15");
                self.send_text(&item);
            }
        }
        if run {
            self.suggest_press(0x0D, 0x1C, b"\r");
        }
    }

    /// Presses a key for the shell: as a key event in mode `?9001`, else as `plain`.
    fn suggest_press(&mut self, vk: u16, scan: u16, plain: &[u8]) {
        if !self.input_modes().win32_input {
            return self.send_user_input(plain);
        }
        let mut bytes = Vec::new();
        for down in [true, false] {
            let event = win32_input::KeyEvent {
                vk,
                scan,
                unit: vk,
                down,
                repeat: 1,
                ..Default::default()
            };
            event.encode(&mut bytes);
        }
        self.send_user_input(&bytes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known(commands: &[&str]) -> Known {
        let mut known = Known {
            loaded: true,
            ..Known::default()
        };
        commands.iter().for_each(|c| known.history.push(c));
        known
    }

    #[test]
    fn the_list_follows_the_typed_text_and_forgets_the_choice_when_it_changes() {
        let mut known = known(&["git status", "git push", "echo git"]);
        let mut s = Suggest::default();
        s.set(Some("git".into()), &mut known);
        assert_eq!(s.items, ["git push", "git status", "echo git"]);
        assert_eq!(s.ghost(), " push");
        s.selected = Some(1);
        assert_eq!(s.ghost(), " status");
        // A suggestion that only contains the text has nothing to show after the cursor.
        s.selected = Some(2);
        assert_eq!(s.ghost(), "");
        let version = s.version;
        s.set(Some("git".into()), &mut known);
        assert_eq!((s.selected, s.version), (Some(2), version), "same text");
        s.closed = true;
        assert_eq!(s.ghost(), "");
        s.set(Some("git s".into()), &mut known);
        assert_eq!(s.items, ["git status"]);
        assert!(s.selected.is_none() && !s.closed && s.version != version);
        // Away from a prompt, and on an empty line, there is nothing.
        s.set(None, &mut known);
        assert!(s.items.is_empty() && s.typed.is_empty());
        s.set(Some("  ".into()), &mut known);
        assert!(s.items.is_empty());
    }

    #[test]
    fn what_is_drawn_covers_the_cursor_row_and_the_rows_of_the_list() {
        let drawn = Drawn {
            version: 0,
            cursor: (4, 7),
            place: Some(Place {
                top: 5,
                left: 2,
                width: 20,
                height: 3,
            }),
        };
        assert_eq!(drawn.rows().collect::<Vec<_>>(), [4, 5, 6, 7]);
        let ghost_only = Drawn {
            place: None,
            ..drawn
        };
        assert_eq!(ghost_only.rows().collect::<Vec<_>>(), [4]);
    }
}
