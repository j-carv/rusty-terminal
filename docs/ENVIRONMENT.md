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

## Decisões tomadas no M0

### Dados Unicode vendorizados
`unicode.org` é bloqueado pelo proxy de saída deste container (HTTP 403 no CONNECT). Os três
arquivos da UCD 16.0.0 (`EastAsianWidth.txt`, `emoji-data.txt`, `DerivedGeneralCategory.txt`) foram
baixados do espelho oficial `unicode-org/unicodetools`
(`https://raw.githubusercontent.com/unicode-org/unicodetools/main/unicodetools/data/ucd/16.0.0/...`)
e ficam em `data/`. O `build.rs` só lê `data/`; nenhum download em tempo de build.

### RAM sob Wine (`scripts/check-ram.sh`)
`--measure-ram <ms>` imprime duas métricas: `working_set_kb` (`WorkingSetSize`) e `private_kb`
(`PagefileUsage`, bytes privados commitados).

- **Gate: `WorkingSetSize`.** É a métrica do PLAN.md e a mais conservadora: sob Wine ela inclui as
  páginas das DLLs do Wine e do runtime, então é um limite superior do que o Windows real mostraria.
  Se ela passa sob Wine, passa no Windows.
- `PrivateUsage` é só diagnóstico (isola o que é do nosso processo); mostrada em todo run e gravada em `BENCHMARKS.md`.
- Se um milestone futuro (por exemplo M3, que carrega user32/gdi32 sob Wine) estourar o limite
  **apenas** por overhead do Wine, o limite em `scripts/ram-limits.txt` não sobe: registrar em
  `BLOCKED.md` com os dois números e esperar decisão humana (a checagem definitiva é o
  `check-ram.ps1` em Windows real).
- Medição do M0: working set ~7,7 MB, private ~1,8 MB (limite: 10 MB).

### Subsistema do executável
Release usa o subsistema GUI (`windows_subsystem = "windows"` quando `not(debug_assertions)`), então
não pisca console. Como consequência, stdout/stderr só chegam ao chamador quando redirecionados
(é o que `check-ram.sh` e `check-ram.ps1` fazem). Os modos `--headless`/`--screenshot` chamarão
`AttachConsole(ATTACH_PARENT_PROCESS)` no M1. Builds de debug ficam no subsistema console.

### Tamanho
`opt-level = "z"` (262144 bytes) venceu `"s"` (265728 bytes) no M0.

### Gate
`scripts/verify.sh` exporta `RUSTFLAGS="-D warnings"` em todos os passos (reaproveita o cache do
`target/`) e roda também `cargo fmt --check`. Logs por passo em `target/verify-logs/`.
