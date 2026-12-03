//! Live reload of the config file (a child module of `window`, so it shares the state).
//!
//! A watcher thread (`platform/watch.rs`) posts `WM_CONFIG` after the config directory has been
//! quiet for a moment. The file is read again, compared with the text applied last (any other
//! file in the directory also wakes the watcher), and handed to `config::reload`: a file with
//! errors keeps the previous config and logs every diagnostic to stderr; a good one is
//! applied at once: theme, chrome colours, font, padding, icon, cursor style, scrollback
//! limit, key bindings and the mouse and clipboard settings (those are read from the config
//! on use). The shell program is not restarted.

use super::{default_cursor_sequence, frame, Outcome, State};
use crate::core::config::{self, Action, Config, ConfigError};
use crate::platform::pty;
use crate::sys::user32 as u32api;

/// Whether a change of config needs the cells laid out again: a font (its size sets the cell) or
/// the padding. Colours, cursor, bindings and the like only repaint.
fn needs_relayout(old: &Config, new: &Config) -> bool {
    old.font != new.font || old.window.padding != new.window.padding
}

impl State {
    /// `WM_CONFIG`: the config directory changed.
    pub(super) fn on_config_changed(&mut self) -> Outcome {
        let Some(path) = self.config_path.clone() else {
            return Outcome::handled();
        };
        // Unreadable now (an editor replacing the file): the next burst of changes retries.
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Outcome::handled();
        };
        // The echo of our own write (the modal saves what it applied): nothing to do.
        if self.config_text.as_deref() == Some(text.as_str()) {
            if self.modal_logging() {
                eprintln!("rterm: modal echo ignored");
            }
            return Outcome::handled();
        }
        self.config_text = Some(text.clone());
        // An edit by someone else while the settings panel is open: the panel shows the file.
        let panel = if self.modal_open() {
            self.modal_external(&text)
        } else {
            Outcome::handled()
        };
        let (config, diags) = config::reload(&self.config, &text);
        for d in &diags {
            eprintln!("rterm: {}: {d}", path.display());
        }
        if diags.iter().any(ConfigError::is_error) {
            eprintln!("rterm: config not applied, keeping the previous one");
            return panel;
        }
        eprintln!("rterm: config reloaded");
        self.apply_config(config)
    }

    /// Makes `new` the running config.
    pub(super) fn apply_config(&mut self, new: Config) -> Outcome {
        let old = std::mem::replace(&mut self.config, new);
        let relayout = needs_relayout(&old, &self.config);
        self.mods_config_changed(&old.mods);
        let cfg = &self.config;
        if relayout {
            self.renderer.set_config(cfg);
        } else {
            self.renderer.set_palette_colors(&cfg.colors);
        }
        frame::apply_dwm(&self.dwm, self.hwnd, &cfg.colors);
        let style = (cfg.cursor != old.cursor).then(|| default_cursor_sequence(cfg));
        let lines =
            (cfg.scrollback.lines != old.scrollback.lines).then_some(cfg.scrollback.lines as usize);
        let graphics = (cfg.graphics != old.graphics).then_some(cfg.graphics.clone());
        if let Some(g) = &graphics {
            pty::set_graphics_env(g.enabled);
        }
        let new_icon = cfg.window.icon != old.window.icon;
        let quake = cfg.keys.chord_of(Action::ToggleQuake);
        if quake != old.keys.chord_of(Action::ToggleQuake) {
            super::quake::register(self.hwnd, quake);
        }
        // Every tab follows the new cursor style and scrollback limit, not just the active one.
        if let Some(style) = style {
            self.for_each_session(|session| session.term.feed(style.as_bytes()));
        }
        if let Some(lines) = lines {
            self.for_each_session(|session| session.term.grid.set_scrollback_limit(lines));
        }
        if let Some(g) = graphics {
            let mb = g.memory_mb as usize;
            self.for_each_session(|session| session.term.grid.set_graphics(g.enabled, mb));
        }
        if new_icon {
            self.apply_icons();
        }
        if relayout {
            // New cell size or padding: the whole back buffer is laid out and drawn again.
            self.relayout = true;
            let (width, height) = self.renderer.surface_size();
            self.on_size(width, height);
            self.invalidate_strip();
        } else {
            self.repaint_all();
        }
        // A tab with a theme of its own keeps it over the new config's colours.
        self.tab_themed |= self.config.profiles.iter().any(|p| p.colors.is_some());
        self.apply_tab_theme();
        self.mark_cursor_rows();
        // The body behind the settings panel is drawn again with the new settings.
        self.modal_refresh();
        Outcome {
            update: true,
            ..Outcome::handled()
        }
    }

    /// Draws every pane and the strip again, with the same layout (only colours or the cursor
    /// changed).
    pub(super) fn repaint_all(&mut self) {
        self.panes_dirty = true;
        self.for_each_session(|session| session.term.grid.mark_all_dirty());
        self.invalidate_strip();
        // SAFETY: valid window handle; a null rectangle is the whole client area.
        unsafe { u32api::InvalidateRect(self.hwnd, std::ptr::null(), 0) };
    }
}
