//! The installer's window (`rusty-setup.exe`): one fixed-size window with no system frame,
//! drawn whole by this program in the colours of the terminal and of its site.
//!
//! Each paint builds the frame in a pixel buffer of our own: the shapes come from
//! `setup::draw` (smooth edges, glows), the text from GDI on top, and the result goes to the
//! window in one copy. The install itself is `msiexec` on the `.msi` this program carries,
//! run on a thread so the window stays alive; a timer moves the progress bar only while that
//! runs. Empty space drags the window (`WM_NCHITTEST`), and Tab, Space, Enter and Esc work.

use crate::draw::{self, Canvas, Paint, Rgb};
use crate::plan::{self, Area, Control, Options, Stage, Words};
use crate::sys::gdi32::{self as gdi, Colorref};
use crate::sys::kernel32;
use crate::sys::to_wide;
use crate::sys::user32::{self as u32api, Hdc, Hwnd, Lparam, Lresult, Rect, Wparam};
use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr::{null, null_mut};

const CLASS: &str = "RustySetup";
const WM_INSTALLED: u32 = u32api::WM_APP + 1;
const TIMER: usize = 1;
/// Code shown when `msiexec` could not even start, or there is nothing to install.
const NOT_STARTED: u32 = u32::MAX;

const VK_TAB: usize = 0x09;
const VK_RETURN: usize = 0x0D;
const VK_SHIFT: i32 = 0x10;
const VK_ESCAPE: usize = 0x1B;
const VK_SPACE: usize = 0x20;

/// The pixel buffer a frame is built in, with the DC that draws text on it.
struct Surface {
    dc: Hdc,
    bitmap: gdi::Hbitmap,
    old: gdi::Hgdiobj,
    bits: *mut u32,
    w: i32,
    h: i32,
}

struct Fonts {
    title: gdi::Hfont,
    heading: gdi::Hfont,
    body: gdi::Hfont,
    button: gdi::Hfont,
    small: gdi::Hfont,
}

struct State {
    hwnd: Hwnd,
    dpi: u32,
    stage: Stage,
    options: Options,
    hover: Option<Control>,
    focus: Option<Control>,
    pressed: Option<Control>,
    tracking: bool,
    tick: u32,
    words: &'static Words,
    payload: &'static [u8],
    msi: Option<PathBuf>,
    surface: Option<Surface>,
    fonts: Option<Fonts>,
}

fn cref(c: Rgb) -> Colorref {
    c.0 as u32 | (c.1 as u32) << 8 | (c.2 as u32) << 16
}

impl Surface {
    fn new(w: i32, h: i32) -> Option<Surface> {
        let info = gdi::BitmapInfo {
            header: gdi::BitmapInfoHeader {
                size: std::mem::size_of::<gdi::BitmapInfoHeader>() as u32,
                width: w,
                // Negative: the first row is the top one.
                height: -h,
                planes: 1,
                bit_count: 32,
                compression: gdi::BI_RGB,
                ..Default::default()
            },
            colors: [0],
        };
        let mut bits: *mut c_void = null_mut();
        // SAFETY: a memory DC of the screen; `info` describes a 32-bit top-down bitmap and
        // `bits` receives the address of its pixels, which live as long as the bitmap.
        unsafe {
            let dc = gdi::CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return None;
            }
            let bitmap =
                gdi::CreateDIBSection(dc, &info, gdi::DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bitmap.is_null() || bits.is_null() {
                gdi::DeleteDC(dc);
                return None;
            }
            let old = gdi::SelectObject(dc, bitmap);
            gdi::SetBkMode(dc, gdi::TRANSPARENT);
            Some(Surface {
                dc,
                bitmap,
                old,
                bits: bits.cast(),
                w,
                h,
            })
        }
    }

    fn canvas(&mut self) -> Canvas<'_> {
        let len = (self.w * self.h) as usize;
        // SAFETY: `bits` points at `w * h` 32-bit pixels owned by `bitmap`, which lives as
        // long as `self`; the borrow of `self` keeps anything else from using them meanwhile.
        let px = unsafe { std::slice::from_raw_parts_mut(self.bits, len) };
        Canvas {
            px,
            w: self.w as usize,
            h: self.h as usize,
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: the DC and the bitmap are ours; the bitmap leaves the DC before it goes.
        unsafe {
            gdi::SelectObject(self.dc, self.old);
            gdi::DeleteObject(self.bitmap);
            gdi::DeleteDC(self.dc);
        }
    }
}

