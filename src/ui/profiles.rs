//! The Profiles page and the form that creates and edits a profile.
//!
//! A profile is a `[profile.<name>]` section of the file (`core::settings::Store::profiles`).
//! The page lists them, with "New profile" as its last row; Enter on a row opens the form and
//! Delete removes the profile. The form has four text fields (name, command, folder, tab
//! title), two fields that step through a short list (icon, theme) and its buttons; nothing
//! reaches the file until Save.

use super::app::{App, Hit, Mode, ToastKind};
use super::dialogs::centered;
use super::event::{Key, KeyEvent};
use super::layout::row_step;
use super::screen::{Rect, Style};
use super::view::{ellipsize, Painter};
use super::widgets::TextInput;
use rterm::core::settings::schema::Category;
use rterm::core::settings::ProfileEntry;

/// The fields of the form, in order; the buttons come after them in the focus order.
const FIELDS: [(&str, &str); 6] = [
    ("Name", "Shown in the + menu and in the command palette."),
    (
        "Command",
        "What the tab runs: pwsh.exe -NoLogo, cmd.exe, ssh.exe me@host...",
    ),
    ("Folder", "Where it starts. Empty: the usual folder."),
    ("Tab title", "Until the program sets one. Empty: the name."),
    ("Icon", "Left and Right change it. The icon of its tabs."),
    (
        "Theme",
        "Left and Right change it. The window wears it while this tab is in front.",
    ),
];
const TEXTS: usize = 4;
const ICON: usize = 4;
const THEME: usize = 5;

/// The form of one profile.
#[derive(Clone, Debug)]
pub struct ProfileState {
    /// The name the profile has in the file; `None` for a new one.
    pub original: Option<String>,
    /// Name, command, folder and tab title.
    pub texts: [TextInput; TEXTS],
    /// What the icon and the theme fields step through (the first, empty, is "no key") and the
    /// one chosen in each.
    pub lists: [Vec<String>; 2],
    pub picked: [usize; 2],
    /// The field with the keyboard, or a button when past the fields.
    pub focus: usize,
    pub error: Option<String>,
}

impl ProfileState {
    fn new(app: &App, entry: Option<&ProfileEntry>) -> ProfileState {
        let blank = ProfileEntry::default();
        let e = entry.unwrap_or(&blank);
        let mut icons = vec![String::new(), "rusted".to_string(), "forged".to_string()];
        let mut themes = vec![String::new()];
        themes.extend(app.store.themes().into_iter().map(|t| t.name));
        let pick = |list: &mut Vec<String>, value: &str| {
            list.iter().position(|v| v == value).unwrap_or_else(|| {
                // A value the lists do not have (the path of an .ico, a theme since removed).
                list.push(value.to_string());
                list.len() - 1
            })
        };
        let picked = [pick(&mut icons, &e.icon), pick(&mut themes, &e.theme)];
        ProfileState {
            original: entry.map(|e| e.name.clone()),
            texts: [&e.name, &e.command, &e.cwd, &e.title].map(|t| TextInput::new(t)),
            lists: [icons, themes],
            picked,
            focus: 0,
            error: None,
        }
    }

    /// Save (or Create), Delete for a profile that exists, Cancel.
    pub fn buttons(&self) -> Vec<&'static str> {
        match self.original {
            Some(_) => vec!["Save", "Delete", "Cancel"],
            None => vec!["Create", "Cancel"],
        }
    }

    fn stops(&self) -> usize {
        FIELDS.len() + self.buttons().len()
    }

    fn entry(&self) -> ProfileEntry {
        let chosen = |i: usize| self.lists[i][self.picked[i]].clone();
        ProfileEntry {
            name: self.texts[0].text(),
            command: self.texts[1].text(),
            cwd: self.texts[2].text(),
            title: self.texts[3].text(),
            icon: chosen(0),
            theme: chosen(1),
        }
    }

    fn step(&mut self, list: usize, forward: bool) {
        let len = self.lists[list].len();
        let delta = if forward { 1 } else { len - 1 };
        self.picked[list] = (self.picked[list] + delta) % len;
    }

    /// What the field shows for a list value.
    fn shown(&self, list: usize) -> String {
        let value = &self.lists[list][self.picked[list]];
        match (value.is_empty(), list) {
            (true, 0) => "The window's".to_string(),
            (true, _) => "The window's theme".to_string(),
            _ => value.clone(),
        }
    }
}

