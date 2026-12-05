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

## Container novo (2026-12-03): o que instalar e o que tropeça

O container da sessão nasce sem o alvo Windows, sem mingw e sem Wine. O que funcionou:

- `rustup target add x86_64-pc-windows-gnu`.
- `apt`: o `archive.ubuntu.com` por **HTTP** fica estrangulado pelo proxy (dezenas de KB/s) e o repositório extra do
  Docker trava o `apt-get update`. Use uma cópia de `ubuntu.sources` com `https://` num diretório próprio
  (`-o Dir::Etc::sourceparts=<dir>`), mais `-o Acquire::https::Proxy=$HTTPS_PROXY` e
  `-o Acquire::https::CaInfo=<cópia legível do ca-bundle do proxy>` (o usuário `_apt` não lê `/root/.ccr`).
- Pacotes: `gcc-mingw-w64-x86-64-win32 g++-mingw-w64-x86-64-win32 binutils-mingw-w64-x86-64 wine64 wine xvfb
  imagemagick msitools`. O modelo de threads tem de ser o **win32** (`update-alternatives --set
  x86_64-w64-mingw32-g++ /usr/bin/x86_64-w64-mingw32-g++-win32`, idem `gcc`): com o `posix` a `rusty-luau.dll` importa
  `libwinpthread-1.dll` e o `build-luau` reprova.
- **`TMPDIR`**: o Wine 9.0 do Ubuntu aborta na partida (`free(): invalid pointer`) com `TMPDIR` definida, e o container
  a define. `scripts/lib.sh` a remove; fora dos scripts, rode o Wine com `env -u TMPDIR`.
- Dois `verify.sh` ao mesmo tempo no mesmo checkout se atrapalham (mesmo `target/`, mesmo prefixo, mesmo display).
  Para rodar o gate enquanto edita, use um `git worktree` e um `CHECK_DISPLAY` próprio.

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
  ~4,3 MB. O alvo em `ram-limits.txt` continua 10 MB e `check-ram.ps1` (Windows real) continua absoluto (ver a seção
  seguinte para o veredito com aviso e falha). Ver `BLOCKED.md`.
- `PrivateUsage` é só diagnóstico (isola o que é do nosso processo); mostrada em todo run e gravada em `BENCHMARKS.md`.
- Se um milestone futuro (por exemplo M3, que carrega user32/gdi32 sob Wine) estourar o limite
  **apenas** por overhead do Wine, o limite em `scripts/ram-limits.txt` não sobe: registrar em
  `BLOCKED.md` com os dois números e esperar decisão humana (a checagem definitiva é o
  `check-ram.ps1` em Windows real).
- Medição do M0: working set ~7,7 MB, private ~1,8 MB (limite: 10 MB).

### RAM no Windows real (`scripts/check-ram.ps1`)
Regra aprovada pelo usuário em 2026-11-03 (CLAUDE.md, "Ajuste aprovado"). Os números ficam em `scripts/ram-limits.txt`:
alvo e falha do working set (colunas 2 e 3) e alvo e falha da memória privada (colunas 4 e 5).

| Métrica (Windows real, absoluta) | Alvo (aviso acima dele) | Falha (acima dela) |
| --- | --- | --- |
| Working set (`WorkingSetSize`) | 10240 KB (10 MB) | 20480 KB (20 MB) |
| Privado (`PagefileUsage`) | 8192 KB (8 MB) | 16384 KB (16 MB) |

- **OK**: até o alvo. **AVISO**: acima do alvo e até a falha; o script sai com 0, o gate passa e o aviso aparece no
  resumo do `verify.ps1` e como anotação no run do CI. **FALHA**: acima da falha em qualquer das duas métricas; sai com 1.
- **Por que o working set tem aviso e não falha.** O working set conta também as páginas de DLL do sistema
  compartilhadas (user32, gdi32 e outras), que o processo usa mas não aloca. Qualquer processo com janela paga esse
  piso; a medição de 2026-11-03 (CI run 41662689045) deu 16388 KB de working set e 2204 KB de privado, então a
  diferença entre os dois é quase toda o que é compartilhado, não o que o terminal aloca.
- **Por que o privado é o indicador de leveza.** É a memória que o processo comete para si (heap, pilhas, buffers do
  grid, scrollback, back buffer): o que o terminal de fato aloca e o que cresce com abas, painéis e saída. Por isso ele
  tem alvo mais apertado (8 MB) e a falha (16 MB) é a que barra.
