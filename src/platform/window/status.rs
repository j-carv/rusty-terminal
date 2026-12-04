//! The status bar the mods fill (`rusty.ui.status.*`, docs/MODS.md, 9.9): the segments they
//! keep, when the bar shows, how it is drawn and what a click on a segment runs. The placement
//! is `core::mods::status`; the painting is `render/chrome/status.rs`.

use super::{Outcome, State};
use crate::core::mods::color::ModColor;
use crate::core::mods::env;
use crate::core::mods::status::{self, Placed, Segment, TabDecor};
use crate::core::mods::value::Value;
use crate::platform::render::StatusText;
use crate::sys::user32 as u32api;
use crate::sys::user32::Rect;

type Answer = Result<Value, String>;

impl State {
    /// The segments the bar shows, each with its first cell and width.
    fn status_placed(&self) -> Vec<Placed> {
        let Some(mods) = self.mods.as_ref() else {
            return Vec::new();
        };
        let sizes: Vec<(bool, usize)> = mods
            .status
            .iter()
            .map(|s| (s.right, env::width(&s.text)))
            .collect();
        status::place(&sizes, self.renderer.footer_cols())
    }

    /// The segments changed: the bar appears or goes (the panes then take the new body) and is
    /// painted again.
    pub(super) fn status_sync(&mut self) {
        let any = self.mods.as_ref().is_some_and(|m| !m.status.is_empty());
        if self.renderer.set_footer(any) {
            self.relayout_panes(true);
            self.invalidate_dirty();
        }
        self.chrome.status_dirty = true;
        self.invalidate_footer();
    }

