//! Drawing of the main page: header, categories, the settings list with its controls, the
//! description line, the status corner and toasts. Dialogs are drawn in `dialogs.rs` by the
//! same [`Painter`].

use super::app::{slider_span, App, Focus, Hit, Hits, Mode, ToastKind};
use super::layout::{row_step, Layout};
use super::logo;
use super::palette::Ui;
use super::screen::{Buffer, Rect, Style};
use rterm::core::chrome::palette::blend;
use rterm::core::config::{KeyChord, Rgb};
use rterm::core::settings::chords::chord_caps;
use rterm::core::settings::schema::{parse_hex, Apply, Kind, Setting};

/// Everything needed to draw one frame.
pub struct Painter<'a> {
    pub app: &'a App,
    pub ui: Ui,
    pub buf: Buffer,
    pub hits: Hits,
    pub layout: Layout,
}

/// Draws the whole frame and returns the clickable regions.
pub fn draw(app: &App) -> (Buffer, Hits) {
    let ui = app.ui();
    let (w, h) = app.size;
    let Some(layout) = app.layout() else {
        return (too_small(&ui, w, h), Hits::default());
    };
    let mut p = Painter {
        app,
        ui,
        buf: Buffer::new(w, h, ui.bg),
        hits: Hits::default(),
        layout,
    };
    p.page();
    p.dialog();
    p.toast();
    (p.buf, p.hits)
}

fn too_small(ui: &Ui, w: usize, h: usize) -> Buffer {
    let mut buf = Buffer::new(w, h, ui.bg);
    let text = "Make the window larger (60×18 at least)";
    let x = w.saturating_sub(text.chars().count()) / 2;
    buf.text(x, h / 2, text, Style::new(ui.muted));
    buf
}

/// `text` cut to `max` columns with a final `…`.
pub fn ellipsize(text: &str, max: usize) -> String {
    let count = text.chars().count();
    if count <= max {
        return text.to_string();
    }
    let keep: String = text.chars().take(max.saturating_sub(1)).collect();
    format!("{keep}…")
}

/// `text` cut to `max` columns keeping the end, with a leading `…`.
fn ellipsize_start(text: &str, max: usize) -> String {
    let count = text.chars().count();
    if count <= max {
        return text.to_string();
    }
    let tail: String = text.chars().skip(count - max.saturating_sub(1)).collect();
    format!("…{tail}")
}

