// Ajudante so das demos (nao faz parte do rterm): escreve um quadro VT (gerado por
// `rusty-config --dump-vt`) no console em pedacos pequenos, com uma pausa entre eles, e depois
// espera para a janela continuar aberta.
//
// Motivo: o conhost do Wine 9 reemite o proprio buffer e embaralha sequencias de escape quando
// recebe de uma vez um quadro inteiro de uma TUI (muitas sequencias de cursor e cor numa
// "linha" so). Em pedacos que nunca cortam uma sequencia ao meio, o resultado e estavel.
//
// Uso: playvt.exe <arquivo> <bytes_por_pedaco> <pausa_ms> <espera_s>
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
    fn WriteFile(h: *mut c_void, b: *const u8, n: u32, w: *mut u32, o: *mut c_void) -> i32;
}

/// Splits `data` into tokens that are never cut in the middle: an escape sequence or one UTF-8
/// character.
fn tokens(data: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < data.len() {
        let start = i;
        if data[i] == 0x1B && data.get(i + 1) == Some(&b'[') {
            i += 2;
            while i < data.len() && !(0x40..=0x7E).contains(&data[i]) {
                i += 1;
            }
            i += 1;
        } else {
            i += 1;
            while i < data.len() && data[i] & 0xC0 == 0x80 {
                i += 1;
            }
        }
        out.push(&data[start..i.min(data.len())]);
    }
    out
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let data = std::fs::read(&args[1]).expect("ler o arquivo");
    let cap: usize = args[2].parse().expect("bytes_por_pedaco");
    let pause: u64 = args[3].parse().expect("pausa_ms");
    let hold: u64 = args[4].parse().expect("espera_s");
    let name: Vec<u16> = "CONOUT$\0".encode_utf16().collect();
    // SAFETY: chamadas Win32 simples com argumentos validos; ferramenta descartavel de demo.
    unsafe {
        let console = CreateFileW(name.as_ptr(), 0xC000_0000, 3, std::ptr::null(), 3, 0, null_mut());
        SetConsoleOutputCP(65001);
        let mut write = |bytes: &[u8]| {
            let mut written = 0u32;
            WriteFile(console, bytes.as_ptr(), bytes.len() as u32, &mut written, null_mut());
            std::thread::sleep(std::time::Duration::from_millis(pause));
        };
        write(b"\x1b[0m\x1b[2J\x1b[?25l");
        let mut chunk: Vec<u8> = Vec::new();
        for token in tokens(&data) {
            if !chunk.is_empty() && chunk.len() + token.len() > cap {
                write(&chunk);
                chunk.clear();
            }
            chunk.extend_from_slice(token);
        }
        if !chunk.is_empty() {
            write(&chunk);
        }
    }
    std::thread::sleep(std::time::Duration::from_secs(hold));
}
