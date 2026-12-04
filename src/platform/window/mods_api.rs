//! What the window answers the mods at once (docs/MODS.md, 9.3, 9.4 and 9.8): the functions of
//! `WINDOW_API` in `platform/mods/dll/host.rs`. The host already checked the permission of the
//! mod that asks; here the arguments are read and the thing is done or looked up.
//!
//! An answer runs inside a call into the mods (see `mods.rs`), so nothing here may call them:
//! the events these answers raise wait in the backlog of that call.

use super::mods::{Bind, PaletteEntry};
use super::shellint::{lines_selection, output_selection};
use super::State;
use crate::core::config;
use crate::core::grid::Grid;
use crate::core::layout::Dir;
use crate::core::mods::value::Value;
use crate::core::selection::LineEnding;
use crate::core::shellui::{self, Link};
use crate::platform::clipboard;
use crate::sys::user32 as u32api;
use std::path::PathBuf;

/// The most history lines `rusty.pane.text` gives above the screen.
const TEXT_LINES_MAX: u64 = 5000;
/// The most bytes of `rusty.pane.last_output` (its end) and of `rusty.clipboard.set`.
const TEXT_BYTES_MAX: usize = 1 << 20;
/// The most characters of a title a mod fixes.
const TITLE_MAX: usize = 256;

type Answer = Result<Value, String>;

fn number(n: u32) -> Answer {
    Ok(Value::Number(f64::from(n)))
}

fn text_or_nil(text: Option<String>) -> Answer {
    Ok(text
        .filter(|t| !t.is_empty())
        .map_or(Value::Nil, Value::Str))
}

/// Argument `i` as an id (a whole number from 1 up). `Ok(None)` when it is nil or missing.
fn id_arg(args: &[Value], i: usize) -> Result<Option<u32>, String> {
    match args.get(i) {
        None | Some(Value::Nil) => Ok(None),
        Some(Value::Number(n)) if n.fract() == 0.0 && *n >= 1.0 && *n <= f64::from(u32::MAX) => {
            Ok(Some(*n as u32))
        }
        Some(_) => Err(format!("argument {} is not a tab or pane number", i + 1)),
    }
}

/// Argument `i` as text. `Ok(None)` when it is nil or missing.
fn text_arg(args: &[Value], i: usize) -> Result<Option<&str>, String> {
    match args.get(i) {
        None | Some(Value::Nil) => Ok(None),
        Some(Value::Str(text)) => Ok(Some(text)),
        Some(_) => Err(format!("argument {} is not a string", i + 1)),
    }
}

/// Field `key` of the options table in argument `i`, when both are there.
fn option<'a>(args: &'a [Value], i: usize, key: &str) -> Result<Option<&'a Value>, String> {
    match args.get(i) {
        None | Some(Value::Nil) => Ok(None),
        Some(Value::Map(pairs)) => Ok(pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v)),
        // An empty Lua table arrives as an empty list.
        Some(Value::List(items)) if items.is_empty() => Ok(None),
        Some(_) => Err(format!("argument {} is not a table of options", i + 1)),
    }
}

/// [`option`] that has to be a string.
fn text_option<'a>(args: &'a [Value], i: usize, key: &str) -> Result<Option<&'a str>, String> {
    match option(args, i, key)? {
        None | Some(Value::Nil) => Ok(None),
        Some(Value::Str(text)) => Ok(Some(text)),
        Some(_) => Err(format!("`{key}` is not a string")),
    }
}

/// The end of `text` that fits in `max` bytes.
fn tail(text: String, max: usize) -> String {
    if text.len() <= max {
        return text;
    }
    let mut from = text.len() - max;
    while !text.is_char_boundary(from) {
        from += 1;
    }
    text[from..].to_string()
}

/// The screen of `grid` with `lines` lines of history above it, without colours.
fn screen_text(grid: &Grid, lines: u64) -> String {
    let top = grid.screen_top_abs();
    let first = top.saturating_sub(lines).max(grid.first_abs_line());
    let last = grid.end_abs_line().saturating_sub(1);
    lines_selection(grid, first, last).text(grid, LineEnding::Lf)
}

