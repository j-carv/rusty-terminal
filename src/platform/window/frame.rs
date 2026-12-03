//! The custom window frame (a child module of `window`, so it shares the state).
//!
//! The system caption is gone: `WM_NCCALCSIZE` gives the client area the whole window, and the
//! title strip (tab, "+" button, caption buttons) is painted by us in the back buffer
//! (`render/chrome.rs`) from the geometry of `core::chrome`. What the system still provides:
//!
//! * `WM_NCHITTEST` answers with `border_hit` (resize edges) and `hit_test` (the strip):
//!   the strip background and the single tab are `HTCAPTION` (drag, Aero Snap, double click),
//!   the maximize button is `HTMAXBUTTON` so Windows 11 shows the Snap Layouts flyout (its
//!   hover and clicks then arrive as `WM_NC*` messages), everything else is `HTCLIENT`.
//! * Minimize, close, "+" and the tab's "x" are ordinary client clicks: pressed on button
//!   down (with the mouse captured), fired on button up if still over the same control.
//! * Hover uses `TrackMouseEvent` (leave notifications), never a timer.
//! * DWM (`dwmapi.dll`, loaded dynamically, every failure ignored): dark mode and border and
//!   caption colours follow the theme, round corners, and a 1 px top frame extension that
//!   keeps the system shadow now that the caption is gone.

use super::{Outcome, State};
use crate::core::chrome::{border_hit, hit_test, Edge, Hit};
use crate::core::config::{Colors, IconChoice};
use crate::core::menu;
use crate::platform::mouse::WheelAccumulator;
use crate::platform::render::StripView;
use crate::platform::spawn;
use crate::platform::theme;
use crate::sys::dwmapi::Dwm;
use crate::sys::gdi32::rgb;
use crate::sys::kernel32::{self, Handle};
use crate::sys::to_wide;
use crate::sys::user32::{self as u32api, DpiApi, Hwnd, Lparam, MinMaxInfo, Point, Rect, Wparam};
use std::ptr::{null, null_mut};

const SC_MINIMIZE: usize = 0xF020;

/// Frame state that lives between messages.
pub(super) struct ChromeState {
    /// Control under the pointer.
    pub hover: Hit,
    /// Control being pressed (the mouse is captured, or a non-client press is in flight).
    pub pressed: Option<Hit>,
    /// A client `WM_MOUSELEAVE` is requested.
    mouse_tracking: bool,
    /// A non-client `WM_NCMOUSELEAVE` is requested.
    nc_tracking: bool,
    /// The window is maximized (the strip loses its top margin).
    pub maximized: bool,
    /// The strip must be painted into the back buffer before the next blit.
    pub strip_dirty: bool,
    /// First visible tab while the tabs overflow the strip.
    pub scroll: usize,
    /// A tab is held: a click, or (after a few pixels) a drag to reorder.
    pub drag: Option<TabDrag>,
    /// Wheel notches over the strip (they scroll the tabs).
    pub wheel: WheelAccumulator,
    /// The icons that profiles ask for, loaded when first drawn.
    pub tab_icons: TabIcons,
    /// Application icon (small size) drawn in the tab; null when the executable has none.
    pub icon_small: Handle,
    /// Application icon (big size) for the taskbar and Alt+Tab.
    icon_big: Handle,
}

/// The small icons of the tabs whose profile names one (`rusted`, `forged` or an `.ico` file),
/// loaded the first time they are drawn at the size of the current DPI and kept until the DPI
/// changes. The handles are ours (`DestroyIcon`).
#[derive(Default)]
pub(super) struct TabIcons {
    size: i32,
    loaded: Vec<(String, Handle)>,
}

impl TabIcons {
    /// The icon `key` names at `size` pixels; null when it cannot be loaded (the tab then
    /// shows the application icon).
    pub(super) fn get(&mut self, key: &str, size: i32) -> Handle {
        if size != self.size {
            self.clear();
            self.size = size;
        }
        if let Some((_, handle)) = self.loaded.iter().find(|(k, _)| k == key) {
            return *handle;
        }
        let handle = match key.to_ascii_lowercase().as_str() {
            "rusted" => load_icon(IconChoice::Rusted, size),
            "forged" => load_icon(IconChoice::Forged, size),
            _ => load_icon_file(key, size),
        };
        self.loaded.push((key.to_string(), handle));
        handle
    }

