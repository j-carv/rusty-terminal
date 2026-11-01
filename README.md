# rterm

Emulador de terminal leve para Windows 10 1809+ / 11, escrito em Rust apenas com `std` e
bindings Win32 feitos à mão (zero crates). Metas: menos de 10 MB de RAM ociosa, binário abaixo de
1 MB, TUIs sem artefatos, abas e splits. O plano completo está em [PLAN.md](PLAN.md); o estado
atual em [PROGRESS.md](PROGRESS.md).

## Estrutura

- `src/core/`: lógica pura (parser VT, grid, scrollback, input, layout, config, largura Unicode). Sem Win32, sem `unsafe`, testável em qualquer SO.
- `src/platform/` e `src/sys/`: camada Win32 (só compila no Windows).
- `build.rs` + `data/`: geram a tabela de largura Unicode 16.0.0 sem dependências.
- `tests/golden/`: casos de entrada/snapshot do grid (ver o README da pasta).
- `scripts/`: verificação e benchmarks.

## Build e testes no Windows

```powershell
cargo build --release
.\verify.ps1          # build, testes, clippy, deps, RAM, tamanho
.\scripts\bench.ps1   # acrescenta uma linha ao BENCHMARKS.md
```

## Build e testes em Linux (cross-compile + Wine)

Requer a target `x86_64-pc-windows-gnu`, mingw-w64 e Wine. Detalhes em [docs/ENVIRONMENT.md](docs/ENVIRONMENT.md).

```sh
cargo test                                   # núcleo puro + golden, nativo
cargo build --release --target x86_64-pc-windows-gnu
CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUNNER=wine cargo test --target x86_64-pc-windows-gnu
scripts/verify.sh                            # o gate completo
scripts/screenshot.sh out.png 3 -- --headless   # print via Xvfb + Wine
```

No Linux o binário nativo apenas avisa que o terminal só roda no Windows.

## Opções de linha de comando

`--headless`, `--screenshot <out.bmp>`, `--config <path>` e `--measure-ram <ms>` (imprime o
working set após ficar ocioso por N ms; usado por `check-ram`).