- O `rterm.exe` com menos de 1 MiB continua sendo um limite duro e independente (`check-size.ps1`).
- A regressão de +10% contra a última linha `windows` de `BENCHMARKS.md` vira AVISO (não FALHA): é uma
  referência de uma medição só. Uma subida legítima vira uma linha nova com `scripts\bench.ps1`.
- Nenhum desses números sobe para fazer o gate passar: um alvo maior exige decisão do usuário (CLAUDE.md).
- Sob Wine (`check-ram.sh`) o veredito usa o working set líquido da janela vazia, com as mesmas colunas de alvo e falha
  do working set (aviso acima de 10 MB, falha acima de 20 MB); o privado é só informativo.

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

**Passe de tamanho (SZ.1 a SZ.4; detalhes, tabela de contribuintes e propostas em `PROGRESS.md`, "Passe de tamanho do binário").**
O código cresceu até 958 464 bytes com `opt-level = 2` (1 004 032 depois dos splits do M8); depois do passe ficou em **867 328**
(835 584 com o `use` de uma linha proposto para `platform/pty.rs`) sobre o 8af174e, e em **912 896** (879 616 com o `use`) sobre o M8. O que pesava e foi tirado: `Display`/`parse` de `f64` da std (-36 KB), B-tree e sorts genéricos
para `KeyChord` (-27 KB), deflate do PNG dos ícones (-16 KB, pixels idênticos). Remedido na árvore atual:

| `opt-level` | `rterm.exe` (bytes) | ASCII+CRLF | SGR | Unicode | TUI |
| --- | --- | --- | --- | --- | --- |
| `"z"` | 698880 | n/m | n/m | n/m | n/m |
| `"s"` | 754688 | 206 MB/s | 106 MB/s | 125 MB/s | 185 MB/s |
| `1` | 872960 | 196 MB/s | 98 MB/s | 126 MB/s | 168 MB/s |
| `2` (atual) | 867328 | 245 a 251 MB/s | 124 a 126 MB/s | 141 a 145 MB/s | 243 a 252 MB/s |

(n/m = não medido.) Decisão da época: **`2`** (superada pela parte B, abaixo: agora `"s"`). Dividir o núcleo quente numa crate em `2` e o resto em `"s"` não funciona com LTO (o
LTO total re-otimiza no nível da crate final: 777 728 bytes mas -14% na carga a; `lto = "thin"` -19%; sem LTO 1,5 MB) e
quebraria "`[dependencies]` vazio". `-C force-unwind-tables=no` é recusado neste alvo, e os 139 KB do backtrace da std só saem com
`-Zbuild-std` (nightly). `scripts/check-size.sh` avisa acima de 900 KiB. Para medir de novo: build com
`CARGO_PROFILE_RELEASE_STRIP=none CARGO_TARGET_DIR=<outro dir>` e `x86_64-w64-mingw32-nm -C -S --size-sort` sobre o `.exe`.

**Passe de tamanho, parte B (SZ.8 a SZ.11; `PROGRESS.md`, "Passe de tamanho do binário", "Parte B").** O `rterm.exe` tinha chegado a
981 504 bytes (934b679, `opt-level = 2`); agora está em **807 936** (limite < 1 048 576, aviso acima de 900 KiB):

| Etapa | `rterm.exe` (bytes) |
| --- | --- |
| 934b679 | 981 504 |
| SZ.8 quadros de 16 a 48 px dos ícones como PNG no ICO (pixels idênticos) | 959 488 |
| SZ.9 alocador global (`src/sys/alloc.rs`): `HeapFree` fora de linha em ~1200 pontos de descarte | 946 688 |
| SZ.10 `IdMap` no lugar de `HashMap` em `State`, glifos em `Vec` ordenado, `with_pane` sem genéricos | 923 648 |
| SZ.11 `opt-level = "s"` com os laços quentes escritos a mão (SWAR em `ascii_run_len`, preenchimento de 4 células por passo, LZ com uma checagem por posição) | **807 936** |