    /// Destroys every loaded icon (they are loaded again when needed).
    pub(super) fn clear(&mut self) {
        for (_, handle) in self.loaded.drain(..) {
            if !handle.is_null() {
                // SAFETY: an icon we loaded and nothing draws any more.
                unsafe { u32api::DestroyIcon(handle) };
            }
        }
    }
}

impl Drop for TabIcons {
    fn drop(&mut self) {
        self.clear();
    }
}

/// Loads the icon file at `path` at `size` x `size` pixels; null when it is missing or not an
/// icon. The caller owns the handle.
fn load_icon_file(path: &str, size: i32) -> Handle {
    let wide = crate::sys::to_wide(path);
    // SAFETY: `wide` is NUL-terminated UTF-16 that outlives the call; LR_LOADFROMFILE makes
    // the name a path; failure returns null.
    unsafe {
        u32api::LoadImageW(
            null_mut(),
            wide.as_ptr(),
            u32api::IMAGE_ICON,
            size,
            size,
            u32api::LR_LOADFROMFILE,
        )
    }
}

/// A tab pressed with the left button.
#[derive(Clone, Copy)]
pub(super) struct TabDrag {
    /// Where the tab is now (it moves as it is dragged).
    pub index: usize,
    /// Where it was when pressed, for `Esc`.
    pub origin: usize,
    /// Pointer x at the press, to tell a click from a drag.
    pub press_x: i32,
    /// Distance from the tab's left edge to the pointer at the press.
    pub grab_dx: i32,
    /// Pointer x now.
    pub x: i32,
    /// The pointer moved far enough: the tab follows it.
    pub started: bool,
}

impl ChromeState {
    pub(super) fn new() -> ChromeState {
        ChromeState {
            hover: Hit::None,
            pressed: None,
            mouse_tracking: false,
            nc_tracking: false,
            maximized: false,
            strip_dirty: true,
            scroll: 0,
            drag: None,
            wheel: WheelAccumulator::default(),
            tab_icons: TabIcons::default(),
            icon_small: null_mut(),
            icon_big: null_mut(),
        }
    }
}

/// Applies the DWM attributes of the theme to the window (all failures are ignored).
pub(super) fn apply_dwm(dwm: &Dwm, hwnd: Hwnd, colors: &Colors) {
    let palette = theme::chrome_palette(colors);
    dwm.set_dark_mode(hwnd, theme::is_dark(colors));
    dwm.set_round_corners(hwnd);
    dwm.set_caption_color(hwnd, rgb(palette.strip.r, palette.strip.g, palette.strip.b));
    dwm.set_border_color(
        hwnd,
        rgb(palette.border.r, palette.border.g, palette.border.b),
    );
    dwm.extend_top_one_pixel(hwnd);
}

thread_local! {
    static DPI_API: DpiApi = DpiApi::load();
}

/// `RT_GROUP_ICON` ids embedded in the executable (`docs/ENVIRONMENT.md`).
fn icon_resource(choice: IconChoice) -> usize {
    match choice {
        IconChoice::Rusted => 1,
        IconChoice::Forged => 2,
    }
}

/// Loads the embedded icon `choice` at `size` x `size` pixels. Null when the executable has no
/// icon resources (the unit-test binaries). The caller owns the handle (`DestroyIcon`).
pub(super) fn load_icon(choice: IconChoice, size: i32) -> Handle {
    // SAFETY: a null module name returns the handle of the running executable.
    let instance = unsafe { kernel32::GetModuleHandleW(null()) };
    // SAFETY: the resource id is a small integer smuggled through the name pointer, as the API
    // wants; failure returns null.
    unsafe {
        u32api::LoadImageW(
            instance,
            u32api::int_resource(icon_resource(choice)),
            u32api::IMAGE_ICON,
            size,
            size,
            0,
        )
    }
}

