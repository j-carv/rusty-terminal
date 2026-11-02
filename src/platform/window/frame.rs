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
use crate::core::chrome::{border_hit, hit_test, Edge, Hit, StripLayout, TabView};
use crate::core::config::{Colors, IconChoice};
use crate::platform::render::StripView;
use crate::platform::spawn;
use crate::platform::theme;
use crate::sys::dwmapi::Dwm;
use crate::sys::gdi32::rgb;
use crate::sys::kernel32::{self, Handle};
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
    /// Name of the shell, shown as the tab title until the program sets one.
    pub shell_name: String,
    /// Application icon (small size) drawn in the tab; null when the executable has none.
    pub icon_small: Handle,
    /// Application icon (big size) for the taskbar and Alt+Tab.
    icon_big: Handle,
}

impl ChromeState {
    pub(super) fn new(shell_name: String) -> ChromeState {
        ChromeState {
            hover: Hit::None,
            pressed: None,
            mouse_tracking: false,
            nc_tracking: false,
            maximized: false,
            strip_dirty: true,
            shell_name,
            icon_small: null_mut(),
            icon_big: null_mut(),
        }
    }
}

/// The program name of a command line, without directory or extension (`cmd.exe /k x` is
/// `cmd`), for the tab title.
pub(super) fn shell_name(cmd: &str) -> String {
    let cmd = cmd.trim_start();
    let program = match cmd.strip_prefix('"') {
        Some(rest) => rest.split('"').next().unwrap_or(""),
        None => cmd.split_whitespace().next().unwrap_or(""),
    };
    let file = program.rsplit(['\\', '/']).next().unwrap_or(program);
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    if stem.is_empty() {
        "Rusty".to_string()
    } else {
        stem.to_string()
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

/// `WM_NCHITTEST` answer for a client position, from the pure geometry.
fn hit_test_code(edge: Option<Edge>, hit: Hit) -> isize {
    // The caption buttons keep their top row: a resize edge there would make them half dead.
    let edge = edge.filter(|e| {
        !(is_caption_button(hit) && matches!(e, Edge::Top | Edge::TopLeft | Edge::TopRight))
    });
    if let Some(edge) = edge {
        return edge_code(edge);
    }
    match hit {
        Hit::Maximize => u32api::HTMAXBUTTON,
        // With a single tab, dragging the tab drags the window.
        Hit::Caption | Hit::Tab(_) => u32api::HTCAPTION,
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

    /// Title of the (only) tab: what the program set, or the shell's name.
    pub(super) fn tab_title(&self) -> String {
        let title = &self.session.term.grid.title;
        if title.is_empty() {
            self.chrome.shell_name.clone()
        } else {
            title.clone()
        }
    }

    fn current_layout(&self) -> StripLayout {
        let tabs = [TabView {
            title: "",
            active: true,
            activity: false,
            bell: false,
        }];
        self.renderer.strip_layout(
            self.client_size().0.max(0) as u32,
            &tabs,
            self.chrome.maximized,
        )
    }

    /// What lies under the client position `(x, y)` in the strip.
    pub(super) fn hit_at(&self, x: i32, y: i32) -> Hit {
        hit_test(&self.current_layout(), x, y)
    }

    /// Paints the strip into the back buffer.
    pub(super) fn paint_strip(&mut self) {
        let title = self.tab_title();
        let tabs = [TabView {
            title: &title,
            active: true,
            activity: false,
            bell: false,
        }];
        let layout = self.renderer.strip_layout(
            self.client_size().0.max(0) as u32,
            &tabs,
            self.chrome.maximized,
        );
        let view = StripView {
            layout: &layout,
            tabs: &tabs,
            icon: self.chrome.icon_small,
            hover: self.chrome.hover,
            pressed: self.chrome.pressed,
            focused: self.focused,
            maximized: self.chrome.maximized,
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
            result: Some(hit_test_code(edge, hit)),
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
        let changed = self.set_hover(Hit::None);
        let sb = self.set_scrollbar_hover(false);
        if sb {
            self.invalidate_dirty();
        }
        Self::repaint(changed || sb)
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
                    self.capture();
                }
                Self::repaint(true)
            }
            (Button::Left, false) => match self.chrome.pressed {
                Some(pressed) => {
                    self.release_capture();
                    self.set_pressed(None);
                    if pressed == hit {
                        self.activate(hit);
                    }
                    Self::repaint(true)
                }
                None => Outcome::handled(),
            },
            (Button::Middle, false) if matches!(hit, Hit::Tab(_)) => {
                self.activate(Hit::TabClose(0));
                Outcome::handled()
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
        let hit = self.hit_at(at.0, at.1);
        let changed = self.set_hover(hit);
        Some(Self::repaint(changed))
    }

    /// Runs what a released strip control does.
    fn activate(&mut self, hit: Hit) {
        match hit {
            Hit::Minimize => self.post_sys_command(SC_MINIMIZE),
            Hit::Maximize => self.toggle_maximize(),
            // Closing the only tab closes the window.
            Hit::Close | Hit::TabClose(_) => {
                // SAFETY: plain call; posting to our own window.
                unsafe { u32api::PostMessageW(self.hwnd, u32api::WM_CLOSE, 0, 0) };
            }
            Hit::NewTab => self.open_new_window(),
            _ => {}
        }
    }

    /// `--config <file>` for a new window, when the file exists (an explicit file that does
    /// not exist would stop the window from opening; the default one is found by itself).
    fn config_args(&self) -> Vec<String> {
        match self.config_path.as_ref().filter(|p| p.is_file()) {
            Some(path) => vec!["--config".to_string(), path.display().to_string()],
            None => Vec::new(),
        }
    }

    /// "+": until tabs exist, a new Rusty window running the same shell.
    fn open_new_window(&self) {
        let mut args = vec!["--cmd".to_string(), self.cmd.clone()];
        args.extend(self.config_args());
        if let Err(e) = spawn::launch_self(&args) {
            eprintln!("rterm: cannot open a new window: {e}");
        }
    }

    /// `Ctrl+,`: a small Rusty window running `rusty-config.exe` from this executable's folder
    /// on the config file in use; a short message there when the tool is missing.
    pub(super) fn open_settings(&self) {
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
    fn shell_name_is_the_program_without_directory_and_extension() {
        assert_eq!(shell_name("cmd.exe"), "cmd");
        assert_eq!(shell_name("cmd.exe /k dir"), "cmd");
        assert_eq!(
            shell_name(r#""C:\Program Files\PowerShell\7\pwsh.exe" -NoLogo"#),
            "pwsh"
        );
        assert_eq!(shell_name("  wsl"), "wsl");
        assert_eq!(shell_name(""), "Rusty");
    }

    #[test]
    fn hit_codes_follow_the_design() {
        use u32api::*;
        assert_eq!(hit_test_code(None, Hit::Maximize), HTMAXBUTTON);
        assert_eq!(hit_test_code(None, Hit::Caption), HTCAPTION);
        assert_eq!(hit_test_code(None, Hit::Tab(0)), HTCAPTION);
        for hit in [Hit::Minimize, Hit::Close, Hit::NewTab, Hit::TabClose(0)] {
            assert_eq!(hit_test_code(None, hit), HTCLIENT);
        }
        // Edges win over the strip background, but not over the caption buttons' top row.
        assert_eq!(hit_test_code(Some(Edge::Top), Hit::Caption), HTTOP);
        assert_eq!(hit_test_code(Some(Edge::Top), Hit::Close), HTCLIENT);
        assert_eq!(
            hit_test_code(Some(Edge::TopRight), Hit::Maximize),
            HTMAXBUTTON
        );
        assert_eq!(hit_test_code(Some(Edge::Right), Hit::Close), HTRIGHT);
        assert_eq!(
            hit_test_code(Some(Edge::BottomLeft), Hit::None),
            HTBOTTOMLEFT
        );
    }
}
