//! The command palette: a field to type in over the list of everything that can be run (the
//! rows of `core::commands`), filtered as the user types. Each row shows the key bound to it,
//! and the last line says which keys the palette itself takes, so nothing has to be known
//! beforehand. The host opens it in the modal panel, like the settings (docs/MODAL-UI.md).

use super::event::{Button, Event, Key, KeyEvent, MouseEvent, MouseKind};
use super::palette::Ui;
use super::screen::{Buffer, Rect, Style};
use super::widgets::{ListNav, TextInput};
use rterm::core::commands::{decode, GROUP_ACTION, GROUP_PROFILE, GROUP_TAB};
use rterm::core::settings::schema::SETTINGS;
use rterm::core::settings::search::fuzzy_score;

/// What the last line shows.
const HINTS: &str = "↑↓ choose   Enter run   Esc close   type to filter";
/// What the field shows while it is empty.
const PLACEHOLDER: &str = "Type a command, a tab or a profile";
/// Rows of the panel that are not list: the borders, the field, the rule and the hints.
const CHROME_ROWS: usize = 5;

struct Entry {
    /// What the row is, shown before the label ("tab", "open", or nothing for an action).
    tag: &'static str,
    label: String,
    key: String,
}

/// The palette's state.
pub struct Commands {
    ui: Ui,
    entries: Vec<Entry>,
    /// Places in `entries` of the rows that match the field, best first.
    shown: Vec<usize>,
    input: TextInput,
    nav: ListNav,
    size: (usize, usize),
    /// The place (in the host's list) of the row the user ran.
    picked: Option<usize>,
    pub quit: bool,
}

/// The label of an action: the one the settings show for its key binding.
fn action_label(name: &str) -> String {
    SETTINGS
        .iter()
        .find(|s| s.action() == Some(name))
        .map_or_else(|| name.replace('_', " "), |s| s.label.to_string())
}

fn entry((group, text, key): (String, String, String)) -> Entry {
    let (tag, label) = match &group[..] {
        GROUP_TAB => ("tab", text),
        GROUP_PROFILE => ("open", text),
        GROUP_ACTION => ("", action_label(&text)),
        _ => ("", text),
    };
    Entry { tag, label, key }
}

impl Commands {
    /// A palette on the rows `text` describes (`core::commands::encode`).
    pub fn new(text: &str, size: (usize, usize)) -> Commands {
        let (light, rows) = decode(text);
        let entries: Vec<Entry> = rows.into_iter().map(entry).collect();
        let mut palette = Commands {
            ui: if light { Ui::light() } else { Ui::dark() },
            shown: Vec::new(),
            entries,
            input: TextInput::new(""),
            nav: ListNav::default(),
            size,
            picked: None,
            quit: false,
        };
        palette.filter();
        palette
    }

    /// The row the user ran, once.
    pub fn take_picked(&mut self) -> Option<usize> {
        self.picked.take()
    }

    fn visible(&self) -> usize {
        self.size.1.saturating_sub(CHROME_ROWS).max(1)
    }

