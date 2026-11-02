// Ajudante so dos benchmarks (nao faz parte do rterm): faz o papel do `type arquivo` de 100 MB.
// Le o arquivo e o escreve no console (CONOUT$) em blocos, o mais rapido que o pipe deixar, e
// depois espera um pouco para a janela continuar aberta enquanto o terminal termina de desenhar.
//
// Motivo do CONOUT$: sob Wine 9 o filho de um pseudo console herda os handles do pai e so escreve
// no terminal se abrir o console ele mesmo (BLOCKED.md, docs/ENVIRONMENT.md).
//
// Uso: flood.exe <arquivo> <bloco_bytes> <espera_s> <marcador_arquivo>
//   Ao terminar de escrever grava em <marcador_arquivo> o tempo da escrita em ms (so o filho,
//   do primeiro ao ultimo WriteFile: inclui o backpressure do pipe, que e o ponto).
use std::ffi::c_void;
use std::ptr::null_mut;
use std::time::{Duration, Instant};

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

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let data = std::fs::read(&args[1]).expect("ler o arquivo");
    let block: usize = args[2].parse().expect("bloco_bytes");
    let hold: u64 = args[3].parse().expect("espera_s");
    let name: Vec<u16> = "CONOUT$\0".encode_utf16().collect();
    // SAFETY: chamadas Win32 simples com argumentos validos; ferramenta descartavel de benchmark.
    let console = unsafe {
        let console = CreateFileW(name.as_ptr(), 0xC000_0000, 3, std::ptr::null(), 3, 0, null_mut());
        SetConsoleOutputCP(65001);
        console
    };
    let started = Instant::now();
    for chunk in data.chunks(block) {
        let mut done = 0usize;
        while done < chunk.len() {
            let mut written = 0u32;
            // SAFETY: `chunk[done..]` e um buffer vivo; `written` e um u32 vivo.
            let ok = unsafe {
                WriteFile(
                    console,
                    chunk[done..].as_ptr(),
                    (chunk.len() - done) as u32,
                    &mut written,
                    null_mut(),
                )
            };
            if ok == 0 || written == 0 {
                return;
            }
            done += written as usize;
        }
    }
    let ms = started.elapsed().as_millis();
    if let Some(marker) = args.get(4) {
        let _ = std::fs::write(marker, format!("{ms}\n"));
    }
    std::thread::sleep(Duration::from_secs(hold));
}