/// `WM_NCCALCSIZE` with `wparam` true: the client area is the whole window. A maximized window
/// extends past the monitor by the size of its (now invisible) frame, so each side loses that
/// much and nothing is cut off. Needs no state, so it also works while the window is created.
pub(super) fn nc_calc_size(hwnd: Hwnd, lparam: Lparam) {
    // SAFETY: plain call with a window handle.
    if unsafe { u32api::IsZoomed(hwnd) } == 0 {
        return;
    }
    let (fx, fy) = DPI_API.with(|api| {
        let dpi = api.dpi_for_window(hwnd).unwrap_or(96);
        let padded = api.system_metric(u32api::SM_CXPADDEDBORDER, dpi);
        (
            api.system_metric(u32api::SM_CXSIZEFRAME, dpi) + padded,
            api.system_metric(u32api::SM_CYSIZEFRAME, dpi) + padded,
        )
    });
    // SAFETY: for `WM_NCCALCSIZE` with a true `wparam`, `lparam` points to an
    // NCCALCSIZE_PARAMS that is valid and writable for the duration of the message.
    let params = unsafe { &mut *(lparam as *mut u32api::NcCalcSizeParams) };
    let r = &mut params.rects[0];
    r.left += fx;
    r.right -= fx;
    r.top += fy;
    r.bottom -= fy;
}

fn edge_code(edge: Edge) -> isize {
    match edge {
        Edge::Top => u32api::HTTOP,
        Edge::Bottom => u32api::HTBOTTOM,
        Edge::Left => u32api::HTLEFT,
        Edge::Right => u32api::HTRIGHT,
        Edge::TopLeft => u32api::HTTOPLEFT,
        Edge::TopRight => u32api::HTTOPRIGHT,
        Edge::BottomLeft => u32api::HTBOTTOMLEFT,
        Edge::BottomRight => u32api::HTBOTTOMRIGHT,
    }
}

fn is_caption_button(hit: Hit) -> bool {
    matches!(hit, Hit::Minimize | Hit::Maximize | Hit::Close)
}

/// `WM_NCHITTEST` answer for a client position, from the pure geometry. With `single_tab`
/// the body of the tab drags the window; with several tabs it is the client's (selecting and
/// reordering).
fn hit_test_code(edge: Option<Edge>, hit: Hit, single_tab: bool) -> isize {
    // The caption buttons keep their top row: a resize edge there would make them half dead.
    let edge = edge.filter(|e| {
        !(is_caption_button(hit) && matches!(e, Edge::Top | Edge::TopLeft | Edge::TopRight))
    });
    if let Some(edge) = edge {
        return edge_code(edge);
    }
    match hit {
        Hit::Maximize => u32api::HTMAXBUTTON,
        Hit::Caption => u32api::HTCAPTION,
        // With a single tab, dragging the tab drags the window.
        Hit::Tab(_) if single_tab => u32api::HTCAPTION,
        _ => u32api::HTCLIENT,
    }
}

impl State {
    fn client_size(&self) -> (i32, i32) {
        self.renderer.surface_size()
    }

    fn strip_height(&self) -> i32 {
        self.renderer.metrics().strip_h as i32
    }

    /// What lies under the client position `(x, y)` in the strip.
    pub(super) fn hit_at(&self, x: i32, y: i32) -> Hit {
        hit_test(&self.strip_layout_now(), x, y)
    }

    /// Paints the strip into the back buffer.
    pub(super) fn paint_strip(&mut self) {
        let titles: Vec<String> = (0..self.tab_count())
            .map(|i| self.tab_title_at(i))
            .collect();
        let tabs = self.tab_views(&titles);
        let width = self.client_size().0.max(0) as u32;
        let layout =
            self.renderer
                .strip_layout(width, &tabs, self.chrome.maximized, self.chrome.scroll);
        // The layout clamps the scroll position; remember what it settled on.
        self.chrome.scroll = layout.first;
        let drag = self
            .chrome
            .drag
            .filter(|d| d.started)
            .map(|d| (d.index, d.x - d.grab_dx));
        let small = DPI_API.with(|api| api.system_metric(u32api::SM_CXSMICON, self.renderer.dpi()));
        let tab_icons: Vec<Handle> = (0..self.tab_count())
            .map(|i| match self.tab_icon_key(i) {
                Some(key) => self.chrome.tab_icons.get(&key, small),
                None => null_mut(),
            })
            .collect();
        let failed = self.tab_failed_flags();
        let view = StripView {
            layout: &layout,
            tabs: &tabs,
            icon: self.chrome.icon_small,
            tab_icons: &tab_icons,
            failed: &failed,
            hover: self.chrome.hover,
            pressed: self.chrome.pressed,
            focused: self.focused,
            maximized: self.chrome.maximized,
            drag,
        };
        self.renderer.paint_strip(&view);
        self.chrome.strip_dirty = false;
    }