impl App {
    /// The Profiles page is showing.
    pub fn on_profiles(&self) -> bool {
        self.cats[self.cat] == Category::Profiles
    }

    /// Rows of the list of the current page.
    pub fn row_count(&self) -> usize {
        if self.on_profiles() {
            self.store.profiles().len() + 1
        } else {
            self.rows().len()
        }
    }

    /// Enter on the selected row of the Profiles page: its form, or an empty one.
    pub(super) fn open_profile(&mut self) {
        let profiles = self.store.profiles();
        let state = ProfileState::new(self, profiles.get(self.sel));
        self.mode = Mode::Profile(state);
    }

    /// Delete on the selected row of the Profiles page.
    pub(super) fn delete_selected_profile(&mut self) {
        if let Some(profile) = self.store.profiles().get(self.sel) {
            self.remove_profile(&profile.name.clone());
        }
    }

    fn remove_profile(&mut self, name: &str) {
        self.store.delete_profile(name);
        self.sel = self.sel.min(self.row_count() - 1);
        self.toast(ToastKind::Ok, format!("Profile {name} removed"));
    }

    /// A key in the form. False closes it.
    pub(super) fn key_profile(&mut self, s: &mut ProfileState, k: KeyEvent) -> bool {
        let stops = s.stops();
        let on_button = s.focus >= FIELDS.len();
        match k.key {
            Key::Esc => return false,
            Key::Enter => {
                return !self.press_profile_button(s, s.focus.saturating_sub(FIELDS.len()))
            }
            Key::Tab if k.mods.shift => s.focus = (s.focus + stops - 1) % stops,
            Key::Up => s.focus = (s.focus + stops - 1) % stops,
            Key::Tab | Key::Down => s.focus = (s.focus + 1) % stops,
            Key::Left | Key::Right if on_button => {
                let first = FIELDS.len();
                let count = stops - first;
                let delta = if k.key == Key::Right { 1 } else { count - 1 };
                s.focus = first + (s.focus - first + delta) % count;
            }
            Key::Left | Key::Right | Key::Char(' ') if s.focus >= TEXTS && !on_button => {
                s.step(s.focus - TEXTS, k.key != Key::Left);
            }
            _ if s.focus < TEXTS && s.texts[s.focus].handle(&k) => s.error = None,
            _ => {}
        }
        true
    }

    /// Button `index` of the form (on a field, Enter is the first one). True when the form is
    /// done.
    fn press_profile_button(&mut self, s: &mut ProfileState, index: usize) -> bool {
        match s.buttons().get(index).copied() {
            Some("Delete") => {
                if let Some(name) = s.original.clone() {
                    self.remove_profile(&name);
                }
                true
            }
            Some("Cancel") => true,
            _ => match self.store.save_profile(s.original.as_deref(), &s.entry()) {
                Ok(()) => {
                    let name = s.texts[0].text().trim().to_string();
                    let at = self.store.profiles().iter().position(|p| p.name == name);
                    self.sel = at.unwrap_or(self.sel);
                    self.toast(ToastKind::Ok, format!("Profile {name} saved"));
                    true
                }
                Err(message) => {
                    s.error = Some(message);
                    // Back to the field the message is about.
                    s.focus = usize::from(
                        !s.texts[0].text().trim().is_empty() && s.texts[1].text().trim().is_empty(),
                    );
                    false
                }
            },
        }
    }

    /// A click in the form. False closes it.
    pub(super) fn click_profile(&mut self, s: &mut ProfileState, hit: Hit) -> bool {
        match hit {
            Hit::Backdrop => false,
            Hit::Field(i) => {
                if s.focus == i && i >= TEXTS {
                    s.step(i - TEXTS, true);
                }
                s.focus = i;
                true
            }
            Hit::Button(i) => !self.press_profile_button(s, i),
            _ => true,
        }
    }
}

