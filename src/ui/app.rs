//! The state of the settings UI and how events change it. Drawing is in `view.rs` and
//! `dialogs.rs`; nothing here touches the terminal, so every flow is tested with plain events.

use super::dialogs;
use super::event::{Button, Event, Key, KeyEvent, MouseEvent, MouseKind};
use super::layout::{self, Layout};
use super::palette::Ui;
use super::profiles::ProfileState;
use super::screen::{Buffer, Rect};
use super::widgets::{ListNav, Span, TextInput};
use rterm::core::config::{KeyChord, LogoMode, Rgb};
use rterm::core::settings::chords::chord_text;
use rterm::core::settings::file::{self, SaveError};
use rterm::core::settings::schema::{
    format_float, hex, parse_hex, Category, Kind, Setting, FONT_SUGGESTIONS, SETTINGS,
};
use rterm::core::settings::search::{fuzzy_score, search, SearchHit};
use rterm::core::settings::store::ThemeEntry;
use rterm::core::settings::Store;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// How long a toast stays on screen.
const TOAST_TIME: Duration = Duration::from_secs(3);
/// How many rows the wheel moves in the main list.
const WHEEL_ROWS: isize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    Sidebar,
    Panel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastKind {
    Ok,
    Warn,
    Err,
}

#[derive(Clone, Debug)]
pub struct Toast {
    pub kind: ToastKind,
    pub text: String,
    /// `None` stays until replaced.
    pub until: Option<Instant>,
}

/// What a click or hover landed on, recorded while drawing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    /// Covers the whole screen under a dialog: swallows clicks meant for the page below.
    Backdrop,
    /// The body of a dialog: clicks on it do nothing.
    Dialog,
    Category(usize),
    Row(usize),
    /// The value area of a row: clicking activates it.
    Control(usize),
    /// A slider track (rows of the panel, channels of the colour dialog).
    Slider(usize),
    /// One option of a choice control: `(row, option)`.
    Choice(usize, usize),
    /// An item of the list of the open dialog.
    Item(usize),
    /// A field of the open dialog.
    Field(usize),
    Button(usize),
    /// The "F5 revert session" hint in the status corner (autosave only).
    Revert,
}

#[derive(Clone, Debug, Default)]
pub struct Hits(Vec<(Rect, Hit)>);

impl Hits {
    pub fn push(&mut self, rect: Rect, hit: Hit) {
        self.0.push((rect, hit));
    }

    /// The topmost region recorded for `hit`.
    pub fn find(&self, hit: Hit) -> Option<Rect> {
        self.0
            .iter()
            .rev()
            .find(|(_, h)| *h == hit)
            .map(|(r, _)| *r)
    }

    /// The topmost region under a cell: the one drawn last.
    pub fn at(&self, col: usize, row: usize) -> Option<(Rect, Hit)> {
        self.0
            .iter()
            .rev()
            .find(|(r, _)| r.contains(col, row))
            .copied()
    }
}

#[derive(Clone, Debug)]
pub struct SearchState {
    pub input: TextInput,
    pub hits: Vec<SearchHit>,
    pub nav: ListNav,
}