fn font(px: i32, weight: i32) -> gdi::Hfont {
    let mut lf = gdi::LogFontW {
        height: -px,
        weight,
        width: 0,
        escapement: 0,
        orientation: 0,
        italic: 0,
        underline: 0,
        strike_out: 0,
        char_set: gdi::DEFAULT_CHARSET,
        out_precision: 0,
        clip_precision: 0,
        quality: gdi::CLEARTYPE_QUALITY,
        pitch_and_family: 0,
        face_name: [0; gdi::LF_FACESIZE],
    };
    for (slot, unit) in lf.face_name.iter_mut().zip("Segoe UI".encode_utf16()) {
        *slot = unit;
    }
    // SAFETY: `lf` is a fully initialized LOGFONTW with a NUL-terminated face name.
    unsafe { gdi::CreateFontIndirectW(&lf) }
}

impl Fonts {
    fn new(dpi: u32) -> Fonts {
        let px = |v: i32| v * dpi as i32 / 96;
        Fonts {
            title: font(px(40), gdi::FW_BOLD),
            heading: font(px(22), 600),
            body: font(px(16), gdi::FW_NORMAL),
            button: font(px(17), 600),
            small: font(px(13), gdi::FW_NORMAL),
        }
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        for f in [self.title, self.heading, self.body, self.button, self.small] {
            // SAFETY: the fonts are ours and selected in no DC (each draw puts the old one back).
            unsafe { gdi::DeleteObject(f) };
        }
    }
}

/// Where a text sits against the x it is given.
#[derive(Clone, Copy)]
enum Align {
    Left,
    Center,
}

/// Draws `text` with `font` on `dc`; `y` is the top of the line.
fn text(dc: Hdc, font: gdi::Hfont, color: Rgb, (x, y): (i32, i32), align: Align, text: &str) {
    let wide: Vec<u16> = text.encode_utf16().collect();
    let mut size = gdi::Size::default();
    // SAFETY: `dc` is the live DC of the surface and `font` a live font; `wide` and `size`
    // live through the calls and the length is passed; the font selected before is put back.
    unsafe {
        let old = gdi::SelectObject(dc, font);
        gdi::GetTextExtentPoint32W(dc, wide.as_ptr(), wide.len() as i32, &mut size);
        let x = match align {
            Align::Left => x,
            Align::Center => x - size.cx / 2,
        };
        gdi::SetTextColor(dc, cref(color));
        gdi::ExtTextOutW(
            dc,
            x,
            y,
            0,
            null(),
            wide.as_ptr(),
            wide.len() as u32,
            null(),
        );
        gdi::SelectObject(dc, old);
    }
}

impl State {
    fn scale(&self) -> f32 {
        self.dpi as f32 / 96.0
    }

    fn px(&self, v: i32) -> i32 {
        v * self.dpi as i32 / 96
    }

    fn boxed(&self, (l, t, w, h): Area) -> draw::Box {
        let s = self.scale();
        (l as f32 * s, t as f32 * s, w as f32 * s, h as f32 * s)
    }

    fn invalidate(&self) {
        // SAFETY: valid window handle; the whole client area, no background erase.
        unsafe { u32api::InvalidateRect(self.hwnd, null(), 0) };
    }

    fn set_stage(&mut self, stage: Stage) {
        self.stage = stage;
        self.hover = None;
        self.pressed = None;
        self.focus = None;
        self.invalidate();
    }

    /// Builds the frame and copies it to `window_dc`.
    fn paint(&mut self, window_dc: Hdc) {
        let (w, h) = (self.px(plan::WIDTH), self.px(plan::HEIGHT));
        if self.surface.as_ref().map(|s| (s.w, s.h)) != Some((w, h)) {
            self.surface = Surface::new(w, h);
            self.fonts = Some(Fonts::new(self.dpi));
        }
        let Some(mut surface) = self.surface.take() else {
            return;
        };
        self.shapes(&mut surface.canvas());
        // SAFETY: nothing draws on the pixels now; GDI finishes what it has queued on them
        // before it draws the text over the shapes.
        unsafe { gdi::GdiFlush() };
        self.labels(surface.dc);
        // SAFETY: both DCs are live and the copy stays inside the surface.
        unsafe { gdi::BitBlt(window_dc, 0, 0, w, h, surface.dc, 0, 0, gdi::SRCCOPY) };
        self.surface = Some(surface);
    }

