// Baseline de RAM sob Wine: um processo com uma janela vazia (user32 + gdi32 ligados, nenhum
// desenho). Mostra quanto do working set do rterm e custo fixo do Wine para qualquer programa
// com janela (ver docs/ENVIRONMENT.md, "RAM sob Wine"). Compilado por scripts/check-ram.sh com
// `rustc --target x86_64-pc-windows-gnu`; imprime a mesma linha que `rterm --measure-ram`.
use std::ffi::c_void;
use std::ptr::{null, null_mut};

#[repr(C)]
struct Counters {
    cb: u32,
    page_faults: u32,
    peak_ws: usize,
    ws: usize,
    pools: [usize; 4],
    pagefile: usize,
    peak_pagefile: usize,
}
#[repr(C)]
struct Msg {
    hwnd: *mut c_void,
    message: u32,
    wparam: usize,
    lparam: isize,
    time: u32,
    pt: [i32; 2],
    private: u32,
}
#[repr(C)]
struct WndClass {
    size: u32,
    style: u32,
    proc_: unsafe extern "system" fn(*mut c_void, u32, usize, isize) -> isize,
    cls_extra: i32,
    wnd_extra: i32,
    instance: *mut c_void,
    icon: *mut c_void,
    cursor: *mut c_void,
    background: *mut c_void,
    menu: *const u16,
    class: *const u16,
    icon_small: *mut c_void,
}

#[link(name = "kernel32")]
extern "system" {
    fn K32GetProcessMemoryInfo(p: *mut c_void, c: *mut Counters, cb: u32) -> i32;
    fn GetCurrentProcess() -> *mut c_void;
    fn GetModuleHandleW(name: *const u16) -> *mut c_void;
}
#[link(name = "user32")]
extern "system" {
    fn RegisterClassExW(c: *const WndClass) -> u16;
    fn CreateWindowExW(
        ex: u32,
        class: *const u16,
        name: *const u16,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: *mut c_void,
        menu: *mut c_void,
        instance: *mut c_void,
        param: *mut c_void,
    ) -> *mut c_void;
    fn DefWindowProcW(h: *mut c_void, m: u32, w: usize, l: isize) -> isize;
    fn ShowWindow(h: *mut c_void, cmd: i32) -> i32;
    fn PeekMessageW(m: *mut Msg, h: *mut c_void, min: u32, max: u32, remove: u32) -> i32;
    fn DispatchMessageW(m: *const Msg) -> isize;
}
// Referenced so gdi32 is loaded like in the real program.
#[link(name = "gdi32")]
extern "system" {
    fn GdiFlush() -> i32;
}

unsafe extern "system" fn proc_(h: *mut c_void, m: u32, w: usize, l: isize) -> isize {
    DefWindowProcW(h, m, w, l)
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn main() {
    // SAFETY: plain Win32 calls with valid, live arguments; this is a throw-away measurement.
    unsafe {
        let class = wide("baseline");
        let wc = WndClass {
            size: size_of::<WndClass>() as u32,
            style: 0,
            proc_,
            cls_extra: 0,
            wnd_extra: 0,
            instance: GetModuleHandleW(null()),
            icon: null_mut(),
            cursor: null_mut(),
            background: null_mut(),
            menu: null(),
            class: class.as_ptr(),
            icon_small: null_mut(),
        };
        RegisterClassExW(&wc);
        let title = wide("baseline");
        let hwnd = CreateWindowExW(
            0, class.as_ptr(), title.as_ptr(), 0x00CF_0000, 0, 0, 1208, 548,
            null_mut(), null_mut(), wc.instance, null_mut(),
        );
        ShowWindow(hwnd, 5);
        GdiFlush();
        let mut msg: Msg = std::mem::zeroed();
        for _ in 0..100 {
            std::thread::sleep(std::time::Duration::from_millis(20));
            while PeekMessageW(&mut msg, null_mut(), 0, 0, 1) != 0 {
                DispatchMessageW(&msg);
            }
        }
        let mut c: Counters = std::mem::zeroed();
        c.cb = size_of::<Counters>() as u32;
        K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb);
        println!("working_set_kb={} private_kb={}", c.ws / 1024, c.pagefile / 1024);
    }
}
