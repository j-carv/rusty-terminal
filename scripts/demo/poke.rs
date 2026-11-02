// Ajudante so das demos (nao faz parte do rterm): espera a janela do rterm e posta nela uma
// sequencia de mensagens de mouse, como se o usuario arrastasse ou clicasse. Serve para as
// capturas do M5 (`m5-shots.sh`): as mensagens sao postadas direto na janela, entao nao dependem
// de ponteiro real nem de foco.
//
// Uso: poke.exe <espera_ms> drag <x1> <y1> <x2> <y2>   arrasta o botao esquerdo (pixels do cliente)
//      poke.exe <espera_ms> click <x> <y> <vezes>      cliques seguidos do botao esquerdo
//      poke.exe <espera_ms> move <x> <y>               leva o ponteiro real e a mensagem de movimento ao ponto
//      poke.exe <espera_ms> wheel <x> <y> <notches>    gira a roda (positivo = para cima), em notches de 120
//      poke.exe <espera_ms> press <x> <y>              pressiona o botao esquerdo (sem soltar) e move o ponteiro
//      poke.exe 0 park <x> <y>                         leva o ponteiro real para a tela (x, y), sem esperar a janela
//      poke.exe <espera_ms> ncdblclk                   duplo clique na area de arrastar (WM_NCLBUTTONDBLCLK)
//      poke.exe <espera_ms> tabmove <i> <n>            leva o ponteiro ao centro da aba i (0 = primeira) de n abas
//      poke.exe <espera_ms> tabdrag <i> <n> <dx>       pressiona a aba i de n e arrasta dx pixels, sem soltar
//      poke.exe <espera_ms> key <vk>                   tecla virtual (down + up) postada na janela
//      poke.exe <espera_ms> type <texto>               um WM_CHAR por caractere
//      poke.exe <espera_ms> seq "<cmd>;<cmd>;..."      varios comandos em ordem (key/type/click/move/wait <ms>)
//      poke.exe <espera_ms> feed <aba> <arquivo>       faz a aba (de 1; 0 = a ativa) imprimir o conteudo do arquivo, como se o programa
//                                                      dela o tivesse escrito (WM_COPYDATA; o rterm precisa de RTERM_FEED=1)
//      poke.exe <espera_ms> cmove <x> <y>              como move, com Ctrl segurado (MK_CONTROL): passa o mouse sobre um link
//      poke.exe <espera_ms> cclick <x> <y>             clique do botao esquerdo com Ctrl segurado (abre o link)
//      poke.exe <espera_ms> splitdrag <pm> <y> <dx>    pressiona no x = pm/1000 da largura (uma divisoria vertical) e arrasta dx pixels, sem soltar
// Coordenadas negativas contam a partir do lado direito (x) ou de baixo (y) da area cliente.
use std::ffi::c_void;
use std::time::{Duration, Instant};

#[link(name = "user32")]
extern "system" {
    fn FindWindowW(class: *const u16, title: *const u16) -> *mut c_void;
    fn PostMessageW(hwnd: *mut c_void, msg: u32, wparam: usize, lparam: isize) -> i32;
    fn SendMessageW(hwnd: *mut c_void, msg: u32, wparam: usize, lparam: isize) -> isize;
    fn GetClientRect(hwnd: *mut c_void, rect: *mut [i32; 4]) -> i32;
    fn ClientToScreen(hwnd: *mut c_void, point: *mut [i32; 2]) -> i32;
    fn SetCursorPos(x: i32, y: i32) -> i32;
}

const WM_COPYDATA: u32 = 0x004A;
const MK_CONTROL: usize = 0x0008;
const WM_KEYDOWN: u32 = 0x0100;
const WM_KEYUP: u32 = 0x0101;
const WM_CHAR: u32 = 0x0102;
const WM_MOUSEMOVE: u32 = 0x0200;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_MOUSEWHEEL: u32 = 0x020A;
const WM_NCLBUTTONDBLCLK: u32 = 0x00A3;
const HTCAPTION: usize = 2;
const MK_LBUTTON: usize = 1;

fn lparam(x: i32, y: i32) -> isize {
    ((x as u16 as u32) | (y as u16 as u32) << 16) as i32 as isize
}