    fn shapes(&self, c: &mut Canvas) {
        let s = self.scale();
        let (w, h) = (c.w as f32, c.h as f32);
        c.fill(draw::BACKGROUND);
        c.glow((w / 2.0, -90.0 * s), 560.0 * s, draw::ACCENT, 0.30);
        c.round_outline((0.0, 0.0, w, h), 0.0, 1.0, Paint::Solid(draw::BORDER), 1.0);
        draw::mark(c, w / 2.0 - 40.0 * s, 44.0 * s, 80.0 * s);
        for (control, area) in plan::controls(self.stage) {
            self.control_shape(c, control, area);
        }
        if self.stage == Stage::Installing {
            self.progress(c);
        }
    }

    fn control_shape(&self, c: &mut Canvas, control: Control, area: Area) {
        let s = self.scale();
        let b = self.boxed(area);
        let hover = self.hover == Some(control);
        match control {
            Control::Close => {
                if hover {
                    c.round_box(b, 8.0 * s, Paint::Solid(draw::HOVER), 1.0);
                }
                let (cx, cy, r) = (b.0 + b.2 / 2.0, b.1 + b.3 / 2.0, 5.0 * s);
                let ink = Paint::Solid(if hover { draw::TEXT } else { draw::MUTED });
                c.line((cx - r, cy - r), (cx + r, cy + r), 0.8 * s, ink);
                c.line((cx - r, cy + r), (cx + r, cy - r), 0.8 * s, ink);
            }
            Control::Choice(i) => {
                if hover {
                    c.round_box(b, 8.0 * s, Paint::Solid(draw::HOVER), 1.0);
                }
                let tick = (b.0 + 10.0 * s, b.1 + 8.0 * s, 20.0 * s, 20.0 * s);
                if self.options.get(i) {
                    let fill = Paint::Down(Rgb(0xFF, 0xA7, 0x69), draw::ACCENT);
                    c.round_box(tick, 6.0 * s, fill, 1.0);
                    let at = |x: f32, y: f32| (tick.0 + x * s, tick.1 + y * s);
                    let ink = Paint::Solid(draw::ON_ACCENT);
                    c.line(at(5.5, 10.5), at(8.8, 13.8), 1.1 * s, ink);
                    c.line(at(8.8, 13.8), at(14.5, 6.8), 1.1 * s, ink);
                } else {
                    let edge = Paint::Solid(Rgb(0x4A, 0x52, 0x62));
                    c.round_outline(tick, 6.0 * s, 1.5 * s, edge, 1.0);
                }
            }
            Control::Primary => {
                c.glow((b.0 + b.2 / 2.0, b.1 + b.3), b.2 * 0.6, draw::ACCENT, 0.30);
                let fill = if hover {
                    Paint::Down(Rgb(0xFF, 0xBB, 0x8A), Rgb(0xF0, 0x83, 0x48))
                } else {
                    Paint::Down(Rgb(0xFF, 0xA7, 0x69), draw::ACCENT)
                };
                c.round_box(b, 13.0 * s, fill, 1.0);
            }
            Control::Secondary => {
                let fill = if hover { draw::HOVER } else { draw::PANEL };
                c.round_box(b, 13.0 * s, Paint::Solid(fill), 1.0);
                let edge = Paint::Solid(Rgb(0x3A, 0x41, 0x50));
                c.round_outline(b, 13.0 * s, 1.0, edge, 1.0);
            }
        }
        if self.focus == Some(control) {
            let ring = (b.0 - 3.0 * s, b.1 - 3.0 * s, b.2 + 6.0 * s, b.3 + 6.0 * s);
            let radius = if matches!(control, Control::Primary | Control::Secondary) {
                16.0
            } else {
                10.0
            };
            c.round_outline(
                ring,
                radius * s,
                1.5 * s,
                Paint::Solid(draw::ACCENT_HOT),
                0.9,
            );
        }
    }