impl Painter<'_> {
    /// The inside of the main panel on the Profiles page.
    pub(super) fn profiles_body(&mut self) {
        let ui = self.ui;
        let list = self.layout.list;
        let profiles = self.app.store.profiles();
        let count = profiles.len() + 1;
        let step = row_step(list.h, count);
        let visible = list.h.min(count.saturating_sub(self.app.scroll));
        let shown = if step == 2 { count } else { visible };
        for k in 0..shown {
            let index = self.app.scroll + k;
            let y = list.y + k * step;
            let bg = self.list_row(index, y);
            let name_w = (list.w / 3).max(12);
            match profiles.get(index) {
                Some(p) => {
                    let mut name = Style::new(ui.fg).on(bg);
                    if index == self.app.sel {
                        name = name.bold();
                    }
                    self.buf
                        .text(list.x + 4, y, &ellipsize(&p.name, name_w - 1), name);
                    let x = list.x + 4 + name_w;
                    let room = list.right().saturating_sub(x + 2);
                    let (text, color) = if p.command.trim().is_empty() {
                        ("no command yet".to_string(), ui.warn)
                    } else {
                        (p.command.clone(), ui.muted)
                    };
                    self.buf
                        .text(x, y, &ellipsize(&text, room), Style::new(color).on(bg));
                }
                None => {
                    let style = Style::new(ui.accent).on(bg).bold();
                    self.buf.text(list.x + 4, y, "+ New profile", style);
                }
            }
        }
        self.scrollbar(count);
        let hint = if profiles.is_empty() {
            "A profile is a shell with a name: Enter creates the first one."
        } else if self.app.sel < profiles.len() {
            "Enter edits, Delete removes. Open one from the + button, Ctrl+Shift+P or Ctrl+Shift+1 to 9."
        } else {
            "Enter creates a profile: a shell, a folder, an SSH host..."
        };
        self.detail_line(hint, ui.muted);
    }

    /// The form over the page.
    pub(super) fn profile_dialog(&mut self, s: &ProfileState) {
        let ui = self.ui;
        let size = (self.buf.w, self.buf.h);
        let w = size.0.saturating_sub(4).min(72);
        let title = match &s.original {
            Some(name) => format!("Profile: {name}"),
            None => "New profile".to_string(),
        };
        let r = self.frame(centered(size, w, FIELDS.len() + 7), &title);
        let label_w = 11;
        let field_x = r.x + 3 + label_w;
        let field_w = r.right().saturating_sub(field_x + 3);
        for (i, (label, _)) in FIELDS.iter().enumerate() {
            let y = r.y + 2 + i;
            let focused = s.focus == i;
            let color = if focused { ui.fg } else { ui.muted };
            self.buf
                .text(r.x + 3, y, label, Style::new(color).on(ui.panel));
            let field = Rect::new(field_x, y, field_w, 1);
            self.hits.push(field, Hit::Field(i));
            if i < TEXTS && focused {
                self.edit_field(field, &s.texts[i], ui.panel);
            } else if i < TEXTS {
                self.buf.tint(field, ui.hover);
                let text = ellipsize(&s.texts[i].text(), field_w.saturating_sub(2));
                self.buf
                    .text(field.x + 1, y, &text, Style::new(ui.fg).on(ui.hover));
            } else {
                self.stepper(field, &s.shown(i - TEXTS), focused);
            }
        }
        let y = r.y + 2 + FIELDS.len() + 1;
        let room = r.w.saturating_sub(6);
        let (text, color) = match (&s.error, FIELDS.get(s.focus)) {
            (Some(message), _) => (message.as_str(), ui.err),
            (None, Some((_, help))) => (*help, ui.muted),
            (None, None) => ("Enter presses the button, Esc closes.", ui.muted),
        };
        self.buf.text(
            r.x + 3,
            y,
            &ellipsize(text, room),
            Style::new(color).on(ui.panel),
        );
        let labels = s.buttons();
        let selected = s.focus.saturating_sub(FIELDS.len());
        self.buttons(r, y + 2, &labels, selected);
    }

    /// `‹ value ›`: a field that steps through a list.
    fn stepper(&mut self, r: Rect, value: &str, focused: bool) {
        let ui = self.ui;
        let bg = if focused { ui.selection } else { ui.hover };
        self.buf.tint(r, bg);
        let arrow = Style::new(if focused { ui.accent } else { ui.muted }).on(bg);
        self.buf.text(r.x + 1, r.y, "‹", arrow);
        self.buf.text(r.right() - 2, r.y, "›", arrow);
        let text = ellipsize(value, r.w.saturating_sub(6));
        self.buf.text(r.x + 3, r.y, &text, Style::new(ui.fg).on(bg));
    }
}
