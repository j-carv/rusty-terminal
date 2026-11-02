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
- **Desde o M3 o `--measure-ram` abre a janela real** (`cmd.exe`, 120x30, ocioso). Sob Wine, user32/gdi32/winex11 elevam o
  piso: um processo com uma janela vazia já dá ~22,7 MB de working set (~8,0 MB private) e o rterm com janela ~27,0 MB (~10,0 MB
  private), ou seja, o absoluto nunca passa de 10 MB sob Wine. Por isso `scripts/check-ram.sh` usa como gate
  `working_set(rterm) - working_set(janela vazia)` (`scripts/ram-baseline/empty_window.rs`, compilado na hora com `rustc`); hoje
  ~4,3 MB. O limite em `ram-limits.txt` continua 10240 KB e `check-ram.ps1` (Windows real) continua absoluto. Ver `BLOCKED.md`.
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
`opt-level = "z"` (262144 bytes) venceu `"s"` (265728 bytes) no M0, quando só havia o esqueleto. No M11 parte A
(fluidez é a prioridade; o limite de 1 MB é regra dura) o perfil foi remedido com o código de então
(`lto = true`, `codegen-units = 1`, `panic = "abort"`, `strip = true` já valiam em todos):

| `opt-level` | `rterm.exe` (bytes) | ASCII+CRLF | SGR | Unicode | TUI | 100 MB de texto |
| --- | --- | --- | --- | --- | --- | --- |
| `"z"` | 483328 | 179 MB/s | 89 MB/s | 94 MB/s | 150 MB/s | 0,59 s |
| `"s"` | 514560 | 213 MB/s | 106 MB/s | 126 MB/s | 182 MB/s | 0,50 s |
| `2` | 593920 | 252 MB/s | 124 MB/s | 145 MB/s | 234 MB/s | 0,42 s |
| `3` | 608768 | 248 MB/s | 122 MB/s | 153 MB/s | 229 MB/s | 0,42 s |

Vazão: `cargo test --release --test throughput -- --ignored --nocapture` (núcleo puro, Linux, melhor de 5, máquina
compartilhada, então só diferenças grandes valem). **Decisão: `opt-level = 2`** (1,4x o `"z"`; o `3` não ganha nada e
custa 15 KB). O `.exe` fica em ~594 KB (< 1 MB, folga de ~430 KB); `check-ram` segue verde (Wine: working set
28020 KB / private 10084 KB contra 27964 / 9988 KB do M4 com `"z"`). Se o limite de tamanho apertar, voltar para `"s"`
perde ~15% de vazão e economiza ~80 KB.

### Gate
`scripts/verify.sh` exporta `RUSTFLAGS="-D warnings"` em todos os passos (reaproveita o cache do
`target/`) e roda também `cargo fmt --check`. Logs por passo em `target/verify-logs/`.

## Decisões tomadas no M3

### Janelas sob Wine (Xvfb)
- Programas com janela precisam de `$DISPLAY`: `scripts/lib.sh` tem `ensure_display` (sobe Xvfb se preciso) e `check-ram.sh`,
  `bench.sh` e `screenshot.sh` o usam. `--headless` e `--screenshot` não criam janela e funcionam sem display (GDI em memória).
- Wine 9 repassa ao filho do pseudo console os handles padrão do pai (ver `BLOCKED.md`): sem um stdin aberto o `cmd.exe` lê EOF e sai,
  e a janela fecha junto. Os scripts rodam o `.exe` com stdin ligado a um FIFO que nunca fecha (`wine_with_open_stdin`).
- O `conhost` do Wine 9 trata sequências de escape como texto comum ao quebrar linhas: uma linha escrita pelo filho com mais
  bytes que colunas (contando os bytes de escape) é quebrada no meio da sequência. Os arquivos de demonstração em
  `scripts/demo/` respeitam esse limite (ver os comentários de `scripts/demo/gen.sh` e `shots.sh`). Mesmo assim o conhost do Wine
  reemite o próprio buffer e, se recebe um arquivo inteiro de uma vez (`type`), o resultado varia entre execuções: as demos
  escrevem no `CONOUT$` linha por linha com uma pausa (`scripts/demo/play.rs`).
- **Capturas de tela (`scripts/demo/shots.sh` → `docs/screenshots/m3-*.png`).** O filho de um pseudo console só escreve no
  terminal se receber os handles do console: `cmd.exe /k "..." <CON >CON 2>CON` (`dir.cmd`) ou `CONOUT$` direto (`play.rs`).
  Isso existe só nas demos, nunca no código do terminal. Entrada digitada chega ao `cmd` (testado postando `WM_CHAR` na janela),
  mas o conhost do Wine decodifica mal UTF-8 vindo do pipe de entrada (texto não ASCII digitado sai errado). Obs. do M4.7: com o
  injetor `SendInput` (`scripts/demo/keyinject.rs`) `é`, `ç` e `ã` chegaram certos ao programa de console; o problema acima não se
  reproduziu. Limitações de entrada do Wine 9 encontradas no M4.7 (ESC/teclas sem caractere somem no `ReadFile`, Ctrl+C mata o
  filho, emoji por `VK_PACKET`, numpad sem NumLock): `BLOCKED.md`. Teste ponta a ponta do teclado: `scripts/demo/check-keys.sh`
  (fora do `verify.sh`).
- Sem fontes CJK/emoji o GDI do Wine desenha caixas vazias; fallback de fonte sob demanda é do M10.