fn arg(args: &[String], i: usize) -> i32 {
    args.get(i).and_then(|s| s.parse().ok()).expect("argumento numerico")
}

/// Centre of tab `i` of `n` in the strip at 96 DPI with scroll 0, replicating `core::chrome`
/// (left inset 8, gap 2, widths 96 to 240, "+" 32, caption buttons 3 x 46, drag reserve 40, arrows 24).
fn tab_centre(width: i32, i: i32, n: i32) -> (i32, i32) {
    let (inset, gap, min, max, plus, arrow) = (8, 2, 96, 240, 32, 24);
    let end = width - 3 * 46 - 40;
    let avail = end - inset - (gap + plus);
    let (w, shown) = if n * min + (n - 1) * gap <= avail {
        (((avail - (n - 1) * gap) / n).min(max), n)
    } else {
        let avail2 = avail - (gap + 2 * arrow);
        let k = (avail2 + gap) / (min + gap);
        ((avail2 - (k - 1) * gap) / k, k)
    };
    assert!(i < shown, "a aba {i} nao esta visivel");
    (inset + i * (w + gap) + w / 2, 14)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(2).map(String::as_str) == Some("park") {
        // SAFETY: plain call; leaves the real pointer where no window of ours is.
        unsafe { SetCursorPos(arg(&args, 3), arg(&args, 4)) };
        return;
    }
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
    if args.get(2).map(String::as_str) == Some("seq") {
        for step in args.get(3).expect("seq precisa de comandos").split(';') {
            let step = step.trim();
            let mut one = vec![args[0].clone(), "0".to_string()];
            match step.split_once(' ') {
                Some(("type", text)) => one.extend(["type".to_string(), text.to_string()]),
                _ => one.extend(step.split_whitespace().map(String::from)),
            }
            run(hwnd, &one);
        }
    } else {
        run(hwnd, &args);
    }
}

