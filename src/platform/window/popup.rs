//! The context menus: the pane's (right click with `[mouse] right_click = menu`, or the Menu
//! key), a tab's and the profile list of the "+" button. `core::menu` says what each has.
//!
//! A menu is a popup of the system whose entries this window measures and draws
//! (`WM_MEASUREITEM`, `WM_DRAWITEM`), so it has the theme's colours and the strip's font. It
//! is modal: `State` only notes what to show (`Outcome::popup`), the popup runs once the
//! state borrow ends, and the entry picked comes back as `WM_MENU_ACTION` with its id. The
//! entries shown stay in `State::menu` meanwhile: the ids, and the data of each item, are
//! their places in that list plus one.

use super::{Outcome, State};
use crate::core::chrome::Hit;
use crate::core::menu::{self, Command, Entry, PaneContext};
use crate::core::shellui::Link;
use crate::platform::clipboard;
use crate::sys::gdi32::{self as gdi, Colorref};
use crate::sys::user32::{self as u32api, Hwnd, Lparam, Point};
use std::ptr::null;

/// A menu to show once the state borrow ends.
pub(super) struct Popup {
    /// Screen position of its top-left corner.
    at: (i32, i32),
    /// The theme's colour behind the entries.
    background: Colorref,
    /// One per entry: `None` a separator, `Some(enabled)` an item.
    items: Vec<Option<bool>>,
}

/// The menu being shown (or the last one shown).
#[derive(Default)]
pub(super) struct Shown {
    entries: Vec<Entry>,
    /// The link under the pointer when a pane's menu opened.
    link: Option<Link>,
    /// The key of the tab a tab's menu is for (the tabs may change while it is open).
    tab: Option<u32>,
}

impl State {
    /// The menu of the focused pane at client position `at`; `None` (the Menu key) puts it
    /// under the text cursor.
    pub(super) fn context_menu_at(&mut self, at: Option<(i32, i32)>) -> Outcome {
        let link = at.and_then(|at| self.link_at_pointer(at, false).map(|h| h.link));
        let at = at.unwrap_or_else(|| {
            let cursor = self.session.term.grid.cursor();
            let (x, y) = self.renderer.origin(cursor.row, cursor.col);
            (x, y + self.renderer.cell_size().1)
        });
        let ctx = PaneContext {
            selection: self.selection_text().is_some(),
            link: link.is_some(),
            split: self.panes_shared() || self.tabs.active().is_some_and(|t| t.zoomed()),
        };
        let entries = menu::pane_menu(ctx, &self.config.keys);
        self.open_menu("context", at, entries, (link, None))
    }

    /// The menu of tab `index`, which becomes the active tab first.
    pub(super) fn tab_menu_at(&mut self, index: usize, at: (i32, i32)) -> Outcome {
        self.switch_to(index);
        self.chrome.hover = Hit::None;
        let entries = menu::tab_menu(index, self.tabs.len(), &self.config.keys);
        let tab = self.key_at(index);
        Outcome {
            update: true,
            ..self.open_menu("tab", at, entries, (None, tab))
        }
    }

    /// The profile menu of the "+" button.
    pub(super) fn profile_menu_at(&mut self, at: (i32, i32)) -> Outcome {
        let names: Vec<String> = self.profile_entries().into_iter().map(|e| e.name).collect();
        let entries = menu::profile_menu(&names, &self.config.keys);
        self.open_menu("profile", at, entries, (None, None))
    }

    fn open_menu(
        &mut self,
        kind: &str,
        (x, y): (i32, i32),
        entries: Vec<Entry>,
        (link, tab): (Option<Link>, Option<u32>),
    ) -> Outcome {
        if cfg!(debug_assertions) {
            eprintln!("rterm: {kind} menu at {x},{y} entries={}", entries.len());
        }
        let mut pt = Point { x, y };
        // SAFETY: valid window handle and a live POINT.
        unsafe { u32api::ClientToScreen(self.hwnd, &mut pt) };
        let items = entries
            .iter()
            .map(|e| match e {
                Entry::Separator => None,
                Entry::Item { enabled, .. } => Some(*enabled),
            })
            .collect();
        self.menu = Shown { entries, link, tab };
        Outcome {
            popup: Some(Popup {
                at: (pt.x, pt.y),
                background: self.renderer.menu_background(),
                items,
            }),
            ..Outcome::handled()
        }
    }

    /// The entry the data of an owner-drawn menu item stands for.
    fn menu_entry(&self, kind: u32, data: usize) -> Option<&Entry> {
        let index = data.checked_sub(1)?;
        (kind == u32api::ODT_MENU)
            .then(|| self.menu.entries.get(index))
            .flatten()
    }

    /// `WM_MEASUREITEM`: the size of an entry of the menu being shown.
    pub(super) fn measure_menu_entry(&mut self, lparam: Lparam) -> Outcome {
        // SAFETY: for this message the system passes a live MEASUREITEMSTRUCT that the window
        // fills in; it is not kept after the call.
        let Some(item) = (unsafe { (lparam as *mut u32api::MeasureItem).as_mut() }) else {
            return Outcome::default();
        };
        let Some(entry) = self.menu_entry(item.ctl_type, item.item_data).cloned() else {
            return Outcome::default();
        };
        let (w, h) = self.renderer.menu_entry_size(&entry);
        item.item_width = w.max(0) as u32;
        item.item_height = h.max(1) as u32;
        Outcome {
            result: Some(1),
            ..Outcome::default()
        }
    }

