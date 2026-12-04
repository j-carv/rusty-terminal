//! user32 declarations used by the window layer: types, constants and `extern "system"`
//! functions as in the Windows SDK headers (x64 layouts).
//!
//! DPI-related entry points that older Windows (or Wine) may lack are not linked
//! statically; see [`DpiApi`], which resolves them with `GetProcAddress`.

use super::kernel32::{self, Bool, Handle};
use std::ffi::c_void;

pub type Hwnd = *mut c_void;
pub type Hdc = *mut c_void;
pub type Hmenu = *mut c_void;
pub type Hinstance = *mut c_void;
pub type Hcursor = *mut c_void;
pub type Hbrush = *mut c_void;
pub type Wparam = usize;
pub type Lparam = isize;
pub type Lresult = isize;
pub type WndProc = unsafe extern "system" fn(Hwnd, u32, Wparam, Lparam) -> Lresult;

// ----- window messages -----
pub const WM_DESTROY: u32 = 0x0002;
pub const WM_SIZE: u32 = 0x0005;
pub const WM_COPYDATA: u32 = 0x004A;
pub const WM_GETMINMAXINFO: u32 = 0x0024;
pub const WM_GETICON: u32 = 0x007F;
pub const WM_SETICON: u32 = 0x0080;
pub const WM_NCCALCSIZE: u32 = 0x0083;
pub const WM_NCHITTEST: u32 = 0x0084;
pub const WM_NCACTIVATE: u32 = 0x0086;
pub const WM_NCMOUSEMOVE: u32 = 0x00A0;
pub const WM_NCLBUTTONDOWN: u32 = 0x00A1;
pub const WM_NCLBUTTONUP: u32 = 0x00A2;
pub const WM_NCLBUTTONDBLCLK: u32 = 0x00A3;
pub const WM_NCRBUTTONUP: u32 = 0x00A5;
pub const WM_SYSCOMMAND: u32 = 0x0112;
pub const WM_MOUSELEAVE: u32 = 0x02A3;
pub const WM_NCMOUSELEAVE: u32 = 0x02A2;
pub const WM_SETFOCUS: u32 = 0x0007;
pub const WM_KILLFOCUS: u32 = 0x0008;
pub const WM_PAINT: u32 = 0x000F;
pub const WM_CLOSE: u32 = 0x0010;
pub const WM_ERASEBKGND: u32 = 0x0014;
pub const WM_SETCURSOR: u32 = 0x0020;
pub const WM_HOTKEY: u32 = 0x0312;
/// `RegisterHotKey` modifiers.
pub const MOD_ALT: u32 = 0x1;
pub const MOD_CONTROL: u32 = 0x2;
pub const MOD_SHIFT: u32 = 0x4;
pub const MOD_NOREPEAT: u32 = 0x4000;
/// `SystemParametersInfoW` action: the work area of the primary monitor, as a `RECT`.
pub const SPI_GETWORKAREA: u32 = 0x0030;
pub const SW_HIDE: i32 = 0;
pub const WM_DRAWITEM: u32 = 0x002B;
pub const WM_MEASUREITEM: u32 = 0x002C;
pub const WM_KEYDOWN: u32 = 0x0100;
pub const WM_KEYUP: u32 = 0x0101;
pub const WM_CHAR: u32 = 0x0102;
pub const WM_DEADCHAR: u32 = 0x0103;
pub const WM_SYSKEYDOWN: u32 = 0x0104;
pub const WM_SYSKEYUP: u32 = 0x0105;
pub const WM_SYSCHAR: u32 = 0x0106;
pub const WM_SYSDEADCHAR: u32 = 0x0107;
pub const WM_IME_STARTCOMPOSITION: u32 = 0x010D;
pub const WM_IME_ENDCOMPOSITION: u32 = 0x010E;
pub const WM_IME_COMPOSITION: u32 = 0x010F;
pub const WM_CANCELMODE: u32 = 0x001F;
pub const WM_MOUSEMOVE: u32 = 0x0200;
pub const WM_LBUTTONDOWN: u32 = 0x0201;
pub const WM_LBUTTONUP: u32 = 0x0202;
pub const WM_RBUTTONDOWN: u32 = 0x0204;
pub const WM_RBUTTONUP: u32 = 0x0205;
pub const WM_MBUTTONDOWN: u32 = 0x0207;
pub const WM_MBUTTONUP: u32 = 0x0208;
pub const WM_MOUSEWHEEL: u32 = 0x020A;
pub const WM_MOUSEHWHEEL: u32 = 0x020E;
pub const WM_CAPTURECHANGED: u32 = 0x0215;
pub const WM_IME_CHAR: u32 = 0x0286;
/// `WM_SETCURSOR` hit-test code for the client area.
pub const HTCLIENT: isize = 1;
pub const WM_TIMER: u32 = 0x0113;
pub const WM_DPICHANGED: u32 = 0x02E0;
/// `GetQueueStatus` flags: keyboard and mouse messages.
pub const QS_INPUT: u32 = 0x0407;
/// `PeekMessageW` flags: remove the message; look only at keyboard and mouse input.
pub const PM_REMOVE: u32 = 1;
pub const PM_QS_INPUT: u32 = QS_INPUT << 16;
pub const WM_APP: u32 = 0x8000;