**Decisão do `opt-level`: agora `"s"`** (era `2`). Antes o `"s"` custava de 9% a 16% de vazão porque o LLVM só desenrola e vetoriza no
`2`; com os laços críticos escritos de forma independente do nível, a vazão do núcleo ficou igual ou melhor que a do `2` anterior
(a 238 a 246 MB/s contra 244 a 248; b 123 a 125 contra 115; c 153 a 156 contra 142; d 228 a 233 contra 208 a 214; 100 MB de texto 0,429 s
contra 0,422 s). O `2` com os mesmos laços daria mais 3% a 8% (a 255 a 259) por +116 KB. Se a vazão voltar a ser medida com
`"s"` e uma carga cair mais de 3%, o primeiro lugar a olhar é um laço escalar que o `2` vetorizava (callgrind por função, `valgrind
--tool=callgrind` sobre `tests/throughput.rs` com `THROUGHPUT_ONLY`/`THROUGHPUT_MB=2` e `CARGO_PROFILE_RELEASE_STRIP=none`).
Como medir o tamanho por contribuinte: `CARGO_PROFILE_RELEASE_STRIP=none CARGO_TARGET_DIR=<outro dir> cargo build --release --target
x86_64-pc-windows-gnu -p rterm --bin rterm`, depois `x86_64-w64-mingw32-nm -C -S --size-sort` e `objdump -h`; para achar código inlinado em
muitos lugares, `objdump -d -C` e contar os alvos de `call` (foi assim que o `GetProcessHeap`/`HeapFree` apareceu 1171 vezes).

**Passe de tamanho C (mods, fase 2a): meta não atingida.** O `rterm.exe` com os mods estava em 1 036 288 bytes (3f53c70), 12 KB do limite
duro. Meta do pedido: 960 000 (estendida 940 000), sem tirar funcionalidade e sem perder mais de 3% de vazão. **Ficou em 1 017 856**
(−18 432, −1,8%), que é o estado de `c1aa6d4`. O resto foi medido e revertido porque custava vazão:

| Etapa | `rterm.exe` (bytes) | Vazão (melhor de 5, duas rodadas; base 3f53c70) | Decisão |
| --- | --- | --- | --- |
| base 3f53c70 | 1 036 288 | a 171,5 · b 92,2 · c 109,0 · d 157,4 · e 164,8 MB/s | |
| `c1aa6d4`: `core::clamp_to` no lugar de `f32::clamp` (**estado final**) | 1 017 856 | melhor de 2 rodadas contra o melhor de 6 do base: a −1,2%, b +0,9%, c +0,2%, d +0,5%, e −0,6% | **mantido** |
| `6505b13`: tabelas de largura com um `u32` por faixa | 1 013 248 | d 146 a 149 (−6%) com instruções iguais (callgrind 609,04 M nos dois) | revertido (`b0b7aa6`) |
| `6505b13`: `placements_on` por inserção (sem `sort_by_key`) | 1 011 712 (com as tabelas) | b 83 a 90 (−5%) | revertido (`fb45978`) |

Por que `f32::clamp` pesava: a asserção `min <= max` formata os limites com `{:?}`, e isso traz o Grisu/Dragon inteiro
(POW5TO256 e cia., ~30 KB). Agora `core::clamp_to` faz a mesma comparação (NaN passa como em `clamp`), sem a asserção.

Medido e descartado (o que o próximo engenheiro não precisa repetir):
- **`opt-level = "z"`**: 919 552 bytes (−98 KB), mas vazão a 148 (a), 73 (b), 67 (c), 128 (d), 121 (e) MB/s, −13% a −38%. Callgrind:
  +24% de instruções. O custo está em `Vec::push`, `Vec::reserve`, `Index`, `RangeInclusive::next`, `Color::eq`/`hash`, que o `z` não
  inlina e que não dá para anotar (são da std). Não serve.
- **Tirar o backtrace da std** (gimli, addr2line, rustc_demangle, ~120 KB de símbolos): o `default_hook` está inlinado em
  `panic_with_hook`, e `--wrap` só age sobre referências indefinidas. Sem `build-std` (nightly) não há corte limpo.
- **Módulo de mods em uma DLL Rust** (ou no `rusty-luau.dll` por ABI): tira o código do `.exe`, mas não diminui o produto (a DLL
  carrega outra cópia da std) e a alternativa em C++ fere a regra de Rust. Não feito.
- **lld / ICF**: o driver `x86_64-w64-mingw32-gcc` aqui não aceita `-fuse-ld=lld` nem `--ld-path`, e o `ld` do mingw não tem `--icf`.
- **`-C llvm-args=-align-all-functions=0`**: nenhuma mudança de tamanho.
- **`#[inline(always)]` -> `#[inline]` no núcleo**: −1 KB, não mantido.
- **Ícones**: os quadros de 256 px têm 9 807 e 5 357 cores (paleta de 8 bits não cabe); os dois `.ico` são usados (o `forged` nas abas).
- **Tamanho de dados no `nm -S`**: no PE o tamanho de símbolos de dados é a distância até o próximo símbolo; as tabelas de Unicode e
  de largura pareciam ~10 a 20 KB e são bem menores. Medir pela `objdump -h` e pela diferença de tamanho do `.exe`.