    /// Marks the strip for repainting and invalidates its rectangle.
    pub(super) fn invalidate_strip(&mut self) {
        self.chrome.strip_dirty = true;
        let rect = Rect {
            left: 0,
            top: 0,
            right: self.client_size().0,
            bottom: self.strip_height(),
        };
        // SAFETY: valid window handle and a live RECT; no background erase.
        unsafe { u32api::InvalidateRect(self.hwnd, &rect, 0) };
    }

    fn set_hover(&mut self, hit: Hit) -> bool {
        let changed = self.chrome.hover != hit;
        if changed {
            self.chrome.hover = hit;
            self.invalidate_strip();
        }
        changed
    }

    pub(super) fn set_pressed(&mut self, pressed: Option<Hit>) {
        if self.chrome.pressed != pressed {
            self.chrome.pressed = pressed;
            self.invalidate_strip();
        }
    }

    fn repaint(update: bool) -> Outcome {
        Outcome {
            update,
            ..Outcome::default()
        }
    }

    // ----- non-client messages -----

    /// `WM_NCHITTEST` (screen coordinates in `lparam`).
    pub(super) fn on_nc_hit_test(&mut self, lparam: Lparam) -> Outcome {
        let mut pt = Point {
            x: lparam as i16 as i32,
            y: (lparam >> 16) as i16 as i32,
        };
        // SAFETY: valid window handle and a live POINT.
        unsafe { u32api::ScreenToClient(self.hwnd, &mut pt) };
        let (w, h) = self.client_size();
        let edge = border_hit(
            pt.x,
            pt.y,
            w.max(0) as u32,
            h.max(0) as u32,
            self.renderer.metrics().resize_border,
            self.chrome.maximized,
        );
        // A visible scrollbar sits inside the resize border: its thumb must stay clickable, so
        // the border gives way there, except for the outermost pixels and the corners.
        let m = self.renderer.metrics();
        let over_scrollbar = self.sb.drawn.is_some() && pt.x < w - m.sb_margin as i32;
        let edge = edge.filter(|e| !(*e == Edge::Right && over_scrollbar));
        let hit = self.hit_at(pt.x, pt.y);
        Outcome {
            result: Some(hit_test_code(edge, hit, self.tab_count() == 1)),
            ..Outcome::default()
        }
    }

    /// `WM_GETMINMAXINFO`: the window never gets narrower than the strip needs.
    pub(super) fn on_get_min_max(&mut self, lparam: Lparam) -> Outcome {
        let m = *self.renderer.metrics();
        let (_, cell_h) = self.renderer.cell_size();
        // SAFETY: for `WM_GETMINMAXINFO`, `lparam` points to a MINMAXINFO that is valid and
        // writable for the duration of the message.
        let info = unsafe { &mut *(lparam as *mut MinMaxInfo) };
        info.min_track_size = Point {
            x: m.min_window_width() as i32,
            y: m.strip_h as i32 + 2 * m.padding as i32 + cell_h,
        };
        Outcome::handled()
    }

    /// `WM_NCMOUSEMOVE`: only the maximize button is a non-client control.
    pub(super) fn on_nc_mouse_move(&mut self, wparam: Wparam) -> Outcome {
        let hit = if wparam as isize == u32api::HTMAXBUTTON {
            Hit::Maximize
        } else {
            Hit::None
        };
        if hit == Hit::Maximize {
            self.track_leave(true);
        }
        let changed = self.set_hover(hit);
        Self::repaint(changed)
    }

    /// `WM_NCMOUSELEAVE`.
    pub(super) fn on_nc_mouse_leave(&mut self) -> Outcome {
        self.chrome.nc_tracking = false;
        let changed = self.set_hover(Hit::None);
        self.set_pressed(None);
        Self::repaint(changed)
    }

    /// `WM_MOUSELEAVE`: the pointer left the client area.
    pub(super) fn on_mouse_leave(&mut self) -> Outcome {
        self.chrome.mouse_tracking = false;
        self.links_leave();
        let changed = self.set_hover(Hit::None);
        self.search_pointer_left();
        let sb = self.set_scrollbar_hover(false);
        if sb {
            self.invalidate_dirty();
        }
        let divider = self.divider_drag.is_none() && self.set_divider_hot(None);
        Self::repaint(changed || sb || divider)
    }