pub const SIZE_MINIMIZED: usize = 1;
pub const SIZE_MAXIMIZED: usize = 2;

// ----- hit-test codes (`WM_NCHITTEST` results) -----
pub const HTCAPTION: isize = 2;
pub const HTMAXBUTTON: isize = 9;
pub const HTLEFT: isize = 10;
pub const HTRIGHT: isize = 11;
pub const HTTOP: isize = 12;
pub const HTTOPLEFT: isize = 13;
pub const HTTOPRIGHT: isize = 14;
pub const HTBOTTOM: isize = 15;
pub const HTBOTTOMLEFT: isize = 16;
pub const HTBOTTOMRIGHT: isize = 17;

// ----- system commands (`WM_SYSCOMMAND` wparam) -----
pub const SC_MAXIMIZE: usize = 0xF030;
pub const SC_RESTORE: usize = 0xF120;

/// `WM_SETICON` sizes.
pub const ICON_SMALL: usize = 0;
pub const ICON_BIG: usize = 1;
/// `LoadImageW` type and flags.
pub const IMAGE_ICON: u32 = 1;
/// `LoadImageW` flag: `name` is the path of a file.
pub const LR_LOADFROMFILE: u32 = 0x0010;
/// `DrawIconEx` flag: draw the image and the mask.
pub const DI_NORMAL: u32 = 3;
/// `GetSystemMetrics` indexes for icon sizes and window frames.
pub const SM_CXSMICON: i32 = 49;
pub const SM_CYSMICON: i32 = 50;
pub const SM_CXICON: i32 = 11;
pub const SM_CYICON: i32 = 12;
pub const SM_CXSIZEFRAME: i32 = 32;
pub const SM_CYSIZEFRAME: i32 = 33;
pub const SM_CXPADDEDBORDER: i32 = 92;

/// `TrackMouseEvent` flags.
pub const TME_LEAVE: u32 = 0x2;
/// `FlashWindowEx` flags: stop; taskbar button; flash until the window is in front.
pub const FLASHW_STOP: u32 = 0;
pub const FLASHW_TRAY: u32 = 0x2;
pub const FLASHW_TIMERNOFG: u32 = 0xC;
pub const TME_NONCLIENT: u32 = 0x10;
/// `TrackPopupMenu` flags.
pub const TPM_RIGHTBUTTON: u32 = 0x2;
pub const TPM_RETURNCMD: u32 = 0x100;
/// `AppendMenuW` flags: a text item, a greyed one and a separator line.
pub const MF_STRING: u32 = 0;
pub const MF_GRAYED: u32 = 0x1;
pub const MF_SEPARATOR: u32 = 0x800;
/// `AppendMenuW`: the item is measured and drawn by the window (`WM_MEASUREITEM`,
/// `WM_DRAWITEM`); the text argument is then the item's data, not a string.
pub const MF_OWNERDRAW: u32 = 0x100;
/// `MENUINFO::mask`: the background brush and the style.
pub const MIM_BACKGROUND: u32 = 0x2;
pub const MIM_STYLE: u32 = 0x10;
/// `MENUINFO::style`: no column reserved for check marks.
pub const MNS_NOCHECK: u32 = 0x8000_0000;
/// `DRAWITEMSTRUCT::item_state`: the item is the highlighted one.
pub const ODS_SELECTED: u32 = 0x1;
/// `MEASUREITEMSTRUCT`/`DRAWITEMSTRUCT::ctl_type` of a menu item.
pub const ODT_MENU: u32 = 1;
pub const SWP_NOSIZE: u32 = 0x0001;
pub const SWP_FRAMECHANGED: u32 = 0x0020;

