# Ambiente de desenvolvimento (decisões do orquestrador)

O plano (PLAN.md) assume uma VM Windows. Este repositório está sendo desenvolvido
num container **Linux** (Ubuntu 24.04), então as decisões abaixo valem:

- **Alvo Windows por cross-compile:** `x86_64-pc-windows-gnu` (mingw-w64 instalado).
  O `.exe` é testado no **Wine 9** (`WINEDEBUG=-all wine target/x86_64-pc-windows-gnu/...`).
- **Núcleo puro** (`src/core/`) compila e testa nativamente no Linux (`cargo test`).
  `src/platform/` e `src/sys/` ficam atrás de `#[cfg(windows)]`.
- **Testes Windows** (ConPTY, headless, screenshot) rodam com
  `CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUNNER=wine cargo test --target x86_64-pc-windows-gnu`.
- **Gate:** `scripts/verify.sh` (Linux + Wine) é o gate usado aqui. `verify.ps1`
  (Windows nativo) faz os mesmos passos e é mantido em paralelo.
- **Prints da janela:** `scripts/screenshot.sh` sobe Xvfb, roda o `.exe` no Wine
  e captura a tela com ImageMagick (`import -window root`). Os prints ficam em `docs/screenshots/`.
- **RAM sob Wine:** números de working set sob Wine incluem DLLs do Wine e não
  são iguais aos do Windows real; registramos os dois contextos em BENCHMARKS.md.
- Branch de trabalho: `agent`.