#[derive(Clone, Debug)]
pub struct EditState {
    pub setting: &'static Setting,
    pub input: TextInput,
    pub error: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ThemeState {
    pub themes: Vec<ThemeEntry>,
    pub nav: ListNav,
}

#[derive(Clone, Debug)]
pub struct ColorState {
    pub setting: &'static Setting,
    pub rgb: [u8; 3],
    pub hex: TextInput,
    /// 0 to 2: the R, G, B sliders; 3: the hex field.
    pub field: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FontItem {
    Suggestion(String),
    /// Use exactly what was typed.
    Typed(String),
}

#[derive(Clone, Debug)]
pub struct FontState {
    pub setting: &'static Setting,
    pub input: TextInput,
    pub nav: ListNav,
    pub current: String,
}

#[derive(Clone, Debug)]
pub struct CaptureState {
    pub setting: &'static Setting,
    /// A chord waiting for confirmation because another action owns it: `(chord, owner label)`.
    pub pending: Option<(KeyChord, String)>,
}

#[derive(Clone, Debug)]
pub enum Mode {
    Browse,
    Search(SearchState),
    Edit(EditState),
    Theme(ThemeState),
    Color(ColorState),
    Font(FontState),
    Capture(CaptureState),
    /// The form of a profile (`profiles.rs`).
    Profile(ProfileState),
    /// Unsaved changes on quit; the value is the highlighted button (0 save, 1 discard, 2 stay).
    Confirm(usize),
    Help,
}

/// What a dialog handler decides about its dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    Stay,
    Close,
}

pub struct App {
    pub store: Store,
    pub path: PathBuf,
    /// Text shown in the header instead of `path` (for screenshots: `--shown-path`).
    pub shown_path: Option<String>,
    /// The header wordmark is a picture (the terminal draws pictures), not text. Derived by
    /// `resolve_logo` from the mode, `RUSTY_GRAPHICS` and the picture query; never set by hand.
    pub image_logo: bool,
    /// `--logo`, when given: it wins over `[graphics] logo`.
    pub logo_flag: Option<LogoMode>,
    /// `RUSTY_GRAPHICS` as the session read it: `Some(true)` for 1, `Some(false)` for 0.
    pub graphics_env: Option<bool>,
    /// The terminal's answer to the picture query, once asked (see `wants_picture_query`).
    pub picture_query: Option<bool>,
    pub cats: Vec<Category>,
    pub cat: usize,
    pub sel: usize,
    pub scroll: usize,
    pub focus: Focus,
    pub mode: Mode,
    pub toast: Option<Toast>,
    pub size: (usize, usize),
    pub quit: bool,
    pub hits: Hits,
    /// Autosave (the settings modal, `ui::host`): the host writes the file, so a save is only a
    /// request to flush it, Esc closes without asking, and F5 reverts to the opening text.
    pub autosave: bool,
    /// Ctrl+S was pressed in autosave mode: the host writes the pending text now.
    flush: bool,
    /// F5 was pressed in autosave mode: the host sends back the text the session opened with.
    revert: bool,
    /// The slider row being dragged with the mouse.
    drag: Option<usize>,
    /// The cell the pointer was last seen on (hosts that report motion): what is under it is
    /// drawn highlighted.
    pub hover: Option<(usize, usize)>,
}

impl App {
    pub fn new(store: Store, path: PathBuf, size: (usize, usize)) -> App {
        let cats: Vec<Category> = Category::ALL
            .into_iter()
            .filter(|c| *c == Category::Profiles || c.settings().next().is_some())
            .collect();
        let mut app = App {
            store,
            path,
            shown_path: None,
            image_logo: false,
            logo_flag: None,
            graphics_env: None,
            picture_query: None,
            cats,
            cat: 0,
            sel: 0,
            scroll: 0,
            focus: Focus::Panel,
            mode: Mode::Browse,
            toast: None,
            size,
            quit: false,
            hits: Hits::default(),
            autosave: false,
            flush: false,
            revert: false,
            drag: None,
            hover: None,
        };
        app.resolve_logo();
        app
    }

    // ----- state helpers -----------------------------------------------------------------

    /// The wordmark mode in effect: the `--logo` flag, else `[graphics] logo`.
    pub fn logo_mode(&self) -> LogoMode {
        self.logo_flag.unwrap_or(self.store.config().graphics.logo)
    }

    /// Whether the terminal must still be asked if it draws pictures: auto mode, no
    /// `RUSTY_GRAPHICS`, and no answer yet. Text and image never ask.
    pub fn wants_picture_query(&self) -> bool {
        self.logo_mode() == LogoMode::Auto
            && self.graphics_env.is_none()
            && self.picture_query.is_none()
    }

    /// Stores the terminal's answer to the picture query and resolves the header again.
    pub fn answer_picture_query(&mut self, pictures: bool) {
        self.picture_query = Some(pictures);
        self.resolve_logo();
    }

    /// Sets `image_logo` for the mode. `image` shows the picture unless `RUSTY_GRAPHICS` is 0,
    /// without asking the terminal; `auto` takes `RUSTY_GRAPHICS`, else the query's answer.
    pub fn resolve_logo(&mut self) {
        self.image_logo = match self.logo_mode() {
            LogoMode::Text => false,
            LogoMode::Image => self.graphics_env != Some(false),
            LogoMode::Auto => self.graphics_env.or(self.picture_query).unwrap_or(false),
        };
    }

    /// A problem in the file that makes the terminal ignore it, worded for the user.
    pub fn file_warning(&self) -> Option<String> {
        let error = self.store.first_error()?;
        Some(format!(
            "Line {}: {}. Rusty ignores the file until this is fixed.",
            error.line, error.message
        ))
    }

    pub fn rows(&self) -> Vec<&'static Setting> {
        self.cats[self.cat].settings().collect()
    }