/// Clipboard format: NUL-terminated UTF-16 text.
pub const CF_UNICODETEXT: u32 = 13;

// ----- system metrics and parameters -----
/// Full width / height of the rectangle in which a second click counts as a double click.
pub const SM_CXDOUBLECLK: i32 = 36;
pub const SM_CYDOUBLECLK: i32 = 37;
/// `SystemParametersInfoW` action: lines scrolled per wheel notch (`u32::MAX` = one page).
pub const SPI_GETWHEELSCROLLLINES: u32 = 0x0068;
pub const WHEEL_PAGESCROLL: u32 = u32::MAX;

// ----- window styles and show commands -----
pub const WS_OVERLAPPEDWINDOW: u32 = 0x00CF_0000;
pub const WS_CLIPCHILDREN: u32 = 0x0200_0000;
pub const CW_USEDEFAULT: i32 = i32::MIN;
pub const SW_SHOW: i32 = 5;
pub const WS_POPUP: u32 = 0x8000_0000;
pub const WS_SYSMENU: u32 = 0x0008_0000;
pub const WS_MINIMIZEBOX: u32 = 0x0002_0000;
pub const SM_CXSCREEN: i32 = 0;
pub const SM_CYSCREEN: i32 = 1;
/// `MAKEINTRESOURCE(32512)`: the standard arrow.
pub const IDC_ARROW: *const u16 = 32512 as *const u16;
pub const SW_RESTORE: i32 = 9;
pub const SW_SHOWNOACTIVATE: i32 = 4;
pub const CS_HREDRAW: u32 = 0x0002;
pub const CS_VREDRAW: u32 = 0x0001;
pub const IDC_IBEAM: usize = 32513;
pub const GWLP_USERDATA: i32 = -21;
pub const SWP_NOMOVE: u32 = 0x0002;
pub const SWP_NOZORDER: u32 = 0x0004;
pub const SWP_NOACTIVATE: u32 = 0x0010;

/// `DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2` (`(HANDLE)-4`).
pub const DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2: isize = -4;
/// Default DPI when no better information exists.
pub const USER_DEFAULT_SCREEN_DPI: u32 = 96;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

/// `MonitorFromPoint` flag: the nearest monitor when the point is on none.
pub const MONITOR_DEFAULTTONEAREST: u32 = 2;

/// `MONITORINFO`. `size` is the size of the structure, set by the caller.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct MonitorInfo {
    pub size: u32,
    pub monitor: Rect,
    /// The monitor without the taskbar.
    pub work: Rect,
    pub flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn width(&self) -> i32 {
        self.right - self.left
    }

    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }
}

/// `MENUINFO` (`SetMenuInfo`).
#[repr(C)]
pub struct MenuInfo {
    pub size: u32,
    pub mask: u32,
    pub style: u32,
    pub max_height: u32,
    pub background: *mut c_void,
    pub context_help_id: u32,
    pub menu_data: usize,
}

/// `MEASUREITEMSTRUCT` (`WM_MEASUREITEM`): the window fills in the width and the height.
#[repr(C)]
pub struct MeasureItem {
    pub ctl_type: u32,
    pub ctl_id: u32,
    pub item_id: u32,
    pub item_width: u32,
    pub item_height: u32,
    pub item_data: usize,
}

/// `DRAWITEMSTRUCT` (`WM_DRAWITEM`).
#[repr(C)]
pub struct DrawItem {
    pub ctl_type: u32,
    pub ctl_id: u32,
    pub item_id: u32,
    pub item_action: u32,
    pub item_state: u32,
    pub hwnd_item: Hwnd,
    pub dc: Hdc,
    pub rect: Rect,
    pub item_data: usize,
}