O que sobra (estimativa, não medida): `Parser::assignment` (chaves de configuração, ~12,7 KB), `Host::enable` (manifesto dos mods
inlinado, ~18,6 KB), `Grid::snapshot` (formato de golden, ~11 KB), `window::run` (~18 KB). Cortar ~6 desses, de 5 a 10 KB cada, é o caminho
para 960 000 sem mexer em opt-level nem em backtrace.

**Passe de tamanho D (mods em DLL, do `rusty_mods.dll`): meta de 940 000 não atingida.** O `rterm.exe` foi de 1 017 856
(6458266) para **965 120** bytes (−52 736, −5,2%). A meta pedida era 940 000 (−77 856); faltam 25 120 bytes. A vazão do núcleo
não mudou (ver abaixo). Mods desligados não carregam nada (`tests/mods_host.rs`, "without_any_mod_nothing_is_loaded", e
`tests/mods_window.rs`, "with_no_mod_enabled_the_engine_is_never_loaded").

**Opção A (host dos mods em `rusty_mods.dll`) — implementada.** O host (manifestos, assinaturas, permissões, lojas, VMs Luau,
pedidos) sai do `rterm.exe` e vira a crate `mods-dll/` (`cdylib`, sem dependências, `panic = "abort"` como o resto). O
`rterm.exe` fica com a ponte (`platform/mods/host.rs`, que codifica os eventos que algum mod escuta e decodifica os pedidos) e
o carregador (`platform/mods/loader.rs`, `LoadLibraryW` + `GetProcAddress`, checagem de versão do ABI). O código do host fica em
`platform/mods/dll/` e entra na DLL por `#[path]`, então o `rterm.exe` não o compila. A DLL só carrega quando um mod está
habilitado; a ordem de busca é a mesma (ao lado do `rterm.exe`, depois `%LOCALAPPDATA%\Rusty`).

**Opção B (crate fria com `[profile.release.package.<nome>] opt-level = "z"`) — descartada, medida.** Com `lto = true` o LTO
reotimiza tudo no nível do binário, então o nível por pacote não tem efeito que sirva:

| Medida (probe com `value.rs` + `store.rs` em um pacote separado) | `rterm.exe` (bytes) |
| --- | --- |
| pacote com `opt-level` padrão ("s") | 1 025 024 |
| pacote com `opt-level = "z"` | 1 030 144 (+5 120) |
| pacote com `opt-level = 3` | 1 031 680 (+6 656) |

**Spikes da opção A (antes de implementar).**

| Etapa | `rterm.exe` (bytes) | Decisão |
| --- | --- | --- |
| base 6458266 (passe C) | 1 017 856 | |
| spike A1: host trocado por um stub completo | 940 544 | inválida: com `listens` constante falso o compilador também apagou o código de eventos da janela (limite superior falso) |
| spike A2: stub + codificação dos eventos + decodificação de respostas (`listens` não constante) | 955 904 | estimativa da ponte; o carregador e a decodificação dos pedidos somaram mais ~13 KB |
| A implementada (`b59e22e`) | 969 728 | mantida |
| A + janela sem tratadores inalcançáveis (`ff8d515`) | 965 120 | mantida |

O tratador de `open_tab`, `split`, `set_title`, `copy_text` e `open_url` na janela saiu porque a ponte não produz esses pedidos
(o host só faz `run_action`, `send_text` e `notify`; qualquer outro vira aviso). Quem reintroduzir a API de abas ou painéis
(fase 2b) tem de devolver esses tratadores junto com a codificação no `dll/exports.rs`.