    pub fn current(&self) -> Option<&'static Setting> {
        self.rows().get(self.sel).copied()
    }

    /// The UI palette: light when the configured terminal background is light.
    pub fn ui(&self) -> Ui {
        let bg = self.store.config().colors.background;
        if rterm::core::chrome::palette::luminance(bg) > 0.4 {
            Ui::light()
        } else {
            Ui::dark()
        }
    }

    pub fn layout(&self) -> Option<Layout> {
        layout::compute(self.size.0, self.size.1)
    }

    /// Rows of settings visible at once.
    fn visible_rows(&self) -> usize {
        self.layout().map_or(8, |l| l.list.h)
    }

    pub fn toast(&mut self, kind: ToastKind, text: impl Into<String>) {
        let until = match kind {
            ToastKind::Ok => Some(Instant::now() + TOAST_TIME),
            _ => Some(Instant::now() + TOAST_TIME * 2),
        };
        self.toast = Some(Toast {
            kind,
            text: text.into(),
            until,
        });
    }

    /// Drops an expired toast. Returns the time left until the next expiry, if a toast is up.
    pub fn tick(&mut self, now: Instant) -> Option<Duration> {
        let until = self.toast.as_ref().and_then(|t| t.until)?;
        if now >= until {
            self.toast = None;
            return None;
        }
        Some(until - now)
    }

    /// Draws the frame and records the clickable regions for the mouse.
    pub fn render(&mut self) -> Buffer {
        self.resolve_logo();
        let rows = self.row_count();
        let visible = self.visible_rows();
        let mut nav = ListNav {
            sel: self.sel,
            offset: self.scroll,
        };
        nav.reveal(rows, visible);
        self.scroll = nav.offset;
        self.reveal_dialog_lists();
        let (buffer, hits) = super::view::draw(self);
        self.hits = hits;
        buffer
    }

    /// Scrolls the lists of the open dialog so their selection is on screen.
    fn reveal_dialog_lists(&mut self) {
        let size = self.size;
        let search_rows = self.layout().map_or(8, |l| l.list.h.saturating_sub(2));
        match &mut self.mode {
            Mode::Theme(s) => s.nav.reveal(s.themes.len(), dialogs::theme_visible(size)),
            Mode::Font(s) => {
                let len = s.items().len();
                s.nav.reveal(len, dialogs::font_visible(size));
            }
            Mode::Search(s) => s.nav.reveal(s.hits.len(), search_rows),
            _ => {}
        }
    }

    fn select_cat(&mut self, index: usize) {
        if index < self.cats.len() && index != self.cat {
            self.cat = index;
            self.sel = 0;
            self.scroll = 0;
        }
    }

    fn move_sel(&mut self, delta: isize) {
        let mut nav = ListNav::at(self.sel);
        nav.move_by(delta, self.row_count());
        self.sel = nav.sel;
    }

    fn select_row(&mut self, index: usize) {
        self.sel = index.min(self.row_count().saturating_sub(1));
    }

    // ----- events -------------------------------------------------------------------------

    pub fn handle(&mut self, event: Event) {
        match event {
            Event::Resize(w, h) => self.size = (w, h),
            Event::Key(key) => self.handle_key(key),
            Event::Mouse(mouse) => self.handle_mouse(mouse),
        }
        // A change of `[graphics] logo` switches the header at once.
        self.resolve_logo();
    }

    fn handle_key(&mut self, k: KeyEvent) {
        match std::mem::replace(&mut self.mode, Mode::Browse) {
            Mode::Browse => self.key_browse(k),
            Mode::Search(mut s) => {
                if self.key_search(&mut s, k) == Next::Stay {
                    self.mode = Mode::Search(s);
                }
            }
            Mode::Edit(mut s) => {
                if self.key_edit(&mut s, k) == Next::Stay {
                    self.mode = Mode::Edit(s);
                }
            }
            Mode::Theme(mut s) => {
                if self.key_theme(&mut s, k) == Next::Stay {
                    self.mode = Mode::Theme(s);
                }
            }
            Mode::Color(mut s) => {
                if self.key_color(&mut s, k) == Next::Stay {
                    self.mode = Mode::Color(s);
                }
            }
            Mode::Font(mut s) => {
                if self.key_font(&mut s, k) == Next::Stay {
                    self.mode = Mode::Font(s);
                }
            }
            Mode::Capture(mut s) => {
                if self.key_capture(&mut s, k) == Next::Stay {
                    self.mode = Mode::Capture(s);
                }
            }
            Mode::Profile(mut s) => {
                if self.key_profile(&mut s, k) {
                    self.mode = Mode::Profile(s);
                }
            }
            Mode::Confirm(choice) => self.key_confirm(choice, k),
            Mode::Help => {}
        }
    }

    // ----- browsing -----------------------------------------------------------------------

    fn key_browse(&mut self, k: KeyEvent) {
        let m = k.mods;
        match k.key {
            Key::Char('s') if m.ctrl => {
                self.save();
            }
            Key::Char('c') if m.ctrl => self.request_quit(),
            Key::F(5) => self.revert_session(),
            Key::Esc | Key::Char('q') if !m.ctrl => self.request_quit(),
            Key::Char('/') => self.open_search(),
            Key::Char('?') | Key::F(1) => self.mode = Mode::Help,
            Key::Tab => self.toggle_focus(),
            Key::Char(c @ '0'..='9') if !m.ctrl && !m.alt => {
                // 1 to 9 are the first nine categories, 0 is the tenth.
                self.select_cat(usize::from((c as u8 + 9 - b'0') % 10));
            }
            _ if self.focus == Focus::Sidebar => self.key_sidebar(k),
            _ => self.key_panel(k),
        }
    }

    fn toggle_focus(&mut self) {
        self.focus = match self.focus {
            Focus::Sidebar => Focus::Panel,
            Focus::Panel => Focus::Sidebar,
        };
    }

    fn key_sidebar(&mut self, k: KeyEvent) {
        let last = self.cats.len() - 1;
        match k.key {
            Key::Up | Key::Char('k') => self.select_cat(self.cat.saturating_sub(1)),
            Key::Down | Key::Char('j') => self.select_cat((self.cat + 1).min(last)),
            Key::Home => self.select_cat(0),
            Key::End => self.select_cat(last),
            Key::Right | Key::Char('l') | Key::Enter | Key::Char(' ') => self.focus = Focus::Panel,
            _ => {}
        }
    }

    fn key_panel(&mut self, k: KeyEvent) {
        let big = k.mods.shift;
        let slider = self.current().is_some_and(|s| slider_span(s).is_some());
        match k.key {
            Key::Up | Key::Char('k') => self.move_sel(-1),
            Key::Down | Key::Char('j') => self.move_sel(1),
            Key::Home => self.select_row(0),
            Key::End => self.select_row(usize::MAX),
            Key::PageUp if slider => {
                self.adjust(1, true);
            }
            Key::PageDown if slider => {
                self.adjust(-1, true);
            }
            Key::PageUp => self.move_sel(-(self.visible_rows() as isize)),
            Key::PageDown => self.move_sel(self.visible_rows() as isize),
            Key::Left | Key::Char('h') => {
                if !self.adjust(-1, big) {
                    self.focus = Focus::Sidebar;
                }
            }
            Key::Right | Key::Char('l') => {
                self.adjust(1, big);
            }
            Key::Enter | Key::Char(' ') => self.activate(),
            Key::Backspace | Key::Delete if self.on_profiles() => self.delete_selected_profile(),
            Key::Backspace | Key::Delete => self.reset_current(),
            _ => {}
        }
    }

    /// Nudges the selected setting. Returns false when it has nothing to adjust.
    fn adjust(&mut self, direction: i32, big: bool) -> bool {
        let Some(setting) = self.current() else {
            return false;
        };
        let plain = self.store.plain(setting);
        let next = match setting.kind {
            Kind::Bool => (direction > 0).to_string(),
            Kind::Int { .. } | Kind::Float { .. } => {
                let Some(span) = slider_span(setting) else {
                    return false;
                };
                let value = plain.parse::<f64>().unwrap_or(span.min);
                number_text(setting, span.nudge(value, direction, big))
            }
            Kind::Choice(options) => {
                let at = options.iter().position(|(v, _)| *v == plain).unwrap_or(0);
                let next = (at as i32 + direction).rem_euclid(options.len() as i32) as usize;
                options[next].0.to_string()
            }
            _ => return false,
        };
        self.apply(setting, &next);
        true
    }

    fn apply(&mut self, setting: &'static Setting, input: &str) {
        if let Err(message) = self.store.set(setting, input) {
            self.toast(ToastKind::Err, format!("{}: {message}", setting.label));
        }
    }

    fn activate(&mut self) {
        if self.on_profiles() {
            return self.open_profile();
        }
        let Some(setting) = self.current() else {
            return;
        };
        let plain = self.store.plain(setting);
        match setting.kind {
            Kind::Bool => {
                let next = (plain != "true").to_string();
                self.apply(setting, &next);
            }
            Kind::Choice(_) => {
                self.adjust(1, false);
            }
            Kind::Int { .. } | Kind::Float { .. } | Kind::Text => {
                self.mode = Mode::Edit(EditState {
                    setting,
                    input: TextInput::new(&plain),
                    error: None,
                });
            }
            Kind::Color => self.open_color(setting, &plain),
            Kind::Theme => self.open_theme(),
            Kind::Font => self.open_font(setting, plain),
            Kind::Chord { .. } => {
                self.mode = Mode::Capture(CaptureState {
                    setting,
                    pending: None,
                });
            }
        }
    }

    fn reset_current(&mut self) {
        if let Some(setting) = self.current() {
            if self.store.is_modified(setting) {
                self.store.reset(setting);
                self.toast(ToastKind::Ok, format!("{} reset to default", setting.label));
            } else {
                self.toast(
                    ToastKind::Ok,
                    format!("{} is already the default", setting.label),
                );
            }
        }
    }

    /// Replaces the working text (the host's file changed, or a revert). The cursor, the list
    /// positions and an open dialog stay where they are.
    pub fn set_text(&mut self, text: &str) {
        self.store = Store::new(text);
        let rows = self.rows().len();
        self.sel = self.sel.min(rows.saturating_sub(1));
    }

    /// Whether the host must write the pending text now (Ctrl+S), once.
    pub fn take_flush(&mut self) -> bool {
        std::mem::take(&mut self.flush)
    }

    /// Whether the host must restore the opening text (F5), once.
    pub fn take_revert(&mut self) -> bool {
        std::mem::take(&mut self.revert)
    }

    /// F5 in autosave mode: the session's changes are undone to the opening text.
    fn revert_session(&mut self) {
        if self.autosave {
            self.revert = true;
            self.toast(
                ToastKind::Ok,
                "Reverted to the settings of this session's start",
            );
        }
    }

    // ----- save and quit -------------------------------------------------------------------

    /// Writes the file (standalone), or in autosave mode asks the host to write it now.
    pub fn save(&mut self) -> bool {
        if self.autosave {
            self.flush = true;
            self.toast(ToastKind::Ok, "Saved ✓");
            return true;
        }
        if !self.store.is_dirty() {
            self.toast(ToastKind::Ok, "Nothing to save");
            return true;
        }
        let text = self.store.text();
        match file::save_atomic(&self.path, &text) {
            Ok(()) => {
                self.store.mark_saved();
                match self.store.first_error() {
                    None => self.toast(ToastKind::Ok, "Saved ✓"),
                    Some(e) => {
                        let text = format!(
                            "Saved, but line {} has an error: {}. Rusty ignores the file.",
                            e.line, e.message
                        );
                        self.toast(ToastKind::Warn, text);
                    }
                }
                true
            }
            Err(error) => {
                let text = match &error {
                    SaveError::ReadOnly(_) => {
                        format!("{error}. Clear the read-only flag and try again.")
                    }
                    SaveError::Io { .. } => error.to_string(),
                };
                self.toast(ToastKind::Err, text);
                false
            }
        }
    }

    fn request_quit(&mut self) {
        // Autosave: every change is already applied and sent to the host, so there is nothing
        // to ask about.
        if self.store.is_dirty() && !self.autosave {
            self.mode = Mode::Confirm(0);
        } else {
            self.quit = true;
        }
    }

    fn key_confirm(&mut self, choice: usize, k: KeyEvent) {
        let next = match k.key {
            Key::Left => (choice + 2) % 3,
            Key::Tab if k.mods.shift => (choice + 2) % 3,
            Key::Right | Key::Tab => (choice + 1) % 3,
            Key::Char('s' | 'S') => return self.confirm_choice(0),
            Key::Char('d' | 'D' | 'n' | 'N') => return self.confirm_choice(1),
            Key::Char('c' | 'C') | Key::Esc => return self.confirm_choice(2),
            Key::Enter | Key::Char(' ') => return self.confirm_choice(choice),
            _ => choice,
        };
        self.mode = Mode::Confirm(next);
    }

    fn confirm_choice(&mut self, choice: usize) {
        match choice {
            0 if self.save() => self.quit = true,
            0 => self.mode = Mode::Confirm(0),
            1 => self.quit = true,
            _ => self.mode = Mode::Browse,
        }
    }

    // ----- search ---------------------------------------------------------------------------

    fn open_search(&mut self) {
        self.mode = Mode::Search(SearchState {
            input: TextInput::default(),
            hits: search(""),
            nav: ListNav::default(),
        });
    }

    fn key_search(&mut self, s: &mut SearchState, k: KeyEvent) -> Next {
        match k.key {
            Key::Esc => return Next::Close,
            Key::Enter => {
                self.jump_to(s);
                return Next::Close;
            }
            Key::Up => s.nav.move_by(-1, s.hits.len()),
            Key::Down => s.nav.move_by(1, s.hits.len()),
            Key::PageUp => s.nav.move_by(-8, s.hits.len()),
            Key::PageDown => s.nav.move_by(8, s.hits.len()),
            _ => {
                if s.input.handle(&k) {
                    s.hits = search(&s.input.text());
                    s.nav = ListNav::default();
                }
            }
        }
        Next::Stay
    }

    /// Selects the highlighted search result in the page.
    fn jump_to(&mut self, s: &SearchState) {
        let Some(hit) = s.hits.get(s.nav.sel) else {
            return;
        };
        let setting = &SETTINGS[hit.index];
        if let Some(cat) = self.cats.iter().position(|c| *c == setting.category) {
            self.cat = cat;
            self.sel = self
                .rows()
                .iter()
                .position(|r| std::ptr::eq(*r, setting))
                .unwrap_or(0);
            self.focus = Focus::Panel;
        }
    }

    // ----- text editing -----------------------------------------------------------------------

    fn key_edit(&mut self, s: &mut EditState, k: KeyEvent) -> Next {
        match k.key {
            Key::Esc => return Next::Close,
            Key::Enter => match self.store.set(s.setting, &s.input.text()) {
                Ok(()) => return Next::Close,
                Err(message) => s.error = Some(message),
            },
            _ => {
                if s.input.handle(&k) {
                    s.error = None;
                }
            }
        }
        Next::Stay
    }

    // ----- theme picker ------------------------------------------------------------------------

    fn open_theme(&mut self) {
        let themes = self.store.themes();
        let current = self.store.config().colors.theme.clone();
        let at = themes.iter().position(|t| t.name == current).unwrap_or(0);
        self.mode = Mode::Theme(ThemeState {
            themes,
            nav: ListNav::at(at),
        });
    }

    fn key_theme(&mut self, s: &mut ThemeState, k: KeyEvent) -> Next {
        let len = s.themes.len();
        match k.key {
            Key::Esc => return Next::Close,
            Key::Enter => {
                self.apply_theme(s);
                return Next::Close;
            }
            Key::Up | Key::Char('k') | Key::Left => s.nav.move_by(-1, len),
            Key::Down | Key::Char('j') | Key::Right => s.nav.move_by(1, len),
            Key::PageUp => s.nav.move_by(-5, len),
            Key::PageDown => s.nav.move_by(5, len),
            Key::Home => s.nav.set(0, len),
            Key::End => s.nav.set(len, len),
            _ => {}
        }
        Next::Stay
    }

    fn apply_theme(&mut self, s: &ThemeState) {
        if let Some(theme) = s.themes.get(s.nav.sel) {
            self.store.apply_theme(&theme.name);
            self.toast(ToastKind::Ok, format!("Theme {} applied", theme.label));
        }
    }

    // ----- colour editor ---------------------------------------------------------------------------

    fn open_color(&mut self, setting: &'static Setting, plain: &str) {
        let c = parse_hex(plain).unwrap_or(Rgb::new(0, 0, 0));
        self.mode = Mode::Color(ColorState {
            setting,
            rgb: [c.r, c.g, c.b],
            hex: TextInput::new(plain),
            field: 0,
        });
    }

    fn key_color(&mut self, s: &mut ColorState, k: KeyEvent) -> Next {
        match k.key {
            Key::Esc => return Next::Close,
            Key::Enter => {
                let text = s.hex_text();
                match self.store.set(s.setting, &text) {
                    Ok(()) => return Next::Close,
                    Err(message) => self.toast(ToastKind::Err, message),
                }
            }
            Key::Tab if !k.mods.shift => s.field = (s.field + 1) % 4,
            Key::Tab => s.field = (s.field + 3) % 4,
            Key::Down => s.field = (s.field + 1).min(3),
            Key::Up => s.field = s.field.saturating_sub(1),
            _ if s.field == 3 => s.edit_hex(&k),
            Key::Left => s.nudge(-1, k.mods.shift),
            Key::Right => s.nudge(1, k.mods.shift),
            Key::PageUp => s.nudge(1, true),
            Key::PageDown => s.nudge(-1, true),
            Key::Home => s.set_channel(0),
            Key::End => s.set_channel(255),
            _ => {}
        }
        Next::Stay
    }

    // ----- font picker ----------------------------------------------------------------------------------

    fn open_font(&mut self, setting: &'static Setting, current: String) {
        self.mode = Mode::Font(FontState {
            setting,
            input: TextInput::default(),
            nav: ListNav::default(),
            current,
        });
    }

    fn key_font(&mut self, s: &mut FontState, k: KeyEvent) -> Next {
        let len = s.items().len();
        match k.key {
            Key::Esc => return Next::Close,
            Key::Enter => return self.pick_font(s),
            Key::Up => s.nav.move_by(-1, len),
            Key::Down => s.nav.move_by(1, len),
            Key::PageUp => s.nav.move_by(-6, len),
            Key::PageDown => s.nav.move_by(6, len),
            _ => {
                if s.input.handle(&k) {
                    s.nav = ListNav::default();
                }
            }
        }
        Next::Stay
    }

    fn pick_font(&mut self, s: &FontState) -> Next {
        let items = s.items();
        let Some(item) = items.get(s.nav.sel) else {
            return Next::Stay;
        };
        let (FontItem::Suggestion(name) | FontItem::Typed(name)) = item;
        match self.store.set(s.setting, name) {
            Ok(()) => Next::Close,
            Err(message) => {
                self.toast(ToastKind::Err, message);
                Next::Stay
            }
        }
    }

    // ----- key capture ------------------------------------------------------------------------------------

    fn key_capture(&mut self, s: &mut CaptureState, k: KeyEvent) -> Next {
        let Some(action) = s.setting.action() else {
            return Next::Close;
        };
        // A chord waiting for confirmation: Enter takes it, Esc gives up, any other key is a
        // new attempt.
        if let Some((chord, _)) = s.pending.take() {
            match k.key {
                Key::Esc => return Next::Close,
                Key::Enter => {
                    self.bind(s.setting, action, chord);
                    return Next::Close;
                }
                _ => {}
            }
        }
        if !k.mods.any() {
            match k.key {
                Key::Esc => return Next::Close,
                Key::Backspace | Key::Delete => {
                    self.store.unbind(action);
                    self.toast(
                        ToastKind::Ok,
                        format!("Shortcut removed: {}", s.setting.label),
                    );
                    return Next::Close;
                }
                _ => {}
            }
        }
        let Some(chord) = k.chord() else {
            self.toast(ToastKind::Warn, "That key cannot be used as a shortcut");
            return Next::Stay;
        };
        match self.store.owner(&chord) {
            Some(owner) if owner != action => {
                s.pending = Some((chord, action_label(&owner)));
                Next::Stay
            }
            _ => {
                self.bind(s.setting, action, chord);
                Next::Close
            }
        }
    }

    fn bind(&mut self, setting: &Setting, action: &str, chord: KeyChord) {
        self.store.bind(action, chord);
        self.toast(
            ToastKind::Ok,
            format!("{}: {}", setting.label, chord_text(&chord)),
        );
    }

    // ----- mouse ---------------------------------------------------------------------------------------------

    fn handle_mouse(&mut self, m: MouseEvent) {
        let hit = self.hits.at(m.col, m.row);
        match m.kind {
            MouseKind::ScrollUp => self.wheel(-1, hit),
            MouseKind::ScrollDown => self.wheel(1, hit),
            MouseKind::Down(Button::Left) => {
                if let Some((rect, hit)) = hit {
                    self.click(hit, rect, m.col);
                }
            }
            MouseKind::Drag(Button::Left) => self.drag_to(hit, m.col),
            MouseKind::Up(_) => self.drag = None,
            MouseKind::Moved => self.hover = Some((m.col, m.row)),
            _ => {}
        }
    }

    /// A drag keeps moving the slider it started on, wherever the pointer is.
    fn drag_to(&mut self, hit: Option<(Rect, Hit)>, col: usize) {
        if let Some(row) = self.drag {
            if let Some(rect) = self.slider_rect(row) {
                self.slide_row(row, rect, col);
            }
        } else if let (Mode::Color(_), Some((rect, Hit::Slider(channel)))) = (&self.mode, hit) {
            self.click_color(Hit::Slider(channel), rect, col);
        }
    }

    fn slider_rect(&self, row: usize) -> Option<Rect> {
        self.hits
            .0
            .iter()
            .find(|(_, h)| *h == Hit::Slider(row))
            .map(|(r, _)| *r)
    }

    fn wheel(&mut self, direction: isize, hit: Option<(Rect, Hit)>) {
        match &mut self.mode {
            Mode::Browse => match hit {
                Some((_, Hit::Category(_))) => {
                    let to = (self.cat as isize + direction).clamp(0, self.cats.len() as isize - 1);
                    self.select_cat(to as usize);
                }
                _ => self.move_sel(direction * WHEEL_ROWS),
            },
            Mode::Search(s) => s.nav.move_by(direction, s.hits.len()),
            Mode::Theme(s) => s.nav.move_by(direction, s.themes.len()),
            Mode::Font(s) => {
                let len = s.items().len();
                s.nav.move_by(direction, len);
            }
            _ => {}
        }
    }

    fn click(&mut self, hit: Hit, rect: Rect, col: usize) {
        match &mut self.mode {
            Mode::Browse => self.click_browse(hit, rect, col),
            Mode::Search(_) => self.click_search(hit),
            Mode::Theme(_) | Mode::Font(_) => self.click_list(hit),
            Mode::Color(_) => self.click_color(hit, rect, col),
            Mode::Confirm(_) => {
                if let Hit::Button(choice) = hit {
                    self.confirm_choice(choice);
                }
            }
            Mode::Profile(s) => {
                let mut s = s.clone();
                if self.click_profile(&mut s, hit) {
                    self.mode = Mode::Profile(s);
                } else {
                    self.mode = Mode::Browse;
                }
            }
            Mode::Help | Mode::Edit(_) | Mode::Capture(_) => {
                if hit == Hit::Backdrop {
                    self.mode = Mode::Browse;
                }
            }
        }
    }

    fn click_browse(&mut self, hit: Hit, rect: Rect, col: usize) {
        match hit {
            Hit::Category(i) => {
                self.select_cat(i);
                self.focus = Focus::Sidebar;
            }
            Hit::Row(i) => {
                self.select_row(i);
                self.focus = Focus::Panel;
            }
            Hit::Revert => self.revert_session(),
            Hit::Control(i) => {
                self.select_row(i);
                self.focus = Focus::Panel;
                self.activate();
            }
            Hit::Slider(i) => {
                self.select_row(i);
                self.focus = Focus::Panel;
                self.drag = Some(i);
                self.slide_row(i, rect, col);
            }
            Hit::Choice(row, option) => {
                self.select_row(row);
                self.focus = Focus::Panel;
                self.pick_option(option);
            }
            _ => {}
        }
    }

    fn pick_option(&mut self, option: usize) {
        let Some(setting) = self.current() else {
            return;
        };
        if let Kind::Choice(options) = setting.kind {
            if let Some((value, _)) = options.get(option) {
                self.apply(setting, value);
            }
        }
    }

    /// Sets the slider of `row` from a column inside its track.
    fn slide_row(&mut self, row: usize, track: Rect, col: usize) {
        let Some(setting) = self.rows().get(row).copied() else {
            return;
        };
        let Some(span) = slider_span(setting) else {
            return;
        };
        let value = span.at_column(col, track.x, track.right() - 1);
        self.apply(setting, &number_text(setting, value));
    }

    fn click_search(&mut self, hit: Hit) {
        let Mode::Search(s) = &mut self.mode else {
            return;
        };
        if let Hit::Item(i) = hit {
            s.nav.set(i, s.hits.len());
            let state = s.clone();
            self.jump_to(&state);
            self.mode = Mode::Browse;
        }
    }

    /// Click in the theme or font list: select, and a second click on the selection applies it.
    fn click_list(&mut self, hit: Hit) {
        let Hit::Item(i) = hit else {
            if let Hit::Button(0) = hit {
                self.press_enter();
            } else if let Hit::Button(1) | Hit::Backdrop = hit {
                self.mode = Mode::Browse;
            }
            return;
        };
        let already = match &mut self.mode {
            Mode::Theme(s) => {
                let was = s.nav.sel == i;
                s.nav.set(i, s.themes.len());
                was
            }
            Mode::Font(s) => {
                let was = s.nav.sel == i;
                let len = s.items().len();
                s.nav.set(i, len);
                was
            }
            _ => false,
        };
        if already {
            self.press_enter();
        }
    }

    fn press_enter(&mut self) {
        self.handle_key(KeyEvent::plain(Key::Enter));
    }

    fn click_color(&mut self, hit: Hit, rect: Rect, col: usize) {
        let Mode::Color(s) = &mut self.mode else {
            return;
        };
        match hit {
            Hit::Slider(channel) => {
                s.field = channel;
                let value = Span {
                    min: 0.0,
                    max: 255.0,
                    step: 1.0,
                    big: 16.0,
                }
                .at_column(col, rect.x, rect.right() - 1);
                s.set_channel(value as u8);
            }
            Hit::Field(f) => s.field = f.min(3),
            Hit::Button(0) => self.press_enter(),
            Hit::Button(_) | Hit::Backdrop => self.mode = Mode::Browse,
            _ => {}
        }
    }
}