    /// Asks for one leave notification (client or non-client) unless one is pending.
    pub(super) fn track_leave(&mut self, non_client: bool) {
        let pending = if non_client {
            &mut self.chrome.nc_tracking
        } else {
            &mut self.chrome.mouse_tracking
        };
        if *pending {
            return;
        }
        *pending = true;
        let mut track = u32api::TrackMouseEventData {
            size: size_of::<u32api::TrackMouseEventData>() as u32,
            flags: u32api::TME_LEAVE | if non_client { u32api::TME_NONCLIENT } else { 0 },
            hwnd: self.hwnd,
            hover_time: 0,
        };
        // SAFETY: `track` is a fully initialized TRACKMOUSEEVENT with its size set.
        unsafe { u32api::TrackMouseEvent(&mut track) };
    }

    /// Non-client button messages: the maximize button (Snap Layouts), double click and the
    /// right click on the caption.
    pub(super) fn on_nc_button(&mut self, msg: u32, wparam: Wparam, lparam: Lparam) -> Outcome {
        let code = wparam as isize;
        match (msg, code) {
            (u32api::WM_NCLBUTTONDOWN, u32api::HTMAXBUTTON) => {
                self.set_pressed(Some(Hit::Maximize));
                Outcome {
                    update: true,
                    ..Outcome::handled()
                }
            }
            (u32api::WM_NCLBUTTONUP, u32api::HTMAXBUTTON)
                if self.chrome.pressed == Some(Hit::Maximize) =>
            {
                self.set_pressed(None);
                self.toggle_maximize();
                Outcome {
                    update: true,
                    ..Outcome::handled()
                }
            }
            (u32api::WM_NCLBUTTONUP, _) if self.chrome.pressed.is_some() => {
                self.set_pressed(None);
                Self::repaint(true)
            }
            (u32api::WM_NCLBUTTONDBLCLK, u32api::HTCAPTION) => {
                self.toggle_maximize();
                Outcome::handled()
            }
            (u32api::WM_NCRBUTTONUP, u32api::HTCAPTION) => Outcome {
                menu: Some((lparam as i16 as i32, (lparam >> 16) as i16 as i32)),
                ..Outcome::handled()
            },
            _ => Outcome::default(),
        }
    }

    fn post_sys_command(&self, command: usize) {
        // SAFETY: plain call; posting to our own window.
        unsafe { u32api::PostMessageW(self.hwnd, u32api::WM_SYSCOMMAND, command, 0) };
    }

    fn toggle_maximize(&self) {
        let command = if self.chrome.maximized {
            u32api::SC_RESTORE
        } else {
            u32api::SC_MAXIMIZE
        };
        self.post_sys_command(command);
    }

    // ----- icons -----

    /// Loads the configured icon at the sizes of the current DPI and gives it to the window
    /// (taskbar, Alt+Tab, system menu) and the tab. The previous icons are destroyed.
    pub(super) fn apply_icons(&mut self) {
        let dpi = self.renderer.dpi();
        let (big_px, small_px) = DPI_API.with(|api| {
            (
                api.system_metric(u32api::SM_CXICON, dpi),
                api.system_metric(u32api::SM_CXSMICON, dpi),
            )
        });
        let choice = self.config.window.icon;
        let (big, small) = (load_icon(choice, big_px), load_icon(choice, small_px));
        self.chrome.tab_icons.clear();
        if cfg!(debug_assertions) {
            let loaded = !big.is_null() && !small.is_null();
            eprintln!("rterm: icon {choice:?} {big_px}/{small_px} px loaded={loaded}");
        }
        for (kind, icon) in [(u32api::ICON_BIG, big), (u32api::ICON_SMALL, small)] {
            // SAFETY: valid window handle; `icon` is a handle we own (or null, which clears
            // the icon). The window procedure is re-entered with the state borrowed and lets
            // `DefWindowProcW` store it.
            unsafe { u32api::SendMessageW(self.hwnd, u32api::WM_SETICON, kind, icon as isize) };
        }
        for old in [
            std::mem::replace(&mut self.chrome.icon_big, big),
            std::mem::replace(&mut self.chrome.icon_small, small),
        ] {
            if !old.is_null() {
                // SAFETY: an icon we created and the window no longer uses.
                unsafe { u32api::DestroyIcon(old) };
            }
        }
        self.invalidate_strip();
    }

