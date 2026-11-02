// Ajudante so das demos (nao faz parte do rterm): escreve um arquivo no console linha por linha,
// com uma pausa entre as linhas, e depois espera para a janela continuar aberta.
//
// Motivo: o conhost do Wine 9 reemite o proprio buffer de tela, e quando recebe um arquivo inteiro
// de uma vez (`type arquivo`) o resultado muda de execucao para execucao (sequencias cortadas).
// Com uma pausa por linha ele termina de emitir cada linha antes da proxima chegar.
//
// Uso: play.exe <arquivo> <pausa_ms> <espera_s> [vt]   (compilado por scripts/demo/shots.sh com rustc)
// Com `vt` o console liga ENABLE_VIRTUAL_TERMINAL_PROCESSING: sem isso o conhost do Wine conta os
// bytes das sequencias de cor como colunas e quebra linhas coloridas cedo demais em consoles
// estreitos (paineis de um split).
use std::ffi::c_void;
use std::ptr::null_mut;

#[link(name = "kernel32")]
extern "system" {
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: *const c_void,
        disposition: u32,
        flags: u32,
        template: *mut c_void,
    ) -> *mut c_void;
    fn SetConsoleOutputCP(cp: u32) -> i32;
    fn GetConsoleMode(h: *mut c_void, mode: *mut u32) -> i32;
    fn SetConsoleMode(h: *mut c_void, mode: u32) -> i32;
    fn WriteFile(h: *mut c_void, b: *const u8, n: u32, w: *mut u32, o: *mut c_void) -> i32;
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let data = std::fs::read(&args[1]).expect("ler o arquivo");
    let pause: u64 = args[2].parse().expect("pausa_ms");
    let hold: u64 = args[3].parse().expect("espera_s");
    let name: Vec<u16> = "CONOUT$\0".encode_utf16().collect();
    // SAFETY: chamadas Win32 simples com argumentos validos; ferramenta descartavel de demo.
    unsafe {
        let console = CreateFileW(name.as_ptr(), 0xC000_0000, 3, std::ptr::null(), 3, 0, null_mut());
        SetConsoleOutputCP(65001);
        if args.get(4).map(String::as_str) == Some("vt") {
            let mut mode = 0u32;
            if GetConsoleMode(console, &mut mode) != 0 {
                SetConsoleMode(console, mode | 0x0001 | 0x0004);
            }
        }
        for line in data.split_inclusive(|&b| b == b'\n') {
            let mut written = 0u32;
            WriteFile(console, line.as_ptr(), line.len() as u32, &mut written, null_mut());
            std::thread::sleep(std::time::Duration::from_millis(pause));
        }
    }
    std::thread::sleep(std::time::Duration::from_secs(hold));
}