/// `MINMAXINFO` (`WM_GETMINMAXINFO`).
#[repr(C)]
pub struct MinMaxInfo {
    pub reserved: Point,
    pub max_size: Point,
    pub max_position: Point,
    pub min_track_size: Point,
    pub max_track_size: Point,
}

/// `NCCALCSIZE_PARAMS` (`WM_NCCALCSIZE` with `wparam` true): `rects[0]` is the proposed window
/// rectangle on entry and the client rectangle on exit.
#[repr(C)]
pub struct NcCalcSizeParams {
    pub rects: [Rect; 3],
    pub pos: *mut c_void,
}

#[repr(C)]
pub struct TrackMouseEventData {
    pub size: u32,
    pub flags: u32,
    pub hwnd: Hwnd,
    pub hover_time: u32,
}

/// `COPYDATASTRUCT` (winuser.h): the data of `WM_COPYDATA`.
#[repr(C)]
pub struct CopyDataStruct {
    pub data: usize,
    pub len: u32,
    pub ptr: *const c_void,
}

/// `FLASHWINFO` (winuser.h).
#[repr(C)]
pub struct FlashInfo {
    pub size: u32,
    pub hwnd: Hwnd,
    pub flags: u32,
    pub count: u32,
    pub timeout: u32,
}

#[repr(C)]
pub struct WndClassExW {
    pub size: u32,
    pub style: u32,
    pub wnd_proc: Option<WndProc>,
    pub cls_extra: i32,
    pub wnd_extra: i32,
    pub instance: Hinstance,
    pub icon: Handle,
    pub cursor: Hcursor,
    pub background: Hbrush,
    pub menu_name: *const u16,
    pub class_name: *const u16,
    pub icon_small: Handle,
}

#[repr(C)]
pub struct Msg {
    pub hwnd: Hwnd,
    pub message: u32,
    pub wparam: Wparam,
    pub lparam: Lparam,
    pub time: u32,
    pub pt: Point,
    pub private: u32,
}

#[repr(C)]
pub struct PaintStruct {
    pub hdc: Hdc,
    pub erase: Bool,
    pub paint: Rect,
    pub restore: Bool,
    pub inc_update: Bool,
    pub reserved: [u8; 32],
}

