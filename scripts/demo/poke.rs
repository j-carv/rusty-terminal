// Ajudante so das demos (nao faz parte do rterm): espera a janela do rterm e posta nela uma
// sequencia de mensagens de mouse, como se o usuario arrastasse ou clicasse. Serve para as
// capturas do M5 (`m5-shots.sh`): as mensagens sao postadas direto na janela, entao nao dependem
// de ponteiro real nem de foco.
//
// Uso: poke.exe <espera_ms> drag <x1> <y1> <x2> <y2>   arrasta o botao esquerdo (pixels do cliente)
//      poke.exe <espera_ms> click <x> <y> <vezes>      cliques seguidos do botao esquerdo
use std::ffi::c_void;
use std::time::{Duration, Instant};

#[link(name = "user32")]
extern "system" {
    fn FindWindowW(class: *const u16, title: *const u16) -> *mut c_void;
    fn PostMessageW(hwnd: *mut c_void, msg: u32, wparam: usize, lparam: isize) -> i32;
}

const WM_MOUSEMOVE: u32 = 0x0200;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const MK_LBUTTON: usize = 1;

fn lparam(x: i32, y: i32) -> isize {
    ((x as u16 as u32) | (y as u16 as u32) << 16) as i32 as isize
}

fn arg(args: &[String], i: usize) -> i32 {
    args.get(i).and_then(|s| s.parse().ok()).expect("argumento numerico")
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let wait = Duration::from_millis(arg(&args, 1) as u64);
    let class: Vec<u16> = "rtermWindow\0".encode_utf16().collect();
    let deadline = Instant::now() + Duration::from_secs(30);
    let hwnd = loop {
        // SAFETY: nome de classe terminado em NUL; titulo nulo casa com qualquer um.
        let h = unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) };
        if !h.is_null() {
            break h;
        }
        assert!(Instant::now() < deadline, "a janela do rterm nao apareceu");
        std::thread::sleep(Duration::from_millis(100));
    };
    std::thread::sleep(wait);
    let post = |msg: u32, wparam: usize, x: i32, y: i32| {
        // SAFETY: janela valida (ou ja destruida, e a chamada so falha); mensagens simples.
        unsafe { PostMessageW(hwnd, msg, wparam, lparam(x, y)) };
        std::thread::sleep(Duration::from_millis(30));
    };
    match args.get(2).map(String::as_str) {
        Some("drag") => {
            let (x1, y1, x2, y2) = (arg(&args, 3), arg(&args, 4), arg(&args, 5), arg(&args, 6));
            post(WM_LBUTTONDOWN, MK_LBUTTON, x1, y1);
            for step in 1..=10 {
                post(WM_MOUSEMOVE, MK_LBUTTON, x1 + (x2 - x1) * step / 10, y1 + (y2 - y1) * step / 10);
            }
            post(WM_LBUTTONUP, 0, x2, y2);
        }
        Some("click") => {
            let (x, y, times) = (arg(&args, 3), arg(&args, 4), arg(&args, 5));
            for _ in 0..times {
                post(WM_LBUTTONDOWN, MK_LBUTTON, x, y);
                post(WM_LBUTTONUP, 0, x, y);
            }
        }
        other => panic!("comando desconhecido: {other:?}"),
    }
}