    // ----- strip clicks (client messages) -----

    /// A button message while the pointer is over the strip (or a strip press is in flight).
    /// `None` when the message is not the strip's: the pointer is in the body, or a mouse
    /// drag that started there (a reported press or a selection) still owns the buttons.
    pub(super) fn strip_button(
        &mut self,
        button: crate::core::input::Button,
        down: bool,
        at: (i32, i32),
    ) -> Option<Outcome> {
        use crate::core::input::Button;
        let owned_elsewhere = self.mouse.held != 0 || self.mouse.selecting;
        let in_strip = at.1 < self.strip_height() && at.1 >= 0;
        if owned_elsewhere || !(in_strip || self.chrome.pressed.is_some()) {
            return None;
        }
        let hit = self.hit_at(at.0, at.1);
        let outcome = match (button, down) {
            (Button::Left, true) => {
                let pressable = !matches!(hit, Hit::Caption | Hit::None);
                if pressable {
                    self.set_pressed(Some(hit));
                    // A tab is selected as soon as it is pressed, and can be dragged from there
                    // (before the capture: selecting a tab ends the capture of the old one).
                    if let Hit::Tab(index) = hit {
                        self.begin_tab_press(index, at.0);
                    }
                    self.capture();
                }
                Self::repaint(true)
            }
            (Button::Left, false) => match self.chrome.pressed {
                Some(pressed) => {
                    self.release_capture();
                    self.set_pressed(None);
                    self.end_tab_drag(false);
                    if pressed == hit {
                        return Some(self.activate(hit));
                    }
                    Self::repaint(true)
                }
                None => Outcome::handled(),
            },
            (Button::Middle, false) if matches!(hit, Hit::Tab(_) | Hit::TabClose(_)) => match hit {
                Hit::Tab(i) | Hit::TabClose(i) => self.close_tab_request(i),
                _ => Outcome::handled(),
            },
            (Button::Right, false) if hit == Hit::NewTab => {
                let mut pt = Point { x: at.0, y: at.1 };
                // SAFETY: valid window handle and a live POINT.
                unsafe { u32api::ClientToScreen(self.hwnd, &mut pt) };
                let names = self.profile_entries().into_iter().map(|e| e.name).collect();
                Outcome {
                    profile_menu: Some((pt.x, pt.y, names)),
                    ..Outcome::handled()
                }
            }
            (Button::Right, false) if hit == Hit::Caption => {
                let mut pt = Point { x: at.0, y: at.1 };
                // SAFETY: valid window handle and a live POINT.
                unsafe { u32api::ClientToScreen(self.hwnd, &mut pt) };
                Outcome {
                    menu: Some((pt.x, pt.y)),
                    ..Outcome::handled()
                }
            }
            _ => Outcome::handled(),
        };
        Some(outcome)
    }

    /// The wheel over the strip scrolls the tabs. `None` when the pointer is below it.
    pub(super) fn strip_wheel(&mut self, delta: i32, at: (i32, i32)) -> Option<Outcome> {
        if at.1 < 0 || at.1 >= self.strip_height() {
            return None;
        }
        let notches = self.chrome.wheel.add(delta, 1);
        if notches != 0 {
            // Wheel up goes towards the first tab.
            self.scroll_strip(-(notches as isize));
        }
        Some(Outcome::handled())
    }

    /// Pointer motion over the strip, or while a strip press is held. `None` when the strip
    /// has nothing to do with it (the caller handles it as a body event).
    pub(super) fn strip_motion(&mut self, at: (i32, i32)) -> Option<Outcome> {
        let owned_elsewhere = self.mouse.held != 0 || self.mouse.selecting;
        let in_strip = at.1 < self.strip_height();
        self.track_leave(false);
        if owned_elsewhere || !(in_strip || self.chrome.pressed.is_some()) {
            self.set_hover(Hit::None);
            return None;
        }
        if self.chrome.drag.is_some() {
            self.drag_tab_to(at.0);
            return Some(Self::repaint(true));
        }
        let hit = self.hit_at(at.0, at.1);
        let changed = self.set_hover(hit);
        Some(Self::repaint(changed))
    }