    /// The bar that runs while `msiexec` works: a lit stretch crossing a dark track.
    fn progress(&self, c: &mut Canvas) {
        let s = self.scale();
        let (left, top, width, height) = (160.0 * s, 318.0 * s, 400.0 * s, 6.0 * s);
        c.round_box(
            (left, top, width, height),
            3.0 * s,
            Paint::Solid(draw::BORDER),
            1.0,
        );
        let lit = 130.0 * s;
        let travel = width + lit;
        let head = (self.tick as f32 * 9.0 * s) % travel;
        let from = (left + head - lit).max(left);
        let to = (left + head).min(left + width);
        if to > from {
            let fill = Paint::Solid(draw::ACCENT_HOT);
            c.round_box((from, top, to - from, height), 3.0 * s, fill, 1.0);
        }
    }

    fn labels(&self, dc: Hdc) {
        let Some(f) = self.fonts.as_ref() else {
            return;
        };
        let mid = self.px(plan::WIDTH / 2);
        let w = self.words;
        text(
            dc,
            f.title,
            draw::TEXT,
            (mid, self.px(132)),
            Align::Center,
            "rusty",
        );
        text(
            dc,
            f.body,
            draw::MUTED,
            (mid, self.px(190)),
            Align::Center,
            w.tagline,
        );
        text(
            dc,
            f.small,
            draw::MUTED,
            (mid, self.px(470)),
            Align::Center,
            concat!("v", env!("RUSTY_SETUP_SHOWN_VERSION")),
        );
        match self.stage {
            Stage::Ready => {
                text(
                    dc,
                    f.small,
                    draw::MUTED,
                    (mid, self.px(430)),
                    Align::Center,
                    w.place,
                );
            }
            Stage::Installing => {
                text(
                    dc,
                    f.heading,
                    draw::TEXT,
                    (mid, self.px(262)),
                    Align::Center,
                    w.installing,
                );
                text(
                    dc,
                    f.small,
                    draw::MUTED,
                    (mid, self.px(340)),
                    Align::Center,
                    w.wait,
                );
            }
            Stage::Done => {
                text(
                    dc,
                    f.heading,
                    draw::GREEN,
                    (mid, self.px(250)),
                    Align::Center,
                    w.done,
                );
                text(
                    dc,
                    f.body,
                    draw::MUTED,
                    (mid, self.px(290)),
                    Align::Center,
                    w.done_hint,
                );
            }
            Stage::Failed(code) => {
                let hint = if self.payload.is_empty() {
                    w.no_package.to_string()
                } else if code == NOT_STARTED {
                    "msiexec.exe".to_string()
                } else {
                    format!("{} {code}.", w.failed_hint)
                };
                text(
                    dc,
                    f.heading,
                    draw::RED,
                    (mid, self.px(250)),
                    Align::Center,
                    w.failed,
                );
                text(
                    dc,
                    f.body,
                    draw::MUTED,
                    (mid, self.px(290)),
                    Align::Center,
                    &hint,
                );
            }
        }
        for (control, (l, t, cw, ch)) in plan::controls(self.stage) {
            let middle = (self.px(l + cw / 2), self.px(t + ch / 2));
            match control {
                Control::Close => {}
                Control::Choice(i) => {
                    let at = (self.px(l + 42), middle.1 - self.px(11));
                    text(dc, f.body, draw::TEXT, at, Align::Left, w.choices[i]);
                }
                Control::Primary => {
                    let label = if self.stage == Stage::Done {
                        w.open
                    } else {
                        w.install
                    };
                    let at = (middle.0, middle.1 - self.px(12));
                    text(dc, f.button, draw::ON_ACCENT, at, Align::Center, label);
                }
                Control::Secondary => {
                    let at = (middle.0, middle.1 - self.px(12));
                    text(dc, f.button, draw::TEXT, at, Align::Center, w.close);
                }
            }
        }
    }

    fn pointer(&mut self, at: (i32, i32)) {
        let hover = plan::control_at(self.stage, at, self.dpi);
        if hover != self.hover {
            self.hover = hover;
            self.invalidate();
        }
        if !self.tracking {
            let mut track = u32api::TrackMouseEventData {
                size: std::mem::size_of::<u32api::TrackMouseEventData>() as u32,
                flags: u32api::TME_LEAVE,
                hwnd: self.hwnd,
                hover_time: 0,
            };
            // SAFETY: a live, fully initialized TRACKMOUSEEVENT for our own window.
            self.tracking = unsafe { u32api::TrackMouseEvent(&mut track) } != 0;
        }
    }