impl State {
    /// Answers `rusty.<name>(args)` of mod `who`. An `Err` becomes that mod's error.
    pub(super) fn mods_answer(&mut self, who: &str, name: &str, args: &[Value]) -> Answer {
        let answer = match name {
            "tab.open" => self.api_tab_open(args),
            "tab.close" => self.api_tab_close(args),
            "tab.focus" => self.api_tab_focus(args),
            "tab.set_title" => self.api_tab_set_title(args),
            "tab.list" => Ok(self.api_tab_list()),
            "tab.focused" => number(self.tab_key_of(self.cur)),
            "pane.split" => self.api_pane_split(args),
            "pane.close" => self.api_pane_close(args),
            "pane.focus" => self.api_pane_focus(args),
            "pane.focused" => number(self.cur),
            "pane.list" => self.api_pane_list(args),
            "pane.info" => self.api_pane_info(args),
            "pane.text" => self.api_pane_text(args),
            "pane.last_output" => self.api_pane_last_output(args),
            "pane.selection" => self.api_pane_selection(args),
            "os.cwd" => text_or_nil(self.session.term.grid.cwd.clone()),
            "clipboard.get" => text_or_nil(clipboard::get_text(self.hwnd).ok().flatten()),
            "clipboard.set" => self.api_clipboard_set(args),
            "open_url" => self.api_open_url(args),
            "search.open" => self.api_search_open(args),
            "keys.bind" => self.api_keys_bind(who, args),
            "keys.unbind" => self.api_keys_unbind(who, args),
            "palette.add" => self.api_palette_add(who, args),
            "palette.remove" => self.api_palette_remove(who, args),
            "status.segment" => self.api_status_segment(who, args),
            "status.remove" => self.api_status_remove(who, args),
            "tab.decorate" => self.api_tab_decorate(who, args),
            "tab.clear" => self.api_tab_clear(who, args),
            "fs.read" => self.api_fs_read(who, args),
            "fs.kind" => self.api_fs_kind(who, args),
            "fs.find_up" => self.api_fs_find_up(who, args),
            _ => Err("not part of this version of the mod API".into()),
        };
        match &answer {
            Ok(_) => self.mods_done(who, name),
            Err(why) => self.mods_done(who, &format!("{name} failed: {why}")),
        }
        answer
    }

    /// The pane argument `i` names, or the focused one. `None` when that pane is gone.
    fn api_pane(&self, args: &[Value], i: usize) -> Result<Option<u32>, String> {
        let id = id_arg(args, i)?.unwrap_or(self.cur);
        Ok(self.tab_index_of_pane(id).map(|_| id))
    }

    /// The index of the tab argument `i` names. `None` when there is no such tab.
    fn api_tab(&self, args: &[Value], i: usize) -> Result<Option<usize>, String> {
        let Some(key) = id_arg(args, i)? else {
            return Err(format!("argument {} is not a tab number", i + 1));
        };
        Ok(self.tabs.tabs().iter().position(|t| t.id() == key))
    }

    /// Asks the window to close (the last tab is gone, or about to be).
    fn api_close_window(&self) {
        // SAFETY: plain call; posting to our own window.
        unsafe { u32api::PostMessageW(self.hwnd, u32api::WM_CLOSE, 0, 0) };
    }

    /// The strip and the rows are painted again after a mod changed what they show.
    fn api_repaint(&mut self) {
        self.invalidate_strip();
        self.invalidate_dirty();
    }

    fn api_tab_open(&mut self, args: &[Value]) -> Answer {
        let entries = self.profile_entries();
        let entry = match text_option(args, 0, "profile")? {
            None => None,
            Some(name) => match entries.iter().find(|e| e.name == name) {
                Some(entry) => Some(entry),
                None => return Err(format!("no profile `{name}`")),
            },
        };
        let mut spec = self.plan_tab(entry);
        if let Some(cwd) = text_option(args, 0, "cwd")? {
            spec.cwd = Some(PathBuf::from(cwd));
        }
        if let Some(title) = text_option(args, 0, "title")? {
            spec.title = title.chars().take(TITLE_MAX).collect();
        }
        self.open_tab(&spec, true).map_err(|e| e.to_string())?;
        let key = self.tab_key_of(self.cur);
        if let Some(info) = self.info.get_mut(&key) {
            info.colors = entry.and_then(|e| e.colors.clone());
        }
        self.apply_tab_theme();
        self.api_repaint();
        number(key)
    }