impl Painter<'_> {
    fn browsing(&self) -> bool {
        matches!(self.app.mode, Mode::Browse | Mode::Edit(_))
    }

    /// Whether the pointer rests on `r`.
    pub(super) fn hot(&self, r: Rect) -> bool {
        self.app
            .hover
            .is_some_and(|(col, row)| r.contains(col, row))
    }

    /// The background of what the pointer rests on, over `base`.
    pub(super) fn hot_bg(&self, base: Rgb) -> Rgb {
        blend(self.ui.hover, base, 150)
    }

    fn page(&mut self) {
        self.header();
        self.banner();
        if self.layout.compact {
            self.tabs();
        } else {
            self.sidebar();
        }
        self.panel();
        self.status();
    }

    // ----- header ---------------------------------------------------------------------------

    fn header(&mut self) {
        let ui = self.ui;
        let r = self.layout.header;
        let path =
            (self.app.shown_path.clone()).unwrap_or_else(|| self.app.path.display().to_string());
        if let Some(size) = self.layout.wordmark {
            if self.app.image_logo && size == logo::Size::Large {
                // The terminal draws the picture over these cells (see `logo_image`).
                self.buf.picture = Some(Rect::new(2, r.y, size.cols(), size.rows()));
            } else {
                logo::paint(&mut self.buf, 2, r.y, size, &ui.forge, ui.bg);
            }
            let x = 2 + size.cols() + 3;
            let room = r.w.saturating_sub(x + 2);
            // The title sits in the middle rows of the wordmark.
            let y = r.y + (size.rows() - 1) / 2;
            self.buf.text(x, y, "Settings", Style::new(ui.fg).bold());
            self.buf.text(
                x,
                y + 1,
                &ellipsize_start(&path, room),
                Style::new(ui.muted),
            );
        } else {
            let mark = Style::new(ui.accent).bold();
            self.buf.text(2, r.y, "▌", mark);
            self.buf.text(3, r.y, "RUSTY", mark);
            self.buf.text(10, r.y, "Settings", Style::new(ui.fg).bold());
            let room = r.w.saturating_sub(22);
            let shown = ellipsize_start(&path, room);
            let x = r.w.saturating_sub(shown.chars().count() + 2);
            self.buf.text(x, r.y, &shown, Style::new(ui.muted));
        }
    }

    fn banner(&mut self) {
        let (Some(r), Some(text)) = (self.layout.banner, self.app.file_warning()) else {
            return;
        };
        let style = Style::new(self.ui.warn);
        self.buf.text(2, r.y, "▲", style);
        let room = r.w.saturating_sub(6);
        self.buf.text(4, r.y, &ellipsize(&text, room), style);
    }

    // ----- navigation -----------------------------------------------------------------------

    fn sidebar(&mut self) {
        let Some(r) = self.layout.sidebar else {
            return;
        };
        let ui = self.ui;
        let focused = self.browsing() && self.app.focus == Focus::Sidebar;
        // The whole column answers the wheel, even between items.
        self.hits.push(r, Hit::Category(self.app.cat));
        let count = self.app.cats.len();
        // The column has no frame: the items sit on the page, with a blank row between them when
        // they fit. The first one is level with the title of the panel.
        let step = if r.h >= 2 * count { 2 } else { 1 };
        for (i, cat) in self.app.cats.iter().enumerate() {
            let y = r.y + i * step;
            let item = Rect::new(r.x + 1, y, r.w - 2, 1);
            let selected = i == self.app.cat;
            let bg = match (selected, focused) {
                (true, true) => ui.selection,
                (true, false) => ui.hover,
                _ if self.browsing() && self.hot(item) => self.hot_bg(ui.bg),
                _ => ui.bg,
            };
            self.buf.tint(item, bg);
            self.hits.push(item, Hit::Category(i));
            if selected {
                self.buf.set(item.x, y, '▌', Style::new(ui.accent).on(bg));
            }
            let glyph = if selected { ui.accent } else { ui.muted };
            self.buf
                .set(item.x + 2, y, cat.glyph(), Style::new(glyph).on(bg));
            let mut label = Style::new(if selected { ui.fg } else { ui.muted });
            if selected {
                label = label.bold();
            }
            self.buf.text(item.x + 4, y, cat.label(), label);
            let modified = self.app.store.modified_count(*cat);
            if modified > 0 {
                let badge = format!("◆{modified}");
                let x = item.right() - badge.chars().count() - 1;
                self.buf.text(x, y, &badge, Style::new(ui.accent));
            }
        }
    }

    /// Narrow layouts: `‹ ◐ Theme & colors ›` and a dot per category.
    fn tabs(&mut self) {
        let Some(r) = self.layout.tabs else {
            return;
        };
        let ui = self.ui;
        let cat = self.app.cats[self.app.cat];
        let last = self.app.cats.len() - 1;
        let arrow = |enabled: bool| Style::new(if enabled { ui.fg } else { ui.border });
        self.buf.text(2, r.y, "‹", arrow(self.app.cat > 0));
        self.hits.push(
            Rect::new(1, r.y, 3, 1),
            Hit::Category(self.app.cat.saturating_sub(1)),
        );
        self.buf
            .text(4, r.y, &cat.glyph().to_string(), Style::new(ui.accent));
        let label_w = self.buf.text(6, r.y, cat.label(), Style::new(ui.fg).bold());
        self.buf
            .text(7 + label_w, r.y, "›", arrow(self.app.cat < last));
        self.hits.push(
            Rect::new(6 + label_w, r.y, 3, 1),
            Hit::Category((self.app.cat + 1).min(last)),
        );
        let dots = self.app.cats.len() * 2;
        let start = r.w.saturating_sub(dots + 1);
        for i in 0..self.app.cats.len() {
            let current = i == self.app.cat;
            let (glyph, color) = if current {
                ('●', ui.accent)
            } else {
                ('○', ui.muted)
            };
            self.buf.set(start + i * 2, r.y, glyph, Style::new(color));
            self.hits
                .push(Rect::new(start + i * 2, r.y, 2, 1), Hit::Category(i));
        }
    }

    // ----- panel ----------------------------------------------------------------------------

    fn panel(&mut self) {
        let ui = self.ui;
        let r = self.layout.panel;
        let searching = matches!(self.app.mode, Mode::Search(_));
        let focused = self.app.focus == Focus::Panel && self.browsing() || searching;
        self.card(r);
        let cat = self.app.cats[self.app.cat];
        let title = if searching { "Search" } else { cat.label() };
        // The title says where the keys go: bright when the panel has the focus.
        let color = if focused { ui.fg } else { ui.muted };
        self.buf
            .text(r.x + 3, r.y, title, Style::new(color).bold().on(ui.panel));
        if let Mode::Search(s) = &self.app.mode {
            self.search_body(s);
            return;
        }
        let rows = self.app.rows();
        let counter = format!(" {}/{} ", self.app.sel + 1, self.app.row_count());
        let x = r.right() - counter.chars().count() - 2;
        self.buf
            .text(x, r.y, &counter, Style::new(ui.muted).on(ui.panel));
        if self.app.on_profiles() {
            return self.profiles_body();
        }
        self.rows(&rows);
        self.description(&rows);
    }

    /// A surface of the panel colour with no outline; its last row is half a row tall.
    fn card(&mut self, r: Rect) {
        let ui = self.ui;
        self.buf.fill(r, ui.panel);
        let edge = Style::new(ui.panel).on(ui.bg);
        self.buf.hline(r.x, r.bottom() - 1, r.w, '▀', edge);
    }

    fn rows(&mut self, rows: &[&'static Setting]) {
        let list = self.layout.list;
        let step = row_step(list.h, rows.len());
        let visible = list.h.min(rows.len().saturating_sub(self.app.scroll));
        let shown = if step == 2 { rows.len() } else { visible };
        for k in 0..shown {
            let index = self.app.scroll + k;
            self.row(index, rows[index], list.y + k * step);
        }
        self.scrollbar(rows.len());
    }

    pub(super) fn scrollbar(&mut self, total: usize) {
        let list = self.layout.list;
        if total <= list.h {
            return;
        }
        let x = self.layout.panel.right() - 1;
        let thumb = (list.h * list.h / total).max(1);
        let travel = list.h - thumb;
        let max_scroll = total - list.h;
        let top = list.y + travel * self.app.scroll / max_scroll.max(1);
        for y in top..top + thumb {
            self.buf
                .set(x, y, '┃', Style::new(self.ui.muted).on(self.ui.panel));
        }
    }

    /// The background and the selection mark of row `index` of the list, drawn on `y`; the
    /// right part of the row activates it when clicked. Returns the background.
    pub(super) fn list_row(&mut self, index: usize, y: usize) -> Rgb {
        let ui = self.ui;
        let list = self.layout.list;
        let selected = index == self.app.sel;
        let focused = selected && self.app.focus == Focus::Panel && self.browsing();
        let row = Rect::new(list.x, y, list.w, 1);
        let bg = match (selected, focused) {
            (true, true) => ui.selection,
            (true, false) => ui.hover,
            _ if self.browsing() && self.hot(row) => self.hot_bg(ui.panel),
            _ => ui.panel,
        };
        self.buf.tint(row, bg);
        self.hits.push(row, Hit::Row(index));
        if selected {
            self.buf.set(row.x, y, '▌', Style::new(ui.accent).on(bg));
        }
        let (ctrl_x, ctrl_w) = self.control_span();
        self.hits
            .push(Rect::new(ctrl_x, y, ctrl_w, 1), Hit::Control(index));
        bg
    }

    /// Where the controls of the list's rows start and how wide they are.
    fn control_span(&self) -> (usize, usize) {
        let list = self.layout.list;
        let w = (list.w * 45 / 100).clamp(24, 38);
        (list.right() - w - 1, w)
    }

    fn row(&mut self, index: usize, setting: &'static Setting, y: usize) {
        let ui = self.ui;
        let list = self.layout.list;
        let selected = index == self.app.sel;
        let bg = self.list_row(index, y);
        let row = Rect::new(list.x, y, list.w, 1);
        if self.app.store.is_modified(setting) {
            self.buf
                .set(row.x + 2, y, '◆', Style::new(ui.accent).on(bg));
        }
        let (ctrl_x, ctrl_w) = self.control_span();
        let label_w = ctrl_x.saturating_sub(row.x + 5);
        let mut label = Style::new(ui.fg);
        if selected {
            label = label.bold();
        }
        let used = self
            .buf
            .text(row.x + 4, y, &ellipsize(setting.label, label_w), label);
        // A setting that takes effect later says when, next to its name.
        if setting.apply != Apply::Live {
            let chip = format!("· {}", setting.apply.label());
            let x = row.x + 4 + used + 2;
            if x + chip.chars().count() < ctrl_x {
                self.buf
                    .text(x, y, &chip, Style::new(ui.muted).italic().on(bg));
            }
        }
        self.control(index, setting, Rect::new(ctrl_x, y, ctrl_w, 1), bg);
    }

    /// The line under the list: the description of the focused setting.
    fn description(&mut self, rows: &[&'static Setting]) {
        let ui = self.ui;
        let text = match &self.app.mode {
            Mode::Edit(e) if e.error.is_some() => {
                let message = e.error.clone().unwrap_or_default();
                Some((message, ui.err))
            }
            _ if self.app.focus == Focus::Panel => rows
                .get(self.app.sel)
                .map(|s| (s.help.to_string(), ui.muted)),
            _ => None,
        };
        let (text, color) = text.unwrap_or((String::new(), ui.muted));
        self.detail_line(&text, color);
    }

    /// A thin rule under the list, short of the edges of the panel.
    pub(super) fn detail_rule(&mut self) {
        let d = self.layout.detail;
        let line = Style::new(self.ui.border).on(self.ui.panel);
        self.buf
            .hline(d.x + 2, d.y, d.w.saturating_sub(4), '─', line);
    }

    /// The rule under the list and one line of text below it.
    pub(super) fn detail_line(&mut self, text: &str, color: Rgb) {
        let ui = self.ui;
        let d = self.layout.detail;
        self.detail_rule();
        let room = d.w.saturating_sub(4);
        self.buf.text(
            d.x + 2,
            d.y + 1,
            &ellipsize(text, room),
            Style::new(color).on(ui.panel),
        );
    }

    // ----- controls ---------------------------------------------------------------------------

    fn control(&mut self, row: usize, setting: &'static Setting, r: Rect, bg: Rgb) {
        if let Mode::Edit(e) = &self.app.mode {
            if std::ptr::eq(e.setting, setting) {
                self.edit_field(r, &e.input, bg);
                return;
            }
        }
        let plain = self.app.store.plain(setting);
        match setting.kind {
            Kind::Bool => self.toggle(r, plain == "true", bg),
            Kind::Int { .. } | Kind::Float { .. } => self.slider(row, setting, r, &plain, bg),
            Kind::Choice(options) => self.choice(row, options, r, &plain, bg),
            Kind::Color => self.swatch(r, &plain, bg),
            Kind::Theme => self.theme_value(r, &plain, bg),
            Kind::Font => {
                let text = ellipsize(&plain, r.w.saturating_sub(2));
                self.buf.text(r.x, r.y, &text, Style::new(self.ui.fg));
                let used = text.chars().count();
                self.buf
                    .text(r.x + used + 1, r.y, "▾", Style::new(self.ui.muted));
            }
            Kind::Chord { .. } => self.keycaps(r, setting, bg),
            Kind::Text => {
                let text = ellipsize(&plain, r.w);
                self.buf.text(r.x, r.y, &text, Style::new(self.ui.fg));
            }
        }
    }

    /// A switch: the knob at the right end of an accent pill when on, at the left end of a grey
    /// one when off.
    fn toggle(&mut self, r: Rect, on: bool, bg: Rgb) {
        let ui = self.ui;
        let (pill, knob, word) = if on {
            ("   ● ", Style::new(ui.on_accent).on(ui.accent), "On")
        } else {
            (
                " ●   ",
                Style::new(ui.muted).on(blend(ui.fg, bg, 30)),
                "Off",
            )
        };
        self.buf.text(r.x, r.y, pill, knob.bold());
        let text = Style::new(if on { ui.fg } else { ui.muted });
        self.buf.text(r.x + 7, r.y, word, text);
    }

    /// `━━━━●────  12 pt`.
    fn slider(&mut self, row: usize, setting: &Setting, r: Rect, plain: &str, bg: Rgb) {
        let ui = self.ui;
        let Some(span) = slider_span(setting) else {
            return;
        };
        let value = plain.parse::<f64>().unwrap_or(span.min);
        let widest = setting.display(&format!("{}", span.max));
        let track = r.w.saturating_sub(widest.chars().count() + 2).clamp(6, 16);
        let knob = (span.fraction(value) * (track - 1) as f64).round() as usize;
        let rest = blend(ui.muted, bg, 90);
        for i in 0..track {
            let (ch, color) = match i.cmp(&knob) {
                std::cmp::Ordering::Less => ('━', ui.accent),
                std::cmp::Ordering::Equal => ('●', ui.accent),
                std::cmp::Ordering::Greater => ('─', rest),
            };
            let mut style = Style::new(color).on(bg);
            if ch == '●' {
                style = style.bold();
            }
            self.buf.set(r.x + i, r.y, ch, style);
        }
        self.hits
            .push(Rect::new(r.x, r.y, track, 1), Hit::Slider(row));
        let shown = setting.display(plain);
        self.buf
            .text(r.x + track + 2, r.y, &shown, Style::new(ui.fg).bold());
    }

    /// Segmented control; falls back to `‹ Block ›` when the chips do not fit.
    fn choice(&mut self, row: usize, options: &[(&str, &str)], r: Rect, plain: &str, bg: Rgb) {
        let ui = self.ui;
        let needed: usize = options.iter().map(|(_, l)| l.chars().count() + 3).sum();
        if needed > r.w {
            let label = options
                .iter()
                .find(|(v, _)| *v == plain)
                .map_or(plain, |(_, l)| l);
            self.buf
                .text(r.x, r.y, &format!("‹ {label} ›"), Style::new(ui.fg));
            return;
        }
        let chip = blend(ui.fg, bg, 30);
        let mut x = r.x;
        for (i, (value, label)) in options.iter().enumerate() {
            let on = *value == plain;
            let text = format!(" {label} ");
            let style = if on {
                Style::new(ui.on_accent).on(ui.accent).bold()
            } else {
                Style::new(ui.muted).on(chip)
            };
            let used = self.buf.text(x, r.y, &text, style);
            self.hits
                .push(Rect::new(x, r.y, used, 1), Hit::Choice(row, i));
            x += used + 1;
        }
    }

    /// `▐████▌ #e8743b`.
    fn swatch(&mut self, r: Rect, plain: &str, bg: Rgb) {
        let ui = self.ui;
        let color = parse_hex(plain).unwrap_or(Rgb::new(0, 0, 0));
        self.buf.text(r.x, r.y, "▐████▌", Style::new(color).on(bg));
        self.buf.text(r.x + 7, r.y, plain, Style::new(ui.fg));
    }

    fn theme_value(&mut self, r: Rect, name: &str, bg: Rgb) {
        let ui = self.ui;
        let themes = self.app.store.themes();
        let found = themes.iter().find(|t| t.name == name);
        let label = found.map_or(name, |t| t.label.as_str());
        let shown = ellipsize(label, r.w.saturating_sub(11));
        let used = self.buf.text(r.x, r.y, &shown, Style::new(ui.fg));
        if let Some(t) = found {
            let strip = [
                t.background,
                t.foreground,
                t.ansi[1],
                t.ansi[2],
                t.ansi[3],
                t.ansi[4],
                t.ansi[5],
                t.ansi[6],
            ];
            let x = r.x + used + 2;
            for (i, color) in strip.iter().enumerate() {
                self.buf.set(x + i, r.y, '█', Style::new(*color).on(bg));
            }
        }
    }

    fn keycaps(&mut self, r: Rect, setting: &Setting, bg: Rgb) {
        let ui = self.ui;
        let chords: Vec<KeyChord> = setting
            .action()
            .map(|a| self.app.store.bindings(a))
            .unwrap_or_default();
        let Some(chord) = chords.first() else {
            self.buf
                .text(r.x, r.y, "unbound", Style::new(ui.muted).italic());
            return;
        };
        let chip = blend(ui.fg, bg, 30);
        let mut x = r.x;
        for cap in chord_caps(chord) {
            let text = format!(" {cap} ");
            let width = text.chars().count();
            if x + width > r.right() {
                break;
            }
            x += self.buf.text(x, r.y, &text, Style::new(ui.fg).on(chip)) + 1;
        }
        if chords.len() > 1 {
            let more = format!("+{}", chords.len() - 1);
            self.buf.text(x, r.y, &more, Style::new(ui.muted));
        }
    }

    /// The text field of an inline edit, with a block caret.
    pub(super) fn edit_field(&mut self, r: Rect, input: &super::widgets::TextInput, _bg: Rgb) {
        let ui = self.ui;
        let field = Rect::new(r.x, r.y, r.w, 1);
        self.buf.tint(field, ui.hover);
        let (text, caret) = input.window(r.w.saturating_sub(2));
        self.buf
            .text(r.x + 1, r.y, &text, Style::new(ui.fg).on(ui.hover));
        let at = r.x + 1 + caret;
        let under = text.chars().nth(caret).unwrap_or(' ');
        self.buf
            .set(at, r.y, under, Style::new(ui.on_accent).on(ui.accent));
    }

    // ----- status corner and toast --------------------------------------------------------------

    fn status(&mut self) {
        let ui = self.ui;
        let r = self.layout.status;
        let help = "? help";
        let mut x = r.right().saturating_sub(help.chars().count() + 2);
        self.buf.text(x, r.y, help, Style::new(ui.muted));
        if self.app.autosave {
            // Changes are applied and saved as they are made; F5 goes back to the opening text.
            let hint = "F5 revert session";
            x = x.saturating_sub(hint.chars().count() + 3);
            self.buf.text(x, r.y, hint, Style::new(ui.muted));
            self.hits
                .push(Rect::new(x, r.y, hint.chars().count(), 1), Hit::Revert);
        } else if self.app.store.is_dirty() {
            let text = "● unsaved";
            x = x.saturating_sub(text.chars().count() + 2);
            self.buf.text(x, r.y, text, Style::new(ui.accent));
        }
        if self.layout.banner.is_none() {
            if let Some(warning) = self.app.file_warning() {
                let room = x.saturating_sub(4);
                self.buf
                    .text(2, r.y, &ellipsize(&warning, room), Style::new(ui.warn));
            }
        }
    }

    fn toast(&mut self) {
        let Some(toast) = &self.app.toast else {
            return;
        };
        let ui = self.ui;
        let (w, h) = (self.buf.w, self.buf.h);
        let color = match toast.kind {
            ToastKind::Ok => ui.ok,
            ToastKind::Warn => ui.warn,
            ToastKind::Err => ui.err,
        };
        let text = ellipsize(&toast.text, w.saturating_sub(10).min(70));
        let width = text.chars().count() + 4;
        let r = Rect::new(w - width - 2, h - 5, width, 3);
        // A raised surface with a bar of the colour of the message on its left edge.
        self.buf.fill(r, ui.hover);
        for y in r.y..r.bottom() {
            self.buf.set(r.x, y, '▌', Style::new(color).on(ui.hover));
        }
        self.buf
            .text(r.x + 2, r.y + 1, &text, Style::new(ui.fg).on(ui.hover));
    }
}