#[link(name = "user32")]
extern "system" {
    pub fn RegisterClassExW(class: *const WndClassExW) -> u16;
    pub fn CreateWindowExW(
        ex_style: u32,
        class_name: *const u16,
        window_name: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: Hwnd,
        menu: Hmenu,
        instance: Hinstance,
        param: *mut c_void,
    ) -> Hwnd;
    pub fn DefWindowProcW(hwnd: Hwnd, msg: u32, wparam: Wparam, lparam: Lparam) -> Lresult;
    pub fn DestroyWindow(hwnd: Hwnd) -> Bool;
    pub fn FindWindowW(class_name: *const u16, window_name: *const u16) -> Hwnd;
    pub fn EnumWindows(
        callback: unsafe extern "system" fn(Hwnd, Lparam) -> Bool,
        param: Lparam,
    ) -> Bool;
    pub fn GetWindowThreadProcessId(hwnd: Hwnd, process: *mut u32) -> u32;
    pub fn GetClassNameW(hwnd: Hwnd, class: *mut u16, max: i32) -> i32;
    pub fn UpdateWindow(hwnd: Hwnd) -> Bool;
    pub fn SetFocus(hwnd: Hwnd) -> Hwnd;
    pub fn ShowWindow(hwnd: Hwnd, cmd: i32) -> Bool;
    pub fn PeekMessageW(msg: *mut Msg, hwnd: Hwnd, min: u32, max: u32, remove: u32) -> Bool;
    pub fn GetMessageW(msg: *mut Msg, hwnd: Hwnd, min: u32, max: u32) -> Bool;
    pub fn TranslateMessage(msg: *const Msg) -> Bool;
    pub fn DispatchMessageW(msg: *const Msg) -> Lresult;
    pub fn PostMessageW(hwnd: Hwnd, msg: u32, wparam: Wparam, lparam: Lparam) -> Bool;
    pub fn PostQuitMessage(exit_code: i32);
    pub fn BeginPaint(hwnd: Hwnd, ps: *mut PaintStruct) -> Hdc;
    pub fn EndPaint(hwnd: Hwnd, ps: *const PaintStruct) -> Bool;
    pub fn InvalidateRect(hwnd: Hwnd, rect: *const Rect, erase: Bool) -> Bool;
    pub fn GetClientRect(hwnd: Hwnd, rect: *mut Rect) -> Bool;
    pub fn GetWindowRect(hwnd: Hwnd, rect: *mut Rect) -> Bool;
    pub fn SetWindowPos(
        hwnd: Hwnd,
        after: Hwnd,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        flags: u32,
    ) -> Bool;
    pub fn AdjustWindowRectEx(rect: *mut Rect, style: u32, menu: Bool, ex_style: u32) -> Bool;
    pub fn SetTimer(hwnd: Hwnd, id: usize, elapse_ms: u32, func: *const c_void) -> usize;
    pub fn KillTimer(hwnd: Hwnd, id: usize) -> Bool;
    pub fn LoadCursorW(instance: Hinstance, name: *const u16) -> Hcursor;
    pub fn LoadIconW(instance: Hinstance, name: *const u16) -> Handle;
    pub fn SetWindowTextW(hwnd: Hwnd, text: *const u16) -> Bool;
    pub fn GetDC(hwnd: Hwnd) -> Hdc;
    pub fn ReleaseDC(hwnd: Hwnd, dc: Hdc) -> i32;
    pub fn GetKeyState(vk: i32) -> i16;
    pub fn GetKeyboardState(state: *mut u8) -> Bool;
    pub fn GetKeyboardLayout(thread: u32) -> *mut c_void;
    pub fn ToUnicodeEx(
        vk: u32,
        scancode: u32,
        key_state: *const u8,
        buf: *mut u16,
        buf_len: i32,
        flags: u32,
        layout: *mut c_void,
    ) -> i32;
    pub fn SetCursor(cursor: Hcursor) -> Hcursor;
    pub fn GetCursorPos(point: *mut Point) -> Bool;
    pub fn MonitorFromPoint(point: Point, flags: u32) -> *mut c_void;
    pub fn GetMonitorInfoW(monitor: *mut c_void, info: *mut MonitorInfo) -> Bool;
    pub fn OpenClipboard(owner: Hwnd) -> Bool;
    pub fn CloseClipboard() -> Bool;
    pub fn EmptyClipboard() -> Bool;
    pub fn SetClipboardData(format: u32, mem: Handle) -> Handle;
    pub fn GetClipboardData(format: u32) -> Handle;
    pub fn IsClipboardFormatAvailable(format: u32) -> Bool;
    pub fn ScreenToClient(hwnd: Hwnd, point: *mut Point) -> Bool;
    pub fn ClientToScreen(hwnd: Hwnd, point: *mut Point) -> Bool;
    pub fn SetCapture(hwnd: Hwnd) -> Hwnd;
    pub fn ReleaseCapture() -> Bool;
    pub fn GetDoubleClickTime() -> u32;
    pub fn GetSystemMetrics(index: i32) -> i32;
    pub fn GetMessageTime() -> i32;
    pub fn SystemParametersInfoW(action: u32, param: u32, pv: *mut c_void, win_ini: u32) -> Bool;
    pub fn SetWindowLongPtrW(hwnd: Hwnd, index: i32, value: isize) -> isize;
    pub fn GetWindowLongPtrW(hwnd: Hwnd, index: i32) -> isize;
    pub fn TrackMouseEvent(track: *mut TrackMouseEventData) -> Bool;
    pub fn FlashWindowEx(info: *const FlashInfo) -> Bool;
    pub fn IsZoomed(hwnd: Hwnd) -> Bool;
    pub fn GetSystemMenu(hwnd: Hwnd, revert: Bool) -> Hmenu;
    pub fn CreatePopupMenu() -> Hmenu;
    pub fn AppendMenuW(menu: Hmenu, flags: u32, id: usize, text: *const u16) -> Bool;
    pub fn DestroyMenu(menu: Hmenu) -> Bool;
    pub fn SetMenuInfo(menu: Hmenu, info: *const MenuInfo) -> Bool;
    pub fn RegisterHotKey(hwnd: Hwnd, id: i32, modifiers: u32, vk: u32) -> Bool;
    pub fn UnregisterHotKey(hwnd: Hwnd, id: i32) -> Bool;
    pub fn SetForegroundWindow(hwnd: Hwnd) -> Bool;
    pub fn GetForegroundWindow() -> Hwnd;
    pub fn IsWindowVisible(hwnd: Hwnd) -> Bool;
    pub fn IsIconic(hwnd: Hwnd) -> Bool;
    pub fn TrackPopupMenu(
        menu: Hmenu,
        flags: u32,
        x: i32,
        y: i32,
        reserved: i32,
        hwnd: Hwnd,
        rect: *const Rect,
    ) -> Bool;
    pub fn LoadImageW(
        instance: Hinstance,
        name: *const u16,
        kind: u32,
        cx: i32,
        cy: i32,
        flags: u32,
    ) -> Handle;
    pub fn DestroyIcon(icon: Handle) -> Bool;
    pub fn DrawIconEx(
        dc: Hdc,
        x: i32,
        y: i32,
        icon: Handle,
        cx: i32,
        cy: i32,
        step: u32,
        brush: Hbrush,
        flags: u32,
    ) -> Bool;
    pub fn SendMessageW(hwnd: Hwnd, msg: u32, wparam: Wparam, lparam: Lparam) -> Lresult;
}

