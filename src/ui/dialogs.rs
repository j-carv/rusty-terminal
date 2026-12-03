//! Dialogs and the search page: theme picker with live preview, colour editor, font picker,
//! shortcut capture, quit confirmation and the key list.

use super::app::{
    CaptureState, ColorState, FontItem, FontState, Hit, Mode, SearchState, ThemeState,
};
use super::screen::{Rect, Style};
use super::view::{ellipsize, Painter};
use rterm::core::chrome::palette::blend;
use rterm::core::config::Rgb;
use rterm::core::settings::chords::chord_caps;
use rterm::core::settings::schema::SETTINGS;
use rterm::core::settings::store::ThemeEntry;

/// Width of the theme list inside the theme dialog.
const THEME_LIST_W: usize = 28;

/// A dialog of `w` x `h` centred on a screen of `size`, shrunk to fit.
pub fn centered(size: (usize, usize), w: usize, h: usize) -> Rect {
    let w = w.min(size.0.saturating_sub(2)).max(1);
    let h = h.min(size.1.saturating_sub(2)).max(1);
    Rect::new((size.0 - w) / 2, (size.1 - h) / 2, w, h)
}

pub fn theme_dialog(size: (usize, usize)) -> Rect {
    centered(size, 78, 22)
}

/// Theme rows visible at once.
pub fn theme_visible(size: (usize, usize)) -> usize {
    theme_dialog(size).h.saturating_sub(5).max(1)
}

pub fn font_dialog(size: (usize, usize)) -> Rect {
    centered(size, 46, 20)
}

/// Font rows visible at once.
pub fn font_visible(size: (usize, usize)) -> usize {
    font_dialog(size).h.saturating_sub(5).max(1)
}