    /// Recomputes the rows shown for the field's text; the best match is selected.
    fn filter(&mut self) {
        let query = self.input.text();
        let mut scored: Vec<(i32, usize)> = self
            .entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| {
                let text = format!("{} {}", e.tag, e.label);
                fuzzy_score(&query, &text).map(|score| (score, i))
            })
            .collect();
        // Stable: equal scores (and the empty query) keep the host's order.
        scored.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        self.shown = scored.into_iter().map(|(_, i)| i).collect();
        self.nav = ListNav::default();
    }

    fn pick(&mut self) {
        if let Some(&index) = self.shown.get(self.nav.sel) {
            self.picked = Some(index);
            self.quit = true;
        }
    }

    pub fn handle(&mut self, event: Event) {
        match event {
            Event::Resize(w, h) => self.size = (w, h),
            Event::Key(key) => self.key(key),
            Event::Mouse(mouse) => self.mouse(mouse),
        }
        self.nav.reveal(self.shown.len(), self.visible());
    }

    fn key(&mut self, key: KeyEvent) {
        let page = self.visible() as isize;
        let len = self.shown.len();
        match key.key {
            Key::Esc => self.quit = true,
            Key::Char('c') if key.mods.ctrl => self.quit = true,
            Key::Enter => self.pick(),
            Key::Up => self.nav.move_by(-1, len),
            Key::Down | Key::Tab => self.nav.move_by(1, len),
            Key::PageUp => self.nav.move_by(-page, len),
            Key::PageDown => self.nav.move_by(page, len),
            _ => {
                let before = self.input.text();
                if self.input.handle(&key) && self.input.text() != before {
                    self.filter();
                }
            }
        }
    }

    /// The row of the list under the panel's row `row`, if any.
    fn row_at(&self, row: usize) -> Option<usize> {
        let index = row.checked_sub(3)? + self.nav.offset;
        (row < 3 + self.visible() && index < self.shown.len()).then_some(index)
    }

    fn mouse(&mut self, mouse: MouseEvent) {
        let len = self.shown.len();
        match mouse.kind {
            MouseKind::ScrollUp => self.nav.move_by(-3, len),
            MouseKind::ScrollDown => self.nav.move_by(3, len),
            MouseKind::Down(Button::Left) => {
                if let Some(index) = self.row_at(mouse.row) {
                    self.nav.set(index, len);
                }
            }
            MouseKind::Up(Button::Left) if self.row_at(mouse.row) == Some(self.nav.sel) => {
                self.pick()
            }
            _ => {}
        }
    }

    pub fn render(&self) -> Buffer {
        let (w, h) = self.size;
        let ui = self.ui;
        let mut buf = Buffer::new(w, h, ui.panel);
        if w < 12 || h < CHROME_ROWS + 1 {
            return buf;
        }
        let all = Rect::new(0, 0, w, h);
        buf.rounded_box(all, ui.border, ui.panel);
        let inner = all.inset(2, 1);
        self.render_field(&mut buf, inner);
        buf.hline(1, 2, w - 2, '─', Style::new(ui.border).on(ui.panel));
        self.render_list(&mut buf, inner);
        let hints = Style::new(ui.muted).on(ui.panel);
        buf.text_in(inner, inner.x, h - 2, HINTS, hints);
        buf
    }

    fn render_field(&self, buf: &mut Buffer, inner: Rect) {
        let ui = self.ui;
        let x = inner.x + buf.text(inner.x, 1, "› ", Style::new(ui.accent).on(ui.panel).bold());
        let (text, caret) = self.input.window(inner.right().saturating_sub(x + 1));
        if self.input.is_empty() {
            buf.text_in(
                inner,
                x + 1,
                1,
                PLACEHOLDER,
                Style::new(ui.muted).on(ui.panel),
            );
        } else {
            buf.text_in(inner, x, 1, &text, Style::new(ui.fg).on(ui.panel));
        }
        let under = text.chars().nth(caret).unwrap_or(' ');
        buf.set(x + caret, 1, under, Style::new(ui.panel).on(ui.fg));
    }

    fn render_list(&self, buf: &mut Buffer, inner: Rect) {
        let ui = self.ui;
        if self.shown.is_empty() {
            let none = Style::new(ui.muted).on(ui.panel).italic();
            buf.text_in(inner, inner.x, 3, "Nothing matches", none);
            return;
        }
        let rows = self.shown.iter().enumerate().skip(self.nav.offset);
        for (line, (place, &index)) in rows.take(self.visible()).enumerate() {
            let y = 3 + line;
            let entry = &self.entries[index];
            let bg = if place == self.nav.sel {
                buf.fill(Rect::new(1, y, self.size.0 - 2, 1), ui.selection);
                ui.selection
            } else {
                ui.panel
            };
            let mut x = inner.x;
            if !entry.tag.is_empty() {
                x += buf.text_in(inner, x, y, entry.tag, Style::new(ui.accent).on(bg)) + 1;
            }
            let key_w = entry.key.chars().count();
            let label = Rect::new(x, y, inner.right().saturating_sub(x + key_w + 2), 1);
            buf.text_in(label, x, y, &entry.label, Style::new(ui.fg).on(bg));
            let key_x = inner.right().saturating_sub(key_w);
            buf.text_in(inner, key_x, y, &entry.key, Style::new(ui.muted).on(bg));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROWS: &str = "dark\ntab\tbuild logs\tCtrl+2\nprofile\tUbuntu\t\naction\tcopy\tCtrl+Shift+C\naction\tsplit_vertical\tAlt+Shift++\n";

    fn palette() -> Commands {
        Commands::new(ROWS, (60, 12))
    }

    fn typed(p: &mut Commands, text: &str) {
        for c in text.chars() {
            p.handle(Event::Key(KeyEvent::ch(c)));
        }
    }

    fn screen(p: &Commands) -> Vec<String> {
        let buf = p.render();
        (0..12).map(|y| buf.row_text(y)).collect()
    }

    #[test]
    fn it_lists_every_row_with_its_key_and_says_how_to_use_it() {
        let rows = screen(&palette());
        assert!(rows[1].contains(PLACEHOLDER), "{rows:#?}");
        assert!(rows[3].contains("tab build logs") && rows[3].contains("Ctrl+2"));
        assert!(rows[4].contains("open Ubuntu"));
        assert!(rows[5].contains("Copy") && rows[5].contains("Ctrl+Shift+C"));
        assert!(
            rows[6].contains("Split"),
            "the action's label, not its name"
        );
        assert!(rows[10].contains("Enter run") && rows[10].contains("Esc close"));
    }

    #[test]
    fn typing_filters_and_enter_runs_the_first_match() {
        let mut p = palette();
        typed(&mut p, "ubu");
        let rows = screen(&p);
        assert!(rows[3].contains("Ubuntu"), "{rows:#?}");
        assert!(!rows.iter().any(|r| r.contains("build logs")));
        p.handle(Event::Key(KeyEvent::plain(Key::Enter)));
        assert_eq!(p.take_picked(), Some(1));
        assert!(p.quit);
        assert_eq!(p.take_picked(), None, "reported once");
    }

    #[test]
    fn the_arrows_choose_and_stop_at_the_ends() {
        let mut p = palette();
        p.handle(Event::Key(KeyEvent::plain(Key::Up)));
        p.handle(Event::Key(KeyEvent::plain(Key::Down)));
        p.handle(Event::Key(KeyEvent::plain(Key::Down)));
        for _ in 0..9 {
            p.handle(Event::Key(KeyEvent::plain(Key::PageDown)));
        }
        p.handle(Event::Key(KeyEvent::plain(Key::Enter)));
        assert_eq!(p.take_picked(), Some(3));
    }

    #[test]
    fn nothing_matching_says_so_and_enter_does_nothing_but_esc_closes() {
        let mut p = palette();
        typed(&mut p, "zzzz");
        assert!(screen(&p)[3].contains("Nothing matches"));
        p.handle(Event::Key(KeyEvent::plain(Key::Enter)));
        assert!(!p.quit && p.take_picked().is_none());
        p.handle(Event::Key(KeyEvent::plain(Key::Esc)));
        assert!(p.quit && p.take_picked().is_none());
    }

    #[test]
    fn a_click_on_a_row_runs_it() {
        let mut p = palette();
        let at = |kind| {
            Event::Mouse(MouseEvent {
                kind,
                col: 10,
                row: 5,
            })
        };
        p.handle(at(MouseKind::Down(Button::Left)));
        p.handle(at(MouseKind::Up(Button::Left)));
        assert_eq!(p.take_picked(), Some(2));
    }

    #[test]
    fn a_list_longer_than_the_panel_scrolls_with_the_selection() {
        let mut text = String::from("light\n");
        for i in 0..30 {
            text.push_str(&format!("tab\ttab number {i}\t\n"));
        }
        let mut p = Commands::new(&text, (50, 10));
        for _ in 0..12 {
            p.handle(Event::Key(KeyEvent::plain(Key::Down)));
        }
        let buf = p.render();
        let rows: Vec<String> = (0..10).map(|y| buf.row_text(y)).collect();
        assert!(rows[7].contains("tab number 12"), "{rows:#?}");
        assert!(!rows.iter().any(|r| r.contains("tab number 0 ")));
    }
}