    /// Runs what a released strip control does.
    fn activate(&mut self, hit: Hit) -> Outcome {
        match hit {
            Hit::Minimize => self.post_sys_command(SC_MINIMIZE),
            Hit::Maximize => self.toggle_maximize(),
            Hit::Close => {
                // SAFETY: plain call; posting to our own window.
                unsafe { u32api::PostMessageW(self.hwnd, u32api::WM_CLOSE, 0, 0) };
            }
            // The last tab's "x" closes the window.
            Hit::TabClose(index) => return self.close_tab_request(index),
            Hit::NewTab => self.open_default_tab(),
            Hit::ScrollLeft => self.scroll_strip(-1),
            Hit::ScrollRight => self.scroll_strip(1),
            _ => {}
        }
        Self::repaint(true)
    }

    /// `--config <file>` for a new window, when the file exists (an explicit file that does
    /// not exist would stop the window from opening; the default one is found by itself).
    fn config_args(&self) -> Vec<String> {
        match self.config_path.as_ref().filter(|p| p.is_file()) {
            Some(path) => vec!["--config".to_string(), path.display().to_string()],
            None => Vec::new(),
        }
    }

    /// The settings program in a window of its own (`[window] settings_ui = window`, and the
    /// fallback when the modal cannot open): `rusty-config.exe` from this executable's folder on
    /// the config file in use; a short message there when the tool is missing.
    pub(super) fn open_settings_window(&self) {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(std::path::Path::to_path_buf))
            .unwrap_or_default();
        let tool_found = exe_dir.join(spawn::SETTINGS_TOOL).is_file();
        let args = spawn::settings_args(
            &exe_dir,
            tool_found,
            self.config_path.as_deref(),
            &self.config_args(),
        );
        if let Err(e) = spawn::launch_self(&args) {
            eprintln!("rterm: cannot open the settings window: {e}");
        }
    }
}

/// Shows the profile menu of the "+" button at screen position `at` and, when a profile is
/// picked, posts `WM_NEW_TAB` with its number. Modal: call it only with the state borrow
/// released.
pub(super) fn show_profile_menu(hwnd: Hwnd, at: (i32, i32), names: &[String]) {
    if names.is_empty() {
        return;
    }
    // SAFETY: plain call; the menu is destroyed below.
    let menu = unsafe { u32api::CreatePopupMenu() };
    if menu.is_null() {
        return;
    }
    for (i, name) in names.iter().enumerate() {
        let text = to_wide(name);
        // SAFETY: `menu` is the popup menu made above and `text` is NUL-terminated UTF-16 that
        // outlives the call (the menu copies it).
        unsafe { u32api::AppendMenuW(menu, u32api::MF_STRING, i + 1, text.as_ptr()) };
    }
    // SAFETY: with TPM_RETURNCMD the call returns the chosen item (0 for none) instead of
    // posting it.
    let picked = unsafe {
        u32api::TrackPopupMenu(
            menu,
            u32api::TPM_RETURNCMD | u32api::TPM_RIGHTBUTTON,
            at.0,
            at.1,
            0,
            hwnd,
            null(),
        )
    };
    // SAFETY: the menu is ours and no longer shown.
    unsafe { u32api::DestroyMenu(menu) };
    if picked > 0 {
        // SAFETY: plain call; posting to the window.
        unsafe { u32api::PostMessageW(hwnd, super::WM_NEW_TAB, picked as usize, 0) };
    }
}

/// Shows the context menu `entries` at screen position `at` and, when an entry is picked, posts
/// `WM_MENU_ACTION` with its id. Modal: call it only with the state borrow released.
pub(super) fn show_context_menu(hwnd: Hwnd, at: (i32, i32), entries: &[menu::Entry]) {
    // SAFETY: plain call; the menu is destroyed below.
    let popup = unsafe { u32api::CreatePopupMenu() };
    if popup.is_null() {
        return;
    }
    for entry in entries {
        let (flags, id, text) = match entry {
            menu::Entry::Separator => (u32api::MF_SEPARATOR, 0, Vec::new()),
            menu::Entry::Item { id, text, enabled } => {
                let grey = if *enabled { 0 } else { u32api::MF_GRAYED };
                (u32api::MF_STRING | grey, *id, to_wide(text))
            }
        };
        let text = if text.is_empty() {
            null()
        } else {
            text.as_ptr()
        };
        // SAFETY: `popup` is the menu made above; `text` is null (a separator) or NUL-terminated
        // UTF-16 that outlives the call (the menu copies it).
        unsafe { u32api::AppendMenuW(popup, flags, id, text) };
    }
    // SAFETY: with TPM_RETURNCMD the call returns the chosen item (0 for none) instead of
    // posting it.
    let picked = unsafe {
        u32api::TrackPopupMenu(
            popup,
            u32api::TPM_RETURNCMD | u32api::TPM_RIGHTBUTTON,
            at.0,
            at.1,
            0,
            hwnd,
            null(),
        )
    };
    // SAFETY: the menu is ours and no longer shown.
    unsafe { u32api::DestroyMenu(popup) };
    if picked > 0 {
        // SAFETY: plain call; posting to the window.
        unsafe { u32api::PostMessageW(hwnd, super::WM_MENU_ACTION, picked as usize, 0) };
    }
}