**Medido e não usado para cortar o restante (símbolos de um build com `strip = none`, tamanhos aproximados por módulo).**
`std`/`alloc`/`core` ~156 KB; backtrace da std (gimli, addr2line, std) ~90 KB (sem `build-std` não sai, ver "Passe de tamanho
C"); `platform::window` ~118 KB; `platform::render` ~50 KB; `core::grid` ~48 KB; `core::vt` ~30 KB; `core::graphics` ~30 KB
(inflate 5 KB, png 3 KB); `core::config` ~26 KB (parser 13 KB, `parse_report` 5 KB, `parse_chord` 2 KB); `platform::crash` 6 KB;
`headless` 3 KB; `res/` (ícones, `.rsrc`) 96 KB. Nenhum deles tem corte que mantenha o comportamento sem uma segunda DLL
(gráficos) ou uma reescrita (parser de configuração). Essa é a conta do que falta para 940 000.

**Vazão** (`tests/throughput.rs`, nativo Linux, melhor de 3). O núcleo (`src/core`) não mudou desde 6458266 (0 linhas de diff) e
os dois binários de teste têm o mesmo hash de compilação. Mesmo assim medimos: base e novo intercalados, três rodadas. A mesma
binária variou de 121 a 164 MB/s no caso a (máquina compartilhada, ±15%), então a diferença real é 0 por construção; nenhuma
rodada mostrou diferença acima do ruído. Os números brutos ficam em `target/tp-base.log` e `target/tp-new.log`.

**Tamanho do `rusty_mods.dll`** (release, Windows): 342 528 bytes. Imports só de sistema (KERNEL32, msvcrt, ntdll,
api-ms-win-core-synch). Exporta `rm_abi_version`, `rm_open`, `rm_call`, `rm_close`. Não entra na meta de 1 MB (que é do `rterm.exe`).

**Riscos.** (1) `panic = "abort"`: um pânico dentro da DLL derruba o terminal inteiro, em vez de desligar só o mod. O código
da DLL não faz `unwrap` em dados externos (entradas são validadas e devolvem código de erro), e o decodificador de valores tem o
teste de cortes (`truncated_input_is_an_error_at_every_cut`); catch_unwind não serve com `panic = abort`. (2) ABI: versão
conferida no carregamento; uma DLL de outra versão é recusada e os mods ficam desligados. (3) Os dois lados compartilham o
código de `core` (mesma compilação), mas a ordem de `EventKind::ALL` e o valor `kind as u8` precisam ser os mesmos nos dois;
são do mesmo código fonte, então não divergem num build só. (4) Não testado no Windows real: carregamento por
`LoadLibraryW` de uma DLL Rust com std própria (testado sob Wine nos testes de mods e na janela).

**Testes que cobrem o carregamento preguiçoso.** `tests/mods_host.rs` (15 testes com a DLL e a `rusty-luau.dll` reais, inclusive
"without_the_engine_the_mod_is_disabled_and_the_host_goes_on" e "without_any_mod_nothing_is_loaded_or_dispatched"),
`tests/mods_examples.rs` (exemplos compilam pela DLL) e `tests/mods_window.rs` (a janela real carrega a DLL só com mod habilitado;
"with_no_mod_enabled_the_engine_is_never_loaded"). Todos rodam sob Wine no gate.

**Passe de tamanho E (std recompilada sem backtrace, 2026-12-04).** O `rterm.exe` foi de 1 035 776 para **858 624** bytes
(−177 152, −17,1%) sem tirar código do Rusty. Os outros binários também: `rusty-utils.exe` 986 112 → 775 680, `rusty_ui.dll`
580 096 → 419 840, `rusty_mods.dll` 342 528 → 194 560.

- **O que é.** O backtrace da std (gimli, addr2line, rustc_demangle, ~139 KB de `.text` no `rterm.exe`) só é alcançado pelo
  gancho de panic padrão, que o Rusty troca pelo seu (`platform/crash.rs`); num binário com `strip` ele nem teria símbolos
  para mostrar. A std pré-compilada o traz sempre (ver "Passe de tamanho C"). Os builds de release agora recompilam a std:
  `-Zbuild-std=std,panic_abort -Zbuild-std-features=panic-unwind` (a lista de recursos sem `backtrace`).
- **Como.** Um ponto só: `cargo_release` (`scripts/lib.sh`) e `Invoke-CargoRelease` (`scripts\lib.ps1`), usados por `verify`,
  `package-release`, `build-setup`, `stress` e pelo CI. O `-Z` é liberado no toolchain estável fixado com `RUSTC_BOOTSTRAP=1`
  **só nesse comando**; testes, clippy e builds de debug seguem no estável puro (nenhum `#![feature]` passa despercebido).
  O `rust-toolchain.toml` pede o componente `rust-src`. No PowerShell, sem `--target` (alvo do host) o build é o comum: o
  `-Zbuild-std` exige o alvo explícito.
- **Risco aceito pelo usuário.** `RUSTC_BOOTSTRAP` não é suportado oficialmente; funciona no 1.97.0 fixado e pode pedir
  ajuste ao trocar a versão do toolchain (rodar o gate inteiro, como o arquivo já manda). Um `cargo build --release` comum
  continua funcionando e gera o binário maior (1 035 776, ainda dentro do limite).
- **Vazão** (programa com o corpo de `tests/throughput.rs`, nativo Linux, 3 rodadas alternadas, antes → depois): a 234–236 →
  222–227 MB/s (−4 a −5%), b 117–119 → 116–118 (igual), c 150 → 144 (−4%), d 215–218 → 224–225 (+3%), e 234 → 223 (−5%).
  A std recompilada usa o `opt-level = "s"` do perfil; a pré-compilada é `3`. `cargo test` com `-Zbuild-std` não compila a
  lib (E0034, dois `core`), por isso a medida foi com um `examples/` temporário.
- **Registro de falhas.** `RTERM_TEST_PANIC=1` no `.exe` novo: "panic: ...", "at: src/platform/crash.rs:61" e os argumentos,
  como antes.

### Gate
`scripts/verify.sh` exporta `RUSTFLAGS="-D warnings"` em todos os passos (reaproveita o cache do
`target/`) e roda também `cargo fmt --check`. Logs por passo em `target/verify-logs/`.

## Decisões tomadas no M3

### Janelas sob Wine (Xvfb)
- Programas com janela precisam de `$DISPLAY`: `scripts/lib.sh` tem `ensure_display` (sobe Xvfb se preciso) e `check-ram.sh`,
  `bench.sh` e `screenshot.sh` o usam. `--headless` e `--screenshot` não criam janela e funcionam sem display (GDI em memória).
- **Handles padrão do filho do pseudo console (2026-11-04).** O código não deixa mais o filho herdar os std handles do
  processo que o criou: `CreateProcessW` usa `STARTF_USESTDHANDLES` com `hStd*` NULL (`src/platform/pty.rs`, seção
  "Standard handles"). Antes disso, o filho usava os handles do pai, e isso era um bug nosso que aparecia no Windows
  real quando o processo tinha saída redirecionada (CI, testes). Sob Wine 9 o vazamento também sumiu, mas o Wine não
  anexa o filho aos handles NULL: a saída do `cmd` não chega ao PTY (ver `BLOCKED.md`, [M1]). Por isso os testes
  mantêm `>CON`/`<CON` só sob Wine. Sem um stdin aberto o `cmd.exe` lê EOF e sai, e a janela fecha junto; os scripts
  rodam o `.exe` com stdin ligado a um FIFO que nunca fecha (`wine_with_open_stdin`).
- O `conhost` do Wine 9 trata sequências de escape como texto comum ao quebrar linhas: uma linha escrita pelo filho com mais
  bytes que colunas (contando os bytes de escape) é quebrada no meio da sequência. Os arquivos de demonstração em
  `scripts/demo/` respeitam esse limite (ver os comentários de `scripts/demo/gen.sh` e `shots.sh`). Mesmo assim o conhost do Wine
  reemite o próprio buffer e, se recebe um arquivo inteiro de uma vez (`type`), o resultado varia entre execuções: as demos
  escrevem no `CONOUT$` linha por linha com uma pausa (`scripts/demo/play.rs`).
- **Capturas de tela (`scripts/demo/shots.sh` → `docs/screenshots/m3-*.png`).** Sob Wine, o filho de um pseudo console só
  escreve no terminal se receber os handles do console: `cmd.exe /k "..." <CON >CON 2>CON` (`dir.cmd`) ou `CONOUT$` direto
  (`play.rs`). Isso existe só nas demos, nunca no código do terminal. No Windows real, desde 2026-11-04 o filho recebe
  handles NULL e o conhost os preenche, então esse redirecionamento provavelmente não é mais necessário lá. Não foi
  removido (sem Windows para provar, e as demos rodam sob Wine); se uma demo rodar limpa num Windows real, dá para
  tirar o `<CON >CON 2>CON` dela. Entrada digitada chega ao `cmd` (testado postando `WM_CHAR` na janela),
  mas o conhost do Wine decodifica mal UTF-8 vindo do pipe de entrada (texto não ASCII digitado sai errado). Obs. do M4.7: com o
  injetor `SendInput` (`scripts/demo/keyinject.rs`) `é`, `ç` e `ã` chegaram certos ao programa de console; o problema acima não se
  reproduziu. Limitações de entrada do Wine 9 encontradas no M4.7 (ESC/teclas sem caractere somem no `ReadFile`, Ctrl+C mata o
  filho, emoji por `VK_PACKET`, numpad sem NumLock): `BLOCKED.md`. Teste ponta a ponta do teclado: `scripts/demo/check-keys.sh`
  (fora do `verify.sh`).
- Sem fontes CJK/emoji o GDI do Wine desenha caixas vazias; fallback de fonte sob demanda é do M10.

## Recursos embutidos (M12, parte A)

Ícone, manifesto e versão entram no `.exe` sem `windres`, `rc.exe` nem crates:

- `build.rs` (só quando o alvo é Windows) lê `res/rterm-rusted.ico`, `res/rterm-forged.ico` e `res/rterm.manifest`, monta um **objeto COFF** com uma seção
  `.rsrc` (árvore de diretórios de recursos: `RT_ICON`, `RT_GROUP_ICON`, `RT_MANIFEST`, `RT_VERSION`) em `OUT_DIR/rterm_res.o`
  (`.obj` no MSVC) e o entrega ao linker só para o binário (`cargo:rustc-link-arg-bins`). O gerador é `build/rsrc.rs`
  (incluído por `#[path]`), cada `OffsetToData` leva uma relocação `ADDR32NB` contra o símbolo da seção.
- GNU ld (`x86_64-pc-windows-gnu`, validado aqui) e `link.exe` (MSVC, **ainda não validado**: não há alvo MSVC neste container)
  aceitam o objeto como arquivo de entrada comum. Também há suporte a `aarch64` e `x86` (constantes de relocação), sem teste.
- `res/rterm.manifest` tem o placeholder `@VERSION@` (versão do crate com 4 campos). A versão em `RT_VERSION` vem de `CARGO_PKG_VERSION`.
- **Dois ícones embutidos.** `RT_GROUP_ICON` **1 = rusted** (variante `a`, padrão; é o que o Explorer, a barra de tarefas do `.exe` e atalhos com índice 0 usam, e `LoadIconW(hinst, MAKEINTRESOURCE(1))`) e **2 = forged** (variante `b`, atalhos com índice 1). Membros `RT_ICON`: 1..=6 (rusted) e 7..=12 (forged), 16/20/24/32/48/256 px cada. Para trocar o ícone da janela em execução: `LoadImageW(hinst, MAKEINTRESOURCE(1 ou 2), IMAGE_ICON, cx, cy, 0)` + `WM_SETICON` (`ICON_BIG` e `ICON_SMALL`), a partir da chave de config `[window] icon = rusted | forged` (padrão rusted); atalhos e menu de contexto usam `rterm.exe,0` (rusted) ou `rterm.exe,1` (forged).
- Os ícones são reproduzíveis: `rustc --edition 2021 -O scripts/icon/gen_icon.rs -o /tmp/gen_icon && /tmp/gen_icon a res/rterm-rusted.ico && /tmp/gen_icon b res/rterm-forged.ico` (opcionais depois do `.ico`: `preview.png` e `sheet.png`; `c` é uma alternativa não embutida; ~6 s por ícone, o deflate faz parse ótimo; a saída é determinística).
  O `.ico` é commitado, o build nunca roda o gerador.
- `tests/resources.rs`: testes puros (rodam em qualquer alvo; reconstroem o objeto e o percorrem campo a campo) e testes
  `#[cfg(windows)]` (sob Wine no gate) que abrem o `rterm.exe` com `LoadLibraryExW(AS_DATAFILE)`, `FindResourceW`, `LoadImageW`
  (16 a 256 px) e `GetFileVersionInfoW`/`VerQueryValueW`.
- Com o manifesto o processo já nasce com DPI per-monitor v2; `SetProcessDpiAwarenessContext` em `window.rs` passa a ser recusado
  (já definido) e o código trata a recusa como "sem erro".

## Prefixo Wine por checkout

Todo programa Wine dos scripts usa o prefixo `target/wineprefix` do próprio checkout (`WINEPREFIX`, definido em
`scripts/lib.sh`): `verify.sh` (testes Windows e `check-ram.sh`), `check-ram.sh`, `bench.sh`, `screenshot.sh`,
`scripts/demo/shots.sh` e `keyecho.sh`.

- **Por quê.** Com o `~/.wine` compartilhado, todos os checkouts usavam o mesmo `wineserver` e o mesmo espaço de janelas.
  `tests/window.rs` acha a janela com `FindWindowW(classe, NULL)`, então podia pegar a janela `rtermWindow` de outro checkout
  que rodava ao mesmo tempo e falhar de forma aleatória (`BadWindow` no X). Com um prefixo por checkout, cada `wineserver`
  só vê as próprias janelas.
- **Criação.** `ensure_display` (chamada antes de qualquer programa com janela) chama `ensure_wineprefix`: na primeira vez roda
  `wineboot -i` (cerca de 10 s no container; a saída vai para `target/wineprefix-init.log`) e espera o `wineserver` terminar.
  Não precisa de display. Depois o prefixo é reaproveitado (marcador `.rterm-ready`). Para recriá-lo, apague `target/wineprefix`.
- **Override.** Um `WINEPREFIX` já exportado no ambiente tem prioridade sobre o padrão. `KEYECHO_WINEPREFIX` troca o prefixo
  só do `keyecho.sh`. O `keyecho.sh` usava antes um prefixo global em `~/.cache/rterm-wineprefix-keys`, que não é mais usado.
- **Limite.** Isto não separa os displays X: dois gates rodando com o mesmo `CHECK_DISPLAY` compartilham o Xvfb, e o
  primeiro a sair o encerra. Para rodar gates em paralelo, use `CHECK_DISPLAY` diferentes.

## Desempenho (M11, parte B)

Tudo é medido por script, sob Wine 9 + Xvfb (números do Wine, não do Windows). Antes de qualquer medida com janela, suba o
`wineserver` do checkout (`wineserver -p 300`; os scripts já fazem): com ele frio as janelas aparecem tarde e sujam a medida. Rode
**uma medida por vez** (as outras janelas do Wine na máquina competem pelos 4 núcleos).

| Script | O que mede |
| --- | --- |
| `scripts/bench-startup.sh [N]` | do `main` ao primeiro `WM_PAINT` com BitBlt (`RTERM_STARTUP_LOG=1`): mediana/p95/mín e custo por fase |
| `scripts/bench-flood.sh` | `type` de 100 MB de ponta a ponta (filho em `CONOUT$` → ConPTY → leitor → fila limitada → parser → pintura), ping de mensagem a cada 5 ms e teclas por `SendInput` durante a enxurrada, pico do working set (`FLOOD_MB`, `FLOOD_KEYS=` sem teclas) |
| `scripts/bench-idle.sh` | janela sem foco e ociosa: mensagens por segundo e `WM_TIMER` (falha se acordar) |
| `cargo test --release --target x86_64-pc-windows-gnu --test render_bench -- --ignored --nocapture --test-threads=1` (com `CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUNNER=wine`) | repintura completa em DIB: ms por quadro e hash dos pixels (conferir antes e depois de mexer na pintura) |
| `scripts/bench.sh` | tudo isso mais tamanho e RAM, numa linha do `BENCHMARKS.md` (`BENCH_LABEL=M11B`) |

Variáveis do terminal (lidas uma vez em `main`, custo de um `load` quando desligadas; `src/platform/perf.rs`): `RTERM_STARTUP_LOG=1`
(marcas de fase e primeiro frame), `RTERM_PERF_LOG=1` (contadores impressos ao fechar a janela: bytes, maior fatia de `WM_PTY`,
pinturas, maior intervalo entre pinturas, espera máxima de uma tecla, mensagens por segundo, CPU, pico do working set),
`RTERM_FEED_SLICE_US=<µs>` (limite de tempo de um `WM_PTY`, para forçar o caminho "entrada primeiro" numa enxurrada lenta).

Pegadinhas de medição sob o Wine:

- **O conhost do Wine é o gargalo da enxurrada** (~20 MB/s): `type` de 100 MB leva ~4,7 s de ponta a ponta contra 0,43 s do núcleo. Por
  isso a UI não satura; o que se mede é que ela continua viva, pinta poucas vezes e não cresce em memória.
- **Cada thread criada custa ~1 MB de memória privada sob o Wine**, mesmo ociosa ou já terminada, e `stack_size` pequeno não muda isso
  (medido: 128 KiB e 2 MiB dão o mesmo). Daí o `EarlyShell` (uma thread que vive 20 ms) custar +1,05 MB e a thread de escrita por sessão
  (M11.8) +0,9 MB até ela passar a nascer sob demanda (M11.10). No Windows real o custo de uma thread é de dezenas de KB.
- **O caminho do exe muda o `keyecho` sob o Wine**: com o `rterm.exe` em `target/x86_64-pc-windows-gnu/release/` (ao lado do
  `rusty-utils.exe`) a rodada de registros do `check-keys.sh` perde 62 linhas em vez de 14 (as 14 já falham no exe original; o resto fica em
  `TIMEOUT` depois de `ctrl-shift-2`). Para medir a latência, copie o exe para fora (`scripts/bench.sh` faz isso).
- `WM_SYSTIMER` (0x0118) chega à janela ociosa ~2 vezes por segundo sob o Wine (não é nosso: sem `SetTimer`, sem caret); `perf.rs` conta
  essas mensagens à parte.