    fn left(&mut self) {
        self.tracking = false;
        if self.hover.take().is_some() {
            self.invalidate();
        }
    }

    fn activate(&mut self, control: Control) {
        match (control, self.stage) {
            (Control::Close | Control::Secondary, _) => self.close(),
            (Control::Choice(i), Stage::Ready) => {
                self.options.toggle(i);
                self.invalidate();
            }
            (Control::Primary, Stage::Ready) => self.install(),
            (Control::Primary, Stage::Done) => {
                open_rusty();
                self.close();
            }
            _ => {}
        }
    }

    /// Asks the window to close; refused while `msiexec` runs (see `WM_CLOSE`).
    fn close(&self) {
        // SAFETY: plain call; posting to our own window.
        unsafe { u32api::PostMessageW(self.hwnd, u32api::WM_CLOSE, 0, 0) };
    }

    fn key(&mut self, vk: usize) {
        match vk {
            VK_ESCAPE => self.close(),
            VK_TAB => {
                // SAFETY: plain query of the keyboard state.
                let back = unsafe { u32api::GetKeyState(VK_SHIFT) } < 0;
                self.focus = plan::next_focus(self.stage, self.focus, back);
                self.invalidate();
            }
            VK_RETURN | VK_SPACE => {
                let primary = plan::controls(self.stage)
                    .into_iter()
                    .map(|(c, _)| c)
                    .find(|c| matches!(c, Control::Primary | Control::Secondary));
                let target = match self.focus {
                    Some(c) if vk == VK_SPACE || !matches!(c, Control::Choice(_)) => Some(c),
                    _ if vk == VK_RETURN => primary,
                    _ => None,
                };
                if let Some(control) = target {
                    self.activate(control);
                }
            }
            _ => {}
        }
    }

    /// Writes the package to a temporary file and runs `msiexec` on it, on a thread.
    fn install(&mut self) {
        if self.payload.is_empty() {
            return self.set_stage(Stage::Failed(NOT_STARTED));
        }
        let msi = std::env::temp_dir().join(format!("rusty-setup-{}.msi", std::process::id()));
        if std::fs::write(&msi, self.payload).is_err() {
            return self.set_stage(Stage::Failed(NOT_STARTED));
        }
        let args = plan::msi_args(&msi.to_string_lossy(), &self.options);
        self.msi = Some(msi);
        let hwnd = self.hwnd as usize;
        let worker = std::thread::Builder::new()
            .name("msiexec".into())
            .spawn(move || {
                let code = run_msiexec(&args);
                // SAFETY: plain call; if the window is gone the message goes nowhere.
                unsafe { u32api::PostMessageW(hwnd as Hwnd, WM_INSTALLED, code as usize, 0) };
            });
        if worker.is_err() {
            self.clean_up();
            return self.set_stage(Stage::Failed(NOT_STARTED));
        }
        self.tick = 0;
        self.set_stage(Stage::Installing);
        // SAFETY: valid window handle; the timer is killed when the install ends.
        unsafe { u32api::SetTimer(self.hwnd, TIMER, 33, null()) };
    }

    fn installed(&mut self, code: u32) {
        // SAFETY: valid window handle; killing a timer that is not there is harmless.
        unsafe { u32api::KillTimer(self.hwnd, TIMER) };
        self.clean_up();
        self.set_stage(plan::stage_after(code));
        self.focus = plan::next_focus(self.stage, None, false);
    }

    fn clean_up(&mut self) {
        if let Some(msi) = self.msi.take() {
            let _ = std::fs::remove_file(msi);
        }
    }
}

/// Runs `msiexec` with `args` and waits; its exit code, or `NOT_STARTED`.
pub fn run_msiexec(args: &[String]) -> u32 {
    std::process::Command::new("msiexec.exe")
        .args(args)
        .status()
        .ok()
        .and_then(|status| status.code())
        .map_or(NOT_STARTED, |code| code as u32)
}