/// Runs one command (`args[2..]`) against the window.
fn run(hwnd: *mut c_void, args: &[String]) {
    let post = |msg: u32, wparam: usize, x: i32, y: i32| {
        // SAFETY: janela valida (ou ja destruida, e a chamada so falha); mensagens simples.
        unsafe { PostMessageW(hwnd, msg, wparam, lparam(x, y)) };
        std::thread::sleep(Duration::from_millis(30));
    };
    // Client size, to resolve coordinates counted from the right or the bottom.
    let mut rect = [0i32; 4];
    // SAFETY: janela valida e um RECT vivo.
    unsafe { GetClientRect(hwnd, &mut rect) };
    let abs = |v: i32, size: i32| if v < 0 { size + v } else { v };
    let (cw, ch) = (rect[2], rect[3]);
    let args = args.to_vec();
    match args.get(2).map(String::as_str) {
        Some("wait") => std::thread::sleep(Duration::from_millis(arg(&args, 3) as u64)),
        Some("key") => {
            let vk = arg(&args, 3) as usize;
            // SAFETY: janela valida; mensagens simples (lParam: repeticao 1, depois "solta").
            unsafe {
                PostMessageW(hwnd, WM_KEYDOWN, vk, 1);
                std::thread::sleep(Duration::from_millis(20));
                PostMessageW(hwnd, WM_KEYUP, vk, 1 | 3 << 30);
            }
            std::thread::sleep(Duration::from_millis(60));
        }
        Some("type") => {
            for unit in args[3].encode_utf16() {
                // SAFETY: janela valida; um WM_CHAR por unidade UTF-16.
                unsafe { PostMessageW(hwnd, WM_CHAR, unit as usize, 1) };
                std::thread::sleep(Duration::from_millis(25));
            }
        }
        Some("move") => {
            let (x, y) = (abs(arg(&args, 3), cw), abs(arg(&args, 4), ch));
            let mut screen = [x, y];
            // SAFETY: janela valida e um POINT vivo; o ponteiro real fica sobre a janela, entao o
            // sistema nao manda WM_MOUSELEAVE logo depois.
            unsafe {
                ClientToScreen(hwnd, &mut screen);
                SetCursorPos(screen[0], screen[1]);
            }
            post(WM_MOUSEMOVE, 0, x, y);
        }
        Some("cmove") => {
            let (x, y) = (abs(arg(&args, 3), cw), abs(arg(&args, 4), ch));
            let mut screen = [x, y];
            // SAFETY: janela valida e um POINT vivo; o ponteiro real fica sobre a janela.
            unsafe {
                ClientToScreen(hwnd, &mut screen);
                SetCursorPos(screen[0], screen[1]);
            }
            post(WM_MOUSEMOVE, MK_CONTROL, x, y);
        }
        Some("cclick") => {
            let (x, y) = (abs(arg(&args, 3), cw), abs(arg(&args, 4), ch));
            post(WM_MOUSEMOVE, MK_CONTROL, x, y);
            post(WM_LBUTTONDOWN, MK_LBUTTON | MK_CONTROL, x, y);
            post(WM_LBUTTONUP, MK_CONTROL, x, y);
        }
        Some("feed") => {
            let data = std::fs::read(&args[4]).expect("ler o arquivo");
            // COPYDATASTRUCT: dwData (a aba), cbData, lpData.
            let cd: [usize; 3] = [arg(&args, 3) as usize, data.len(), data.as_ptr() as usize];
            // SAFETY: janela valida; a mensagem e sincrona, entao `data` e `cd` vivem durante a chamada.
            unsafe { SendMessageW(hwnd, WM_COPYDATA, 0, cd.as_ptr() as isize) };
        }
        Some("press") => {
            let (x, y) = (abs(arg(&args, 3), cw), abs(arg(&args, 4), ch));
            post(WM_MOUSEMOVE, 0, x, y);
            post(WM_LBUTTONDOWN, MK_LBUTTON, x, y);
        }
        Some("wheel") => {
            let (x, y) = (abs(arg(&args, 3), cw), abs(arg(&args, 4), ch));
            let mut screen = [x, y];
            // SAFETY: como acima.
            unsafe { ClientToScreen(hwnd, &mut screen) };
            let delta = (arg(&args, 5) * 120) as i16 as u16 as usize;
            // SAFETY: janela valida; o lParam da roda e em coordenadas de tela.
            unsafe { PostMessageW(hwnd, WM_MOUSEWHEEL, delta << 16, lparam(screen[0], screen[1])) };
        }
        Some("tabmove") => {
            let (x, y) = tab_centre(cw, arg(&args, 3), arg(&args, 4));
            let mut screen = [x, y];
            // SAFETY: janela valida e um POINT vivo; o ponteiro real fica sobre a janela.
            unsafe {
                ClientToScreen(hwnd, &mut screen);
                SetCursorPos(screen[0], screen[1]);
            }
            post(WM_MOUSEMOVE, 0, x, y);
        }
        Some("tabdrag") => {
            let (x, y) = tab_centre(cw, arg(&args, 3), arg(&args, 4));
            let dx = arg(&args, 5);
            post(WM_MOUSEMOVE, 0, x, y);
            post(WM_LBUTTONDOWN, MK_LBUTTON, x, y);
            for step in 1..=12 {
                post(WM_MOUSEMOVE, MK_LBUTTON, x + dx * step / 12, y);
            }
        }
        Some("splitdrag") => {
            let (x, y, dx) = (cw * arg(&args, 3) / 1000, arg(&args, 4), arg(&args, 5));
            let mut screen = [x, y];
            // SAFETY: janela valida e um POINT vivo; o ponteiro real acompanha o arrasto.
            unsafe {
                ClientToScreen(hwnd, &mut screen);
                SetCursorPos(screen[0], screen[1]);
            }
            post(WM_MOUSEMOVE, 0, x, y);
            post(WM_LBUTTONDOWN, MK_LBUTTON, x, y);
            for step in 1..=12 {
                post(WM_MOUSEMOVE, MK_LBUTTON, x + dx * step / 12, y);
            }
        }
        Some("ncdblclk") => {
            // SAFETY: janela valida; o lParam e em coordenadas de tela (qualquer ponto serve).
            unsafe { PostMessageW(hwnd, WM_NCLBUTTONDBLCLK, HTCAPTION, lparam(300, 10)) };
        }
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