    fn api_tab_close(&mut self, args: &[Value]) -> Answer {
        let Some(index) = self.api_tab(args, 0)? else {
            return Ok(Value::Bool(false));
        };
        if self.close_tab_at(index) {
            self.api_close_window();
        }
        self.api_repaint();
        Ok(Value::Bool(true))
    }

    fn api_tab_focus(&mut self, args: &[Value]) -> Answer {
        let Some(index) = self.api_tab(args, 0)? else {
            return Ok(Value::Bool(false));
        };
        if Some(index) != self.tabs.active_index() {
            self.switch_to(index);
            self.api_repaint();
        }
        Ok(Value::Bool(Some(index) == self.tabs.active_index()))
    }

    fn api_tab_set_title(&mut self, args: &[Value]) -> Answer {
        let Some(index) = self.api_tab(args, 0)? else {
            return Ok(Value::Bool(false));
        };
        let title = text_arg(args, 1)?.map(|t| t.chars().take(TITLE_MAX).collect());
        let Some(info) = self.key_at(index).and_then(|key| self.info.get_mut(&key)) else {
            return Ok(Value::Bool(false));
        };
        info.pinned = title;
        self.apply_window_title();
        self.invalidate_strip();
        Ok(Value::Bool(true))
    }

    fn api_tab_list(&self) -> Value {
        let active = self.tabs.active_index();
        let mut list = Vec::new();
        for (i, tab) in self.tabs.tabs().iter().enumerate() {
            let pane = tab.focused().value();
            let cwd = self.with_pane_grid(pane, |grid| grid.cwd.clone()).flatten();
            list.push(Value::Map(vec![
                ("id".into(), Value::Number(f64::from(tab.id()))),
                ("title".into(), Value::Str(self.tab_title_at(i))),
                ("cwd".into(), cwd.map_or(Value::Nil, Value::Str)),
                ("pane".into(), Value::Number(f64::from(pane))),
                ("focused".into(), Value::Bool(Some(i) == active)),
            ]));
        }
        Value::List(list)
    }

    fn api_pane_split(&mut self, args: &[Value]) -> Answer {
        let dir = match text_arg(args, 0)? {
            Some("vertical") => Dir::Vertical,
            Some("horizontal") => Dir::Horizontal,
            _ => return Err("the direction is \"vertical\" or \"horizontal\"".into()),
        };
        let pane = match option(args, 1, "pane")? {
            None | Some(Value::Nil) => None,
            Some(value) => id_arg(std::slice::from_ref(value), 0)?,
        };
        if let Some(pane) = pane {
            if !self.api_focus(pane) {
                return Err(format!("no pane {pane}"));
            }
        }
        let command = match text_option(args, 1, "profile")? {
            None => None,
            Some(name) => match self.profile_entries().into_iter().find(|e| e.name == name) {
                Some(entry) => Some(entry.command),
                None => return Err(format!("no profile `{name}`")),
            },
        };
        let folder = text_option(args, 1, "cwd")?.map(PathBuf::from);
        let before = self.cur;
        self.split_in(dir, command.as_ref(), folder);
        if self.cur == before {
            return Err(
                "the pane could not be split (no room, or the program did not start)".into(),
            );
        }
        self.api_repaint();
        number(self.cur)
    }

    fn api_pane_close(&mut self, args: &[Value]) -> Answer {
        let Some(pane) = self.api_pane(args, 0)? else {
            return Ok(Value::Bool(false));
        };
        if self.close_pane_value(pane) {
            self.api_close_window();
        }
        self.api_repaint();
        Ok(Value::Bool(true))
    }

    fn api_pane_focus(&mut self, args: &[Value]) -> Answer {
        let Some(pane) = id_arg(args, 0)? else {
            return Err("argument 1 is not a pane number".into());
        };
        Ok(Value::Bool(self.api_focus(pane)))
    }