/// `/quiet`: installs with the default choices and no window; the exit code of `msiexec`.
pub fn install_quietly(payload: &[u8]) -> u32 {
    if payload.is_empty() {
        return NOT_STARTED;
    }
    let msi = std::env::temp_dir().join(format!("rusty-setup-{}.msi", std::process::id()));
    if std::fs::write(&msi, payload).is_err() {
        return NOT_STARTED;
    }
    let code = run_msiexec(&plan::msi_args(&msi.to_string_lossy(), &Options::default()));
    let _ = std::fs::remove_file(msi);
    code
}

/// Starts the installed terminal (the default folder of the package).
fn open_rusty() {
    let Some(base) = std::env::var_os("LOCALAPPDATA") else {
        return;
    };
    let exe = PathBuf::from(base)
        .join("Programs")
        .join("Rusty")
        .join("rterm.exe");
    let _ = std::process::Command::new(exe).spawn();
}

fn state<'a>(hwnd: Hwnd) -> Option<&'a mut State> {
    // SAFETY: the slot holds null or the `State` leaked in `run`, which outlives the window;
    // the window procedure runs on one thread and no handler keeps the reference across a
    // call that sends this window another message that uses it.
    unsafe { (u32api::GetWindowLongPtrW(hwnd, u32api::GWLP_USERDATA) as *mut State).as_mut() }
}

fn point(lparam: Lparam) -> (i32, i32) {
    (
        (lparam & 0xFFFF) as i16 as i32,
        ((lparam >> 16) & 0xFFFF) as i16 as i32,
    )
}