/// `MAKEINTRESOURCE`: a small integer smuggled through a string pointer.
pub fn int_resource(id: usize) -> *const u16 {
    id as *const u16
}

type SetDpiAwarenessContextFn = unsafe extern "system" fn(isize) -> Bool;
type GetDpiForWindowFn = unsafe extern "system" fn(Hwnd) -> u32;
type GetSystemMetricsForDpiFn = unsafe extern "system" fn(i32, u32) -> i32;
type AdjustWindowRectExForDpiFn = unsafe extern "system" fn(*mut Rect, u32, Bool, u32, u32) -> Bool;

/// Per-monitor DPI entry points of user32 (Windows 10 1607+), resolved at run time so the
/// program still starts where they are missing; every method then falls back gracefully.
#[derive(Clone, Copy, Default)]
pub struct DpiApi {
    set_context: Option<SetDpiAwarenessContextFn>,
    get_for_window: Option<GetDpiForWindowFn>,
    adjust_rect: Option<AdjustWindowRectExForDpiFn>,
    metrics_for_dpi: Option<GetSystemMetricsForDpiFn>,
}

impl DpiApi {
    /// Looks the functions up in user32.
    pub fn load() -> DpiApi {
        let user32 = super::to_wide("user32.dll");
        // SAFETY: `user32` is NUL-terminated UTF-16; user32 is linked, so it is already loaded.
        let module = unsafe { kernel32::GetModuleHandleW(user32.as_ptr()) };
        if module.is_null() {
            return DpiApi::default();
        }
        let find = |name: &std::ffi::CStr| {
            // SAFETY: `module` is a valid module handle and `name` is NUL-terminated ASCII.
            unsafe { kernel32::GetProcAddress(module, name.as_ptr().cast()) }
        };
        // SAFETY (all three): each pointer, when non-null, is the export of that name, whose
        // documented signature matches the function-pointer type it is cast to.
        unsafe {
            let set = find(c"SetProcessDpiAwarenessContext");
            let get = find(c"GetDpiForWindow");
            let adj = find(c"AdjustWindowRectExForDpi");
            let metrics = find(c"GetSystemMetricsForDpi");
            DpiApi {
                metrics_for_dpi: (!metrics.is_null()).then(|| {
                    std::mem::transmute::<*const c_void, GetSystemMetricsForDpiFn>(metrics)
                }),
                set_context: (!set.is_null())
                    .then(|| std::mem::transmute::<*const c_void, SetDpiAwarenessContextFn>(set)),
                get_for_window: (!get.is_null())
                    .then(|| std::mem::transmute::<*const c_void, GetDpiForWindowFn>(get)),
                adjust_rect: (!adj.is_null())
                    .then(|| std::mem::transmute::<*const c_void, AdjustWindowRectExForDpiFn>(adj)),
            }
        }
    }