    /// `WM_DRAWITEM`: paints an entry of the menu being shown.
    pub(super) fn draw_menu_entry(&mut self, lparam: Lparam) -> Outcome {
        // SAFETY: for this message the system passes a live DRAWITEMSTRUCT; it is only read,
        // and not kept after the call.
        let Some(item) = (unsafe { (lparam as *const u32api::DrawItem).as_ref() }) else {
            return Outcome::default();
        };
        let Some(entry) = self.menu_entry(item.ctl_type, item.item_data) else {
            return Outcome::default();
        };
        let selected = item.item_state & u32api::ODS_SELECTED != 0;
        self.renderer
            .paint_menu_entry(item.dc, item.rect, entry, selected);
        Outcome {
            result: Some(1),
            ..Outcome::default()
        }
    }

    /// `WM_MENU_ACTION`: runs the entry with this id of the menu that was shown.
    pub(super) fn run_menu_entry(&mut self, id: usize) -> Outcome {
        let Some(command) = menu::command(&self.menu.entries, id) else {
            return Outcome::handled();
        };
        self.run_command(command)
    }

    /// Runs a command of a menu or of the command palette.
    pub(super) fn run_command(&mut self, command: Command) -> Outcome {
        if cfg!(debug_assertions) {
            eprintln!("rterm: menu command {command:?}");
        }
        let updated = Outcome {
            update: true,
            ..Outcome::handled()
        };
        match command {
            Command::Run(action) => self.run_action(action).unwrap_or_else(Outcome::handled),
            Command::OpenLink => {
                if let Some(link) = self.menu.link.take() {
                    self.open_link(&link);
                }
                Outcome::handled()
            }
            Command::CopyLink => {
                self.copy_menu_link();
                Outcome::handled()
            }
            Command::CloseTab(_) => match self.menu_tab() {
                Some(index) => self.close_tab_request(index),
                None => Outcome::handled(),
            },
            Command::CloseOtherTabs(_) => {
                if let Some(index) = self.menu_tab() {
                    self.close_other_tabs(index);
                }
                updated
            }
            Command::Profile(n) => {
                self.open_profile_tab(n);
                updated
            }
            Command::Launch(index) => {
                if let Some(entry) = self.launchers.get(index).cloned() {
                    self.open_entry_tab(&entry);
                }
                updated
            }
            Command::EditProfiles => self.open_profile_settings(),
            Command::Mod(index) => {
                self.mods_palette_run(index);
                updated
            }
            Command::SelectTab(index) => {
                self.switch_to(index);
                updated
            }
        }
    }

    /// Where the tab of the tab menu is now, if it still exists.
    fn menu_tab(&self) -> Option<usize> {
        let key = self.menu.tab?;
        self.tabs.tabs().iter().position(|t| t.id() == key)
    }

    fn close_other_tabs(&mut self, keep: usize) {
        // From the end, so the places of the tabs still to close (and of `keep`, until the
        // tabs before it go) do not move.
        for index in (0..self.tabs.len()).rev().filter(|&i| i != keep) {
            self.close_tab_at(index);
        }
    }

    fn copy_menu_link(&mut self) {
        let text = match self.menu.link.take() {
            Some(Link::Open(text) | Link::OpenPath(text)) => text,
            Some(Link::Edit(loc)) => loc.path,
            None => return,
        };
        if let Err(e) = clipboard::set_text(self.hwnd, &text) {
            eprintln!("rterm: cannot copy the link: {e}");
        }
    }
}

/// Shows `menu` and, when an entry is picked, posts `WM_MENU_ACTION` with its id. Modal: call
/// it only with the state borrow released (the window measures and draws the entries).
pub(super) fn show(hwnd: Hwnd, menu: &Popup) {
    // SAFETY: plain call; the menu is destroyed below.
    let popup = unsafe { u32api::CreatePopupMenu() };
    if popup.is_null() {
        return;
    }
    // SAFETY: plain call; the brush is deleted below, after the menu that uses it.
    let brush = unsafe { gdi::CreateSolidBrush(menu.background) };
    let info = u32api::MenuInfo {
        size: std::mem::size_of::<u32api::MenuInfo>() as u32,
        mask: u32api::MIM_BACKGROUND | u32api::MIM_STYLE,
        style: u32api::MNS_NOCHECK,
        max_height: 0,
        background: brush,
        context_help_id: 0,
        menu_data: 0,
    };
    // SAFETY: `popup` is the menu made above and `info` a live, fully initialized MENUINFO.
    unsafe { u32api::SetMenuInfo(popup, &info) };
    for (i, item) in menu.items.iter().enumerate() {
        let flags = match item {
            None => u32api::MF_SEPARATOR,
            Some(true) => 0,
            Some(false) => u32api::MF_GRAYED,
        };
        let id = if item.is_some() { i + 1 } else { 0 };
        // SAFETY: `popup` is the menu made above. With MF_OWNERDRAW the last argument is not a
        // string but the item's data, handed back in WM_MEASUREITEM and WM_DRAWITEM: here the
        // entry's place plus one, never dereferenced.
        unsafe {
            u32api::AppendMenuW(
                popup,
                u32api::MF_OWNERDRAW | flags,
                id,
                (i + 1) as *const u16,
            )
        };
    }
    // SAFETY: with TPM_RETURNCMD the call returns the chosen item (0 for none) instead of
    // posting it.
    let picked = unsafe {
        u32api::TrackPopupMenu(
            popup,
            u32api::TPM_RETURNCMD | u32api::TPM_RIGHTBUTTON,
            menu.at.0,
            menu.at.1,
            0,
            hwnd,
            null(),
        )
    };
    // SAFETY: the menu is ours and no longer shown; the brush is ours and, with the menu
    // gone, no longer used.
    unsafe {
        u32api::DestroyMenu(popup);
        gdi::DeleteObject(brush);
    }
    if picked > 0 {
        // SAFETY: plain call; posting to the window.
        unsafe { u32api::PostMessageW(hwnd, super::WM_MENU_ACTION, picked as usize, 0) };
    }
}