impl Painter<'_> {
    /// Draws the dialog of the current mode, if any, over a dimmed page.
    pub fn dialog(&mut self) {
        if matches!(
            self.app.mode,
            Mode::Browse | Mode::Edit(_) | Mode::Search(_)
        ) {
            return;
        }
        let (color, alpha) = self.ui.scrim;
        // A picture cannot be dimmed or sit under a dialog: the header goes blank instead.
        self.buf.picture = None;
        self.buf.dim(color, alpha);
        let all = Rect::new(0, 0, self.buf.w, self.buf.h);
        self.hits.push(all, Hit::Backdrop);
        match &self.app.mode {
            Mode::Theme(s) => self.theme_dialog(s),
            Mode::Color(s) => self.color_dialog(s),
            Mode::Font(s) => self.font_dialog(s),
            Mode::Capture(s) => self.capture_dialog(s),
            Mode::Profile(s) => self.profile_dialog(s),
            Mode::Confirm(choice) => self.confirm_dialog(*choice),
            Mode::Help => self.help_dialog(),
            Mode::Browse | Mode::Edit(_) | Mode::Search(_) => {}
        }
    }

    /// The box of a dialog with its title in the top border. Returns the rectangle.
    pub(super) fn frame(&mut self, r: Rect, title: &str) -> Rect {
        let ui = self.ui;
        self.buf.rounded_box(r, ui.accent, ui.panel);
        self.hits.push(r, Hit::Dialog);
        let line = Style::new(ui.accent).on(ui.panel);
        self.buf.set(r.x + 2, r.y, ' ', line);
        let shown = ellipsize(title, r.w.saturating_sub(8));
        let used = self
            .buf
            .text(r.x + 3, r.y, &shown, Style::new(ui.fg).bold().on(ui.panel));
        self.buf.set(r.x + 3 + used, r.y, ' ', line);
        r
    }

    /// Buttons right-aligned on `y`; `selected` is drawn in the accent colour.
    pub(super) fn buttons(&mut self, r: Rect, y: usize, labels: &[&str], selected: usize) {
        let ui = self.ui;
        let total: usize = labels.iter().map(|l| l.chars().count() + 4).sum::<usize>()
            + labels.len().saturating_sub(1);
        let mut x = (r.right() - 2).saturating_sub(total).max(r.x + 1);
        for (i, label) in labels.iter().enumerate() {
            let text = format!("  {label}  ");
            let style = if i == selected {
                Style::new(ui.on_accent).on(ui.accent).bold()
            } else {
                Style::new(ui.fg).on(blend(ui.fg, ui.panel, 30))
            };
            let used = self.buf.text(x, y, &text, style);
            self.hits.push(Rect::new(x, y, used, 1), Hit::Button(i));
            x += used + 1;
        }
    }

    // ----- confirm ------------------------------------------------------------------------------

    fn confirm_dialog(&mut self, choice: usize) {
        let ui = self.ui;
        let r = self.frame(
            super::dialogs::centered((self.buf.w, self.buf.h), 48, 7),
            "Unsaved changes",
        );
        self.buf.text(
            r.x + 3,
            r.y + 2,
            "Save your changes before quitting?",
            Style::new(ui.fg).on(ui.panel),
        );
        self.buttons(r, r.y + 4, &["Save", "Discard", "Cancel"], choice);
    }

    // ----- shortcut capture ------------------------------------------------------------------------

    fn capture_dialog(&mut self, s: &CaptureState) {
        let ui = self.ui;
        let title = format!("Shortcut — {}", s.setting.label);
        let r = self.frame(centered((self.buf.w, self.buf.h), 52, 9), &title);
        let mid = |text: &str| r.x + (r.w.saturating_sub(text.chars().count())) / 2;
        match &s.pending {
            None => {
                let prompt = "Press the shortcut…";
                self.buf.text(
                    mid(prompt),
                    r.y + 3,
                    prompt,
                    Style::new(ui.fg).bold().on(ui.panel),
                );
                let note = "Esc cancels";
                self.buf
                    .text(mid(note), r.y + 5, note, Style::new(ui.muted).on(ui.panel));
            }
            Some((chord, owner)) => {
                let caps = chord_caps(chord);
                let width: usize = caps.iter().map(|c| c.chars().count() + 3).sum::<usize>() - 1;
                let mut x = r.x + r.w.saturating_sub(width) / 2;
                let chip = blend(ui.fg, ui.panel, 30);
                for cap in &caps {
                    x += self
                        .buf
                        .text(x, r.y + 3, &format!(" {cap} "), Style::new(ui.fg).on(chip))
                        + 1;
                }
                let taken = format!("Already used by “{owner}”");
                self.buf.text(
                    mid(&taken),
                    r.y + 5,
                    &taken,
                    Style::new(ui.warn).on(ui.panel),
                );
                let note = "Enter replaces · Esc cancels";
                self.buf
                    .text(mid(note), r.y + 6, note, Style::new(ui.muted).on(ui.panel));
            }
        }
    }

    // ----- colour editor -----------------------------------------------------------------------------

    fn color_dialog(&mut self, s: &ColorState) {
        let ui = self.ui;
        let title = format!("Color — {}", s.setting.label);
        let r = self.frame(centered((self.buf.w, self.buf.h), 50, 14), &title);
        let color = s.color();
        // A large swatch and the hex field next to it.
        let swatch = Rect::new(r.x + 3, r.y + 2, 14, 3);
        self.buf.fill(swatch, color);
        let field = Rect::new(r.x + 20, r.y + 3, r.w - 24, 1);
        let focused = s.field == 3;
        self.buf
            .tint(field, if focused { ui.selection } else { ui.hover });
        let bg = if focused { ui.selection } else { ui.hover };
        let (text, caret) = s.hex.window(field.w.saturating_sub(2));
        self.buf
            .text(field.x + 1, field.y, &text, Style::new(ui.fg).on(bg));
        if focused {
            let under = text.chars().nth(caret).unwrap_or(' ');
            self.buf.set(
                field.x + 1 + caret,
                field.y,
                under,
                Style::new(ui.on_accent).on(ui.accent),
            );
        }
        self.hits.push(field, Hit::Field(3));
        for (channel, name) in ["R", "G", "B"].iter().enumerate() {
            self.channel_row(r, s, channel, name);
        }
        self.buttons(r, r.bottom() - 2, &["Apply", "Cancel"], 0);
    }

    /// One `R  ━━●━━━  232` row: the track is a gradient of that channel.
    fn channel_row(&mut self, r: Rect, s: &ColorState, channel: usize, name: &str) {
        let ui = self.ui;
        let y = r.y + 6 + channel;
        let on = s.field == channel;
        if on {
            self.buf
                .text(r.x + 2, y, "▸", Style::new(ui.accent).on(ui.panel));
        }
        let label = if on {
            Style::new(ui.accent).bold()
        } else {
            Style::new(ui.muted)
        };
        self.buf.text(r.x + 4, y, name, label);
        let track = Rect::new(r.x + 7, y, r.w.saturating_sub(7 + 8), 1);
        let knob = usize::from(s.rgb[channel]) * (track.w - 1) / 255;
        for i in 0..track.w {
            let mut rgb = s.rgb;
            rgb[channel] = (i * 255 / (track.w - 1)) as u8;
            let tone = Rgb::new(rgb[0], rgb[1], rgb[2]);
            let (ch, style) = if i == knob {
                ('●', Style::new(ui.fg).bold().on(ui.panel))
            } else {
                ('━', Style::new(tone).on(ui.panel))
            };
            self.buf.set(track.x + i, y, ch, style);
        }
        self.hits.push(track, Hit::Slider(channel));
        let value = format!("{:>3}", s.rgb[channel]);
        self.buf
            .text(track.right() + 2, y, &value, Style::new(ui.fg).on(ui.panel));
    }

    // ----- font picker ----------------------------------------------------------------------------------

    fn font_dialog(&mut self, s: &FontState) {
        let ui = self.ui;
        let title = format!("Font — {}", s.setting.label);
        let r = self.frame(font_dialog((self.buf.w, self.buf.h)), &title);
        let field = Rect::new(r.x + 2, r.y + 1, r.w - 4, 1);
        self.buf.tint(field, ui.hover);
        if s.input.is_empty() {
            self.buf.text(
                field.x + 2,
                field.y,
                "Type to filter or enter a name",
                Style::new(ui.muted).on(ui.hover),
            );
            self.buf.set(
                field.x + 1,
                field.y,
                ' ',
                Style::new(ui.on_accent).on(ui.accent),
            );
        } else {
            let (text, caret) = s.input.window(field.w.saturating_sub(2));
            self.buf
                .text(field.x + 1, field.y, &text, Style::new(ui.fg).on(ui.hover));
            let under = text.chars().nth(caret).unwrap_or(' ');
            self.buf.set(
                field.x + 1 + caret,
                field.y,
                under,
                Style::new(ui.on_accent).on(ui.accent),
            );
        }
        let items = s.items();
        let area = Rect::new(r.x + 1, r.y + 3, r.w - 2, r.h.saturating_sub(4));
        for k in 0..area.h.min(items.len().saturating_sub(s.nav.offset)) {
            let index = s.nav.offset + k;
            let selected = index == s.nav.sel;
            let row = Rect::new(area.x, area.y + k, area.w, 1);
            let bg = if selected { ui.selection } else { ui.panel };
            self.buf.tint(row, bg);
            if selected {
                self.buf
                    .set(row.x, row.y, '▌', Style::new(ui.accent).on(bg));
            }
            let (text, current) = match &items[index] {
                FontItem::Suggestion(name) => (name.clone(), *name == s.current),
                FontItem::Typed(name) => (format!("Use “{name}”"), false),
            };
            if current {
                self.buf
                    .set(row.x + 2, row.y, '●', Style::new(ui.accent).on(bg));
            }
            let shown = ellipsize(&text, row.w.saturating_sub(6));
            self.buf
                .text(row.x + 4, row.y, &shown, Style::new(ui.fg).on(bg));
            self.hits.push(row, Hit::Item(index));
        }
    }

    // ----- theme picker ------------------------------------------------------------------------------------

    fn theme_dialog(&mut self, s: &ThemeState) {
        let ui = self.ui;
        let r = self.frame(theme_dialog((self.buf.w, self.buf.h)), "Theme");
        let current = self.app.store.config().colors.theme.clone();
        let visible = r.h.saturating_sub(5).max(1);
        let list = Rect::new(r.x + 1, r.y + 2, THEME_LIST_W, visible);
        for k in 0..visible.min(s.themes.len().saturating_sub(s.nav.offset)) {
            let index = s.nav.offset + k;
            let theme = &s.themes[index];
            let selected = index == s.nav.sel;
            let row = Rect::new(list.x, list.y + k, list.w, 1);
            let bg = if selected { ui.selection } else { ui.panel };
            self.buf.tint(row, bg);
            if selected {
                self.buf
                    .set(row.x, row.y, '▌', Style::new(ui.accent).on(bg));
            }
            if theme.name == current {
                self.buf
                    .set(row.x + 2, row.y, '●', Style::new(ui.accent).on(bg));
            }
            let label = ellipsize(&theme.label, row.w.saturating_sub(12));
            let mut style = Style::new(ui.fg).on(bg);
            if selected {
                style = style.bold();
            }
            self.buf.text(row.x + 4, row.y, &label, style);
            for (i, c) in theme.ansi[1..=6].iter().enumerate() {
                let x = row.right() - 7 + i;
                self.buf.set(x, row.y, '█', Style::new(*c).on(bg));
            }
            self.hits.push(row, Hit::Item(index));
        }
        let divider = r.x + 1 + THEME_LIST_W;
        let line = Style::new(ui.border).on(ui.panel);
        for y in r.y + 1..r.bottom() - 1 {
            self.buf.set(divider, y, '│', line);
        }
        if let Some(theme) = s.themes.get(s.nav.sel) {
            let area = Rect::new(
                divider + 2,
                r.y + 2,
                r.right().saturating_sub(divider + 4),
                r.h.saturating_sub(5),
            );
            self.preview(area, theme);
        }
        self.buttons(r, r.bottom() - 2, &["Apply", "Cancel"], 0);
    }

    /// A fake terminal session painted with the colours of `theme`.
    fn preview(&mut self, area: Rect, t: &ThemeEntry) {
        self.buf.fill(area, t.background);
        type Line = Vec<(String, Style)>;
        let plain = Style::new(t.foreground).on(t.background);
        let color = |i: usize| Style::new(t.ansi[i]).on(t.background);
        let part = |text: &str, style: Style| (text.to_string(), style);
        let prompt = |command: &str| -> Line {
            vec![
                part("~/rusty", color(4).bold()),
                part(" $ ", color(2)),
                part(command, plain),
            ]
        };
        let mut lines: Vec<Line> = vec![
            Vec::new(),
            prompt("ls -la"),
            vec![part("drwxr-xr-x  ", plain), part("src/", color(4).bold())],
            vec![part("-rwxr-xr-x  ", plain), part("rusty.exe", color(2))],
            vec![part("-rw-r--r--  ", plain), part("config.ini", plain)],
            vec![part("-rw-r--r--  ", plain), part("crash.log", color(1))],
        ];
        if area.h >= 14 {
            lines.push(prompt("git status"));
            lines.push(vec![
                part("  modified:", color(1)),
                part(" src/main.rs", plain),
            ]);
            lines.push(vec![
                part("  new file:", color(2)),
                part(" README.md", plain),
            ]);
        }
        lines.push(Vec::new());
        lines.push(vec![
            part(" selected text ", Style::new(t.foreground).on(t.selection)),
            part(" ", plain),
            part(" ", Style::new(t.background).on(t.cursor)),
        ]);
        lines.push(Vec::new());
        for base in [0usize, 8] {
            lines.push((base..base + 8).map(|i| part("██ ", color(i))).collect());
        }
        for (i, parts) in lines.iter().enumerate() {
            let mut x = area.x + 2;
            for (text, style) in parts {
                x += self.buf.text_in(area, x, area.y + i, text, *style);
            }
        }
    }

    // ----- help ----------------------------------------------------------------------------------------------

    fn help_dialog(&mut self) {
        let ui = self.ui;
        const KEYS: [(&str, &str); 12] = [
            ("↑ ↓   j k", "Move"),
            ("← →   h l", "Adjust, or switch list"),
            ("Shift ← →", "Adjust in big steps"),
            ("Tab", "Switch sidebar and list"),
            ("Enter  Space", "Edit or toggle"),
            ("Backspace", "Reset to default"),
            ("/", "Search all settings"),
            ("1 – 0", "Jump to a category"),
            ("Ctrl+S", "Save"),
            ("Esc  q", "Quit"),
            ("?  F1", "This list"),
            ("Mouse", "Click, drag sliders, wheel"),
        ];
        let size = (self.buf.w, self.buf.h);
        let r = self.frame(centered(size, 54, KEYS.len() + 4), "Keyboard");
        for (i, (keys, what)) in KEYS.iter().enumerate() {
            let y = r.y + 2 + i;
            if y >= r.bottom() - 1 {
                break;
            }
            self.buf
                .text(r.x + 3, y, keys, Style::new(ui.fg).bold().on(ui.panel));
            self.buf
                .text(r.x + 19, y, what, Style::new(ui.muted).on(ui.panel));
        }
    }

    // ----- search page -------------------------------------------------------------------------------------------

    /// The inside of the main panel while searching: the query and the results.
    pub fn search_body(&mut self, s: &SearchState) {
        let ui = self.ui;
        let list = self.layout.list;
        self.buf
            .text(list.x + 2, list.y, "/", Style::new(ui.accent).bold());
        let (text, caret) = s.input.window(list.w.saturating_sub(8));
        self.buf.text(list.x + 4, list.y, &text, Style::new(ui.fg));
        let under = text.chars().nth(caret).unwrap_or(' ');
        self.buf.set(
            list.x + 4 + caret,
            list.y,
            under,
            Style::new(ui.on_accent).on(ui.accent),
        );
        let count = format!("{} found", s.hits.len());
        let x = list.right().saturating_sub(count.chars().count() + 1);
        self.buf.text(x, list.y, &count, Style::new(ui.muted));
        let area = Rect::new(list.x, list.y + 2, list.w, list.h.saturating_sub(2));
        if s.hits.is_empty() {
            self.buf.text(
                area.x + 4,
                area.y,
                "No matching settings",
                Style::new(ui.muted),
            );
        }
        for k in 0..area.h.min(s.hits.len().saturating_sub(s.nav.offset)) {
            self.search_row(area, s, s.nav.offset + k, area.y + k);
        }
        self.search_description(s);
    }

    fn search_row(&mut self, area: Rect, s: &SearchState, index: usize, y: usize) {
        let ui = self.ui;
        let hit = &s.hits[index];
        let setting = &SETTINGS[hit.index];
        let selected = index == s.nav.sel;
        let bg = if selected { ui.selection } else { ui.panel };
        let row = Rect::new(area.x, y, area.w, 1);
        self.buf.tint(row, bg);
        if selected {
            self.buf.set(row.x, y, '▌', Style::new(ui.accent).on(bg));
        }
        for (i, ch) in setting.label.chars().enumerate() {
            let marked = hit.label_marks.contains(&i);
            let style = if marked {
                Style::new(ui.accent).bold()
            } else {
                Style::new(ui.fg)
            };
            self.buf.set(row.x + 4 + i, y, ch, style);
        }
        let category = setting.category.label();
        let x = row.right().saturating_sub(category.chars().count() + 2);
        self.buf.text(x, y, category, Style::new(ui.muted));
        self.hits.push(row, Hit::Item(index));
    }

    fn search_description(&mut self, s: &SearchState) {
        let ui = self.ui;
        let d = self.layout.detail;
        let line = Style::new(ui.border).on(ui.panel);
        self.buf.set(d.x, d.y, '├', line);
        self.buf.hline(d.x + 1, d.y, d.w - 2, '─', line);
        self.buf.set(d.right() - 1, d.y, '┤', line);
        if let Some(hit) = s.hits.get(s.nav.sel) {
            let help = SETTINGS[hit.index].help;
            let text = ellipsize(help, d.w.saturating_sub(4));
            self.buf
                .text(d.x + 2, d.y + 1, &text, Style::new(ui.muted).on(ui.panel));
        }
    }
}