impl ColorState {
    pub fn color(&self) -> Rgb {
        Rgb::new(self.rgb[0], self.rgb[1], self.rgb[2])
    }

    /// The hex text normalised to `#rrggbb` when it parses, as typed otherwise.
    pub fn hex_text(&self) -> String {
        let text = self.hex.text();
        let with_hash = if text.starts_with('#') {
            text
        } else {
            format!("#{text}")
        };
        match parse_hex(&with_hash) {
            Some(c) => hex(c),
            None => with_hash,
        }
    }

    fn set_channel(&mut self, value: u8) {
        if self.field < 3 {
            self.rgb[self.field] = value;
            self.hex.set(&hex(self.color()));
        }
    }

    fn nudge(&mut self, direction: i32, big: bool) {
        if self.field < 3 {
            let amount = if big { 16 } else { 1 };
            let value = i32::from(self.rgb[self.field]) + direction * amount;
            self.set_channel(value.clamp(0, 255) as u8);
        }
    }

    fn edit_hex(&mut self, k: &KeyEvent) {
        let typing = matches!(k.key, Key::Char(c) if !c.is_ascii_hexdigit() && c != '#');
        if typing && !k.mods.ctrl {
            return;
        }
        if self.hex.handle(k) {
            if let Some(c) = parse_hex(&self.hex_text()) {
                self.rgb = [c.r, c.g, c.b];
            }
        }
    }
}