    /// Gives pane `pane` the focus, bringing its tab to the front. False when it is gone.
    fn api_focus(&mut self, pane: u32) -> bool {
        if pane == self.cur {
            return true;
        }
        let Some(tab) = self.tab_index_of_pane(pane) else {
            return false;
        };
        if Some(tab) != self.tabs.active_index() {
            self.switch_to(tab);
        }
        if let Some(id) = self.pane_id(pane) {
            if self.tabs.focus(id) {
                self.follow_focus();
            }
        }
        self.api_repaint();
        self.cur == pane
    }

    fn api_pane_list(&self, args: &[Value]) -> Answer {
        let index = match args.first() {
            None | Some(Value::Nil) => self.tabs.active_index(),
            Some(_) => self.api_tab(args, 0)?,
        };
        let panes = index
            .and_then(|i| self.tabs.tabs().get(i))
            .map_or_else(Vec::new, |tab| tab.pane_ids());
        let ids = panes.iter().map(|p| Value::Number(f64::from(p.value())));
        Ok(Value::List(ids.collect()))
    }

    fn api_pane_info(&self, args: &[Value]) -> Answer {
        let Some(pane) = self.api_pane(args, 0)? else {
            return Ok(Value::Nil);
        };
        let tab = self.tab_index_of_pane(pane);
        // SAFETY: plain call on our own window.
        let minimized = unsafe { u32api::IsIconic(self.hwnd) } != 0;
        let visible = tab == self.tabs.active_index() && !minimized;
        let key = self.tab_key_of(pane);
        let info = self.with_pane_grid(pane, |grid| {
            Value::Map(vec![
                ("id".into(), Value::Number(f64::from(pane))),
                ("tab".into(), Value::Number(f64::from(key))),
                (
                    "cwd".into(),
                    grid.cwd.clone().map_or(Value::Nil, Value::Str),
                ),
                ("title".into(), Value::Str(grid.title.clone())),
                ("cols".into(), Value::Number(grid.cols() as f64)),
                ("rows".into(), Value::Number(grid.rows() as f64)),
                ("visible".into(), Value::Bool(visible)),
            ])
        });
        Ok(info.unwrap_or(Value::Nil))
    }

    fn api_pane_text(&self, args: &[Value]) -> Answer {
        let Some(pane) = self.api_pane(args, 0)? else {
            return Err("no such pane".into());
        };
        let lines = match option(args, 1, "lines")? {
            None | Some(Value::Nil) => 0,
            Some(Value::Number(n)) if *n >= 0.0 => (*n as u64).min(TEXT_LINES_MAX),
            Some(_) => return Err("`lines` is not a number from 0 up".into()),
        };
        let text = self.with_pane_grid(pane, |grid| screen_text(grid, lines));
        Ok(Value::Str(text.unwrap_or_default()))
    }

    fn api_pane_last_output(&self, args: &[Value]) -> Answer {
        let Some(pane) = self.api_pane(args, 0)? else {
            return Ok(Value::Nil);
        };
        let text = self.with_pane_grid(pane, |grid| {
            output_selection(grid).map(|sel| sel.text(grid, LineEnding::Lf))
        });
        text_or_nil(text.flatten().map(|t| tail(t, TEXT_BYTES_MAX)))
    }

    fn api_pane_selection(&self, args: &[Value]) -> Answer {
        let Some(pane) = self.api_pane(args, 0)? else {
            return Ok(Value::Nil);
        };
        let text = if pane == self.cur {
            Some(self.selection.text(&self.session.term.grid, LineEnding::Lf))
        } else {
            let parked = self.parked.get(&pane);
            parked.map(|p| p.selection.text(&p.session.term.grid, LineEnding::Lf))
        };
        text_or_nil(text)
    }

    fn api_clipboard_set(&mut self, args: &[Value]) -> Answer {
        let Some(text) = text_arg(args, 0)? else {
            return Err("argument 1 is not a string".into());
        };
        if text.len() > TEXT_BYTES_MAX {
            return Err("more than 1 MB of text".into());
        }
        clipboard::set_text(self.hwnd, text).map_err(|e| e.to_string())?;
        Ok(Value::Bool(true))
    }