/// Shows the system menu of the window at screen position `(x, y)` and runs the command the
/// user picks. Modal: call it only with the state borrow released.
pub(super) fn show_system_menu(hwnd: Hwnd, x: i32, y: i32) {
    // SAFETY: plain call; a null result (no menu) is handled below.
    let menu = unsafe { u32api::GetSystemMenu(hwnd, 0) };
    if menu.is_null() {
        return;
    }
    // SAFETY: `menu` is the window's system menu; with TPM_RETURNCMD the call returns the
    // chosen command (0 for none) instead of posting it.
    let command = unsafe {
        u32api::TrackPopupMenu(
            menu,
            u32api::TPM_RETURNCMD | u32api::TPM_RIGHTBUTTON,
            x,
            y,
            0,
            hwnd,
            null(),
        )
    };
    if command != 0 {
        // SAFETY: plain call; posting to the window.
        unsafe { u32api::PostMessageW(hwnd, u32api::WM_SYSCOMMAND, command as usize, 0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profile_icon_file_is_loaded_once_per_size_and_a_missing_one_is_null() {
        let path = std::env::temp_dir().join(format!("rterm-icon-{}.ico", std::process::id()));
        std::fs::write(&path, include_bytes!("../../../res/rterm-forged.ico")).expect("write");
        let key = path.display().to_string();
        let mut icons = TabIcons::default();
        let first = icons.get(&key, 16);
        assert!(!first.is_null(), "the icon file did not load");
        assert_eq!(icons.get(&key, 16), first, "loaded again for the same size");
        // Another size (a DPI change) drops what was loaded and loads at the new size.
        assert!(!icons.get(&key, 24).is_null());
        assert_eq!(icons.loaded.len(), 1);
        assert!(icons.get(r"C:\no\such\icon.ico", 24).is_null());
        icons.clear();
        assert!(icons.loaded.is_empty());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn hit_codes_follow_the_design() {
        use u32api::*;
        assert_eq!(hit_test_code(None, Hit::Maximize, true), HTMAXBUTTON);
        assert_eq!(hit_test_code(None, Hit::Caption, true), HTCAPTION);
        // One tab: its body drags the window. Several: it is the client's, to select and reorder.
        assert_eq!(hit_test_code(None, Hit::Tab(0), true), HTCAPTION);
        assert_eq!(hit_test_code(None, Hit::Tab(0), false), HTCLIENT);
        assert_eq!(hit_test_code(None, Hit::Caption, false), HTCAPTION);
        for hit in [Hit::Minimize, Hit::Close, Hit::NewTab, Hit::TabClose(0)] {
            assert_eq!(hit_test_code(None, hit, true), HTCLIENT);
            assert_eq!(hit_test_code(None, hit, false), HTCLIENT);
        }
        // Edges win over the strip background, but not over the caption buttons' top row.
        assert_eq!(hit_test_code(Some(Edge::Top), Hit::Caption, true), HTTOP);
        assert_eq!(hit_test_code(Some(Edge::Top), Hit::Close, true), HTCLIENT);
        assert_eq!(
            hit_test_code(Some(Edge::TopRight), Hit::Maximize, true),
            HTMAXBUTTON
        );
        assert_eq!(hit_test_code(Some(Edge::Right), Hit::Close, true), HTRIGHT);
        assert_eq!(
            hit_test_code(Some(Edge::BottomLeft), Hit::None, true),
            HTBOTTOMLEFT
        );
    }
}
