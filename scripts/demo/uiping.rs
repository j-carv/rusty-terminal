// Ajudante so dos benchmarks (nao faz parte do rterm): mede se a janela do rterm continua
// respondendo enquanto o terminal engole uma enxurrada de saida.
//
// Espera a janela `rtermWindow` e, por no maximo <duracao_s> segundos (ou ate a janela fechar), a cada ~<intervalo_ms>, manda uma
// mensagem SENT (`SendMessageTimeoutW`, WM_NULL) e mede quanto a thread da UI demora para
// responder: so responde quando a thread volta ao laco de mensagens, entao o maximo e o maior
// tempo que um tratador segurou a UI (o que o Windows chama de "Nao respondendo" passa de 5 s).
// Com a opcao `keys` tambem digita um `x` a cada 20 rodadas com SendInput (a entrada de hardware, que o
// sistema entrega depois das mensagens postadas): o terminal (RTERM_PERF_LOG=1) registra o maior
// tempo que uma tecla esperou antes de ser tratada (`input_wait_max_ms`, relogio de 1 ms do
// `MSG.time`) e o RTERM_INPUT_LOG=1 mostra quantas chegaram ao PTY.
//
// Uso: uiping.exe <espera_janela_ms> <duracao_s> <intervalo_ms> [keys|blur]
//   blur: so posta WM_KILLFOCUS na janela (ela fica sem foco) e sai.
// Saida (uma linha): `uiping: n=... p50_us=... p99_us=... max_us=... timeouts=... hung=...`
use std::ffi::c_void;
use std::time::{Duration, Instant};

#[link(name = "user32")]
extern "system" {
    fn FindWindowW(class: *const u16, title: *const u16) -> *mut c_void;
    fn SendMessageTimeoutW(
        hwnd: *mut c_void,
        msg: u32,
        wparam: usize,
        lparam: isize,
        flags: u32,
        timeout: u32,
        result: *mut usize,
    ) -> isize;
    fn SendInput(n: u32, inputs: *const Input, size: i32) -> u32;
    fn IsHungAppWindow(hwnd: *mut c_void) -> i32;
    fn IsWindow(hwnd: *mut c_void) -> i32;
    fn PostMessageW(hwnd: *mut c_void, msg: u32, wparam: usize, lparam: isize) -> i32;
}

#[repr(C)]
struct KeybdInput {
    vk: u16,
    scan: u16,
    flags: u32,
    time: u32,
    extra: usize,
}
/// INPUT with the keyboard member of the union (as big as MOUSEINPUT).
#[repr(C)]
struct Input {
    kind: u32,
    _pad: u32,
    ki: KeybdInput,
    _union_pad: [u8; 8],
}

const WM_NULL: u32 = 0;
const KEYEVENTF_KEYUP: u32 = 2;

fn press_x() {
    for flags in [0, KEYEVENTF_KEYUP] {
        let input = Input {
            kind: 1,
            _pad: 0,
            ki: KeybdInput { vk: 0x58, scan: 0x2D, flags, time: 0, extra: 0 },
            _union_pad: [0; 8],
        };
        // SAFETY: um INPUT inicializado do tamanho informado; SendInput so le.
        unsafe { SendInput(1, &input, std::mem::size_of::<Input>() as i32) };
    }
}
const SMTO_ABORTIFHUNG: u32 = 0x0002;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let wait_ms: u64 = args[1].parse().expect("espera_janela_ms");
    let secs: u64 = args[2].parse().expect("duracao_s");
    let interval: u64 = args[3].parse().expect("intervalo_ms");
    let keys = args.get(4).map(String::as_str) == Some("keys");
    let blur = args.get(4).map(String::as_str) == Some("blur");
    let class: Vec<u16> = "rtermWindow\0".encode_utf16().collect();
    let deadline = Instant::now() + Duration::from_millis(wait_ms);
    let hwnd = loop {
        // SAFETY: nome de classe UTF-16 terminado em NUL; titulo nulo casa com qualquer um.
        let h = unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) };
        if !h.is_null() {
            break h;
        }
        if Instant::now() >= deadline {
            println!("uiping: window not found");
            std::process::exit(1);
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    if blur {
        // Tira o foco da janela (como o teste de timers de tests/window.rs) e sai.
        // SAFETY: handle de janela valido; mensagem simples.
        unsafe { PostMessageW(hwnd, 0x0008, 0, 0) };
        println!("uiping: blurred");
        return;
    }
    // O terminal ainda esta subindo quando a janela aparece: as primeiras mensagens esperariam isso.
    std::thread::sleep(Duration::from_millis(1500));
    let mut rtts: Vec<u64> = Vec::new();
    let mut round = 0u32;
    let (mut timeouts, mut hung) = (0u32, 0u32);
    let end = Instant::now() + Duration::from_secs(secs);
    // SAFETY: handle de janela; IsWindow aceita qualquer valor.
    while Instant::now() < end && unsafe { IsWindow(hwnd) } != 0 {
        round += 1;
        if keys && round % 20 == 0 {
            press_x();
        }
        let t = Instant::now();
        let mut result = 0usize;
        // SAFETY: handle de janela valido e um usize vivo para o resultado.
        let ok = unsafe {
            SendMessageTimeoutW(hwnd, WM_NULL, 0, 0, SMTO_ABORTIFHUNG, 5000, &mut result)
        };
        // SAFETY: handle de janela; IsWindow aceita qualquer valor.
        if ok == 0 && unsafe { IsWindow(hwnd) } == 0 {
            break;
        } else if ok == 0 {
            timeouts += 1;
        } else {
            rtts.push(t.elapsed().as_micros() as u64);
        }
        // SAFETY: handle de janela valido.
        if unsafe { IsHungAppWindow(hwnd) } != 0 {
            hung += 1;
        }
        std::thread::sleep(Duration::from_millis(interval));
    }
    rtts.sort_unstable();
    let pick = |q: f64| rtts.get(((rtts.len() as f64 * q) as usize).min(rtts.len().saturating_sub(1))).copied().unwrap_or(0);
    println!(
        "uiping: n={} p50_us={} p99_us={} max_us={} timeouts={} hung={}",
        rtts.len(),
        pick(0.5),
        pick(0.99),
        rtts.last().copied().unwrap_or(0),
        timeouts,
        hung
    );
}