    fn api_open_url(&mut self, args: &[Value]) -> Answer {
        let Some(url) = text_arg(args, 0)? else {
            return Err("argument 1 is not a string".into());
        };
        if !self.mods.as_ref().is_some_and(|m| m.gesture) {
            return Err("only from something the user did (a key press)".into());
        }
        match shellui::classify_uri(url) {
            Some(Link::Open(text)) => self.shell_open("url", &text, None),
            Some(Link::OpenPath(path)) => self.shell_open("path", &path, None),
            _ => return Err("not a link the terminal opens".into()),
        }
        Ok(Value::Bool(true))
    }

    /// `[chord, callback]`: binds the key for mod `who`. The answer is the callback the mod
    /// had on that key before, or true.
    fn api_keys_bind(&mut self, who: &str, args: &[Value]) -> Answer {
        let (Some(Value::Str(text)), Some(Value::Number(callback))) = (args.first(), args.get(1))
        else {
            return Err("malformed question".into());
        };
        let chord = config::parse_chord(text)?;
        if self.config.keys.get(&chord).is_some() {
            return Err(format!("`{text}` is bound in [keys] of the config"));
        }
        let Some(mods) = self.mods.as_mut() else {
            return Err("the mods are not running".into());
        };
        let before = mods.binds.iter().position(|b| b.chord == chord);
        if let Some(other) = before.map(|at| &mods.binds[at]).filter(|b| b.who != who) {
            return Err(format!("`{text}` is bound by the mod `{}`", other.who));
        }
        let old = before.map(|at| mods.binds.remove(at).callback);
        mods.binds.push(Bind {
            chord,
            who: who.to_string(),
            callback: *callback as u32,
        });
        Ok(old.map_or(Value::Bool(true), |id| Value::Number(f64::from(id))))
    }

    /// `[chord]`: the callback mod `who` had on that key, now free; false when it had none.
    fn api_keys_unbind(&mut self, who: &str, args: &[Value]) -> Answer {
        let Some(text) = text_arg(args, 0)? else {
            return Err("argument 1 is not a string".into());
        };
        let chord = config::parse_chord(text)?;
        let Some(mods) = self.mods.as_mut() else {
            return Ok(Value::Bool(false));
        };
        let own = |b: &Bind| b.chord == chord && b.who == who;
        match mods.binds.iter().position(own) {
            Some(at) => number(mods.binds.remove(at).callback),
            None => Ok(Value::Bool(false)),
        }
    }

    /// `[id, title, callback]`: adds (or replaces) an entry of mod `who` in the command palette.
    fn api_palette_add(&mut self, who: &str, args: &[Value]) -> Answer {
        let [Value::Str(id), Value::Str(title), Value::Number(callback)] = args else {
            return Err("malformed question".into());
        };
        let Some(mods) = self.mods.as_mut() else {
            return Err("the mods are not running".into());
        };
        mods.palette.retain(|e| !(e.who == who && e.id == *id));
        mods.palette.push(PaletteEntry {
            who: who.to_string(),
            id: id.clone(),
            title: title.clone(),
            callback: *callback as u32,
        });
        Ok(Value::Bool(true))
    }

    /// `[id]`: removes that entry of mod `who` from the command palette.
    fn api_palette_remove(&mut self, who: &str, args: &[Value]) -> Answer {
        let Some(id) = text_arg(args, 0)? else {
            return Err("malformed question".into());
        };
        if let Some(mods) = self.mods.as_mut() {
            mods.palette.retain(|e| !(e.who == who && e.id == id));
        }
        Ok(Value::Bool(true))
    }

    fn api_search_open(&mut self, args: &[Value]) -> Answer {
        let query = text_arg(args, 0)?;
        self.search_open();
        if let Some(line) = query.and_then(|q| q.lines().next()) {
            self.search_text(line);
        }
        self.api_repaint();
        Ok(Value::Bool(true))
    }
}