    /// Opts the process in to per-monitor v2 DPI awareness; false if unavailable or refused.
    pub fn enable_per_monitor_v2(&self) -> bool {
        match self.set_context {
            // SAFETY: the constant is the documented pseudo-handle value for this context.
            Some(f) => unsafe { f(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) != 0 },
            None => false,
        }
    }

    /// DPI of `hwnd`'s monitor, or `None` when the API is missing (callers use 96 or the
    /// screen DC's `LOGPIXELSX`).
    // An invalid window handle makes the call return 0, so it is sound for any `hwnd`.
    #[allow(clippy::not_unsafe_ptr_arg_deref)]
    pub fn dpi_for_window(&self, hwnd: Hwnd) -> Option<u32> {
        // SAFETY: `hwnd` is a window handle; the function returns 0 on failure.
        let dpi = unsafe { self.get_for_window?(hwnd) };
        (dpi != 0).then_some(dpi)
    }

    /// `GetSystemMetrics(index)` as it is at `dpi` (the plain call where the API is missing).
    pub fn system_metric(&self, index: i32, dpi: u32) -> i32 {
        match self.metrics_for_dpi {
            // SAFETY: plain call with two integers.
            Some(f) => unsafe { f(index, dpi) },
            // SAFETY: plain call with one integer.
            None => unsafe { GetSystemMetrics(index) },
        }
    }

    /// Converts a client rectangle into the outer window rectangle for `dpi`.
    pub fn adjust_window_rect(&self, rect: &mut Rect, style: u32, ex_style: u32, dpi: u32) {
        match self.adjust_rect {
            // SAFETY: `rect` is a live RECT.
            Some(f) => unsafe { f(rect, style, 0, ex_style, dpi) },
            // SAFETY: `rect` is a live RECT.
            None => unsafe { AdjustWindowRectEx(rect, style, 0, ex_style) },
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{align_of, offset_of, size_of};

    #[test]
    fn struct_layouts_match_win64_abi() {
        assert_eq!(size_of::<Point>(), 8);
        assert_eq!(size_of::<Rect>(), 16);
        assert_eq!(size_of::<WndClassExW>(), 80);
        assert_eq!(offset_of!(WndClassExW, wnd_proc), 8);
        assert_eq!(offset_of!(WndClassExW, instance), 24);
        assert_eq!(offset_of!(WndClassExW, cursor), 40);
        assert_eq!(offset_of!(WndClassExW, class_name), 64);
        assert_eq!(size_of::<Msg>(), 48);
        assert_eq!(offset_of!(Msg, wparam), 16);
        assert_eq!(offset_of!(Msg, time), 32);
        assert_eq!(size_of::<MinMaxInfo>(), 40);
        assert_eq!(offset_of!(MinMaxInfo, min_track_size), 24);
        assert_eq!(size_of::<NcCalcSizeParams>(), 56);
        assert_eq!(offset_of!(NcCalcSizeParams, pos), 48);
        assert_eq!(size_of::<TrackMouseEventData>(), 24);
        assert_eq!(offset_of!(TrackMouseEventData, hwnd), 8);
        assert_eq!(size_of::<PaintStruct>(), 72);
        assert_eq!(offset_of!(PaintStruct, paint), 12);
        assert_eq!(align_of::<PaintStruct>(), 8);
    }

    #[test]
    fn dpi_api_resolves_or_falls_back() {
        let api = DpiApi::load();
        // Whatever is missing must not crash; a null window has no DPI to report.
        let _ = api.dpi_for_window(std::ptr::null_mut());
        let mut r = Rect {
            left: 0,
            top: 0,
            right: 100,
            bottom: 50,
        };
        api.adjust_window_rect(&mut r, WS_OVERLAPPEDWINDOW, 0, 96);
        assert!(r.width() > 100 && r.height() > 50);
    }
}