impl FontState {
    /// What the list shows: the families matching the typed text, then "use what I typed".
    pub fn items(&self) -> Vec<FontItem> {
        let query = self.input.text();
        let query = query.trim();
        let mut names: Vec<String> = Vec::new();
        if !FONT_SUGGESTIONS.contains(&self.current.as_str()) {
            names.push(self.current.clone());
        }
        names.extend(FONT_SUGGESTIONS.iter().map(|n| n.to_string()));
        let mut scored: Vec<(i32, String)> = names
            .into_iter()
            .filter_map(|name| Some((fuzzy_score(query, &name)?, name)))
            .collect();
        if !query.is_empty() {
            scored.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        }
        let mut items: Vec<FontItem> = scored
            .into_iter()
            .map(|(_, name)| FontItem::Suggestion(name))
            .collect();
        let exact = items
            .iter()
            .any(|i| matches!(i, FontItem::Suggestion(n) if n.eq_ignore_ascii_case(query)));
        if !query.is_empty() && !exact {
            items.push(FontItem::Typed(query.to_string()));
        }
        items
    }
}

/// The slider range of a numeric setting.
pub fn slider_span(setting: &Setting) -> Option<Span> {
    match setting.kind {
        Kind::Int {
            min,
            max,
            step,
            big,
            ..
        } => Some(Span {
            min: min as f64,
            max: max as f64,
            step: step as f64,
            big: big as f64,
        }),
        Kind::Float {
            min,
            max,
            step,
            big,
            ..
        } => Some(Span {
            min,
            max,
            step,
            big,
        }),
        _ => None,
    }
}

/// A slider value as the plain text of its setting.
fn number_text(setting: &Setting, value: f64) -> String {
    match setting.kind {
        Kind::Int { .. } => format!("{}", value.round() as i64),
        _ => format_float(value),
    }
}

/// Portuguese label of an action name, for messages.
pub fn action_label(action: &str) -> String {
    SETTINGS
        .iter()
        .find(|s| s.action() == Some(action))
        .map_or_else(|| action.to_string(), |s| s.label.to_string())
}