unsafe extern "system" fn wnd_proc(
    hwnd: Hwnd,
    msg: u32,
    wparam: Wparam,
    lparam: Lparam,
) -> Lresult {
    let Some(st) = state(hwnd) else {
        // SAFETY: the default handling, with the arguments as received.
        return unsafe { u32api::DefWindowProcW(hwnd, msg, wparam, lparam) };
    };
    match msg {
        u32api::WM_PAINT => {
            // SAFETY: zero is a valid PAINTSTRUCT to hand to BeginPaint, which fills it.
            let mut ps: u32api::PaintStruct = unsafe { std::mem::zeroed() };
            // SAFETY: valid window handle and a live PAINTSTRUCT; EndPaint pairs with it.
            let dc = unsafe { u32api::BeginPaint(hwnd, &mut ps) };
            st.paint(dc);
            // SAFETY: the pair of the BeginPaint above.
            unsafe { u32api::EndPaint(hwnd, &ps) };
            0
        }
        u32api::WM_ERASEBKGND => 1,
        u32api::WM_NCHITTEST => {
            let mut pt = u32api::Point {
                x: point(lparam).0,
                y: point(lparam).1,
            };
            // SAFETY: valid window handle and a live POINT.
            unsafe { u32api::ScreenToClient(hwnd, &mut pt) };
            match plan::control_at(st.stage, (pt.x, pt.y), st.dpi) {
                Some(_) => u32api::HTCLIENT as Lresult,
                None => u32api::HTCAPTION as Lresult,
            }
        }
        u32api::WM_MOUSEMOVE => {
            st.pointer(point(lparam));
            0
        }
        u32api::WM_MOUSELEAVE | u32api::WM_NCMOUSEMOVE => {
            st.left();
            0
        }
        u32api::WM_LBUTTONDOWN => {
            st.pressed = plan::control_at(st.stage, point(lparam), st.dpi);
            0
        }
        u32api::WM_LBUTTONUP => {
            let at = plan::control_at(st.stage, point(lparam), st.dpi);
            if let Some(control) = st.pressed.take().filter(|&c| Some(c) == at) {
                st.activate(control);
            }
            0
        }
        u32api::WM_KEYDOWN => {
            st.key(wparam);
            0
        }
        u32api::WM_TIMER => {
            st.tick = st.tick.wrapping_add(1);
            st.invalidate();
            0
        }
        WM_INSTALLED => {
            st.installed(wparam as u32);
            0
        }
        u32api::WM_DPICHANGED => {
            st.dpi = (wparam & 0xFFFF) as u32;
            // SAFETY: for this message `lparam` points at the RECT the system suggests.
            if let Some(r) = unsafe { (lparam as *const Rect).as_ref() } {
                let flags = u32api::SWP_NOZORDER | u32api::SWP_NOACTIVATE;
                let (w, h) = (st.px(plan::WIDTH), st.px(plan::HEIGHT));
                // SAFETY: valid window handle; moving and sizing our own window.
                unsafe { u32api::SetWindowPos(hwnd, null_mut(), r.left, r.top, w, h, flags) };
            }
            0
        }
        // The install cannot be cancelled half way: the window stays until it ends.
        u32api::WM_CLOSE if st.stage == Stage::Installing => 0,
        u32api::WM_DESTROY => {
            st.clean_up();
            // SAFETY: plain call; ends the message loop.
            unsafe { u32api::PostQuitMessage(0) };
            0
        }
        // SAFETY: the default handling, with the arguments as received.
        _ => unsafe { u32api::DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// The DPI of the screen (the window opens on the primary monitor).
fn screen_dpi() -> u32 {
    // SAFETY: the screen DC, asked for one number and released.
    unsafe {
        let dc = u32api::GetDC(null_mut());
        let dpi = gdi::GetDeviceCaps(dc, gdi::LOGPIXELSX);
        u32api::ReleaseDC(null_mut(), dc);
        if dpi > 0 {
            dpi as u32
        } else {
            96
        }
    }
}

/// Shows the installer and runs it until its window closes. `payload` is the `.msi`.
pub fn run(payload: &'static [u8]) {
    u32api::DpiApi::load().enable_per_monitor_v2();
    let dpi = screen_dpi();
    // SAFETY: plain query.
    let language = unsafe { kernel32::GetUserDefaultUILanguage() };
    let class = to_wide(CLASS);
    let title = to_wide("Rusty Setup");
    // SAFETY: null asks for the module of this program.
    let instance = unsafe { kernel32::GetModuleHandleW(null()) };
    let wc = u32api::WndClassExW {
        size: std::mem::size_of::<u32api::WndClassExW>() as u32,
        style: 0,
        wnd_proc: Some(wnd_proc),
        cls_extra: 0,
        wnd_extra: 0,
        instance,
        // SAFETY: icon 1 of this program's resources; null (no icon) if it is missing.
        icon: unsafe { u32api::LoadIconW(instance, std::ptr::without_provenance(1)) },
        // SAFETY: a stock cursor of the system.
        cursor: unsafe { u32api::LoadCursorW(null_mut(), u32api::IDC_ARROW) },
        background: null_mut(),
        menu_name: null(),
        class_name: class.as_ptr(),
        icon_small: null_mut(),
    };
    let (w, h) = (
        plan::WIDTH * dpi as i32 / 96,
        plan::HEIGHT * dpi as i32 / 96,
    );
    // SAFETY: plain queries of the primary screen's size.
    let (sw, sh) = unsafe {
        (
            u32api::GetSystemMetrics(u32api::SM_CXSCREEN),
            u32api::GetSystemMetrics(u32api::SM_CYSCREEN),
        )
    };
    let style = u32api::WS_POPUP | u32api::WS_SYSMENU | u32api::WS_MINIMIZEBOX;
    // SAFETY: `wc` is fully initialized and its strings outlive the calls; the class is the
    // one registered on the line before.
    let hwnd = unsafe {
        u32api::RegisterClassExW(&wc);
        u32api::CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            style,
            (sw - w) / 2,
            (sh - h) / 2,
            w,
            h,
            null_mut(),
            null_mut(),
            instance,
            null_mut(),
        )
    };
    if hwnd.is_null() {
        return;
    }
    let st = Box::leak(Box::new(State {
        hwnd,
        dpi,
        stage: Stage::Ready,
        options: Options::default(),
        hover: None,
        focus: None,
        pressed: None,
        tracking: false,
        tick: 0,
        words: plan::words_for(language),
        payload,
        msi: None,
        surface: None,
        fonts: None,
    }));
    // SAFETY: the state is leaked, so the pointer stays valid for the life of the window;
    // then the window is shown and the usual message loop runs until WM_QUIT.
    unsafe {
        u32api::SetWindowLongPtrW(hwnd, u32api::GWLP_USERDATA, st as *mut State as isize);
        u32api::ShowWindow(hwnd, u32api::SW_SHOW);
        u32api::SetForegroundWindow(hwnd);
        let mut msg: u32api::Msg = std::mem::zeroed();
        while u32api::GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            u32api::TranslateMessage(&msg);
            u32api::DispatchMessageW(&msg);
        }
    }
}