    fn invalidate_footer(&self) {
        let (x, y, w, h) = self.renderer.footer();
        if h <= 0 {
            return;
        }
        let rect = Rect {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        // SAFETY: valid window handle and a live RECT; no background erase.
        unsafe { u32api::InvalidateRect(self.hwnd, &rect, 0) };
    }

    /// Draws the bar into the back buffer.
    pub(super) fn status_paint(&mut self) {
        self.chrome.status_dirty = false;
        let placed = self.status_placed();
        let owned: Vec<_> = match self.mods.as_ref() {
            Some(mods) => mods
                .status
                .iter()
                .map(|s| (s.text.clone(), s.color))
                .collect(),
            None => Vec::new(),
        };
        let list: Vec<StatusText> = owned
            .iter()
            .map(|(text, color)| StatusText {
                text,
                color: *color,
            })
            .collect();
        self.renderer.paint_status(&list, &placed);
    }

    /// A press or release in the bar: a left click on a segment with an action runs it (a
    /// gesture, like a key press). Everything else in the bar does nothing.
    pub(super) fn status_button(
        &mut self,
        button: crate::core::input::Button,
        down: bool,
        at: (i32, i32),
    ) -> Option<Outcome> {
        let (x, y, w, h) = self.renderer.footer();
        let inside = h > 0 && at.0 >= x && at.0 < x + w && at.1 >= y && at.1 < y + h;
        if !inside || self.mouse.held != 0 || self.mouse.selecting {
            return None;
        }
        if down && button == crate::core::input::Button::Left {
            self.status_click(at.0 - x);
        }
        Some(Outcome::handled())
    }

    fn status_click(&mut self, x: i32) {
        let (cw, _) = self.renderer.cell_size();
        let col = usize::try_from(x / cw.max(1)).unwrap_or(0);
        let placed = self.status_placed();
        let Some(at) = status::at(&placed, col) else {
            return;
        };
        let target = self
            .mods
            .as_ref()
            .and_then(|m| m.status.get(at))
            .and_then(|s| Some((s.who.clone(), s.callback?)));
        let Some((who, callback)) = target else {
            return;
        };
        if !self.mods_invoke(&who, callback) {
            // The mod stopped since it added the segment: the segment goes.
            if let Some(mods) = self.mods.as_mut() {
                mods.status
                    .retain(|s| !(s.who == who && s.callback == Some(callback)));
            }
            self.status_sync();
        }
    }

    /// `[id, text, color|nil, right, callback|nil]`: adds (or replaces) a segment of mod `who`.
    pub(super) fn api_status_segment(&mut self, who: &str, args: &[Value]) -> Answer {
        let [Value::Str(id), Value::Str(text), color, Value::Bool(right), click] = args else {
            return Err("malformed question".into());
        };
        let Some(mods) = self.mods.as_mut() else {
            return Err("the mods are not running".into());
        };
        let segment = Segment {
            who: who.to_string(),
            id: id.clone(),
            text: text.clone(),
            color: match color {
                Value::Str(name) => crate::core::mods::color::ModColor::parse(name),
                _ => None,
            },
            right: *right,
            callback: match click {
                Value::Number(n) => Some(*n as u32),
                _ => None,
            },
        };
        let same = |s: &Segment| s.who == who && s.id == *id;
        match mods.status.iter().position(same) {
            Some(at) => mods.status[at] = segment,
            None => {
                let own = mods.status.iter().filter(|s| s.who == who).count();
                if own >= status::SEGMENTS_MAX {
                    return Err(format!(
                        "too many status segments (at most {})",
                        status::SEGMENTS_MAX
                    ));
                }
                mods.status.push(segment);
            }
        }
        self.status_sync();
        Ok(Value::Bool(true))
    }

    /// `[tab, color|nil, icon|nil, badge|nil]`: mod `who` decorates a tab (false: no such tab).
    pub(super) fn api_tab_decorate(&mut self, who: &str, args: &[Value]) -> Answer {
        let [Value::Number(tab), color, icon, badge] = args else {
            return Err("malformed question".into());
        };
        let text = |v: &Value| match v {
            Value::Str(s) => s.clone(),
            _ => String::new(),
        };
        let decor = TabDecor {
            color: match color {
                Value::Str(name) => ModColor::parse(name),
                _ => None,
            },
            icon: text(icon),
            badge: text(badge),
        };
        let Some(info) = self.tab_info_by_id(*tab as u32) else {
            return Ok(Value::Bool(false));
        };
        info.decor.retain(|(w, _)| w != who);
        info.decor.push((who.to_string(), decor));
        self.invalidate_strip();
        Ok(Value::Bool(true))
    }

    /// `[tab]`: takes the decoration of mod `who` off a tab.
    pub(super) fn api_tab_clear(&mut self, who: &str, args: &[Value]) -> Answer {
        let [Value::Number(tab)] = args else {
            return Err("malformed question".into());
        };
        let Some(info) = self.tab_info_by_id(*tab as u32) else {
            return Ok(Value::Bool(false));
        };
        let before = info.decor.len();
        info.decor.retain(|(w, _)| w != who);
        let found = info.decor.len() != before;
        self.invalidate_strip();
        Ok(Value::Bool(found))
    }

    fn tab_info_by_id(&mut self, id: u32) -> Option<&mut super::tabs::TabInfo> {
        let index = self.tabs.tabs().iter().position(|t| t.id() == id)?;
        let key = self.key_at(index)?;
        self.info.get_mut(&key)
    }

    /// Every decoration goes (the mods restart).
    pub(super) fn tab_decor_clear_all(&mut self) {
        for info in self.info.values_mut() {
            info.decor.clear();
        }
    }

    /// `[id]`: removes that segment of mod `who`; whether it was there.
    pub(super) fn api_status_remove(&mut self, who: &str, args: &[Value]) -> Answer {
        let [Value::Str(id)] = args else {
            return Err("malformed question".into());
        };
        let Some(mods) = self.mods.as_mut() else {
            return Ok(Value::Bool(false));
        };
        let before = mods.status.len();
        mods.status.retain(|s| !(s.who == who && s.id == *id));
        let found = mods.status.len() != before;
        self.status_sync();
        Ok(Value::Bool(found))
    }
}
