# Progresso

**Milestone atual:** M10 (M6–M9 concluídos; M9 coberto pelo hot reload do UI.2 + rusty-config)

(`scripts/check-ram.sh` e `scripts/check-ram.ps1` leem a linha acima para escolher o limite em `scripts/ram-limits.txt`; mantenha o formato.)

## Última sessão

Sessão 2 (2026-11-01/02): M4 e M5 concluídos (teclado completo; mouse, seleção, clipboard, OSC 52, reflow preguiçoso na janela).
Também mergeados: núcleo de seleção + reflow, M11 parte A (núcleo 4-6x mais rápido, `opt-level = 2`), M12 parte A + M12.4/M12.5
(ícones enferrujado/forjado embutidos, instaladores sem COM), UI.1 (`docs/DESIGN.md` + `core/chrome`), prefixo do Wine por checkout.
Em andamento: UI.2 (moldura própria, tema Rusty Dark, padding, scrollbar, ícone configurável, hot reload, Ctrl+,), M13 (comandos Unix
nativos), M14 (rusty-prompt), rusty-config (TUI de configurações). Validação com mouse/IME/DPI/clipboard reais: Windows real.

## CI real em Windows (2026-11-02): o que falhou no primeiro run, e o que mudou

Primeiro run do `ci.yml` no GitHub (run `41531726818`, commit `9a3612d`). Logs e trechos: `BLOCKED.md`, entradas "CI real";
passo a passo em Windows: `docs/WINDOWS-CHECKLIST.md`, "Resultados do primeiro CI em Windows real".

- **Linux (clippy)**: o runner usou o stable do dia (1.99); a lint `chunks_exact_to_as_chunks` reprovou 16 sítios (núcleo,
  `prompt/`, e um em `render.rs` só do Windows). Local (1.97) passa. Correção: `rust-toolchain.toml` fixa `1.97.0` com
  rustfmt e clippy; o CI e o gate usam o mesmo rustc. Nenhum lint foi afrouxado.
- **Windows build (testes)**: `fallback_render` tem 3 testes que dependem da fonte instalada e de premissas que valem sob Wine
  (ver BLOCKED "CI real: fallback_render"). Saem do passo bloqueante com `--skip` nomeado; continuam no Wine e no `windows-verify`.
  Os outros quatro testes do arquivo passam em Windows real.
- **Windows build**: o `cargo test` parava no primeiro binário com falha, então `resources`, `glyphs_render`, `mods_host` e
  `mods_examples` nunca rodaram em Windows real. Agora: `--no-fail-fast` nos passos de teste de `verify.sh`, `verify.ps1` e `ci.yml`.
- **verify.ps1 (não bloqueante)**: passam build-release, build-luau, fmt, check-deps, check-size, install-check, luau-engine e
  check-core-purity. Falham test (2 testes de lib: busca e marca de caractere largo), clippy (a mesma lint, corrigida pelo pin) e
  check-ram (medição vazia: o banner do cmd no stdout). Os dois primeiros são registrados em BLOCKED.md sem correção (causa não
  confirmada sem Windows interativo). O check-ram: `Invoke-Rterm` (`scripts/lib.ps1`) passou a manter o stdin do rterm aberto, como
  `wine_with_open_stdin` faz no Wine (BLOCKED.md, M1), e a mensagem de falha mostra o código de saída. Não verificado no Windows.
- **Ambiente**: o gate roda com `CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0` quando o disco do
  container está apertado (menos artefato; mesmo código e mesmos testes).

Gate (`CHECK_DISPLAY=88 scripts/verify.sh`) neste commit: PASS (15 passos, `VERIFY_EXIT=0`; log em `/tmp/claude-0/-home-user-rusty-terminal/1ab29e61-a1c5-5d54-849a-81b50f562c8b/scratchpad/verify2.log`).

## M4 — Teclado completo (concluído; validar vim/less/fzf, IME e AltGr no Windows real)

Aceite: tabela de testes tecla -> bytes cobrindo todas as combinações; vim, less e fzf utilizáveis (a validação com esses
programas fica para o Windows real: aqui não é permitido rodar binários de terceiros; ver "Validação" abaixo).

- [x] 1. Núcleo: `Key::KpBegin` (numpad 5 sem NumLock), texto associado do kitty (flag 16) separado do código da tecla, ações de rolagem no config (`scroll_page_up/down`, `scroll_to_top/bottom`, padrões `shift+pageup/pagedown/home/end`).
- [x] 2. `platform/keyboard.rs` puro (sem unsafe): VK -> `Key`, VK -> `KeyName` (atalhos), decisão por evento (`decide`: texto via WM_CHAR, tecla especial, AltGr, Alt+char, kitty), montagem de pares substitutos UTF-16, testes de tabela exaustivos (rodam também no Wine).
- [x] 3. Bindings user32 (PeekMessageW, ToUnicodeEx, MapVirtualKeyExW, GetKeyboardLayout, SetCursor, GetCursorPos, QueryPerformanceCounter) e ligação no `window.rs`: WM_KEYDOWN/UP, WM_SYSKEYDOWN/UP, WM_CHAR, WM_SYSCHAR, WM_DEADCHAR, atalhos (`Config::action_for`) antes do PTY, ações de fonte e de rolagem.
- [x] 4. Núcleo VT: pilha do kitty keyboard protocol (`CSI > u`, `CSI < u`, `CSI = u`, `CSI ? u`), uma por tela (principal/alternativa), RIS zera; goldens.
- [x] 5. IME: bindings imm32 carregados dinamicamente, janela de composição/candidatos na célula do cursor, resultado via `WM_IME_COMPOSITION` sem envio duplo.
- [x] 6. Responsividade: escrita imediata no PTY, rolagem volta ao fim ao digitar, pintura imediata da saída, log de latência (`RTERM_LATENCY_LOG=1`, só debug), ponteiro some ao digitar.
- [x] 7. Verificação ponta a ponta no Wine: `scripts/demo/keyecho.rs` (console em modo VT bruto ou em registros, mostra o que recebe) + `scripts/demo/keyinject.rs` (injetor `SendInput`) + `scripts/demo/check-keys.sh` (134 casos, fora do `verify.sh`); `docs/screenshots/m4-keyecho.png` e `m4-cmd-history.png` (`scripts/demo/shots.sh m4`).
- [x] 8. Fechamento: PROGRESS/BLOCKED/ENVIRONMENT, linha no `BENCHMARKS.md` via `scripts/bench.sh` (linha M4 gravada no M4.7).

Notas do M4.2: `platform/keyboard.rs` é puro (sem Win32, sem unsafe; o layout entra pelo trait `Layout`); a parte de sistema fica em `platform/keylayout.rs` (M4.3). A decisão é tomada antes do `TranslateMessage` (`process_key`): teclas especiais/atalhos/Alt+char não geram WM_CHAR, teclas de texto (inclusive AltGr e mortas) são traduzidas e enviadas só pelo WM_CHAR, então nunca há envio duplo e não é preciso espiar a fila. Alt sozinho é ignorado (não vai ao `DefWindowProc`, para não abrir o menu do sistema depois de um Alt+tecla engolido); Alt+F4 e Alt+Espaço seguem o padrão do sistema. Atalhos de `Config::keys` vêm antes do PTY; `+`/`-` aceitam Shift a mais. Padrões de rolagem: `shift+pageup/pagedown` e `ctrl+shift+home/end` (Shift+Home/End pertencem aos editores de linha). Correção no núcleo: o encoder kitty re-enviava a sequência legada na liberação de teclas quando só a flag 1 estava ativa (agora só a flag 2 reporta liberações).

Notas do M4.3: o `window.rs` decide as mensagens de tecla no laço (`route_key`, antes do `TranslateMessage`) com `keyboard::process_key`; o sistema entra por `platform/keylayout.rs` (`ToUnicodeEx` com a flag 4, que não mexe no estado das teclas mortas, e `GetKeyState`). Por isso `PeekMessageW`/`MapVirtualKeyExW` não foram necessários e não foram declarados. WM_CHAR agora repassa qualquer unidade (Enter/Tab/Esc deixam de ser filtrados: as teclas nomeadas nunca viram WM_CHAR); WM_SYSCHAR só é texto logo depois de uma tecla de texto com Alt no contexto (AltGr), senão vai ao `DefWindowProc` (Alt+Espaço abre o menu do sistema); WM_DEADCHAR é engolido. Ações: `font_increase/decrease/reset` (passo de 1 pt, 4..100; a janela mantém o tamanho em pixels e o grid/PTY recalculam colunas e linhas) e as quatro de rolagem (desligadas na tela alternativa, onde a tecla vai ao programa; página = linhas - 1). O renderizador desenha a viewport por `Grid::view_row` (cursor escondido quando rolado) e digitar volta ao fim. As demais ações (abas, split, copiar/colar, busca) ainda não existem: a tecla segue para o programa como se não houvesse atalho. `tests/window.rs` ganhou um teste que posta teclas na janela real (e os testes de janela passaram a ser serializados).

Notas do M4.5: `sys/imm32.rs` carrega imm32 com `LoadLibraryW`/`GetProcAddress` (nunca em tempo de link; sem a DLL tudo vira no-op e o caminho padrão do sistema fica valendo). O texto final vem só de `WM_IME_COMPOSITION` (`GCS_RESULTSTR`); a mensagem segue para o `DefWindowProc` sem os bits `GCS_RESULT*` (o sistema continua desenhando a composição, mas não gera `WM_IME_CHAR`/`WM_CHAR` duplicados) e um `WM_IME_CHAR` solto é engolido. As janelas de composição e de candidatos ficam na célula do cursor (início da composição e a cada saída enquanto compõe). A escolha está documentada no módulo `platform/ime.rs`. Não testável aqui com um IME de verdade (Wine sem IME): os testes cobrem layouts, remoção dos bits, conversão UTF-16 e mensagens IME postadas na janela real; validar no Windows com um IME japonês/chinês. Lacuna: a fonte da composição ainda é a padrão do IME (sem `ImmSetCompositionFont`).

Notas do M4.6: a tecla é escrita no PTY dentro do laço de mensagens, assim que decidida, e a saída do programa é pintada por `UpdateWindow` logo depois de alimentar o terminal (caminho que já existia). `RTERM_LATENCY_LOG=1` (lida uma vez na abertura; sem a variável o custo é um `if`) liga `platform/latency.rs`: timestamp (`QueryPerformanceCounter`) no WM_KEYDOWN e linha `rterm: latency key-to-pixel N us` no stderr ao fim do BitBlt do WM_PAINT que mostra a próxima saída do PTY (um paint anterior à saída não conta; com várias teclas antes do eco vale a última); testado de ponta a ponta em `tests/window.rs`. O ponteiro some ao digitar (`SetCursor(NULL)` + `WM_SETCURSOR` na área cliente) e volta num `WM_MOUSEMOVE` com posição diferente da de quando sumiu (o sistema manda `WM_MOUSEMOVE` espúrio) ou ao perder o foco; sem teste automático (precisa de ponteiro real): validar no Windows. Cliques ainda não trazem o ponteiro de volta (mouse é do M5).

Notas do M4.4: a pilha fica em `vt/kitty.rs`, uma por tela (indexada por `alt_active`, como o DECSC); `Grid::kitty_flags()` alimenta `InputModes::kitty_flags` em `window.rs`. Pilha de 16 entradas (a mais antiga cai), flags de 5 bits, `CSI < n u` além do fundo zera as flags; RIS zera as duas pilhas e DECSTR não mexe nelas. Goldens `tests/golden/kitty_*` (respostas de `CSI ? u`) e testes em `vt/kitty/tests.rs`.

Notas do M4.7: `scripts/demo/check-keys.sh` sobe o rterm real sob Wine com `keyecho.exe` dentro (programa de console com `ENABLE_VIRTUAL_TERMINAL_INPUT`) e o `keyinject.exe` aperta teclas com `SendInput` (o caminho de teclado de verdade: `route_key` + `TranslateMessage`; `PostMessage` não serve porque não muda `GetKeyState`, de onde o rterm lê Ctrl/Alt/Shift). Cada caso confere duas coisas: os bytes exatos que o rterm escreveu no PTY (`RTERM_INPUT_LOG=1`, diagnóstico novo em `window.rs`: uma linha `rterm: input HH ..` por escrita do usuário, como o log de latência; nenhuma lógica de Wine) e o que o programa de console enxergou (`keys.expected`, 109 casos em modo registros; `keys-bytes.expected`, 25 casos em modo bytes). Cobre texto ASCII e acentuado (UTF-8), Enter, Backspace, Tab, Shift+Tab, Esc, setas, Home/End/Ins/Del/PgUp/PgDn, F1-F12 (+ Shift/Ctrl/Alt), Ctrl+letra/pontuação, Alt+tecla, Ctrl+Alt, Ctrl/Shift/Alt+setas, teclado numérico, modo de cursor de aplicação (DECCKM) e teclado numérico de aplicação (DECKPAM), ligados e desligados pelo próprio keyecho. Resultado: todos passam, nenhum bug do rterm apareceu (Ctrl+`-` não sai porque é o atalho `font_decrease`). `tests/keyboard_e2e.rs` tem dois testes baratos (tabelas e casos em sincronia; rodam no gate) e um `#[ignore]` que roda o `check-keys.sh`. Limitações do Wine 9 (ESC e teclas sem caractere somem no `ReadFile`, Ctrl+C mata o filho, emoji por `VK_PACKET` não chega, numpad sem NumLock): `BLOCKED.md`, com evidências. Latência tecla-pixel medida nessa execução (números do **Wine** sobre Xvfb, não do Windows): mediana 1,8 ms, p95 2,3 ms, máximo 2,5 a 8,7 ms em 104 amostras (duas execuções de `check-keys.sh`: mediana 1,7 e 1,8 ms), do `WM_KEYDOWN` ao fim do `BitBlt` do eco que o keyecho escreve; também na linha M4 do `BENCHMARKS.md`. Não cobre o protocolo kitty (o M4.4 entrou depois e não é exercitado por esta checagem) nem IME/AltGr (sem layout de teclado real no Xvfb).

## M5 — Mouse, seleção e clipboard na janela (concluído; validar com mouse real no Windows)

Aceite: arrastar seleciona e destaca; duplo/triplo clique = palavra/linha; Alt+arrastar = bloco; Shift+clique estende; copiar/colar
pelos atalhos, Ctrl+C/Ctrl+V inteligentes e botão direito; programas com rastreio de mouse recebem os eventos (Shift força seleção local);
roda do mouse rola a viewport, vira setas na tela alternativa ou botões 64-67 com rastreio; OSC 52 (escrita liberada, leitura negada);
reflow preguiçoso depois do resize. Validação com mouse de verdade, DPI e clipboard do Windows fica para o Windows real.

- [x] 1. `platform/mouse.rs` puro: pixel -> célula, contagem de cliques (duplo/triplo), acumulador da roda (WHEEL_DELTA = 120), velocidade do auto-scroll; testes.
- [x] 2. Relatório de mouse (`encode_mouse`) nas mensagens WM_*BUTTON*/MOUSEMOVE/MOUSEWHEEL/MOUSEHWHEEL com SetCapture; roda: rastreio, setas na tela alternativa, viewport; ponteiro volta nos cliques.
- [x] 3. Seleção na janela (arrastar, palavra, linha, bloco, Shift+clique, auto-scroll por timer só durante o arrasto), destaque no renderizador, `validate` após o PTY, digitar limpa.
- [x] 4. Clipboard (`platform/clipboard.rs`, CF_UNICODETEXT): ações copy/paste, Ctrl+C/Ctrl+V inteligentes e botão direito configuráveis, paste por `encode_paste`, OSC 52 (escrita sim, leitura não, com limite de tamanho).
- [x] 5. Reflow depois do resize: `reflow_step(4096)` de um timer de um disparo de ~16 ms, sem timer quando nada pendente.
- [x] 6. Eventos de foco (`encode_focus` em WM_SETFOCUS/WM_KILLFOCUS com o modo 1004).
- [x] 7. Testes de janela (`tests/window.rs`) e prints `docs/screenshots/m5-selection.png` e `m5-word.png` (`scripts/demo/m5-shots.sh`, com `poke.rs` postando o mouse na janela).

Notas do M5:
- **Arquivos.** `platform/mouse.rs` (puro), `platform/clipboard.rs` (user32, `CF_UNICODETEXT`, base64 e política do OSC 52 puros), `platform/window/pointer.rs` (botões, movimento, roda, seleção, auto-scroll), `platform/window/clip.rs` (copiar/colar, Ctrl+C/Ctrl+V inteligentes, botão direito, OSC 52). `window.rs` ganhou o estado, o despacho das mensagens, `pending_rows`, o timer de reflow e dois ganchos curtos no teclado (`smart_clipboard_key` em `route_key`, `selection.clear()` em `send_user_input`); `input_modes` não foi tocada (o mouse usa `mouse_input_modes`, que parte dela).
- **Quem recebe o mouse.** Rastreio ligado e sem Shift: o programa (`encode_mouse`), com `SetCapture` até soltar todos os botões reportados (soltar fora da janela é reportado; perder a captura/`WM_CANCELMODE` reporta as solturas devidas). Shift sempre força o tratamento local (seleção, rolagem, botão direito). Roda: programa = botões 64/65 (66/67 na horizontal), tela alternativa sem rastreio = setas (3 por notch ou `SPI_GETWHEELSCROLLLINES`; respeita DECCKM; `[mouse] alternate_scroll`, ligado por padrão, não depende do modo 1007), senão `scroll_display`. Deltas de alta resolução acumulam em 1/120 de linha e o acúmulo é descartado ao inverter o sentido. Clique traz o ponteiro de volta.
- **Seleção.** Esquerdo arrasta (Simple), duplo clique = palavra, triplo = linha (contagem pelas regras de duplo clique do sistema, 1-2-3-1), Alt+arrastar = bloco, Shift+clique estende. Clique sem arrastar limpa a seleção. Arrastar acima/abaixo das linhas liga `TIMER_SCROLL` (50 ms, 1 linha + 1 por célula de distância, no máximo 10); o timer só existe durante esse arrasto (teste conta os `SetTimer`/`KillTimer`). O destaque usa `[colors] selection` como fundo (já existia no config; não criei `selection_foreground`): o texto mantém a cor, exceto quando o contraste WCAG com o fundo da seleção é menor que 3, caso em que usa o primeiro plano padrão (vermelho sobre azul ficava ilegível). A janela compara o destaque desenhado com o atual por linha da viewport (`drawn_sel`), então só as linhas que mudaram são repintadas; a grade não conhece a seleção. `Selection::validate` roda depois de cada PTY e de cada resize/passo de reflow; digitar, colar, copiar com botão direito e Ctrl+C inteligente limpam.
- **Clipboard.** `OpenClipboard(hwnd)` com até 8 tentativas de 10 ms; texto com `\r\n` (`LineEnding::CrLf`). Ações `copy`/`paste` (padrões novos: `ctrl+insert = copy`, `shift+insert = paste`, além de `ctrl+shift+c/v`): copiar por atalho mantém a seleção; sem seleção a tecla não faz nada (não vira ^C). `Ctrl+C` com seleção copia e limpa (o ^C nunca sai quando há seleção, mesmo com o clipboard ocupado), sem seleção vai ao programa; `Ctrl+V` cola; um atalho explícito no `[keys]` ganha dos dois; repetições e soltura da tecla consumida são engolidas. Botão direito (`[mouse] right_click`): copia e limpa se há seleção, senão cola. Colar usa `encode_paste` (bracketed paste quando o modo 2004 está ligado), volta ao fim e limpa a seleção. OSC 52: escrita permitida, leitura negada por padrão, tamanho limitado (`osc52_max_bytes`, recusado antes de decodificar), seleção `c`/`p`/`s` (buffers 0-7 ignorados), no máximo 8 pedidos por lote de saída; a resposta de leitura vai com o texto vazio se passar do limite.
- **Config nova (`config.example.ini`, teste do exemplo = padrões verde).** `[mouse] alternate_scroll = true`, `right_click = copy_or_paste` (ou `paste`, `none`); `[clipboard] smart_ctrl_c = true`, `ctrl_v_paste = true`, `osc52_write = true`, `osc52_read = false`, `osc52_max_bytes = 1000000`; teclas `ctrl+insert = copy` e `shift+insert = paste`.
- **Reflow.** Depois de um resize que deixa linhas pendentes (`reflow_pending_rows() > 0`, ou seja, histórico além das 2048 linhas refluídas na hora) um timer de um disparo de 16 ms roda `reflow_step(4096)` e se rearma até acabar; sem pendência não há timer. Com a vista rolada para o histórico a tela inteira é repintada a cada passo.
- **Foco.** Já estava ligado desde o M3/M4 (`on_focus` envia `encode_focus`); o M5 só ganhou o teste de janela.
- **Testes.** `mouse.rs` (18), `clipboard.rs` (base64, UTF-16, política OSC 52, ida e volta no clipboard real do Wine), `clip.rs` (decisão das teclas inteligentes), `render.rs` (destaque em DIB, linhas da viewport, largos, contraste) e `tests/window.rs` (mensagens de mouse/roda/captura, timer do auto-scroll, duplo/triplo clique e arrasto copiados para o clipboard e lidos de volta pela API, colar e ver o eco do filho, OSC 52, reflow, foco). Os filhos desses testes esperam 2 s antes de tocar o `CON`: no Wine, `>CON`/`<CON` logo na partida falham com "Invalid function." e o erro encerra o comando inteiro (é a mesma corrida que às vezes derruba `latency_log_reports_the_echo_of_a_key_when_asked`, que não é do M5).
- **Lacunas / não verificável no Wine.** Ponteiro, foco e Alt reais (as mensagens são postadas, então `GetKeyState` não muda: Alt+arrastar e o Ctrl dos atalhos inteligentes só têm teste da decisão pura), tempo e distância de duplo clique do sistema, roda de alta resolução e a configuração de linhas por notch, DPI, clipboard com outros programas/histórico do Windows e colar texto enorme (a escrita no PTY é síncrona na thread da janela). O núcleo não rastreia o modo 1016 (SGR-pixels; `MouseEncoding::SgrPixels` do `input.rs` fica sem uso: faltam `?1016` em `core/vt/handler.rs` e o valor em `grid::MouseEncoding`) nem encoda urxvt (1015, cai no padrão). `Selection` ainda não tem Ctrl+clique para abrir links (`url_at`/`hyperlink_at` prontos para o M10).

## M0 — Esqueleto e verificação (concluído)

- [x] Cargo.toml (`rterm`, deps vazias, release otimizado para tamanho, lib + bin)
- [x] Árvore de módulos conforme PLAN.md (`core` com `forbid(unsafe_code)`, `platform` e `sys` atrás de `cfg(windows)`)
- [x] `build.rs` + `data/*.txt` (Unicode 16.0.0) + `core/width.rs` com testes
- [x] `main.rs`: `--headless`, `--screenshot`, `--config`, `--measure-ram <ms>` (bindings à mão em `src/sys/`)
- [x] `scripts/verify.sh`, `check-deps.sh`, `check-ram.sh`, `check-size.sh`, `bench.sh`, `screenshot.sh`
- [x] Equivalentes PowerShell (`verify.ps1`, `check-deps.ps1`, `check-ram.ps1`, `bench.ps1`, `run-agent.ps1`) e wrappers na raiz (escritos, não executáveis neste ambiente: validar na primeira sessão em Windows real)
- [x] Arquivos de estado: `CLAUDE.md`, `prompts/session.md`, `PROGRESS.md`, `BLOCKED.md`, `DEPS.md`, `BENCHMARKS.md`
- [x] `tests/golden/` (README com a notação) + harness `tests/golden.rs`
- [x] `.gitignore`, `README.md`
- [x] `scripts/verify.sh` verde e commit

Aceite do M0: `verify` roda build + testes + clippy + checagem de deps e sai com código 0. Cumprido.

## M1 — ConPTY headless (concluído; revalidar em Windows real)

Aceite: teste automatizado manda `echo marker123` e lê `marker123` de volta; o processo filho morre
junto com o terminal; nenhum handle vazado.

- [x] 1. `src/sys/`: bindings de `CreatePipe`, `CloseHandle`, `ReadFile`, `WriteFile`, `CreatePseudoConsole`, `ResizePseudoConsole`, `ClosePseudoConsole` (kernel32) e tipos `COORD`/`HANDLE`. Testes de tamanho/layout das structs.
- [x] 2. `src/sys/`: `STARTUPINFOEXW`, `InitializeProcThreadAttributeList`, `UpdateProcThreadAttribute` (`PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE`), `CreateProcessW`, `PROCESS_INFORMATION`, `WaitForSingleObject`, `TerminateProcess`.
- [x] 3. `platform/pty.rs`: `Pty::spawn(cmdline, cols, rows)` com pipes, pseudo console e processo filho; fechar as pontas do lado do PTY depois do `CreateProcessW`; strings W com terminador nulo.
- [x] 4. `platform/pty.rs`: thread de leitura contínua que envia chunks por `std::sync::mpsc`; `write_input(&[u8])`; `resize(cols, rows)`.
- [x] 5. Encerramento limpo: `Drop` fecha o pseudo console, mata o filho (Job Object com `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` para o filho morrer junto com o terminal), junta a thread de leitura, sem vazar handles.
- [x] 6. Teste de integração (`tests/pty_conpty.rs`, `cfg(windows)`): `cmd /c echo marker123` e leitura de `marker123`; teste do filho morrendo ao dropar o `Pty`; contagem de handles (`GetProcessHandleCount`) antes/depois. Obs.: ConPTY exige Windows 10 1809+ e **pode não funcionar sob Wine 9**. Se não funcionar, registrar em `BLOCKED.md` e marcar o teste `#[ignore]` apenas com motivo documentado e rodá-lo no `verify.ps1`.
- [x] 7. `main.rs`: **TODO do M0** — chamar `AttachConsole(ATTACH_PARENT_PROCESS)` nos modos `--headless`/`--screenshot` (o release usa o subsistema GUI, então hoje stdout/stderr só funcionam quando redirecionados). Implementar `--headless` básico: sobe o PTY, despeja a saída crua em stdout por N segundos/até o filho sair.
- [x] 8. Atualizar `bench.sh`/`check-ram.sh` se o `--headless` virar o modo de medição de RAM do milestone; rodar `verify.sh` e (quando houver Windows) `verify.ps1`.

Decisões do M1:
- `Pty::spawn(cmd, cols, rows)` e `spawn_with_notifier(.., Some(Box<dyn Fn() + Send>))`; saída por `Pty::output()` (`mpsc::Receiver<Vec<u8>>`); `Disconnected` = fim da saída. O notificador roda na thread de leitura depois de cada chunk e uma vez no fim.
- Anti-deadlock do `ClosePseudoConsole`: o `Drop` fecha o Job (mata o filho), chama `ClosePseudoConsole` com a thread de leitura ainda drenando, espera o EOF por até 5 s e só então fecha os handles; no timeout vaza a thread e o handle em vez de travar a UI. Filho criado `CREATE_SUSPENDED` e atribuído ao Job antes de rodar.
- Tarefa 8: `--headless` não vira o modo de medição de RAM (continua `--measure-ram`); `bench.sh`/`check-ram.sh` não precisaram de mudança. `--headless` sai com 0 (filho terminou), 124 (timeout) ou 1 (falha ao iniciar). Alimentar o parser VT e despejar o grid fica para depois do merge do M2 (TODO em `headless()` no `main.rs`).
- Limitações do Wine 9 e como os testes as tratam: `BLOCKED.md`.


## M3 — Janela + render GDI (concluído; revalidar em Windows real)

Aceite: `dir`, `git log` e um TUI simples renderizam certo; RAM ociosa < 10 MB; CPU ociosa ~0%.

- [x] 1. `--headless` alimenta `vt::Terminal`, devolve `pending_responses` ao PTY (conhost envia DSR/DA no início e espera resposta) e imprime `grid.snapshot()` no fim; `tests/pty_headless.rs` atualizado.
- [x] 2. `src/sys/`: bindings user32/gdi32 (janela, mensagens, timers, DC/bitmap/DIB, fontes, texto, pincéis), DPI carregado dinamicamente (`GetProcAddress`) com fallback; testes de layout das structs.
- [x] 3. `platform/render.rs`: renderizador GDI (back-buffer persistente, linhas sujas, runs de mesmo estilo com um `ExtTextOutW` e `lpDx`, largas/clusters/negrito/itálico/sublinhado/tachado/inverso/dim/oculto, paleta 16+256+truecolor, cursor block/bar/underline/oco, fonte Cascadia→Consolas→Courier New com escala de DPI).
- [x] 4. `platform/window.rs`: janela + loop de mensagens (sem busy loop), notificador do PTY via `PostMessageW` com coalescência, `Terminal::feed` + respostas, invalidação só das linhas sujas (+ cursor antigo/novo), modo 2026 com timeout de 150 ms, título OSC, WM_SIZE → resize do grid + PTY, `WM_DPICHANGED`, saída do filho fecha a janela, teclado mínimo via `core::input`, cursor piscante com timer só com foco.
- [x] 5. `--screenshot out.bmp`: PTY + Terminal, espera ociosidade (500 ms) ou timeout, renderiza o grid inteiro num DIB fora da tela e grava BMP 24-bit; teste de integração sob Wine (dimensões + imagem não uniforme).
- [x] 6. `--measure-ram` mede a janela real com `cmd.exe` (abre, espera, imprime working set/private, fecha limpo); `check-ram.sh` verde (se estourar só por overhead user32/gdi32 do Wine: baseline de janela vazia em `BLOCKED.md`/`ENVIRONMENT.md`, limite intocado).
- [x] 7. Capturas (`docs/screenshots/m3-*.png`): `dir`+`echo`, teste de cores/estilos/CJK/emoji, TUI com tela alternativa; contorno do limite do Wine (stdout do filho) só no `screenshot.sh`/demos; corrigir bugs de render vistos.
- [x] 8. RAM/CPU: confirmar zero timers com a janela ociosa e sem foco (log de SetTimer/KillTimer em debug; `tests/window.rs`); exe < 1 MB; `bench.sh`; fechar o milestone.

Decisões e lacunas do M3 (para os próximos milestones):
- Fluxo: a thread de leitura do PTY e uma thread que espera a saída do filho (no Windows o pipe não dá EOF no exit) chamam o notificador, que posta `WM_APP+1` só se um `AtomicBool` estiver limpo. O tratador esvazia o canal (até 256 KiB por mensagem), alimenta o terminal, escreve as respostas no PTY, marca as linhas do cursor antigo/novo como sujas e invalida só os retângulos sujos; `UpdateWindow` pinta logo (WM_PAINT tem prioridade baixa e passaria fome num fluxo contínuo). O estado fica num `thread_local RefCell`; chamadas que enviam mensagens síncronas (`UpdateWindow`, `SetWindowPos`, `DestroyWindow`) são feitas depois de soltar o empréstimo.
- Cursor: o estilo configurado entra como um DECSCUSR inicial (`ESC[n q`); um DECSCUSR 0 do programa volta ao bloco piscante, não ao valor do config (lacuna). Bloco redesenha o glifo invertido; sem foco vira bloco oco. SGR 5 (blink) não pisca, para não criar timers. Negrito = fonte negrito (sem "bright"); fraco = 2/3 fg + 1/3 bg; DECSCNM troca fg/bg padrão e suja tudo.
- Combinantes: um cluster (base + marcas) vai num único `ExtTextOutW`, com avanço 0 nas unidades UTF-16 anteriores e o avanço da célula na última, então a marca sobrepõe a base. Emoji/CJK dependem do GDI/fontes do sistema; o Wine daqui não tem fonte de emoji (caixas). Fallback de fonte sob demanda é do M10. Hiperlinks OSC 8 ainda não têm destaque.
- Teclado mínimo: WM_CHAR (UTF-16 → UTF-8, Ctrl+letra como controle) e VK de edição/navegação/F1-F12 via `core::input::encode_key`; Enter/Tab/Backspace/Esc saem do WM_KEYDOWN. AltGr/Alt/IME/numpad: M4.
- Limitações do Wine 9 para quem rodar capturas/testes aqui: ver `docs/ENVIRONMENT.md` ("Decisões tomadas no M3") e `BLOCKED.md`.
- `--measure-ram` abre a janela real; `--screenshot` e `--headless` não precisam de display.

## M2 — Parser VT + grid (núcleo puro)

Aceite: testes golden (bytes de entrada → snapshot do grid em texto) passando; zero `unsafe` neste módulo.

- [x] 1. `core/style.rs`: `Color`, `Style` (fg/bg/cor de sublinhado, atributos, estilo de sublinhado, link OSC 8) e `StyleTable` interna (id 0 = estilo padrão); `core/scrollback.rs` com `VecDeque<Row>` e limite configurável (compactação fica no M6).
- [x] 2. `core/grid.rs`: `Cell` de 8 bytes (`ch` u32 com codepoint nos 21 bits baixos + flags WIDE/SPACER/CLUSTER, `style` u32 = id da tabela), `Row` (com flag de soft-wrap), tela principal e alternativa, cursor com wrap pendente, margens, tabs, DECSC/DECRC, modos, dirty bitset por linha, resize sem reflow, GC das tabelas de estilo/cluster.
- [x] 3. `core/vt/parser.rs`: máquina de estados de Paul Williams (ground, escape, csi_*, dcs_*, osc_string, sos/pm/apc) com decodificador UTF-8 (U+FFFD, cortes em qualquer byte), `Params` com subparâmetros `:`, trait `Perform`.
- [x] 4. `core/vt/handler.rs`: `impl Perform for Grid` com CSI/ESC/OSC/DCS(ignorado), SGR completo, modos DEC, relatórios (DSR/CPR/DA1/DA2/DECRQM/XTVERSION/CSI t) em `pending_responses`, OSC 0/2/8/52; `vt::Terminal` (parser + grid).
- [x] 5. `core/snapshot.rs` + `tests/golden.rs` (harness com `UPDATE_GOLDEN=1`, execução inteira e byte a byte) + 96 casos golden revisados à mão.
- [x] 6. Testes unitários do parser (transições, UTF-8 cortado em todo byte, overflow de parâmetros, equivalência com `from_utf8_lossy`) e `tests/fuzz.rs` (fuzz caseiro com seeds fixas, redimensionamentos aleatórios, invariantes do grid).
- [x] 7. `scripts/verify.sh` verde.

Decisões e lacunas do M2 (para os próximos milestones):
- Resize com reflow (ver "Núcleo: seleção + reflow" abaixo): mudar as colunas reflui a tela principal e o scrollback; a tela alternativa é cortada/preenchida. Reduzir só as linhas com o cursor na última linha empurra as linhas do topo para o scrollback; aumentar linhas só adiciona linhas em branco embaixo.
- Largura de grapheme: VS16 não alarga emoji estreito; pares de indicadores regionais ocupam duas células. ZWJ junta o próximo caractere no mesmo cluster/célula.
- Sem margens laterais (DECLRMM), sem DECCOLM, sem sixel/kitty graphics, sem seleção protegida (DECSCA); `CSI ? J/K` agem como ED/EL.
- OSC 4/10/11/104 ignorados; OSC 52 só enfileira o pedido (`grid.clipboard_requests`); o título fica em `grid.title` (+ `title_changed`); BEL incrementa `grid.bell_count`.
- A plataforma deve: escrever `grid.pending_responses` no PTY e esvaziá-lo; redesenhar `grid.dirty_rows()` e chamar `clear_dirty()`; redesenhar também a linha antiga e a nova do cursor (mudar o cursor não suja linhas).
- Scrollback: só rolagem da região de tela inteira na tela principal alimenta; ED 3 limpa; RIS preserva.

## Pendências de milestones futuros (anotadas no M0)

- Falha do `verify` por regressão de RAM > 10% em relação ao `BENCHMARKS.md` (PLAN.md, Testes): não implementado no M0 para não prender o baseline; fazer no M11 junto do passe de performance. **Feito no M11 parte B** (`scripts/check-ram.sh`, ver "M11 parte B").
- Os `.ps1` nunca foram executados (sem pwsh aqui): validar na primeira oportunidade em Windows.


## Núcleo antecipado (input)

`src/core/input.rs` (+ `src/core/input/tests.rs`) implementa a parte pura de M4/M5, sem Win32 e sem unsafe:
- Tipos: `InputModes`, `Mods`, `Key`, `KeyEventKind`, `MouseTracking`, `MouseEncoding`, `Button`, `MouseKind`, `MouseEvent`.
- Teclado: `encode_key`, `encode_key_event` (xterm legado + kitty flags 1/2/8/16), `kitty_query_response`. F13-F24 seguem a convenção xterm (Shift+F1-F12); com kitty usam 57376+. AltGr: a camada de plataforma deve passar o texto já resolvido como `Key::Char` sem ctrl/alt.
- Colar/foco: `encode_paste` (CRLF/LF -> CR; bracketed remove `ESC[201~` repetidamente), `encode_focus`.
- Mouse: `encode_mouse` (X10/1000/1002/1003; Default/UTF-8/SGR/SGR-pixels; dedupe de movimento por célula/pixel), `should_app_receive_mouse`.
- Testes: tabela literal (~80 casos), modelo de referência independente (todas as teclas nomeadas x 16 modificadores x DECCKM x DECKPAM), kitty, paste, mouse com limites de coordenada.
- Camada de plataforma: VK -> `Key`/`Mods` feito no M4 (`platform/keyboard.rs`); pilha kitty no VT feita no M4.4; pixels em `MouseEvent::pixel` ficam para o M5.

## Núcleo antecipado (layout/config)

Núcleo puro de M7/M8/M9, feito fora da ordem do PLAN (sem Win32, sem `unsafe`). Ainda não está ligado à janela.

- `src/core/layout.rs`: `Tabs` (nova aba, fechar, mover, selecionar, próxima/anterior, renomear), árvore de splits (`Node`, `Dir`, `Direction`) e `PaneId` opaco. Operações: dividir o foco, fechar painel (o irmão assume o lugar; o último painel fecha a aba), foco por direção e por ponto, redimensionar pelo teclado (ajusta o split ancestral mais próximo que tem a borda), divisórias (`divider_at`/`drag_divider`), `layout`/`dividers` em inteiros. Mínimo de painel via `Geometry::min_pane`. `Dir::Vertical` é divisória vertical (lado a lado) e `Dir::Horizontal` é horizontal (empilhado).
- `src/core/config.rs`: parser `chave = valor` com seções (`parse`, `parse_report`, `reload`), valores tipados com erro por linha, temas (`[themes.<nome>]` sobre o tema embutido `campbell`), atalhos (`KeyChord`, `KeyName`, `Action`) e `none` para desligar um atalho padrão. Erro rejeita o arquivo inteiro e `reload` mantém a configuração anterior. Chave ou seção desconhecida só gera aviso.
- `config.example.ini` na raiz documenta todas as chaves com os valores padrão. Um teste garante que ele equivale a `Config::default()`.


## M6 (núcleo) — scrollback compacto, viewport e busca (puro, sem Win32)

Feito fora da ordem, sem ligar à janela. Arquivos: `src/core/scrollback.rs`, `src/core/search.rs`, diffs pequenos em `grid.rs`, `snapshot.rs` e `vt/handler.rs` (teste).

- **Armazenamento** (`scrollback.rs`): cada linha vira um registro de bytes (flag de soft-wrap + runs de estilo `(id, nº de células)` + células: ASCII = 1 byte, demais caracteres = UTF-8, largura 2 = lead+spacer implícito, demais casos = escape `0x80|flags` + varint). Os registros vão para um bloco aberto (reaproveitado) e, a cada 128 linhas ou 32 KB, o bloco é selado e comprimido com um LZ77 próprio (estilo LZ4, ~100 linhas, sem dependência). Sem alocação por linha: uma alocação por bloco. Limite exato em linhas (`set_scrollback_limit`); blocos inteiros são liberados da frente. Linhas soft-wrapped não têm brancos finais cortados (o espaço no fim faz parte do texto da busca); as demais cortam brancos finais padrão.
- **Medida**: 100 000 linhas de 80 colunas de texto com 3 runs de estilo = 3,46 MB (`heap_bytes()`, teste `hundred_thousand_lines_fit_in_8_mb`). Pior caso (texto aleatório incompressível) = ~85 B/linha, ou seja ~8,5 MB por 100 mil linhas.
- **Coordenadas**: `get_line(i)` conta do mais antigo (0). Número absoluto de linha = linhas empurradas desde o início; `first_abs_line()`, `screen_top_abs()`, `end_abs_line()` no `Grid`. Não mudam de significado quando linhas chegam ou são descartadas (ED 3 só avança `first_abs`).
- **Viewport** (`Grid`): `display_offset()`, `scroll_display(delta)` (positivo = para o passado), `set_display_offset`, `scroll_to_bottom`, `scroll_to_abs_line`, `view_row(r, &mut LineBuf) -> (&[Cell], wrapped)` (linhas do histórico são decodificadas e completadas/cortadas para `cols`), `cursor_view_row()`. Saída nova com o offset > 0 mantém a vista ancorada (offset sobe junto). `dirty_rows()` passa a ser em linhas da *viewport*: mudar a linha de tela `r` suja `r + offset`. Mudar o offset suja tudo. Tela alternativa: offset sempre 0.
- **Busca** (`Searcher`, `find_next`/`find_prev`, `find_next_wrap`/`find_prev_wrap`, `find_in_lines` para destacar a viewport): texto puro, com/sem diferença de maiúsculas (lowercase Unicode), junta linhas soft-wrapped (inclusive na fronteira scrollback/tela), colunas de células com wide/spacer e clusters; `Match` com fim inclusivo; posições em coordenadas absolutas.
- **GC de estilos/clusters**: marca/remapeia o scrollback pelo novo formato (`for_each_line`/`map_cells`, reconstrói os blocos).
- Lacunas conhecidas: sem regex; linha lógica com mais de 512 linhas de tela é buscada em pedaços; o branco deixado na última coluna quando um caractere largo vai para a linha seguinte aparece como espaço na busca; linhas antigas ainda sem reflow depois de um resize (cortadas/completadas na exibição) só até `reflow_step` alcançá-las (ver a seção de reflow); a janela ainda precisa desenhar a viewport, tratar roda do mouse/PgUp e voltar ao fim ao digitar.


## Núcleo: seleção + reflow (parte pura do M5)

Feito fora da ordem, sem ligar à janela (que vem no M5). Arquivos: `src/core/selection.rs` (+ `selection/tests.rs`), `src/core/grid/reflow.rs` (+ `reflow/tests.rs`), `grid.rs`, `scrollback.rs`, `search.rs`, `tests/reflow.rs`, `tests/golden/reflow_*`. Partiu do rascunho não verificado da branch `wip/selection-reflow`, revisado e corrigido.

**Reflow** (`Grid::resize`):
- Linhas encadeadas pela flag de soft-wrap formam uma *linha lógica*; mudar as colunas refaz o layout da tela principal e do scrollback. Cursor e cursor salvo (DECSC) mantêm a posição lógica; cursor logo após a última célula de uma linha cheia vira wrap pendente; o wrap pendente também sobrevive a uma mudança só de altura. Brancos finais padrão são descartados, mas a linha sempre alcança o cursor. A tela nova mantém o cursor na mesma linha de tela (puxando histórico ao alargar) e empurra o topo para o scrollback quando o conteúdo não cabe; linhas abaixo da janela que não cabem são descartadas (o rascunho dava underflow aqui).
- Tela alternativa **não** sofre reflow (xterm): é cortada/preenchida, cursor limitado, wrap pendente zerado. A principal é refluída mesmo com a alternativa ativa (o cursor salvo faz o papel do cursor principal). Tabs: colunas que permanecem mantêm as paradas; colunas novas ganham paradas a cada 8.
- Caractere largo que não cabe no fim da linha vai para a seguinte e deixa uma célula *filler* marcada (`CELL_PAD`, bit 24 do `ch`, 8 bytes por célula intactos; guardada no scrollback como flag 8). Juntar as linhas descarta só o filler, nunca um espaço real (o rascunho inferia o filler e perdia o espaço); `push_cell_text` não imprime o filler, então busca e seleção deixam de ver um espaço ali (lacuna conhecida do M6 resolvida). Com 1 coluna o largo vira uma célula estreita; ao alargar volta a ocupar duas.
- Goldens: `reflow_*` (12 casos, 1 novo: `reflow_wide_pad_vs_space`). Alterados por causa do reflow (comportamento pretendido mudou): `resize_cursor_clamp.out` (o `x` escrito na última célula antes de reduzir 10x5 -> 4x3 agora é preservado como ` x` na última linha, com cursor depois dele, em vez de ser cortado; as 4 linhas vazias de cima vão para o scrollback como no encolhimento só de altura) e `resize_shrink.out` (10 -> 6 colunas: `abcdefghij` vira `abcdef`+`ghij` no scrollback em vez de perder `ghij`). `reflow_cols_one.out` (do rascunho) tinha o cursor errado (0,4) porque o caractere largo perdia a largura; o certo é (0,5).
- Teste de propriedade (`tests/reflow.rs`, RNG fixo, sem crates): conteúdo aleatório com largos, combinantes, estilos, espaços e quebras -> sequência aleatória de tamanhos (inclui 1 e 2 colunas, alturas variáveis) -> volta ao tamanho original: texto+estilo de toda linha lógica (scrollback + tela) e posição lógica do cursor idênticos a cada passo, invariantes do grid, todas as linhas sujas; versão com o reflow preguiçoso (`reflow_step` entre os resizes). Único desvio aceito: células em branco coloridas (BCE) depois do cursor que não cabem abaixo da janela. `tests/fuzz.rs` ganhou `reflow_step` e a checagem de linhas sujas nos resizes aleatórios.

**Custo** (build release do projeto, `opt-level = "z"`; `cargo test --release --test reflow -- --ignored --nocapture`, linhas de 68 colunas com estilos, resize 80 -> 79/78/120/40 -> 80): reflow completo medido no rascunho = 11 ms com 10 mil linhas e ~113 ms com 100 mil (só decodificar já custa 52 ms). Decisão: um resize rewrapa a tela e só as **2048 linhas mais novas** do scrollback (linhas lógicas inteiras; `Grid::set_eager_reflow_rows`); as mais velhas ficam com o layout antigo (a vista as corta/completa) até `Grid::reflow_step(max_rows)` rewrapá-las em fatias, da mais nova para a mais velha. Medido: **~3 ms por resize** (10 mil ou 100 mil linhas) e **~6-8 ms por passo** de 4096 linhas; 100 mil linhas terminam em ~140 ms (24 passos). Memória: 100 mil linhas = 0,90 MB nesses dados (`hundred_thousand_lines_fit_in_8_mb` segue verde; reflow não mantém cópias). A janela deve chamar `reflow_step(4096)` de um timer de um disparo (~16 ms) depois de cada resize até devolver `false` (sem timer ocioso). Cada passo que trabalha muda os números absolutos das linhas mais novas e incrementa `resize_epoch`.
- Primitivas novas do `Scrollback` (blocos movidos, não recodificados): `split_off`, `truncate_back`, `append` (renumera; normaliza linhas já descartadas do primeiro bloco).

**Seleção** (`selection.rs`, coordenadas absolutas `Pos { line, col }` como na busca):
- `Selection::{start(grid,pos,mode), update(grid,pos), extend(grid,pos), select_all, clear, validate(grid), is_active, is_empty, mode, range, col_range(line), contains(pos), text(grid, LineEnding), set_word_separators}`; modos `Simple/Word/Line/Block`; livres: `word_at`, `line_at`, `url_at`, `hyperlink_at` (OSC 8 -> URI), `hyperlink_span`. `extend` (Shift+clique) move a ponta mais próxima e mantém a outra (em bloco, o canto oposto). `text` junta linhas com soft-wrap sem quebra, apara brancos finais das linhas duras, pula spacers/fillers, mantém clusters; `LineEnding::{Lf, CrLf}`.
- Sobrevive a rolagem e saída nova (coordenadas absolutas). `validate` limpa quando linhas foram descartadas, quando `resize_epoch` mudou (resize ou `reflow_step`; decisão: limpar em vez de remapear), quando a tela principal/alternativa foi trocada ou quando o texto de uma linha selecionada ainda na tela mudou (estilo sozinho não conta).
- Lacunas conhecidas: sem regex nem seleção por semântica de shell; `url_at` só reconhece http/https/file/www; linha lógica com mais de 512 linhas de tela é juntada em pedaços; linhas abaixo da janela que não cabem num resize são descartadas (só células em branco coloridas na prática); linhas de histórico ainda pendentes de `reflow_step` aparecem cortadas/completadas na largura nova.

## M12 — parte A (recursos e instalação)

Feito fora da ordem, sem tocar em `src/`. Arquivos: `build.rs`, `build/rsrc.rs`, `res/`, `scripts/icon/`, `tests/resources.rs`,
`scripts/install.ps1`, `scripts/uninstall.ps1`, `scripts/*.reg`, `docs/INSTALL.md`.

- [x] Compilador de recursos sem crates e sem ferramentas externas (`build/rsrc.rs` -> objeto COFF `.rsrc`, ligado só ao binário)
- [x] Manifesto: DPI per-monitor v2 (`dpiAwareness` + `dpiAware true/pm`), `activeCodePage` UTF-8, Windows 10/11, `asInvoker`
- [x] Ícone (agora `res/rterm-*.ico`, ver M12.5) (16, 20, 24, 32, 48 e 256 px PNG; ~63 KB) e gerador reproduzível `scripts/icon/gen_icon.rs`
- [x] M12.4: ícone novo "ferro forjado" (variante `b`, marca original, sem logo/letra/animal de terceiros): placa escura com brilho de brasa, borda ferrugem e prompt `>_` em branco-quente com bloom; 16 a 32 px sem textura e com o prompt alinhado ao pixel. Variantes `a` (placa oxidada com rebites) e `c` (laranja chapado) ficam no gerador. O PNG de 256 px usa filtros adaptativos + deflate com Huffman dinâmico próprio
- [x] M12.5: **dois ícones embutidos**. `RT_GROUP_ICON` 1 = rusted (variante `a`, padrão; Explorer/barra de tarefas/atalhos `rterm.exe,0`), 2 = forged (variante `b`; `rterm.exe,1`); `RT_ICON` 1..=6 e 7..=12. `res/rterm.ico` removido (`res/rterm-rusted.ico`, `res/rterm-forged.ico`). Ícones: grupo 1 = rusted (padrão), grupo 2 = forged; o terminal troca o ícone da janela com `LoadImageW` + `WM_SETICON` ICON_BIG/ICON_SMALL a partir da chave de config `[window] icon = rusted | forged`, padrão rusted; atalhos/menu de contexto usam `rterm.exe,0` ou `rterm.exe,1` (a troca em `src/` é de outro engenheiro). `Resources::add_icon(group, first_icon_id, ico)`
- [x] `RT_VERSION` (ProductName "Rusty", FileDescription "Rusty terminal", versão de `CARGO_PKG_VERSION`)
- [x] `tests/resources.rs` (puros + Wine: `FindResourceW`, `LoadImageW` 16..256, `VerQueryValueW`)
- [x] `scripts/install.ps1` / `uninstall.ps1` (cópia, menu de contexto nas 3 chaves, atalhos `.lnk` escritos byte a byte sem COM, PATH opcional, idempotentes; só ASCII + modo estrito)
- [x] `scripts/rusty-context-menu.reg` / `-remove.reg` (`REG_EXPAND_SZ` como `hex(2)`, gerados por `install-check.py --write`; `.gitattributes` mantém CRLF)
- [x] `scripts/install-check.py`: layout do `.lnk` reconstruído e relido campo a campo, ordem das escritas e CLSID extraídos do `install.ps1`, constantes e `.reg` conferidos (`python3 -I scripts/install-check.py`)
- [x] `docs/INSTALL.md` (instalação, desinstalação, terminal padrão do Windows 11 / alternativas, lista do que validar no Windows real)
- [ ] Validar no Windows real: scripts em PS 5.1 e 7, `.lnk` sem `LinkTargetIDList`, MSVC `link.exe`, menu de contexto (ver `docs/INSTALL.md`)
- [ ] Pendente em `src/` (outro dono): `--cwd` no `main.rs` e `LoadIconW`/`hIcon` no `window.rs`

Notas:
- `.exe` de release: 480 768 -> 509 952 bytes (+29 184: ícones 26,5 KB + manifesto + versão); limite < 1 MB.
- GNU ld validado (Wine). MSVC `link.exe` e a janela usando o ícone (`LoadIconW` no `WNDCLASSEXW`, ver relatório) ficam para validar
  no Windows real / quando `src/platform/window.rs` estiver livre.


## Interface moderna (pedido do usuário)

Prioridade do usuário: janela moderna e bonita (Fluent, escura, calma). Especificação em `docs/DESIGN.md`.

- [x] (a) Spec + geometria pura: `docs/DESIGN.md`, `src/core/chrome.rs` (faixa de título, abas com overflow, hit-test, bordas de redimensionar, padding, `grid_fit`, scrollbar overlay, reordenação de abas, `ellipsize`) e `src/core/chrome/palette.rs` (paletas Rusty Dark/Light com contraste WCAG testado). As paletas agora são temas embutidos (UI.2a).
- [x] (b) UI.2: moldura própria + tema + padding + scrollbar desenhados na janela (`WM_NCCALCSIZE`, `HTMAXBUTTON`, DWM, fonte Cascadia), ícone configurável, hot reload, `Ctrl+,`, `--cwd`/`--size` (ver "Notas do UI.2" abaixo).
- [x] (c) Abas (M7) na faixa de título (ver "M7 — Abas" abaixo).
- [ ] (d) Visual dos splits (M8): divisória de 1 px, borda de foco de acento.
- [ ] (e) Caixa de busca (M6 UI).
- [~] (f) Prints de cada etapa em `docs/screenshots/ui-*.png`: feitos `ui-chrome`, `ui-hover-close`, `ui-scrollbar`, `ui-scrollbar-hover`, `ui-light`, `ui-forged-icon` (`scripts/demo/ui-shots.sh`) e `ui-tabs`, `ui-tabs-hover`, `ui-tabs-drag`, `ui-tabs-overflow` (`scripts/demo/ui-tabs.sh`); faltam os dos splits e da busca.

Notas do UI.2 (commits UI.2a a UI.2f):
- **Arquivos.** `platform/render/chrome.rs` (pintura da faixa, botões, scrollbar; cantos arredondados por varredura com borda misturada, linhas com anti-aliasing por distância, glifos Segoe Fluent -> MDL2 -> linhas), `platform/window/frame.rs` (NCCALCSIZE/NCHITTEST/GETMINMAXINFO, hover, cliques da faixa, menu do sistema, ícones, DWM), `window/scrollbar.rs`, `window/reload.rs`, `platform/theme.rs` (paleta da faixa para qualquer tema), `platform/watch.rs` (vigia da pasta da config), `platform/spawn.rs` (outra janela Rusty: "+" e configurações), `sys/dwmapi.rs`.
- **Config.** Temas embutidos `rusty-dark` (padrão), `rusty-light`, `campbell` (nome sem distinção de caixa/espaço), fonte `Cascadia Mono` com `fallback = "Cascadia Code, Consolas"` (lista separada por vírgula), `[window] padding = 8`, nova chave `[window] icon = rusted | forged`, nova ação `open_settings` (`ctrl+comma`). Sem `--config` o terminal usa `core::settings::file::default_path()`.
- **Timers.** Nenhum timer novo ocioso: hover por `TrackMouseEvent`, vigia da config numa thread bloqueada no kernel, linger da scrollbar com um timer de um disparo (id 5, 1200 ms) morto quando dispara.
- **Números do gate (Wine).** `.exe` 830 464 bytes (limite 1 048 576); RAM líquida ~5,4 MB (limite 10 MB; a thread do vigia só existe quando a pasta da config existe: ela custava ~1,3 MB sob o Wine).
- **Só dá para validar no Windows real.** Snap Layouts (`HTMAXBUTTON`), sombra/contorno/cantos do DWM com o caption removido e a extensão de 1 px no topo (o vidro pode aparecer como linha), maximizar em monitores com barra de tarefas em qualquer lado ou oculta, menu do sistema escuro, glifos Segoe Fluent Icons, DPI misto, `WM_GETICON`, ClearType real na faixa.


## M11 parte A — vazão do núcleo

Feito fora da ordem (parser + grid + scrollback, sem tocar na janela). Arquivos: `tests/throughput.rs` (novo), `src/core/vt/{parser,handler,mod}.rs`, `grid.rs`, `scrollback.rs`, `width.rs`, `style.rs`, `Cargo.toml` (`[profile.release]`), `docs/ENVIRONMENT.md` (Tamanho), `BENCHMARKS.md`. Commits M11.1 a M11.5.

**Harness** (`cargo test --release --test throughput -- --ignored --nocapture --test-threads=1`; `THROUGHPUT_MB`, `THROUGHPUT_FEED_MB`, `THROUGHPUT_RUNS`, `THROUGHPUT_ONLY=a..d`): terminal 120x30, scrollback de 10 mil linhas, chunks de 64 KiB, melhor de 5. Cargas: (a) ASCII 80-120 colunas + `\r\n` (o que `type`/`cat` faz), (b) SGR pesado (cores 8/256/truecolor de paleta pequena, negrito, sublinhado, reset), (c) Unicode (latim acentuado, CJK, emoji), (d) TUI (CUP + texto colorido + EL, repintando a tela), (e) 100 MB de texto simples em chunks de 64 KiB, e o custo por mensagem de `dirty_rows()` + `clear_dirty()`. Contagem de instruções (noise-free, máquina compartilhada): `valgrind --tool=callgrind` sobre o mesmo teste com `THROUGHPUT_ONLY`/`THROUGHPUT_MB=2` (não há `perf` no container).

**Antes -> depois** (MB/s, `opt-level = "z"` nas duas colunas, mesma máquina; depois = M11.4; última coluna = perfil escolhido, `opt-level = 2`):

| Carga | Antes (`"z"`) | Depois (`"z"`) | Depois (`2`) |
| --- | --- | --- | --- |
| a) ASCII + CRLF (scroll) | 42,0 (23,8 ns/B) | 179 (5,6 ns/B) | 252 (4,0 ns/B) |
| b) SGR pesado | 45,9 | 89,0 | 123,5 |
| c) Unicode | 47,9 | 93,6 | 145,2 |
| d) TUI (CUP + texto) | 71,6 | 150,3 | 233,5 |
| e) 100 MB de texto, chunks de 64 KiB | 2,52 s | 0,59 s | 0,42 s |
| `dirty_rows()`+`clear_dirty()`, 2 linhas sujas | 35,1 ns | 6,4 ns | 9,8 ns |
| idem, 30 linhas sujas (`mark_all_dirty`) | 40,7 ns | 43,4 ns | 25,9 ns |

**O que mudou** (um commit cada, todos com `scripts/verify.sh` verde):
- **M11.1 — run de ASCII.** O hot path era `Perform::print` por byte + `maybe_collect_garbage` + `put_char` completo (largura, `joins_previous`, wrap, `clear_fragment`) por caractere, ~95 instruções por caractere. Agora, no estado Ground, o parser acha o run de ASCII imprimível e chama `Perform::print_ascii(&[u8])` (método com implementação padrão que chama `print`, então outros `Perform` seguem iguais); `Grid::put_ascii` escreve trechos inteiros da linha (um GC check, um `mark_dirty`, um `clear_fragment` em cada ponta por trecho; só o primeiro byte pode "colar" num cluster ZWJ; modo insert e gráficos DEC caem no `put_char`). Teste diferencial (`vt::tests::ascii_run_fast_path_matches_per_char_printing`, 3000 casos com largos, ZWJ, insert, DECAWM, DEC graphics) comparando contra impressão byte a byte; derrubei de propósito o `clear_fragment` da ponta direita para confirmar que o teste detecta. Carga a: 42 -> ~116-135 MB/s.
- **M11.2 — scrollback.** Linha só de ASCII num único estilo (`encode_plain`) vira registro em uma passada; runs de estilo/ASCII das outras linhas por `position()`; `lz_compress` estende o match 8 bytes por vez (`match_len`, com teste). O LZ77 por bloco é hoje o maior custo restante da carga a (~30% das instruções no callgrind). Carga a: ~135 -> ~176 MB/s.
- **M11.3 — Unicode e tabelas.** Em Ground, um caractere multibyte completo e válido é decodificado de uma vez (`decode_whole`; mesmas regras do decodificador byte a byte, que continua tratando sequências inválidas, partidas entre chunks e C1 decodificados); testes diferenciais (alimentação byte a byte, todo code point contra `char::from_u32`, casos inválidos). `char_width` abaixo de U+20000 usa uma tabela de 2 bits (32 KiB, `OnceLock`, montada a partir das faixas no primeiro caractere acima de U+02FF) no lugar de duas buscas binárias (teste compara a tabela com as faixas em todo o intervalo). `StyleTable`/`ClusterTable` usam um hasher multiplicativo (FxHash, ~40 linhas) no lugar de SipHash (era 12% das instruções da carga b); `joins_previous` sai cedo sem clusters; `maybe_collect_garbage` inline. Callgrind: carga b 656 M -> 290 M instruções, c 337 M -> 244 M.
- **M11.4 — dirty.** `dirty_rows()` percorre o bitmap por palavra (`trailing_zeros`), `mark_dirty_range()` para scroll/IL/DL, `mark_all_dirty()` reaproveita o `Vec`. 35 ns -> 6,4 ns por mensagem com poucas linhas sujas.
- **M11.5 — perfil.** `opt-level = 2` (tabela de tamanho x vazão em `docs/ENVIRONMENT.md`): 1,4x a vazão do `"z"` por +110 KB (594 KB, limite 1 MB). `check-ram` verde (Wine: 28020 KB working set, 10084 KB private).

**Decisões e o que ficou de fora:**
- Carga b com truecolor aleatório de 24 bits (milhares de estilos distintos) faz o GC de estilos redecodificar o scrollback inteiro várias vezes; a carga do harness usa uma paleta de 24 cores (saída real reaproveita poucas cores). O GC continua o mesmo; saída com gradiente truecolor contínuo (ex.: `bat` com tema truecolor em arquivo grande) ainda pode pagar GCs, cada um proporcional ao tamanho do scrollback (não medido isoladamente; na carga antiga com ~15 mil estilos distintos a carga b caiu de 46 para 23 MB/s). Candidato a otimização futura: GC incremental ou contagem de referências por estilo.
- `scroll_up` já usava `rotate_left` das linhas (sem copiar células) e reaproveita os buffers das linhas; o que custava era o `Scrollback::push` (codificar + LZ). Não mexi no formato do registro nem no LZ além do item M11.2.
- Alocações por caractere: não havia (o scrollback aloca uma vez por bloco); `ClusterTable::intern` aloca `String` por combinação nova (raro).
- Proposta para a camada da janela (não implementado, `src/platform/` não é meu): `FEED_BUDGET` de 256 KiB por mensagem equivale a ~1 ms de núcleo a 250 MB/s (antes ~6 ms a 42 MB/s), então o orçamento pode subir (1 MiB ≈ 4 ms, ainda abaixo de um quadro) sem prejudicar a latência de teclado/pintura, e `Session::feed` pode receber o chunk inteiro sem partir. O custo de `dirty_rows()`+`clear_dirty()` por mensagem é desprezível (< 50 ns); o gargalo de `type` de 100 MB passa a ser a leitura do ConPTY e a pintura GDI (M12), não o núcleo: 100 MB em 0,42 s só no núcleo.

## M11 parte B — desempenho do lado da janela

Arquivos: `src/platform/perf.rs` (novo), `window.rs`, `window/tabs.rs`, `window/clip.rs`, `pty.rs`, `core/chan.rs` (só `bounded`/`discard`),
`sys/{kernel32,user32,mod}.rs`, `main.rs`, `scripts/bench*.sh`, `scripts/demo/{flood,uiping}.rs`, `scripts/check-ram.sh`, `tests/flood_perf.rs`,
`tests/render_bench.rs`, `BENCHMARKS.md`, `docs/ENVIRONMENT.md` (Desempenho). Commits M11.6 a M11.12. Tudo sob Wine 9 + Xvfb, máquina
compartilhada (ruído de ±5% nas medianas); **nada disso é medida de Windows real**.

**Antes -> depois**

| Meta | Antes | Depois | Como |
| --- | --- | --- | --- |
| Startup até o 1º frame (`main` -> 1º `WM_PAINT`), mediana | 92 a 99 ms (n=15) | **68 ms** (p95 74, mín 61; n=25) | `scripts/bench-startup.sh` |
| Tecla -> pixel, mediana / p95 | 1,8 / 2,2 ms (94 amostras, build original) | 1,8 a 2,1 / 2,1 a 2,9 ms (a variação entre rodadas é maior que a diferença) | `check-keys.sh`, `RTERM_LATENCY_LOG=1`, exe fora de `target/` |
| `type` de 100 MB, pinturas | 3819 (uma por bloco) | 285 a 303 (~60/s) | `scripts/bench-flood.sh` sem teclas |
| `type` de 100 MB, CPU do terminal | 5,3 s | 2,7 s | idem (`cpu_ms`) |
| `type` de 100 MB, ponta a ponta | 5,3 s de alimentação (18,7 MB/s) | 4,5 a 4,8 s (21 a 22 MB/s) | limite: conhost do Wine |
| UI durante a enxurrada (ping a cada 5 ms) | p50 599 us, p99 1,9 ms | p50 213 us, p99 0,85 ms; digitando: p99 0,8 ms, espera máxima de tecla 2 a 31 ms | `uiping.exe` + `MSG.time` |
| Memória na enxurrada | working set 31,3 MB; fila **ilimitada** | pico 30,6 a 31,8 MB; fila de saída limitada (64 x 16 KiB = 1 MiB) | `peak_working_set_kb` |
| Repintura completa (DIB) 120x30 TUI / 240x65 TUI / confete 120x30 / ASCII 120x30 | n/m | 1,5 / 6,4 / 4,6 / 0,55 ms (661 / 156 / 215 / 1816 fps) | `tests/render_bench.rs` |
| CPU ociosa sem foco | n/m | 0 mensagens/s nos últimos 3 s, 0 `WM_TIMER`, 60 a 80 ms de CPU em 10 s (a subida) | `scripts/bench-idle.sh` |
| `rterm.exe` | 807 936 | ver a tabela de commits no relatório (836 096 no M11.11) | |
| RAM ociosa (`check-ram`: private / net) | 10 788 KB / 6,0 MB | 11 788 KB / 7,3 MB (limite 10 240 KB do net) | +1,05 MB é a thread do `EarlyShell` sob o Wine (ver abaixo) |

("Antes" da enxurrada = o build do M11.9, que já tem a fila limitada mas ainda pinta a cada bloco; o build original só se distingue por não
limitar a fila, o que o conhost lento do Wine nunca deixa aparecer.)

**O que cada commit fez**

- **M11.6 — startup.** `src/platform/perf.rs` (`RTERM_STARTUP_LOG`, `RTERM_PERF_LOG`) e `scripts/bench-startup.sh`. Fases medidas (mediana, ms desde o
  `main`): config 1; classe 25 (a primeira chamada de user32 inicia o driver X11 do Wine; no Windows real é uma fração); janela 10; renderer
  1; `SetWindowPos` 1,7; DWM 0,7; **spawn do shell 17 (agora em paralelo)**; State 3; `on_size` 3; ícones 7; `ShowWindow` + primeiro paint ~18 (o Wine
  mapeia a janela no X e cria o contexto de IME). Cortes: (1) o primeiro shell sobe numa thread (`EarlyShell`) enquanto a janela é criada, com
  o tamanho da config; o notificador lê o HWND de uma célula e um `WM_PTY` é postado ao juntar a thread; (2) classe sem ícones e `WM_DEFERRED`,
  postado pelo primeiro paint, carrega os ícones (6,5 ms), liga o vigia da config (1 ms) e relê o arquivo (cobre uma troca entre a leitura e o vigia);
  (3) o texto da config aplicada vem do `main` (`Options::config_text`), sem reler nem reparsear. Sobra no caminho crítico: o que é do Wine
  (classe 25 + ShowWindow 18 = 43 ms dos 68). **Rejeitado:** mostrar a janela antes de montar o State (o `WM_PAINT` padrão apagaria o fundo e
  piscaria); mover `Renderer::new` para outra thread (depende do DPI da janela; ganho de ~1 ms).
- **M11.7 — bug do `WM_DPICHANGED` sem retângulo** (`lparam == 0` não derruba mais a janela). Teste do M12 sem `#[ignore]`.
- **M11.8 — colar 5 MiB sem deixar a janela surda.** Eram dois travamentos, ambos na UI: o `WriteFile` síncrono (`pty.rs`) e a **leitura do clipboard**
  (`GetClipboardData` espera o dono: 5,0 s sob o Wine quando o dono é um processo que não bombeia mensagens; a escrita sozinha não resolvia o
  teste). Agora uma thread de escrita por sessão (fila `core::chan`, ordem preservada) e a colagem lê e codifica (bracketed paste) numa thread de
  leitura, uma por vez (um mutex: duas leituras ao mesmo tempo derrubaram o Wine com um page fault em `from_utf16z`); a fila ganha `Input::Later`
  e a escritora espera o texto, então o que se digita depois da colagem sai depois dela (limite de 10 s, desiste quando a sessão fecha). Digitar
  depois de colar espera 1,5 ms (era 5 s). O teste do M12 está sem `#[ignore]`, limite de 1 s intacto; testes novos da ordem e do abandono em `pty.rs`.
  A colagem agora limpa a seleção e volta ao fim da tela mesmo sem texto no clipboard (antes só com texto): perguntar ao clipboard também espera o dono.
- **M11.9 — contrapressão.** `core::chan::bounded` e `Receiver::discard`; a fila de saída guarda 1 MiB. O `Drop` do `Pty` descarta a fila antes do
  `ClosePseudoConsole` (senão o leitor esperando espaço trava o fechamento: `drop_with_unread_output_does_not_hang` pegou isso).
- **M11.10 — a thread de escrita nasce sob demanda** (escritas de até 1 KiB vão direto ao pipe enquanto não há thread): -1,07 MB de private por
  sessão sob o Wine; sessões ociosas nunca pagam a thread. Vale muito para `check-ram-splits` (8 sessões).
- **M11.11 — enxurrada.** `WM_PTY` processa no máximo 8 ms e pede outra volta; sobrando fila, o laço de mensagens olha antes o teclado e o mouse
  (`PeekMessage` + `PM_QS_INPUT`: uma mensagem postada sempre sairia antes da entrada). Pintura coalescida: depois de 8 voltas seguidas
  a menos de 30 ms uma da outra, a saída que não é eco de tecla (até 4 KiB nos 150 ms depois de uma escrita do usuário) só é pintada a cada
  max(16 ms, 4x o custo do último quadro), por um timer de um disparo (`TIMER_FRAME`); o eco de teclas continua imediato. O conhost do Wine reenvia
  o título a cada bloco, o que sujava a barra e pintava a cada bloco: título igual não suja mais. `scripts/bench-flood.sh`, `tests/flood_perf.rs` (no gate).
- **M11.12 — medidas e gate.** `scripts/bench.sh` roda tudo e grava a linha M11B; `scripts/bench-idle.sh`; `tests/render_bench.rs`; regressão de RAM
  no `check-ram.sh`; `BENCHMARKS.md` e `docs/ENVIRONMENT.md` (Desempenho).

**Pintura (item 4).** A repintura completa de um TUI 120x30 leva 1,5 ms e a de 240x65 6,4 ms (DIB, Wine): ~150 fps no pior caso medido. Já
agrupa células do mesmo estilo num `ExtTextOutW`, só troca cor/fonte quando mudam, preenche o fundo no mesmo `ExtTextOutW` (ETO_OPAQUE) e só faz
BitBlt do retângulo inválido. Uma linha de texto simples (30 chamadas de 120 glifos) custa 0,55 ms: ~150 ns por glifo, que é o GDI do Wine; o
nosso custo por célula é pequeno perto disso. **Não mexi na pintura** (saída idêntica, hashes em `tests/render_bench.rs`); o ganho está em
pintar menos vezes (M11.11), não em pintar mais barato.

**CPU ociosa (item 5).** `scripts/bench-idle.sh` (sem foco, `RTERM_PERF_LOG`): 0 mensagens por segundo nos últimos segundos e 0 `WM_TIMER`
(o Wine manda ~2 `WM_SYSTIMER`/s a qualquer janela; contados à parte). Os timers do terminal continuam todos de um disparo ou ligados só com
foco/seleção/busca (`tests/window.rs` os confere nos eventos `SetTimer`/`KillTimer`). O `TIMER_FRAME` é de um disparo e só existe durante uma enxurrada.

**Regressão de RAM (item 6).** Implementada em `scripts/check-ram.sh`: compara o `private` (varia 0,05% entre execuções) e o working set líquido (±1,5%)
com a última linha `wine (janela vazia: N KB)` do `BENCHMARKS.md` e falha com mais de +10%, só no cenário padrão (1 aba ociosa). Uma subida
legítima vira uma linha nova (`scripts/bench.sh`), nunca um limite maior. `check-ram.ps1` (Windows real) segue absoluto.

**Dívida de RAM sob o Wine.** O gate mede net 7,3 MB (limite 10,2 MB); antes do M11B eram 6,0 MB. O `EarlyShell` (M11.6) custa +1,05 MB de private
no Wine (cada thread criada custa ~1 MB lá, mesmo terminada e com pilha de 128 KiB). Mantido porque tira ~17 ms do caminho crítico e o
Windows real não cobra isso; se uma medida no Windows real mostrar o mesmo custo, o `EarlyShell` é o primeiro a sair (um `if` em
`window::run`: `early` passa a `None`).

**Rejeitado:** pilhas menores nas threads auxiliares (sem efeito no private do Wine); `CancelSynchronousIo` no `Drop` (pode não existir no
Wine; o pipe quebra ao fechar o pseudo console e a espera é limitada a 1 s); `SetTimer` para ceder à entrada (a espera mínima de um
`WM_TIMER` é 10 a 15 ms; `PeekMessage` com `PM_QS_INPUT` cede sem esperar); pintar menos linhas por quadro (já pinta só as sujas).

**Só se valida no Windows real:** o tempo de startup (o Wine gasta 43 de 68 ms em user32/X11), `PM_QS_INPUT` com a fila de mensagens do Windows
(aqui só dá para forçar o caminho com `RTERM_FEED_SLICE_US=1`: espera máxima de tecla 6 ms), a vazão real do ConPTY (o conhost do Windows é muito
mais rápido que o do Wine e é onde a pintura coalescida vai importar), a latência tecla-pixel (1,8 ms aqui é quase só Wine/pipes), a leitura
assíncrona do clipboard com donos reais (renderização atrasada de apps do Office/navegadores), o custo de uma thread no working set e o
`WM_SYSTIMER`.

## Passe de tamanho do binário

Pedido: `rterm.exe` (release, `x86_64-pc-windows-gnu`) estava em **958 464 bytes** para um limite duro de 1 048 576, e vêm aí splits, UI de
busca e UI de integração com o shell. Meta: folga confortável (~800 KB) **sem perder a vazão do M11 parte A**. Arquivos: `res/*.ico`,
`scripts/icon/gen_icon.rs`, `src/core/{config,glyphs,chan,mod}.rs`, `scripts/check-size.sh`, `docs/ENVIRONMENT.md`. Commits SZ.1 a SZ.4.

**Resultado:** 958 464 (8af174e) -> **867 328** (-91 136, -9,5%) com o que está commitado, e **835 584** (-122 880, -12,8%) com a troca de uma linha em
`src/platform/pty.rs` descrita abaixo (verificada com o gate inteiro, mas não commitada: `platform/` não é meu). Vazão do núcleo idêntica
(mesmas instruções no callgrind, 4 cargas, e MB/s dentro do ruído; tabela abaixo). Todos os testes e goldens iguais.
**Depois do rebase sobre o M8 (splits, a6d7bed):** o M8 sozinho levou o `.exe` de 958 464 para **1 004 032** (`platform::window` 73 -> 103 KB), a 44 KB do limite duro;
com o passe fica em **912 896** (o mesmo -91 136) e em **879 616** com o `use` de `pty.rs`. Faltam só 8,7 KB para o aviso de 900 KiB do `check-size.sh` no tip + passe sem o `use` (ele some com o `use`).
As tabelas abaixo são da árvore anterior ao M8 (8af174e + passe), mas os deltas valem igual.

**Como medi.** `CARGO_PROFILE_RELEASE_STRIP=none CARGO_TARGET_DIR=<outro> cargo build --release --target x86_64-pc-windows-gnu -p rterm
--bin rterm`, depois `x86_64-w64-mingw32-nm -C -S --size-sort` (tamanhos por símbolo) e `objdump -h` (seções), agrupando por prefixo do nome
demangled. Cada mudança foi medida sozinha com o `.exe` stripped (o tamanho dos `.exe` anda em passos de 512 bytes, o alinhamento de arquivo).
Instruções por carga com `valgrind --tool=callgrind` (2 MiB por carga, `THROUGHPUT_ONLY`).

**Onde iam os bytes** (8af174e; `.text` 690 616, `.rdata` 85 576, `.rsrc` 133 956, `.pdata`+`.xdata` 31 452, `.idata` 8 304, resto ~7 000):

| Contribuinte | Antes | Depois | Observação |
| --- | --- | --- | --- |
| `.rsrc`: dois ícones (PNG 256 px + 5 DIBs cada) | 133 956 | 118 304 | SZ.1: deflate ótimo no gerador, pixels idênticos |
| std: backtrace do hook de pânico (gimli, addr2line, rustc-demangle, `backtrace_rs::symbolize`) | 139 488 (20% do `.text`) | 139 389 | alcançado por `default_hook` -> `backtrace::print`; **não dá para podar no stable** (ver abaixo) |
| `rterm::platform::window` (WndProc, mouse, abas) | 73 216 | 73 216 | de outro dono |
| `rterm::platform::render` (GDI, `paint_builtin`, abas) | 49 424 | 49 488 | idem |
| `rterm::core::grid` | 50 672 | 50 688 | quente, não mexi |
| `rterm::core::config` (inclui B-tree e sort instanciados para `KeyChord`) | 60 256 | 31 328 | SZ.2 |
| `rterm::(root)`: `main`, `headless`, `run_window` | 40 640 | 40 656 | `src/main.rs` não é meu (tem o núcleo inlinado) |
| `core::fmt`/`Debug`/`Display` | 37 552 | 23 755 | o `Display` de `f64` (Grisu/Dragon) saiu |
| `std::sync::mpsc` para `Vec<u8>` (array + lista + zero, waker, contexto) | ~26 000 | ~26 000 | **troca de uma linha em `platform/pty.rs`: -31,7 KB** |
| `.rdata`: tabelas de `f64` (potências de 5, flt2dec) | 23 300 | 0 | SZ.2 |
| `rterm::platform::shell` / `pty` / demais | 24 096 / 13 552 / ~11 600 | iguais | |
| `core::vt` / `scrollback` / `glyphs` / `selection` | 15 968 / 13 090 / 10 816 / 10 384 | iguais (glyphs -6 KB do sort) | |
| `std::path`/`fs`/`env`/`wtf8` | 19 600 | 19 600 | `Path::join` etc. são necessários |
| `hashbrown` (HashMap de `u32`, `char`, `String`, `Style`) | ~14 900 | ~14 900 | 3 mapas em `platform/` + 2 no núcleo |
| `.rdata`: tabelas Unicode da core (`grapheme_extend`, `white_space`) | ~14 000 | ~14 000 | puxadas pelo `Debug` de `str`/`char` (pânico de fatiamento, `io::Error`) |
| `core::settings` e código só do `rusty-config` | 0 | 0 | já eram podados pelo LTO (`nm | grep settings` só acha `platform::spawn::settings_args`) |

**O que mudou** (tamanho do `.exe` com cada item isolado; vazão não afetada porque nenhum está no caminho quente):
- **SZ.1 ícones, -15,7 KB.** O IDAT de 256 px usava LZ77 guloso + um bloco Huffman, ~10% acima do zlib -9. O gerador agora faz parse ótimo por custo
  (12 passadas estilo zopfli, 2048 candidatos por posição, custos de entropia da passada anterior): `rterm-rusted.ico` 68 058 -> 60 108,
  `rterm-forged.ico` 63 108 -> 55 403. Conferido com o zlib do Python: dados IDAT decodificados byte a byte iguais (mesmas linhas filtradas),
  CRCs/adler32 certos, e os 5 DIBs de 16 a 48 px não mudaram um byte. Testes novos no gerador (ida e volta do deflate com um inflate de teste; IDAT
  de um PNG real). Dividir em vários blocos Huffman foi testado e ganha < 10 bytes; filtros por entropia/Paeth fixo ficam pior que a soma de
  resíduos. Instruções do cabeçalho do gerador agora com `--edition 2021` (os testes usam `try_into`).
- **SZ.2 config, -57 KB** (itens medidos um a um): `f64` Display + `str::parse::<f64>` -35,8 KB (`parse_decimal` exato até 15 dígitos, igual bit a bit à std
  com teste diferencial de 20 000 casos; a mensagem de faixa imprime o texto normalizado do token e `want_float` recebe limites inteiros; **única mudança
  observável: com mais de 17 dígitos significativos o número impresso na mensagem de erro é o texto digitado, não o `f64` arredondado**); `BTreeMap` -> `KeyMap`
  (Vec ordenado, mesma API) e `[themes.*]` em `Vec` -15,4 KB; `default_keys()` sem `collect` (o sort estável do `from_iter`) e `fill_poly` com insertion sort
  (`xs` tem poucos elementos) -6,1 KB; `want_text`/`want_int`/`want_bool`/`mismatch` fora de linha -3,5 KB (as outras `*_key` testadas não mudavam nada).
- **SZ.3/SZ.4 `core::chan`.** Canal MPSC com `Mutex<VecDeque>` + `Condvar`, mesmos nomes de `std::sync::mpsc` (`channel`, `Sender::send`, `Receiver::{recv,
  try_recv, recv_timeout}`) e os tipos de erro **reexportados da std**, então só o `use` de `platform/pty.rs` muda (`tests/*.rs`, `window.rs`, `tabs.rs`,
  `screenshot.rs` e `main.rs` casam `std::sync::mpsc::*Error` e continuam compilando). Aplicando essa única linha: `scripts/verify.sh` PASS (PTY/ConPTY sob Wine,
  `check-ram` net 5584 KB), `rterm.exe` 867 328 -> 835 584. **Proposta para `src/platform/pty.rs` (não aplicada):**
  `use std::sync::mpsc::{self, Receiver, RecvTimeoutError};` -> `use crate::core::chan::{self as mpsc, Receiver, RecvTimeoutError};`. A thread leitora manda
  um chunk inteiro por vez, então o lock é pego uma vez por chunk.
- `scripts/check-size.sh` avisa (sem falhar) acima de 900 KiB; o limite duro continua 1 048 576.

**Vazão** (`cargo test --release --test throughput -- --ignored --nocapture --test-threads=1`, melhor de 5, várias rodadas, intercaladas base/depois; o ruído é ~±3%):

| Carga | Base 8af174e (MB/s) | Depois (SZ.4) | callgrind (instruções) base -> depois |
| --- | --- | --- | --- |
| a) ASCII + CRLF | 245 a 253 | 241 a 251 | 140 771 660 -> 140 771 745 |
| b) SGR pesado | 125 a 127 | 121 a 126 | 282 318 967 -> 282 318 996 |
| c) Unicode | 147 a 149 | 141 a 145 | 246 555 339 -> 246 555 518 |
| d) TUI | 247 a 254 | 243 a 252 | 290 824 731 -> 290 824 424 |

O código quente é o mesmo (instruções iguais até a 7ª casa); as diferenças de MB/s são alinhamento/ruído da máquina compartilhada.

**Medido e descartado** (o que o próximo engenheiro não precisa repetir):
- **`opt-level`** (árvore atual): `"z"` 698 880; `"s"` 754 688; `2` 867 328 (`rterm.exe` sem o `use` de `pty.rs`). `"s"` custa -16% a -25% de vazão (a 206, b 106, c 125, d 185
  MB/s, instruções +10% a +19%); `1` é maior (872 960) **e** mais lento (196/98/126/168). Fica `2`. A diferença `2` -> `"s"` cresceu de 80 KB (M11) para 112 KB conforme o código cresceu: a maior parte
  está em `platform/`, `config` e `main`, que não são caminho quente.
- **`"s"` + `#[inline(always)]` nos helpers quentes** (a pista mais promissora, não commitada): o callgrind mostra que a perda do `"s"` vem de funções pequenas que ele deixa de inlinar
  (`mark_dirty_range`, `clear_fragment`, `maybe_collect_garbage`, `fix_wide`, `push_utf8`, `write_varint`, `joins_previous`, `sync_pen`, `char_width`, `push_group`, `group`,
  `commit_param`, `param`, `raw`, `finish_params`, `arg`: +10% a +19% de instruções). Com `#[inline(always)]` nessas 16 e `mark_dirty_range` por palavra (testado contra a definição linha a linha),
  `"s"` dá 791 552 contra 914 944 do `2` com as mesmas anotações (-123 KB) e instruções +12% (a), +5% (b), 0% (c), +3% (d), mas MB/s a 224 (-11%), b 119 (-6%), c 155 (+5%), d 219 (-13%): o `.exe` cai
  ~13% e ainda sobra uma perda de vazão acima de 10% em duas cargas. Em d o callgrind (instruções, previsões de desvio, cache) é praticamente igual ao do `2` e mesmo assim o tempo é 13% pior; não
  consegui identificar o ciclo extra sem `perf` (sampling com gdb ficou ralo demais). Próximo passo para quem quiser: contadores de hardware no Windows/Linux real, e `#[inline(always)]` em
  `StyleTable::intern`/`FastMap::get`, `Vec<u8>::extend_from_slice` em `scrollback::emit` (trocar por `reserve` + cópia) e `Scrollback::push`.
- **Dividir em crates** (núcleo quente `rterm-engine` em `opt-level = 2`, o resto em `"s"`): protótipo em cópia (selection/search/snapshot precisam ir junto, por `impl Grid` e campos privados; vt, grid,
  scrollback, style, width, input não dependem de config). Com `lto = true` o `.exe` ficou em 777 728, mas o LTO total re-otimiza tudo no nível do crate final e a carga a caiu para 215 MB/s (-14%,
  `Scrollback::push` voltou às 62 M de instruções do `"s"`); com `lto = "thin"` 821 248 e a = 205 (-19%); sem LTO o `.exe` fica em 1 506 816. Além disso `[dependencies]` deixaria de estar vazio
  (regra do projeto). Não vale.
- **`-C llvm-args=-inline-threshold=N`** (só dá por `RUSTFLAGS`; o perfil do Cargo não tem `rustflags` no stable e o `verify.sh` exporta `RUSTFLAGS` e anula `.cargo/config.toml`):
  N=100 -> 828 416 (-39 KB) com a 245, b 119, c 137, d 237 MB/s (-3% a -7%); N=50 -> 893 952 de 958 464 no código antigo (-64 KB) e -7% a -14%. Opção para quem aceitar perder alguns % de vazão.
- **`-C force-unwind-tables=no`**: o rustc recusa neste alvo ("target requires unwind tables"). `.pdata`+`.xdata` (30,6 KB) ficam.
- **backtrace da std (139 KB = 22% do `.text`)**: só sai com `-Zbuild-std` + `panic_immediate_abort` (nightly + `rust-src`, que não está instalado) ou com um alvo `msvc`/`gnullvm`. No stable não
  há como podar: `std::panicking::default_hook` o referencia sempre, e `#[panic_handler]` próprio só existe em `no_std`.
- **Tabelas de largura em varint** (`width_table.rs`): -2 KB líquidos (tabelas -2,9 KB, decodificador + índice das planas altas +1 KB); revertido, não paga a complexidade.
- **Ícones de 16 a 48 px como PNG em vez de DIB** (medido com zlib: 19 192 -> 8 600 bytes por ícone, ~-21 KB nos dois): **não aplicado**; PNG em frames < 256 px
  só é garantido do Vista em diante e não tenho como validar no Windows real. Se aceitarem, é um `if` no `gen_icon.rs` (`png()` em vez de `dib()`) e rodar `tests/resources.rs` sob Wine (não testei).

**Propostas para `src/platform/**` e `src/main.rs`** (não são meus; a primeira está medida, as demais são estimativas):
1. `platform/pty.rs`: o `use` acima, **-31,7 KB** (verificado com o gate).
2. `HashMap<u32, Parked>`, `HashMap<u32, TabInfo>` (`window.rs`) e `HashMap<char, (Vec<Rect>, u8)>` (`glyphs_gdi.rs`) instanciam o hashbrown três vezes (`reserve_rehash` ~0,8 a 2 KB cada, mais
   inserir/remover): com poucas abas, `Vec<(u32, T)>` com busca linear deve render uns 4 a 6 KB.
3. `std::path::Path::join` (3,5 KB) e `get_long_path`/`Components` vêm de `shell.rs`, `spawn.rs`, `window.rs` e `main.rs`; só diminuem se o número de `join` diminuir (montar caminhos
   como `String` onde der).
4. `src/main.rs`: `headless` (19 KB) e `main` (15 KB) são os maiores símbolos do crate raiz; não os investiguei a fundo (o que há dentro é sobretudo `Session`/PTY/`Terminal` inlinados, não código só dos modos
   de teste, que o `check-ram` e os testes usam no `.exe` de release).
5. `platform::window` + `platform::render` somam 122 KB de código de evento/pintura que não é caminho quente: é onde o `"s"` ajudaria, o que só seria possível com duas crates (descartado acima).

### Parte B (SZ.8 a SZ.11): de 981 504 para 807 936

Ponto de partida: `rterm.exe` em **981 504 bytes** (934b679, depois de splits, busca, abas, shell UI e links), a 67 KB do limite duro de 1 048 576 e acima do aviso de 900 KiB. Meta: <= 880 KB sem perder vazão. Resultado: **807 936** (-173 568, -17,7%), 240 KB de folga, com a vazão do núcleo igual ou melhor em todas as cargas. Gate (`CHECK_DISPLAY=107 scripts/verify.sh`) verde em cada commit.

**Medição de partida** (`CARGO_PROFILE_RELEASE_STRIP=none`, `nm -C -S --size-sort`, `objdump -h`; `.text` 739 144, `.rdata` 74 056, `.rsrc` 118 304, `.pdata`+`.xdata` 33 024, `.idata` 8 424). `.text` por dono:

| Contribuinte (981 504) | Bytes | Observação |
| --- | --- | --- |
| `platform::window` (WndProc, mouse, abas, painéis, busca, links, clipboard, shell UI) | 142 500 | `State::handle` sozinho 29 KB (inlina todo `on_*`); o `.text` da janela é a maior área própria |
| std: backtrace do hook de pânico (gimli, addr2line, rustc-demangle, symbolize) | 140 400 | não removível no stable (nada novo) |
| `.rsrc`: dois ícones | 118 304 | 94 KB eram os 5 quadros pequenos de cada um + os PNG de 256 px |
| `platform::render` (GDI, `paint_builtin`, abas, rolagem) | 66 000 | `paint_builtin` 14 KB (geometria dos glifos nativos), `layout_text` 10 KB |
| `core::grid` | 43 300 | quente |
| `core::config` | 30 100 | `Parser::assignment` 13 KB, `parse_report` 7 KB |
| `rterm::main` + `headless` + `run_window` | 17 500 + 18 000 + 10 000 | `src/main.rs`, não é do passe |
| `platform::shell` (`launch_for` 8,8 KB, `installed_shells`) | 21 000 | |
| `.pdata`+`.xdata` (unwind do alvo) | 33 000 | fixo |
| `core::vt` / `scrollback` / `selection` | 17 900 / 12 300 / 11 400 | |
| `hashbrown` (3 mapas da `platform/` + 2 do núcleo) | ~16 000 | |
| std: `Path`/`Components`/`get_long_path`/`fs` | ~12 000 | `Path::_join` 3,5 KB |
| liberação inlinada: `GetProcessHeap()+HeapFree()` em 1171 pontos de descarte | ~15 000 | nova nesta tabela |

**O que mudou** (tamanho do `.exe` com cada item isolado e em sequência; vazão medida onde há caminho quente):

| Commit | Mudança | `.exe` | Delta |
| --- | --- | --- | --- |
| 934b679 | ponto de partida | 981 504 | |
| SZ.8 | ícones de 16 a 48 px como quadros PNG no ICO | 959 488 | -22 016 |
| SZ.9 | alocador global com a liberação fora de linha | 946 688 | -12 800 |
| SZ.10 | `IdMap` no lugar de dois `HashMap`, cache de glifos em `Vec` ordenado, `with_pane` sem genéricos | 923 648 | -23 040 |
| SZ.11 | `opt-level = "s"` + laços quentes que não dependem do nível | 807 936 | -115 712 |

- **SZ.8 ícones, -22 KB.** Os cinco quadros pequenos de cada `.ico` (16, 20, 24, 32, 48 px) passam de DIB de 32 bits a PNG RGBA de 8 bits (suportado no ICO desde o Vista; o alvo é Windows 10 1809+), com o deflate ótimo do gerador; para quadros de até 64 px ele tenta também cada filtro fixo e fica com o menor. `rterm-rusted.ico` 60 108 -> 49 088, `rterm-forged.ico` 55 403 -> 44 450; o quadro de 256 px não mudou um byte. **Pixels idênticos**, conferidos três vezes: com o zlib do Python contra os DIB antigos (todos os 12 quadros), em teste novo do gerador (cada quadro decodificado com o inflate de teste contra o DIB dos mesmos pixels) e sob Wine (`LoadImageW` entrega, nos dois grupos e nos 6 tamanhos, os mesmos pixels que o PNG do `.ico` decodificado). `tests/resources.rs` ganhou um inflate/leitor de PNG próprio (assinatura, IHDR, adler32, comprimento, canto transparente e centro opaco) e continua verificando tamanhos, grupos, ids, membros disjuntos e carregamento por `LoadImageW`; o único trecho que mudou é o que antes exigia DIB nos quadros menores de 256 px: agora aceita DIB ou PNG com as mesmas dimensões.
- **SZ.9 alocador, -12,8 KB.** Achado por contagem de chamadas no disassembly: a std do Windows expande `HeapFree(GetProcessHeap(), 0, p)` em cada descarte de `Vec`/`String`/`Box` (1171 pontos). `src/sys/alloc.rs` é o mesmo alocador (heap do processo, `HeapAlloc`/`HeapReAlloc`/`HeapFree`, cabeçalho para alinhamento > 16) com `dealloc` `inline(always)` que chama uma função de 5 bytes por ponto; 1253 chamadas a `free_plain`. Testes: alinhamentos de 1 a 4096 com realloc para cima e para baixo, e blocos zerados. RAM idêntica (mesmo heap).
- **SZ.10 mapas e genéricos, -23 KB.** `HashMap<u32, Parked>` e `HashMap<u32, TabInfo>` (`State`) viram `IdMap` (`window/idmap.rs`, Vec de pares com busca linear, mesma API); o cache de glifos nativos, `HashMap<char, ...>`, vira Vec ordenado com busca binária (-4,6 KB com o alocador). O maior ganho foi `with_pane<R, F>`: instanciado 8 vezes, cada cópia trazia `swap_tab` e os `parked.remove/insert` inlinados; agora delega a `pane_in`/`pane_out`, não genéricos (-6 KB).
- **SZ.11 `opt-level = "s"`, -115,7 KB.** Ver abaixo.

**Por que o `"s"` agora cabe.** Comparando por função os símbolos do `2` e do `"s"`, os 132 KB de diferença estavam em `platform::window` (-58 KB), `platform::render` (-21 KB) e `main` (-17 KB); o núcleo quente (`grid`, `vt`, `scrollback`) quase não encolhia. A perda de 9% a 16% de vazão do `"s"` não vinha do código menor e sim de laços que o LLVM só desenrola/vetoriza no `2`. O callgrind (instruções por função, carga a) mostrou onde: `Grid::scroll_up` 24,3 M contra 15,0 M instruções (o `fill` da linha em blanco virava laço escalar de 1 célula por passo), `Scrollback::push` 62,5 M contra 55,8 M (o laço do LZ com 4 bounds checks na leitura de 4 bytes e outro no índice da tabela), `Vec::extend_from_slice` fora de linha. O que foi feito, sem mudar nenhum resultado:
  - `ascii_run_len` (varredura de ASCII imprimível) compara 8 bytes por vez com aritmética em `u64` (SWAR; a menor posição marcada é exata porque empréstimos/vai-uns só afetam bytes acima de um já marcado). Teste: todo valor de byte em toda posição de corridas de 0 a 20 bytes, combinações de bytes que carregam vai-um, 20 000 misturas pseudoaleatórias, sempre contra o laço byte a byte.
  - Preenchimento de células (`put_ascii`, `fill_cells` nas linhas apagadas/rolagem) grava 4 por passo (`chunks_exact_mut(4)`).
  - `lz_compress`: um `get(i..i + 4)` por posição e tabela indexada como `[u32; 4096]` (índice < 4096 provado pelo deslocamento: sem bounds check). Mesmos bytes comprimidos.
  - `#[inline(always)]` nos helpers pequenos que o `"s"` deixava de inlinar (a lista da passada anterior: `mark_dirty`, `mark_dirty_range`, `clear_fragment`, `maybe_collect_garbage`, `fix_wide`, `joins_previous`, `sync_pen`, `push_utf8`, `write_varint`, `char_width`, e `push_group`, `group`, `raw`, `arg`, `commit_param`, `param`, `finish_params` do parser).
  - Tentado e descartado: `inline(always)` em `hash4`/`match_len`/`emit` (d piorou 2%), ler a palavra de 4 bytes com 4 índices (a caiu para 214 a 227 MB/s).

**Vazão** (`cargo test --release --test throughput -- --ignored --nocapture --test-threads=1`, máquina ociosa, 3 a 4 rodadas intercaladas; ruído ~±2%). "Base" é `opt-level = 2` sem nenhuma mudança do SZ.11; "final" é o commit SZ.11 com `"s"`; "2 + SZ.11" é o mesmo código do SZ.11 compilado com `opt-level = 2` (mostra que os laços novos também ajudam no `2`).

| Carga | Base (2) | `"s"` sem os laços (passada anterior) | **Final (`"s"`)** | `2` + SZ.11 |
| --- | --- | --- | --- | --- |
| a) ASCII + CRLF | 244 a 248 | 210 (-15%) | **238 a 246** (-1,9% na média) | 255 a 259 |
| b) SGR pesado | 115 a 116 | 105 | **123 a 125** (+7%) | 121 a 126 |
| c) Unicode | 142 | 125 | **153 a 156** (+9%) | 157 a 158 |
| d) TUI | 208 a 214 | 178 | **228 a 233** (+10%) | 224 a 236 |
| e) 100 MB de texto | 0,422 s | n/m | **0,429 s** (+1,7%) | n/m |
| `dirty_rows()+clear_dirty()`, 2 linhas | 9,8 ns | n/m | 10,2 ns | |
| idem, `mark_all_dirty` (30 linhas) | 25,8 ns | n/m | 45,1 ns (+19 ns por mensagem de repintura total) | |

Só a carga a fica um pouco abaixo da base (uma rodada isolada a 237,8 contra a média de 246 da base, -3,5%; a média de 4 rodadas é -1,9%). O `mark_all_dirty` + 30 linhas custa +19 ns por mensagem que repinta a janela inteira (a pintura GDI dessa mensagem custa centenas de microssegundos). Não deu para igualar a carga a sem mexer no formato do LZ.

**Medido e descartado nesta passada:**
- **`#[inline(never)]` por atacado em `platform/window/*`, `render/chrome*` e `main.rs`** (a primeira ideia, ainda com `opt-level = 2`): -20 KB, mas com `"s"` o conjunto dos atributos não muda nada (o `.exe` dá 807 936 com e sem eles); não commitado para não deixar ~300 atributos. A conta por função mostrou que o benefício vem até de funções pequenas (limiar de 64 bytes: -21 KB; só >= 400 bytes: -16 KB) e que aplicar a mesma regra em `shell/pty/spawn/fonts/clipboard` piora 1,5 KB. `#[cold]` não muda nada no tamanho.
- **Logging de diagnóstico**: já estava atrás de `cfg!(debug_assertions)` (`SetTimer`, abas, links, busca, painéis...), ou seja, fora do release; no release só restam 8 chamadas a `eprint` (`RTERM_INPUT_LOG`, `RTERM_LATENCY_LOG`, `RTERM_OPEN_LOG` e erros de linha de comando, usados por `scripts/demo/*.sh` e `keyboard_e2e` com o `.exe` de release). Nada a ganhar sem mudar comportamento.
- `format!` em `platform/`: 50 pontos de `format_inner` + 39 de `fmt::write`, ~3 KB no total, sem agrupamento óbvio.
- `str::contains/replace` com padrões `&str` (`StrSearcher`, ~6 KB) e `Path::join`/`Components` (~12 KB): os `join` já são uma única função fora de linha.

**Ideias que sobraram:** (1) `src/main.rs`: `main` (14,5 KB) e `headless` (17 KB com `opt-level = 2`) inlinam o drop glue de `Session`/`Config` em cada caminho de saída; não é do passe. (2) O backtrace da std (136 KB, 17% do `.exe`) só sai com `-Zbuild-std` + `panic_immediate_abort` (nightly + `rust-src`, não instalados). (3) `.pdata`/`.xdata` (33 KB) crescem com o número de funções. (4) A carga a: o LZ do scrollback é 42% das instruções; um passo adaptativo (LZ4-style acceleration) mudaria os bytes comprimidos, então ficou de fora.

## M14 — QoL do shell (rusty-prompt, integração PowerShell)

Pedido do usuário: qualidade de vida no estilo Oh My Posh (prompt bonito, informativo e rápido; PowerShell polido), feito por nós,
sem binários de terceiros. Arquivos: `prompt/**` (pacote `rusty-prompt`, membro do workspace, zero crates), `shell/rusty-init.ps1`,
`scripts/prompt-check.py`, `scripts/demo/prompt-*`, `docs/PROMPT.md`, `docs/screenshots/m14-*`. Tudo que o usuário vê (saída do
`rusty-prompt`, temas, mensagens, o que o script imprime) está em inglês; a documentação do repositório segue em português.

- [x] M14.1 Git nativo sem processo `git`: descoberta (worktrees ligados), refs soltas/`packed-refs`, objetos soltos e packfiles
      (inflate próprio, idx v2, deltas OFS/REF), índice v2/v3/v4 + cache-tree, `.gitignore`, config, estado (merge/rebase/cherry-pick/
      revert/bisect), stash, ahead/behind (varredura de commits com teto), contagens staged/modificado/apagado/não rastreado/conflito
      com orçamento de tempo e threads
- [x] Testes diferenciais contra `git status --porcelain=v2 --branch` em repositórios criados com o `git` real (`prompt/tests/git_status.rs`,
      23 cenários, 23 verdes, inclusive um cenário aleatório de 60 operações; sob Wine pulam por falta de `git`)
- [x] M14.2 Segmentos (path, git, status, duration, time, user@host por SSH, admin, venv/conda, node, rust, jobs), temas INI embutidos
      (`rusty`, `powerline`, `minimal`) + temas do usuário + `prompt.ini`, `print`/`themes`/`preview`/`z`/`status`, SGR truecolor/256/sem cor,
      larguras CJK/emoji, escapes de bash/zsh, caminho que encolhe em janelas estreitas, prompt transiente (`print --transient`)
- [x] M14.3 `shell/rusty-init.ps1` (ASCII, modo estrito, silencioso; PowerShell 7 e 5.1): `prompt`, marcas OSC 133 A/B/C/D, 9;9 e 7, PSReadLine
      (cores Rusty Dark, predição, MenuComplete, Ctrl+R/S, Ctrl+Backspace/Delete, Ctrl+D), `z` com banco de frecency, `..`/`...`/`ll`/`la`/`mkcd`,
      prompt transiente opcional, gancho opcional para `rusty-unix.ps1`, uma variável de ambiente para desligar cada recurso
- [x] `scripts/prompt-check.py` (checagem estática sem PowerShell: codificação, modo estrito, delimitadores/aspas, sem COM nem saída,
      subcomandos/flags existentes, sequências OSC documentadas, variáveis de ambiente documentadas; `--self-test`)
- [x] `docs/PROMPT.md` e capturas `docs/screenshots/m14-prompt*.png` (preview dentro da janela real do Rusty sob Wine,
      `scripts/demo/prompt-shots.sh`)
- [ ] Validar `rusty-init.ps1` num PowerShell real (7 e 5.1): prompt, marcas OSC, PSReadLine, `z`, prompt transiente, `-Unix`
- [ ] Medir a latência no Windows real (custo de `stat`/abrir pastas é maior que no Linux)
- [ ] `install.ps1`/`uninstall.ps1`: copiar `rusty-prompt.exe` para `bin\` e o bloco opcional de perfil (linhas propostas no relatório do M14)

**Latência** (Linux, 4 núcleos, cache quente, processo incluído; `scripts/demo/prompt-bench.sh`): repositório normal ~2,7 ms por prompt;
repositório de 30 000 arquivos/3 000 pastas ~12 ms (limpo ou com poucas alterações), ~25 ms com 1 thread, ~50 ms com cache frio;
sem git ~1,5 ms. O orçamento (150 ms) impede travar: se estourar, o git mostra `…`.

**Limites do git nativo:** sem reftable, índice esparso/dividido (mostra só o barato), submódulos não inspecionados, renomeações como
adição + remoção, `.gitattributes`/filtros ignorados (só `core.autocrlf`), ahead/behind com teto de 2000 commits e confiança nas datas dos commits.

**Pendências do lado do terminal (src/, outro dono):** desenhar glifos Powerline (U+E0B0–E0B3) e de caixa/blocos nativamente;
navegação por prompts com OSC 133 e marcas de status na barra de rolagem; usar OSC 7 / 9;9 para "nova aba na mesma pasta";
aviso quando um comando longo termina numa aba em segundo plano (OSC 133;D com código de saída); fallback de fonte para os glifos
(`❯ ⇡ ⇣ ✓ ✗ ≡`) quando a fonte configurada não os tem.

## Configurações interativas (rusty-config)

Pedido do usuário: mudar as configurações dentro do terminal, sem editar o arquivo. Segundo binário do pacote `rterm`
(`src/bin/rusty-config.rs` + `src/bin/rusty_config/`), núcleo puro em `src/core/settings/`, bindings em `src/sys/console.rs`.
Documentação: `docs/CONFIG-TUI.md`. Interface em inglês e sem barra de dicas (mudança de requisito do usuário no meio
do trabalho). Commits CFG.1 a CFG.3.

- [x] CFG.1 `core/settings`: esquema de todas as chaves do `config.rs` (38 chaves + 27 ações de atalho; tipo, padrão, rótulo,
  descrição, categoria, quando aplica), edição de INI no lugar (comentários, ordem, chaves desconhecidas, BOM, CRLF, chaves
  duplicadas, chave antes de seção, arquivo ausente, somente leitura), gravação atômica, 10 temas (Campbell, Rusty Dark/Light,
  One Dark, Tokyo Night, Dracula, Nord, Gruvbox, Solarized), atalhos como texto/keycaps, busca difusa, `Store` (lê pelo
  `config::parse_report`). `tests/settings_sync.rs`: esquema × `config.rs` × `config.example.ini` (padrões, faixas, opções,
  atalhos padrão, nomes de ação, grafias de atalho, temas).
- [x] CFG.2 TUI: decodificador VT (teclas, modificadores, kitty `CSI u`, mouse SGR) e mapeamento dos registros do console;
  buffer de células + apresentador com diff de quadros em saída sincronizada; sessão (modo bruto, tela alternativa, restauração em
  saída/pânico/Ctrl+Break); telas, controles, diálogos e mouse; `--script`/`--demo`/`--dump`; testes de fluxo, goldens
  (`tests/golden_settings/`, 100x30 e 60x18) e `tests/settings_cli.rs` (binário real, sob o Wine no gate).
- [x] CFG.3 capturas `docs/screenshots/config-tui-*.png` (`scripts/demo/config-shots.sh`, `examples/config_shot.rs`), docs.

**Decisões:**
- Entrada no Windows por registros de console (`ReadConsoleInputW`), com `CONIN$`/`CONOUT$` abertos pelo programa (funciona com
  stdin/stdout redirecionados e dentro do ConPTY). Sequências de mouse VT também são pedidas na saída, para o ConPTY do Rusty.
- O gate precisa rodar de fora de `.claude/worktrees/` quando o `Cargo.toml` da raiz ganha `[workspace]` (o cargo acha o
  workspace pai): as verificações desta tarefa foram feitas numa cópia fora da árvore.
- Capturas pelo renderizador GDI do Rusty alimentado direto com o quadro VT: o conhost do Wine 9 embaralha TUIs (BLOCKED.md).
- O seletor de tema grava `[themes.<nome>]` e remove as cores diretas de `[colors]` (teriam prioridade sobre o tema).

**Fica para a integração no terminal:** `Ctrl+,` abrindo uma janela pequena com o `rusty-config`, `rusty config`, recarga a
quente do arquivo, glifos `╭╮╰╯` nativos, instalar o `.exe` ao lado do `rterm.exe`, e o ícone/opacidade quando o
`config.rs` tiver essas chaves (ver `docs/CONFIG-TUI.md`).
- [x] CFG.4 sincronia com o M5 mergeado: `[mouse]` (alternate_scroll, right_click) e `[clipboard]` (smart_ctrl_c, ctrl_v_paste,
  osc52_write/read/max_bytes) viram as categorias Mouse & selection e Clipboard; atalhos padrão `ctrl+insert = copy` e
  `shift+insert = paste` (uma ação pode ter vários padrões; o primeiro aparece na linha); teclas `1`-`9` e `0` para as 10 categorias;
  `tests/settings_sync.rs` ganhou a varredura da forma `Debug` de `Config::default()`, que falha se o `config.rs` ganhar seção ou
  chave que o esquema não tem. Como estender: `docs/CONFIG-TUI.md`.


## Integração com o shell (núcleo): OSC 133, OSC 7/9;9, mouse 1016/1015

Núcleo puro (sem Win32, sem `unsafe`, células continuam com 8 bytes), feito para o que `shell/rusty-init.ps1` já emite (ver `docs/PROMPT.md`).
Nada disso está ligado à janela ainda; abaixo, o que a camada `platform` pode usar. Arquivos: `src/core/grid/marks.rs` (+ `marks/tests.rs`),
`src/core/vt/osc.rs` (OSC 133), `src/core/vt/cwd.rs` (OSC 7, 9, 9;9, 777), `grid/reflow.rs`, `grid.rs`, `snapshot.rs`, `input.rs`.

**Marcas OSC 133** (`A` início do prompt, `B` fim do prompt/início do comando, `C` início da saída, `D[;código]` fim do comando; aceita
parâmetros extras `;chave=valor`, terminador BEL ou ST, letras desconhecidas ignoradas; código de saída `u32` acima de `i32::MAX`, como um
status NT, vira o `i32` correspondente):
- `grid.marks_in(range: Range<u64>) -> impl Iterator<Item = (u64, MarkKind, Option<i32>)>`: marcas nas linhas absolutas do intervalo, em ordem de linha (e de chegada dentro da linha). `MarkKind::{PromptStart, CommandStart, OutputStart, CommandEnd}`, `letter()`.
- `grid.prev_prompt(from: u64) -> Option<u64>` / `grid.next_prompt(from: u64) -> Option<u64>`: a marca `A` mais próxima estritamente antes/depois da linha `from` (use `view_top_abs()` ou a linha do cursor).
- `grid.last_command_output() -> Option<(u64, u64)>`: linhas absolutas (inclusivas) da saída do último comando, de `C` até `D` (ou até o cursor se ainda roda). Começa na linha seguinte a `C` se o cursor não estava no começo da linha e termina na linha anterior a `D` se `D` veio no começo da linha. `None` sem `C` ou com saída vazia. Para "selecionar/copiar a última saída": `Selection::start(grid, Pos{line: a, col: 0}, Line)` + `update` até `b` (ou ler o texto por `Selection::text`).
- `grid.mark_count()`. Constante `MAX_MARKS` (4096).
- Eventos para notificação: `grid.command_started: Vec<CommandStarted { seq, line }>` (OSC 133;C) e `grid.command_finished: Vec<CommandFinished { seq: Option<u64>, exit: Option<i32>, line }>` (OSC 133;D). A janela esvazia as filas (`drain(..)`) depois de cada lote de saída e carimba o `Instant` ao receber; a duração é a diferença entre o `start` e o `finish` com o mesmo `seq` (`seq: None` = `D` sem `C`, por exemplo Enter num prompt vazio). Filas limitadas a 64 eventos (o mais velho cai).

Decisões das marcas:
- **Fora das células**: lista ordenada por linha absoluta (`Vec` de 16 bytes por marca), só na tela principal (a alternativa ignora OSC 133 por inteiro, inclusive os eventos). Limite de 4096 marcas (as mais antigas caem) e marcas de linhas que saíram do scrollback são descartadas (`prune` em cada rolagem que descarta, em `set_scrollback_limit`, ED 3 e reflow). A mesma marca repetida na mesma linha só atualiza a existente (prompt redesenhado).
- **Linhas que se movem**: rolar a tela inteira só empurra a linha para o scrollback (a numeração absoluta não muda, nada a fazer). Região parcial, SU/SD, IL/DL e RI movem as marcas com a linha; as das linhas que saem da região somem. ED 0/1/2 apagam as marcas das linhas inteiras que limpam; EL e a linha parcial do ED mantêm (shells redesenham o prompt assim). ED 3 apaga o que o scrollback perde; RIS apaga as marcas da tela (o scrollback continua com as dele) e esquece o comando em andamento. Diminuir só a altura derruba as marcas das linhas cortadas embaixo.
- **Reflow**: cada marca fica presa à *linha lógica* (linhas encadeadas por soft-wrap) e, depois do resize, vai para a **primeira linha** dela no novo layout (o `B` de um prompt que quebrou em duas linhas passa para a primeira). `Reflow` coleta as marcas das linhas que reescreve (`reflow_main` e cada `reflow_step`) e remapeia; as marcas das linhas depois do trecho reescrito andam o mesmo que a contagem de linhas; marcas de linhas abaixo da janela que não cabem somem. `tests/reflow.rs` ganhou três testes de propriedade com marcas espalhadas no conteúdo (as marcas por linha lógica, com tipo, código e ordem, não mudam em nenhuma sequência de larguras, nem com o reflow preguiçoso).
- Sem coluna guardada: só `bol` (cursor no começo da linha), usado por `last_command_output`.

**Pasta de trabalho**: `grid.cwd: Option<String>` (caminho nativo), `grid.cwd_host: Option<String>` (máquina da URL do OSC 7; `None` para sem máquina ou `localhost`), `grid.cwd_changed: bool` (ligado quando a pasta ou a máquina mudou; a janela desliga).
- `OSC 7 ; file://host/path`: percent-decoding em UTF-8 (escape inválido fica literal), `query`/`#fragmento` cortados, `file:///C:/Users/x` e `file://PC/C:/Users/x` viram `C:\Users\x`, `file://C:/x` (letra de unidade no lugar da máquina) idem, raiz `C:` vira `C:\`; URL que não é `file://`, sem caminho, com caracteres de controle ou com mais de 4096 caracteres é ignorada e a pasta anterior fica.
- `OSC 9 ; 9 ; "caminho"` (ConEmu/Windows Terminal): com ou sem aspas, `;` dentro do caminho preservado; vazio é ignorado. Quem chega por último (os dois chegam a cada prompt) vale.
- Outras máquinas: `grid.set_local_host(nome)` (a janela passa o nome do computador); depois disso um OSC 7 de outra máquina (shell numa sessão SSH) é ignorado e `cwd` é sempre local. Sem chamar, tudo é aceito e `grid.cwd_for_host(nome) -> Option<&str>` devolve a pasta só se a máquina for a local (use isso antes de "nova aba na mesma pasta").
- `OSC 9 ; texto` (iTerm2/ConEmu) vira notificação em `grid.notifications: Vec<Notification { title, body }>` (título vazio); `OSC 9;1..12;...` são comandos do ConEmu (sleep, mensagem, progresso 9;4, ...) e **não** viram notificação nem mudam a pasta; texto que só começa com dígitos (`9;5 minutes left`, `9;42`) é texto. `OSC 777;notify;título;corpo` também entra na fila. Controle removido, título até 256 e corpo até 1024 caracteres, fila de 8 (a mais velha cai); a janela esvazia a fila. Nenhuma das duas aparece na tela nem no snapshot (o golden `osc_unknown_ignored` continua dizendo que `777;notify` não imprime nada).

**Mouse**: `?1016` (SGR-pixels) agora é rastreado. Para não quebrar o `match` exaustivo de `platform/mouse.rs` o enum `grid::MouseEncoding` **não** ganhou variante: o grid guarda `Modes::mouse_pixels: bool` (sempre com `mouse_encoding == Sgr`, então um host que só conhece células ainda recebe relatórios SGR válidos). Última a ser ligada vence, como no xterm: `?1006h` depois de `?1016h` volta às células e `?1016h` depois de `?1006h` vai para pixels; `?1005h`/`?1015h` também substituem os pixels; desligar um formato que não é o ativo não muda nada. DECRQM responde `1006` ligado só sem pixels e `1016` pelo flag. `?1015` (urxvt) já era rastreado no grid; agora `core/input.rs` encoda `MouseEncoding::Urxvt` = `CSI Cb ; Cx ; Cy M` (Cb = byte do formato padrão, ou seja código+32, em decimal; soltar = botão 3; movimento +32; modificadores +4/+8/+16; 1-based; sem limite de coordenada). `Modes::input_mouse_encoding()` devolve o `input::MouseEncoding` completo (inclui `Urxvt` e `SgrPixels`).
- **Mudança de uma linha na plataforma (não feita aqui)**: em `src/platform/window/pointer.rs`, `mouse_input_modes`, trocar `mouse_encoding: encoding_from_grid(m.mouse_encoding),` por `mouse_encoding: m.input_mouse_encoding(),` (e, se quiser, apagar `encoding_from_grid` e o comentário sobre urxvt). Os `MouseEvent` já levam `pixel: Some(geo.grid_pixel(x, y))`.

**Testes**: unitários em `marks/tests.rs` (API, descarte, tampa, ED/EL/RIS, regiões, IL/DL, resize, reflow preguiçoso, lista), `osc/tests.rs`, `cwd/tests.rs` (URLs, percent, unidades, ConEmu, notificações, limites, cortes byte a byte), `handler.rs` (1016/1015, DECRQM), `input/tests.rs` (urxvt, matriz sem pânico); goldens `osc133_*` (17, mais `osc133_and_cwd_prompt_like_rusty_init`), `osc7_*`, `osc9_*`, `mouse_1016_*`, `mouse_1015_*`, `osc133_and_cwd_prompt_like_rusty_init`; o snapshot ganhou `cwd`/`cwd-host` no cabeçalho, seções `--- marks` e `--- commands` e o token `mouse-enc=sgr-pixels`, todos só quando há o que mostrar (nenhum golden antigo mudou); `tests/fuzz.rs` ganhou fuzz com sequências de shell/cwd/notificação/mouse e operações de linha (marcas sempre dentro das linhas guardadas, em ordem, até `MAX_MARKS`; filas limitadas; byte a byte igual ao inteiro) e `check_invariants` verifica as marcas.
- Lacunas: sem OSC 633 (VS Code), sem OSC 99 (kitty), sem o progresso 9;4 (taskbar), sem coluna nas marcas (sem "selecionar só a linha de comando"), `OSC 7` com máquina diferente é guardado como veio quando `set_local_host` não foi chamado.

## M13 — Comandos Unix nativos (pedido do usuário)

Pedido do usuário: `ls`, `grep`, `cat`... disponíveis no Rusty como executáveis nativos do Windows (sem WSL, sem Git-Bash, sem
binários de terceiros). Pacote novo `utils/` (`rusty-utils`, zero crates), um binário multi-call; referência em `docs/UNIX.md`.
Não mexe em `src/` (a integração no terminal está descrita no fim desta seção).

- [x] Esqueleto: workspace (`[workspace] members = ["prompt", "utils"]` no `Cargo.toml` raiz), `utils/build.rs` (ícone + manifesto UTF-8 + versão
      "Rusty Unix utilities" pelo `build/rsrc.rs` da raiz via `#[path]`), `unsafe` só em `utils/src/sys/`
- [x] Núcleo comum: parser de opções GNU, glob + parser da linha de comando do Windows (aspas decidem o que expande), ordem de nomes,
      cores (`LS_COLORS`, `NO_COLOR`, VT no console), `strftime`/datas, `PATH`/`PATHEXT`, erros no texto do GNU
- [x] Grupo 1 (M13.1): `ls cat head tail wc pwd echo touch mkdir rm cp mv which clear true false basename dirname realpath env sleep yes seq`
- [x] `scripts/verify.sh` (workspace nativo + Windows, clippy, fmt `--all`, `install-check`), `check-deps.sh` (lê `utils/Cargo.toml`),
      `check-size.sh` (`rusty-utils.exe` < 1,5 MB)
- [x] Grupo 2 (M13.3): `grep` (regex próprio: parser BRE/ERE, Pike VM leftmost-longest, backtracking só para `\1`) `sort uniq cut tr tee nl rev`
- [x] Grupo 3 (M13.4): `find xargs du df ln stat date tree`
- [x] Grupo 4 (M13.5): `diff` (Myers, normal e unificado, diretórios) `sed` (comandos, endereços, `-i`, grupos `\1`) `less` (paginador nativo; lógica testada, modo bruto do console a validar no Windows real)
- [x] Instalação (M13.2): `install.ps1`/`uninstall.ps1` (hard links em `bin\`, `-NoUtils`, `-UtilsSource`), `utils/shell/rusty-unix.ps1`, `install-check.py`, `docs/INSTALL.md`; menu do Explorer "Open in Rusty", mensagens dos scripts em inglês
- [x] Rebase no M12.5/M14 (M13.6): `utils/build.rs` embute `res/rterm-rusted.ico` (`add_icon(1, 1, ...)`); `install.ps1`/`uninstall.ps1` ganharam
      `rusty-config.exe` ao lado do `rterm.exe`, `bin\rusty-prompt.exe`, `shell\rusty-init.ps1`, `-PromptProfile` (bloco `# >>> rusty-prompt >>>` nos perfis
      `CurrentUserCurrentHost` do `pwsh` e do `powershell`, idempotente; o desinstalador remove o bloco e mantém `%LOCALAPPDATA%\Rusty`) e `-Icon rusted|forged`
      (`rterm.exe,0` / `rterm.exe,1` no atalho e no menu de contexto); `install-check.py` confere tudo isso

Notas e pendências do M13:
- Testes: ~600 comparações diferenciais com o GNU (coreutils 9.4, grep 3.11, findutils 4.9, sed 4.9, diff 3.10) em `utils/tests/gnu_*.rs`,
  unitários em `utils/src/**`, Windows sob Wine em `utils/tests/windows.rs`.
- Integração no terminal (`src/` é de outros): ao criar o filho PowerShell/cmd, pôr `%LOCALAPPDATA%\Programs\Rusty\bin` na frente do
  `PATH` do processo filho (`Path`) e, para `pwsh.exe`/`powershell.exe`, iniciar com `-NoLogo -NoExit -Command ". '<instalação>\rusty-unix.ps1'"`
  (ou `-File` com um perfil que a carregue); `cmd.exe` só precisa do `PATH`. O script remove só os aliases/funções em conflito
  (`ls cat cp mv rm echo sort tee pwd sleep diff clear mkdir`) e é idempotente.
- Pendente / limitações conhecidas: `ls -D/-Z/--dired`; `cp --backup/--reflink`; `grep -P -z -T` e cores `sl/cx/rv`; `sed w r l e` e `M`;
  `diff -c -e -y` e o mesmo script de edição do GNU em casos de empate; `date` com sigla de fuso (`BRT`) e `-s`; `df` com tipos
  de sistema de arquivos no Windows; `du` no Windows não deduplica hard links (precisa abrir cada arquivo); `less` sem `+cmd`,
  marcas e múltiplos arquivos navegáveis (`:n`); `tree -s -h -o`; `find -ok -newerXY -user -group -lname`; validação do
  `install.ps1`/`uninstall.ps1` (hard links, PATH) e do `less` num Windows real.

## Glifos nativos (caixa, blocos, sextantes, Powerline)
- `src/core/glyphs.rs` (puro): `builtin(ch)` e `shapes(ch, cell_w, cell_h, line_w)` devolvem retângulos e polígonos em pixels da célula;
  `Shapes::rasterize` amostra os polígonos no centro do pixel (sem antialias, mesma regra espelhada) e entrega retângulos recortados à célula.
  Cobertura: caixa U+2500–257F (leve/pesada/dupla, todas as junções, tracejados 2/3/4, diagonais, meias linhas, `╭╮╯╰` como arcos elípticos
  verdadeiros), blocos U+2580–259F (oitavos, metades, quadrantes; `░▒▓` com alpha 25/50/75%), Powerline U+E0B0–E0BF, Braille U+2801–28FF
  (U+2800 em branco fica com a fonte) e sextantes U+1FB00–1FB3B: 256 + 16 + 255 + 60 = 587 pontos de código.
- Linhas centradas com a mesma fórmula em todas as células, então braços vizinhos se encontram nas mesmas linhas/colunas em qualquer tamanho
  (testes de conectividade em 6x12 … 24x48); pesada = 2x a leve; dupla = duas leves com vão de uma espessura.
- Render: `layout_text` troca o caractere nativo por um espaço (o `ExtTextOutW` pinta só o fundo) e anota `(coluna, char)`; depois da corrida,
  `paint_builtin` preenche os retângulos com `fg` (ou mistura `fg`/`bg` em software para as sombras). Vale para inverso, dim, seleção,
  cursor de bloco (usa as cores invertidas) e sublinhado/riscado (desenhados depois). Células largas e clusters com marcas combinantes ficam com a fonte.
  Cache de retângulos por caractere em `src/platform/glyphs_gdi.rs`.
- Config: `[font] builtin_glyphs = true` (padrão); `false` devolve tudo à fonte.
- Provas: `tests/glyphs_render.rs` (pixels em 96/144/192 DPI), `scripts/demo/glyph-shots.sh` → `docs/screenshots/ui-glyphs.png`;
  refeitos `m14-prompt-powerline.png` e `config-tui-*.png`.
- Pendente: ícones Nerd Font (U+F000+ etc.) continuam dependendo da fonte; `▀▄` etc. em negrito não ficam mais grossos.

## M7 — Abas (concluído; validar no Windows real: ver o fim da seção)

Abas de verdade: cada uma é uma sessão (PTY + `vt::Terminal` + seleção + barra de rolagem). A faixa fica calma: ícone, título,
"×" só na ativa e no hover, um "+"; nada de contador, selo, rótulo ou botão extra. Prints: `docs/screenshots/ui-tabs.png`,
`ui-tabs-hover.png`, `ui-tabs-drag.png`, `ui-tabs-overflow.png` (`scripts/demo/ui-tabs.sh`). Decisões visuais em `docs/DESIGN.md` §6.2.

- [x] M7.0: base (config, perfis, `shell.rs`, PTY com prefixo de PATH, contagem de descartes, esquema do rusty-config), do trabalho parcial revisado.
- [x] Multi-sessão (`window/tabs.rs`): dados da aba ativa nos campos de sempre do `State`, as outras em `parked` por id de painel;
      trocar de aba troca os campos e repinta tudo. Um notificador por sessão posta `WM_PTY` com o id (coalescência por sessão); aba em
      segundo plano continua lendo o PTY e só pinta a faixa (ponto de atividade / sino). Resize vale para todas. Fechar derruba a
      sessão (pseudoconsole fechado, filho morto, thread junta); a última aba fecha a janela; o filho que sai fecha a própria aba.
- [x] Faixa: estados ativa/inativa/hover, "×", clique do meio, clique ativa ao pressionar, arrastar para reordenar (`drag_target` +
      `Tabs::move_tab` + `SetCapture`, `Esc` desfaz, aba flutuante com filete), setas de overflow, roda sobre a faixa, `scroll_to_reveal`,
      título por OSC 0/2 (caminho de executável vira o nome do shell), ponto e sino no lugar do ícone, "+" com menu de perfis no clique
      direito (`TrackPopupMenu`), duplo clique na faixa vazia maximiza, título da janela = o da aba ativa, ícone por perfil.
- [x] Teclado: `new_tab` (`ctrl+shift+t`), `close_tab`, `close_pane` (`ctrl+shift+w`; um painel por aba até o M8), `next_tab`/`prev_tab`
      (`ctrl+tab`, `ctrl+shift+tab`), `move_tab_left/right` (`ctrl+shift+pageup/pagedown`), `select_tab_1..9` (`ctrl+alt+1..9`, 9 = última),
      `new_tab_profile_1..9` (`ctrl+shift+1..9`). Cada ação tem linha no esquema do rusty-config (`tests/settings_sync.rs` verde).
- [x] Shells e perfis: `[shell] program = auto` (pwsh, depois powershell, depois cmd; `PATH` e pastas padrão); `[profile.<nome>]` com `command`,
      `cwd`, `title`, `icon`; sem perfis o menu "+" lista os shells encontrados.
- [x] Nova aba na mesma pasta: `grid.cwd` (OSC 7/9;9) da aba ativa, senão `cwd` do perfil, senão a home (pasta que não existe é pulada).
- [x] Comandos Unix nas sessões: `[shell] unix_tools` (PATH do filho com `bin\` na frente), `unix_aliases` (pwsh/powershell com
      `-NoLogo -NoExit -Command ". '<rusty-unix.ps1>'"`, mesclando os argumentos do usuário), `rusty_prompt` (também o `rusty-init.ps1`).
      `shell/rusty-init.ps1` ganhou `rconfig` e o Enter para `/config` (`RUSTY_NO_CONFIG=1`); `scripts/prompt-check.py` confere os dois.
- [x] Prints de cada passo visual, sessões reais em inglês e sem legendas; `scripts/demo/poke.rs` ganhou `tabmove` e `tabdrag`.

Chaves e ações novas (seção, chave, tipo, padrão): `[shell] program` texto `auto` (era `cmd.exe`); `[shell] unix_tools` bool `true`;
`[shell] unix_aliases` bool `true`; `[shell] rusty_prompt` bool `false`; `[shell] suggestions` bool `true`; `[profile.<nome>]` com `command` (obrigatória), `cwd`, `title`,
`icon` (`rusted`, `forged` ou um `.ico`), texto livre (sem linha no esquema: o nome é do usuário, `tests/settings_sync.rs` confere que
a TUI deixa as seções em paz); ações `select_tab_1..9`, `new_tab_profile_1..9` e os padrões de `move_tab_left/right`. Opção de linha de
comando `--tab <linha>` (repetível, abas em segundo plano; serve a scripts e às demos).

Decisões:
- **Troca de campos em vez de `Vec<Tab>` em todo lugar:** o teclado, o mouse, a pintura, a seleção e a área de transferência continuam
  falando com "a" sessão (`self.session`); só `tabs.rs` sabe que há outras. Menos 100 pontos de edição e nenhuma mudança no caminho quente.
- **Fechar escolhe a vizinha da direita** (a da esquerda se era a última), como navegadores e o Windows Terminal.
- **Saída nos primeiros 1,5 s de uma aba não é atividade** (é o shell subindo); depois, qualquer saída acende o ponto até a aba ser
  vista. O sino (BEL fora de OSC) vence o ponto. Uma aba em segundo plano nunca escreve na área de transferência (OSC 52 dela é descartado).
- **A aba é ativada ao pressionar** (e já pode ser arrastada); "×" e "+" disparam ao soltar.
- **`close_pane` fecha a aba** enquanto cada aba tem um painel só.
- **Sob Wine o shell detectado é o `powershell.exe` de mentira do Wine** (sai na hora): os testes de janela usam `[shell] program` e perfis
  que rodam `ping.exe`.

Números (Wine; `scripts/check-ram.sh`): **1 aba ociosa: ~5,6 MB líquidos** (limite 10 MB, inalterado); **4 abas: ~11,9 MB líquidos**
(`RAM_ARGS="--measure-ram 3000 --tab cmd.exe --tab cmd.exe --tab cmd.exe"`), ou seja ~2,1 MB por aba a mais (a janela do Wine, a lista de
processos e os dois threads de cada sessão; o `private` de quatro sessões sobe ~6,6 MB e volta a ~0,4 MB acima do começo quando elas são
fechadas, verificado em `tests/tabs.rs`). O gate mede só 1 aba. `rterm.exe`: ver `check-size` (limite 1 MB).

Testes: `tests/tabs.rs` (janela real sob Wine: abrir/trocar/fechar, última aba fecha a janela, atividade e saída do filho em aba de fundo,
arrastar e Esc, overflow com roda e setas, nova aba na pasta de OSC 9;9, liberação da sessão: contador de descartes, filho morto, handles
quando o sistema os informa, memória devolvida), `render/chrome.rs` (ponto, sino, setas, aba arrastada, em pixels), `shell.rs` (detecção,
menu, pasta inicial, nomes), `core/config.rs` (perfis, ações). `scripts/demo/check-tab-keys.sh` (fora do gate) aperta as teclas de verdade
(`SendInput`) e confere o log de abas.

Validar no Windows real: o DPI misto (faixa, ponto e sino em 125/150/200%), o menu do "+" (`TrackPopupMenu` claro num tema escuro; talvez
precise do modo escuro do uxtheme, como o menu do sistema), os glifos Segoe Fluent das setas e do "+", pwsh/powershell de verdade com o
`-Command ". 'rusty-unix.ps1'"` e com o `rusty-init.ps1` (o script nunca rodou sem um pwsh aqui), `rconfig` e `/config`, o ícone `.ico` de
um perfil, Aero Snap com a aba arrastada para fora da faixa (não faz nada, de propósito), a contagem de handles ao fechar abas e a RAM
absoluta com 1 e 4 abas (`check-ram.ps1`).

## M8 — Splits (concluído; validar no Windows real: ver o fim da seção)

Cada aba é uma árvore de painéis (`core::layout`) e cada painel é uma sessão própria (PTY + `vt::Terminal` + seleção + rolagem +
barra). Visual calmo: divisória de 1 px na cor `border`, anel de acento de 2 px (cantos suavizados) só no painel focado e só quando
a aba tem 2 ou mais painéis, cursor oco nos outros; nada de título ou legenda por painel. Decisões visuais em `docs/DESIGN.md`
§4.7 e §6.3. Prints: `docs/screenshots/ui-splits.png`, `ui-splits-drag.png`, `ui-splits-light.png` (`scripts/demo/ui-splits.sh`).

- [x] M8.1 núcleo (`layout.rs`): `Tab::id` (estável), `Tab::pane_ids/pane_count/zoomed`, `Tabs::focus`, `tab_of`, `layout_of`,
      `toggle_zoom` (o painel focado ocupa a aba; dividir, fechar ou mudar o foco desfaz); testes novos: foco por direção numa
      árvore desigual, foco por id, id da aba, zoom, layout de aba em segundo plano, fechar dá o espaço todo ao irmão, redimensionar
      por teclado nunca passa do mínimo. Ação nova `toggle_zoom_pane` (`alt+shift+z`) com linha no esquema do rusty-config.
- [x] M8.2 painéis na janela (`window/panes.rs`, `window/tabs.rs`): o painel focado continua nos campos do `State` (`session`,
      `selection`, `sb`...) e os demais ficam em `parked`; `with_pane` troca um painel visível para dentro por um instante (pintar,
      roda, saída). `WM_PTY` por painel; painel visível sem foco repinta só as próprias linhas, o de aba em segundo plano só acende
      o ponto da aba. `relayout_panes` dá a cada painel de todas as abas o tamanho do seu retângulo e chama `ResizePseudoConsole`
      onde a grade mudou. Fechar um painel dá o espaço ao irmão, derruba a sessão (mesmos descartes do M7) e passa o foco; o último
      painel fecha a aba, a última aba fecha a janela; o filho que sai fecha o próprio painel (também sem foco). Ações: dividir
      (`split_vertical` = novo à direita, `split_horizontal` = novo embaixo, na pasta do painel focado e com o comando da aba),
      `close_pane`, `focus_*`, `resize_*`, `toggle_zoom_pane`; sem vizinho na direção (ou com um painel só) a tecla vai para o
      programa. Tamanho mínimo: 6 linhas + padding; dividir um painel pequeno demais não faz nada.
- [x] M8.3 mouse: clique foca o painel (e vale como clique nele), arrastar a divisória (zona de ±3 px, `SetCapture`, cursor
      `IDC_SIZEWE`/`IDC_SIZENS` por `WM_SETCURSOR`, divisória com toque de acento sob o ponteiro), a roda gira o painel sob o
      ponteiro (focado ou não), seleção, relatório de mouse e barra de rolagem por painel (coordenadas relativas ao painel).
- [x] M8.4 visual: divisórias e anéis só são pintados quando mudam (`panes_dirty`); arrastar apaga e redesenha só os painéis que
      mudaram de retângulo; a janela nunca é apagada (sem flicker). Decisão: **anel de foco em vez de escurecer os painéis sem foco**
      (ver o argumento em `docs/DESIGN.md` 4.7). Padding de painel = o da janela (8 px): o texto não se mexe ao dividir.
- [x] M8.5 testes e RAM: `tests/splits.rs` (janela real sob o Wine, mensagens postadas: dividir, foco, redimensionar, ampliar, fechar com
      contagem de sessões descartadas, clique e arrasto de divisória, painel cujo filho sai fecha sozinho, 4 abas x 2 painéis sobem e
      descem limpos, nenhum timer fora o do cursor), `core/layout.rs`, `main.rs` (`--split`), `core/config.rs` e o esquema.
- [x] Prints: `ui-splits.png` (editor, testes e git log em 3 painéis), `ui-splits-drag.png`, `ui-splits-light.png`.

Chaves, ações e opções novas: ação `toggle_zoom_pane` (`[keys]`, padrão `alt+shift+z`); linha de comando `--split right=<cmd>` /
`--split down=<cmd>` (repetível; vale para a última `--tab`, ou para a primeira aba), para scripts e capturas. Nenhuma chave nova de
seção; as ações de split/foco/redimensionar já existiam na config e no esquema.

Decisões:
- **Troca de campos de novo, em vez de `Vec<Pane>` em todo lugar:** teclado, mouse, clipboard e pintura continuam falando com "a"
  sessão. O custo é a troca de uns poucos `mem::replace` para pintar cada painel visível; com um painel só não há troca nenhuma.
- **Tab::id é o id do primeiro painel da aba** (os ids de painel nunca se repetem), então `TabInfo` não muda quando o painel da frente
  fecha ou o foco passa.
- **`Alt`+setas sem vizinho vão para o programa**: o atalho padrão de foco não tira o `Alt+←` do readline numa aba de um painel só.
- **Sob o Wine** (`BLOCKED.md`: `ResizePseudoConsole` = E_NOTIMPL; o console reemite o buffer e conta os bytes de cor como colunas) um
  painel redimensionado depois de nascer ou num console estreito sai bagunçado nas capturas: por isso `--split` cria os painéis já no
  tamanho final das linhas e com console largo (200 colunas), e o `play.exe` ganhou o argumento opcional `vt`.

Números (Wine; working set líquido da janela vazia do Wine; `scripts/check-ram.sh`, `scripts/check-ram-splits.sh`): **1 aba: ~5,8 MB**
(limite do gate 10 MB, inalterado); **4 abas: ~12,2 MB**; **4 abas x 2 painéis (8 sessões): ~20,6 MB** contra o limite de 25 MB do PLAN
(chave `M8-splits` de `ram-limits.txt`, medida fora do gate): cerca de 2,1 MB por sessão, painel ou aba. `rterm.exe`: 1.004.032 bytes
(limite 1.048.576; o passe de tamanho em paralelo mexe no perfil de release e no código de core/sys).

Validar no Windows real: o `ResizePseudoConsole` por painel durante o arrasto (o Wine não implementa), o cursor de redimensionar, a roda
no painel sob o ponteiro, o anel e a divisória nos 4 DPIs, `Alt+setas` chegando ao programa com um painel só, pwsh/powershell de verdade
em cada painel (cwd por OSC 7/9;9 ao dividir), vim/less/fzf num painel sem foco recebendo foco (`?1004`) ao clicar, e a RAM absoluta de
1 aba, 4 abas e 4 abas x 2 painéis (`rterm.exe --measure-ram 5000 --cmd cmd.exe --split right=cmd.exe --tab cmd.exe --split right=cmd.exe ...`
com `check-ram.ps1`).

## M6 — UI da busca (concluído; validar no Windows real: ver o fim da seção)

Caixa de busca por painel desenhada pelo Rusty (GDI), com realce das ocorrências, contagem em segundo plano e tracinhos na barra de
rolagem. Visual calmo, sem rótulos nem dicas: campo, contador, `Aa` e três ícones. Decisões visuais em `docs/DESIGN.md` §4.8. Prints:
`docs/screenshots/ui-search.png` (log de build, `3/12`), `ui-search-light.png`, `ui-search-scroll.png` (log longo, ocorrência no scrollback,
tracinhos na barra) — `scripts/demo/ui-search.sh`.

- [x] M6.1 helpers puros (`core/search.rs`, `core/chrome.rs`): `Searcher::find_overlapping` (ocorrências que tocam um intervalo, inclusive as que
      começam acima), `row_spans` (colunas realçadas de uma linha a partir de `Match`, com quebra entre linhas e largura dos caracteres largos),
      `Count` (contagem em fatias de linhas, mais antigas primeiro, teto de 999), `counter_text`, `LineEdit` (campo de uma linha com cursor e
      seleção), `search_layout`/`search_hit`/`scroll_tick`/`field_scroll` (geometria, teste de acerto, tracinhos, rolagem do campo); testes unitários.
- [x] M6.2 caixa e teclas (`platform/window/search.rs`, `render/chrome/search.rs`): estado por painel (`SearchState` viaja com o painel em `Parked`);
      ação `search` (`ctrl+shift+f`, já no esquema do rusty-config; nenhuma ação ou chave nova) abre com a última consulta selecionada; o campo
      captura as teclas só quando tem o teclado (`focus`); `Enter`/`F3`/`↓` próxima, `Shift+Enter`/`Shift+F3`/`↑` anterior, `Esc` fecha,
      `Alt+C` maiúsculas, `Ctrl+V`/`Shift+Insert` cola, `Ctrl+A`, `Shift`+setas selecionam; IME no cursor do campo (`ime.place`); I-beam sobre o campo.
- [x] M6.3 realce (`render.rs`): tinta de acento a 27% sobre o fundo da célula, atual em acento sólido com texto de contraste, seleção + ocorrência
      coexistem (atual vence); as linhas só são repintadas quando seus trechos mudam (`SearchState::drawn`, como a seleção); a vista rola até a
      atual (`scroll_to_abs_line` só se ela não estiver visível); recontagem depois de saída (com 60 ms de silêncio), de resize e de reflow.
- [x] M6.4 comportamento: reabrir mantém a consulta (selecionada); fechar limpa os realces; consulta e flag de maiúsculas por painel; mouse (botões
      disparam ao soltar, clique no campo posiciona o cursor, clique fora mantém a caixa e devolve o teclado ao terminal); tracinhos de acento na
      barra de rolagem só com a caixa aberta e a contagem completa (a barra fica visível enquanto isso).
- [x] M6.5 testes: `core/search.rs` (spans, quebra entre linhas, caracteres largos, contagem em fatias e teto, `LineEdit`), `core/chrome/tests.rs`
      (geometria, teste de acerto, tracinhos, rolagem do campo), `platform/window/search.rs` (teclas, primeira ocorrência, passos com volta,
      revelar no scrollback, linhas que mudam, quebra entre linhas, maiúsculas, resize), `render.rs` e `render/chrome/search.rs` (pixels do realce,
      da caixa, dos botões, do cursor, dos tracinhos) e `tests/search_ui.rs` (janela real sob o Wine, mensagens postadas: abrir, digitar, passos,
      rolagem até o scrollback, só as linhas que mudam são repintadas, botões e cliques, `Esc`, reabrir selecionado, uma caixa por painel, teto da
      contagem, o timer de busca sempre desarmado no fim).

Chaves, ações e opções novas: nenhuma (a ação `search` e seu atalho já existiam). `poke.exe` ganhou `key <vk>`, `type <texto>` e `seq "<cmd>;..."`.

Decisões:
- **Realce por assinatura de linha em vez de marcar linhas sujas:** as ocorrências que tocam a vista são recalculadas a cada pedido de repintura
  (dezenas de microssegundos) e viram trechos por linha; uma linha é repintada se seus trechos diferem dos desenhados. Saída nova, rolagem, resize e
  mudança da atual não precisam saber que linhas mudaram (uma ocorrência que quebra entre linhas muda a linha de cima sem ela estar suja).
- **Contagem em fatias e um só timer:** uma fatia (512 linhas por passo, 6 ms) roda na hora (o caso comum termina ali); o resto, e a recontagem depois
  de saída, roda num timer de um disparo (`TIMER_SEARCH`, 4 ms entre fatias, 60 ms de silêncio depois de saída) que só existe enquanto há contagem
  incompleta ou velha. Os tracinhos só aparecem com a contagem completa (senão cada fatia repintaria a tela).
- **Tracinhos fora do desenho das linhas:** a ocorrência atual mudando de tracinho não repinta a tela (a trilha é apagada e redesenhada inteira a cada
  quadro enquanto há tracinhos); com o ponteiro na barra (variante larga, que cobre 2 px do texto) qualquer mudança repinta as linhas.
- **Cursor da caixa não pisca:** nenhum timer ocioso; `focus` (teclado na caixa) é separado de `open` (caixa visível), por isso clicar fora mantém a
  caixa e devolve o teclado ao terminal.
- **Sem copiar/recortar nem palavras:** o pedido só tinha `Ctrl+V`; `Ctrl+C`/`Ctrl+X`/`Ctrl+setas` ficaram de fora (sobraram do corte feito quando o `.exe`
  estava a 4 KB do limite; com o passe de tamanho há folga para recolocá-los). `LineEdit` guarda `Vec<char>`: mais simples e menor que `String` com deslocamentos em bytes.
- **Lacunas:** na tela alternativa só as linhas da própria tela são realçadas e o scrollback da tela principal entra na contagem mas não pode ser
  mostrado; a contagem passa de 999 só como `999+` e os tracinhos cobrem as primeiras 999 ocorrências; o campo não seleciona com o mouse (arrastar).

Números: a busca custou ~39 KB no `.exe` (motor `Searcher`, `Count`, `LineEdit`, a caixa e o realce); com o passe de tamanho (`SZ.7` incluído)
`rterm.exe` = 919.552 bytes (limite 1.048.576).

Validar no Windows real: IME (composição no cursor do campo, `Esc`/`Enter` durante a composição), `Alt+C` (o `Alt` solto depois do atalho não pode
abrir o menu do sistema), `Ctrl+V` com texto de várias linhas, Segoe Fluent Icons nos botões, a caixa nos 4 DPIs e em painéis estreitos, o desempenho da
contagem num scrollback de 100 mil linhas e a recontagem durante saída contínua (`cat` de um arquivo grande com a caixa aberta).

## M10b — fallback de fonte (concluído; validar fontes Segoe, Yu Gothic, Nerd Fonts e emoji no Windows real)

Caracteres que a fonte configurada não tem (CJK, `❯ ⇡ ⇣ ✓ ✗ ★ ≡`, ícones Nerd Font, emoji) saem de outra fonte, pedida só quando o
caractere aparece, em vez de caixa (tofu) ou do vínculo de fontes que o GDI decide sozinho. Captura: `docs/screenshots/ui-fallback.png`
(`scripts/demo/fallback-shots.sh`: fonte primária Liberation Mono, que não tem CJK nem esses símbolos; todos os glifos vêm do fallback).

**Arquivos.** `core/fallback.rs` (parte pura: classe de script, cadeia embutida, `ChoiceCache`, geometria do encaixe, nomes de Nerd Font),
`platform/fonts.rs` (`Fallback`: consultas ao GDI, fontes por família, `place`), `sys/gdi32.rs` (`GetGlyphIndicesW`, `GetCharABCWidthsW`,
`EnumFontFamiliesExW`, `ENUMLOGFONTEXW`, `ABC`), `platform/render.rs` (`layout_text` separa as células, `paint_fallback` desenha),
`tests/fallback_render.rs` (7 testes sob o Wine) e `scripts/demo/fallback-shots.sh`. Chaves novas: nenhuma; a lista `[font] fallback`
(que já servia para a fonte primária ausente) agora também vale, primeiro, para os glifos que faltam (texto da descrição em
`core/settings/schema.rs`, `config.rs` e `config.example.ini` atualizado; os goldens de `rusty-config` não mudaram).

**Detecção.** Para cada caractere a partir de U+00A0, na primeira vez que aparece: `GetGlyphIndicesW(..., GGI_MARK_NONEXISTING_GLYPHS)` na
fonte primária regular (índice 0xFFFF = falta). ASCII e controles C1 nunca consultam nada. A consulta usa um DC de memória próprio
(`Fallback::dc`), então a seleção de fonte do renderizador não é tocada. O resultado (`Primary`, `Nowhere` ou `Face(n)`) fica num
`ChoiceCache`: um byte por caractere em páginas de 256 caracteres, alocadas só para as páginas vistas e guardadas ordenadas (acesso
quente por um índice da última página). Um cluster (base + marcas) decide pela base; espaços fora do ASCII (U+3000...) viram célula em
branco; seletores de variação, ZWJ/ZWSP e marcas bidirecionais não vão para a fonte de fallback (viram caixa em fontes sem eles).

**Cadeia.** Em ordem, a primeira família instalada que tem o glifo: (1) a lista `[font] fallback`, só para o plano básico; (2) para
uso privado (U+E000–F8FF, U+F0000+), as Nerd Fonts instaladas, achadas uma vez por `EnumFontFamiliesExW` (nomes com "Nerd Font" ou
terminados em " NF"/" NFM"/" NFP", variantes Mono primeiro, no máximo 4), só quando um caractere de uso privado aparece pela primeira vez;
(3) a cadeia embutida da classe: símbolos -> Segoe UI Symbol, Segoe UI, Arial Unicode MS, MS Gothic, Yu Gothic UI; uso privado ->
Segoe Fluent Icons, Segoe MDL2 Assets, Segoe UI Symbol; emoji -> Segoe UI Emoji, Segoe UI Symbol, Arial Unicode MS; CJK -> Yu Gothic UI,
Microsoft YaHei UI, Malgun Gothic, MS Gothic, Segoe UI Symbol, Arial Unicode MS; outros -> Segoe UI, Arial Unicode MS, Segoe UI Symbol.
Uma família só conta se `GetTextFaceW` confirma o nome pedido (o mapeador do GDI substitui em silêncio); inexistentes ficam marcadas e
não são tentadas de novo. Se nenhuma serve, vale a primária (a caixa dela, como antes). Os glifos nativos (caixa, blocos, Braille,
sextantes, Powerline) continuam com precedência.

**Desenho.** As fontes de fallback nascem na primeira necessidade, na altura em em-pixels da primária (mesma escala de DPI, negrito e
itálico como a célula pede). `fit_height` reduz a fonte inteira se a caixa de linha dela passar de 1/8 da altura da célula acima da
ascendência ou abaixo da descendência da primária; as linhas de base são alinhadas (`dy = ascent_primária - ascent_fallback`). Por glifo,
`GetCharABCWidthsW` (ou `GetTextExtentPoint32W` para pares substitutos e fontes sem ABC) dá o avanço e a tinta: se a tinta é mais larga que a
caixa (1 ou 2 células, conforme `width.rs`), a fonte é refeita menor (`fit_width`, mais passos de 1 px por causa do hinting; no máximo 16
tamanhos extras por família) e a origem é calculada para centralizar o avanço sem deixar a tinta sair (`glyph_offset`). Células seguidas
com a mesma fonte e a mesma linha de base saem num único `ExtTextOutW` (`ETO_OPAQUE | ETO_CLIPPED`, retângulo das células, `lpDx`
ajustado para que cada glifo caia centralizado), então um prompt ou um `ls` com nomes CJK custa um desenho por trecho, não por célula; o
recorte garante que nada invade a célula vizinha nem a linha de cima ou de baixo. O cursor de bloco refaz o glifo com as cores invertidas
pelo mesmo caminho.

**Limites assumidos.**
- **Emoji sem cor.** O GDI desenha os contornos monocromáticos de Segoe UI Emoji; emoji colorido exige DirectWrite (proibido pelo projeto).
- **Planos suplementares (emoji, CJK Ext. B, ícones Nerd Font U+F0000+).** `GetGlyphIndicesW` só olha unidades UTF-16, então não dá para
  saber se uma fonte tem um glifo fora do plano básico: esses caracteres usam a primeira família instalada da classe (e as Nerd Fonts
  para uso privado), sem checagem, e nunca a lista do usuário; a fonte primária também é presumida sem eles. Usar `ScriptGetCMap`
  (usp10) resolveria, mas foge de "só GDI"; fica como evolução se faltar na prática.
- **Ícones de uso privado sem Nerd Font:** as fontes Segoe de ícones ocupam U+E700+ e aparecem em lugares que os programas esperam de
  Nerd Fonts (ícone errado em vez de caixa); sem Nerd Font instalada, é isso ou tofu. Trocar a ordem é uma linha em `builtin_chain`.
- A cobertura é medida na fonte regular; negrito/itálico da primária com cobertura diferente não são consultados.
- Famílias com nome localizado diferente do pedido (a checagem compara o nome que o GDI devolve) são ignoradas, como já acontece com a primária.

**Números.**
- `rterm.exe`: 919.552 -> 940.032 bytes (+20.480; 918 KiB, acima do aviso de 900 KiB, folga de 108 KiB até o limite duro). A parte pura
  e os testes não entram no `.exe`; o grosso é `layout_text`, `paint_fallback` e `Fallback` (busca na cadeia, strings e vetores). Se for
  preciso recuperar espaço, o passe de tamanho já tem candidatos (`PROGRESS.md`, "Passe de tamanho do binário").
- RAM ociosa (`scripts/check-ram.sh`, três pares de execuções alternadas sob o Wine, antes/depois): líquida 5.928/5.872/5.720 KB contra
  5.748/5.836/5.916 KB, private 10.876-10.880 KB contra 10.792-10.796 KB: indistinguível (o limite é 10.240 KB líquidos). Nada é criado
  antes do primeiro caractere fora do ASCII: o DC de consulta, uma tabela vazia e três vetores vazios. Em uso: 256 bytes por página
  de caracteres vista (uma tela CJK cheia usa algumas dezenas de páginas, ~10 KB), 1 `HFONT` por família e estilo usados mais os
  tamanhos reduzidos (limite de 16 por família).
- Custo de desenho sob o Wine (release, 120x30, tela inteira): ASCII 0,49 ms; CJK + símbolos
  1,7 ms por quadro (média de 20 quadros; o primeiro, com a criação das fontes e as consultas: 4,2 ms). Não é número do Windows.

**Testes.** `core/fallback.rs`: classes, cadeias (ordem e sem repetição), cache (todos os tipos de resposta, páginas, limpeza), encaixe de
altura e largura, centralização com a tinta dentro da caixa, nomes de Nerd Font. `platform/fonts.rs`: `LOGFONT`, caracteres que não
chegam à fonte de fallback, resposta lembrada e `U+FFFF` como `Nowhere`, família inexistente nunca escolhida. `tests/fallback_render.rs`
(Wine; escolhe entre Liberation/Courier New, DejaVu/Segoe UI Symbol e WenQuanYi/IPAGothic/MS Gothic/Yu Gothic o que estiver instalado e
avisa quando falta alguma): a célula de `❯ ✓ 中` não é a caixa da primária (que é igual para qualquer caractere ausente, a referência é
`U+FFFF`), nenhum pixel fora das células dos glifos em 96/144/192 DPI com fonte monoespaçada e com uma proporcional mais larga, glifos
largos reduzidos (mesma proporção, não cortados; derrubei o encolhimento de propósito e o teste falhou), lote de células igual ao
desenho célula a célula, ASCII e glifos conhecidos pixel a pixel iguais com e sem lista, negrito/itálico, vídeo inverso, cursor de
bloco, `U+3000` em branco. Derrubei também o `ETO_CLIPPED` e o encolhimento juntos para conferir que os testes de limite pegam o problema.

**Validar no Windows real:** a cadeia embutida de verdade (Segoe UI Symbol para `❯ ⇡ ⇣ ✓ ✗ ★ ≡`, Segoe Fluent Icons/MDL2 em uso privado,
Segoe UI Emoji monocromático, Yu Gothic UI / Microsoft YaHei UI / Malgun Gothic / MS Gothic para japonês, chinês e coreano), a escolha
de Nerd Fonts com "Mono" e "Propo" instaladas (e o nome curto "NF"), Cascadia Mono como primária (cobertura de Powerline e símbolos),
emoji (plano suplementar presumido: confirmar que Segoe UI Emoji está instalada e que o recorte não corta o glifo), `[font] fallback`
com uma família localizada, DPI 125/150/200 % (altura e encolhimento por glifo), e `GetTextFaceW` devolvendo exatamente o nome pedido
para cada família da cadeia (famílias que o mapeador renomeia são ignoradas).

## M10a — integração com o shell na janela e links

Liga à janela o que o núcleo já sabia (OSC 133, OSC 9/777, OSC 8, URLs): navegação entre prompts, saída do último comando, tracinhos de
status na barra de rolagem, alertas de comando longo e links clicáveis. Visual e regras em `docs/DESIGN.md` §4.10. Código: `core/shellui.rs` (tudo
que é decisão, puro e testado), `platform/window/shellint.rs` (prompts, saída, alertas), `platform/window/links.rs` (hover, sublinhado, clique),
`platform/window/scrollbar.rs` (tracinhos), `sys/shell32.rs` (`ShellExecuteW` carregado na hora do clique). Prints: `docs/screenshots/ui-marks.png`
(barra com tracinhos neutros e vermelhos, vista num prompt) e `ui-link-hover.png` (Ctrl sobre uma URL) — `scripts/demo/ui-marks.sh`.

- [x] M10.1 ações `scroll_to_prev_prompt` / `scroll_to_next_prompt` (`ctrl+shift+up/down`, sem conflito: as setas com `alt+shift` são do redimensionar),
      `copy_last_output` (`ctrl+shift+o`), `select_last_output` (sem atalho), cada uma com linha no esquema do rusty-config; seção `[shell_integration]`.
- [x] M10.2 tracinhos na barra (`command_ticks` / `grid_ticks`, `Renderer::paint_scrollbar`), `marks = false` desliga.
- [x] M10.3 alertas: `ShellWatch` (pareia `command_started`/`command_finished` por `seq`, carimbo na chegada de cada pedaço) dentro do `Session`, decisão em
      `alert_for`, `FlashWindowEx`, bolinha vermelha (`TabInfo::failed`, `StripView::failed`). OSC 9 e OSC 777 entram igual (sem limite de tempo).
- [x] M10.4 links: OSC 8 (`hyperlink_span`), URLs (`url_at`), `path:linha:col` (`path_at`, só com `editor` configurado e arquivo existente), hover com Ctrl,
      mão, sublinhado, Ctrl+clique; `LinkState` por painel em `Parked`.
- [ ] M10.5 triple-click num prompt selecionar só o comando: **não feito.** As marcas não guardam coluna (lacuna já anotada no núcleo), então não há como saber onde
      termina o prompt sem mexer no `core/grid/marks.rs`; ficou fora para não complicar a seleção.
- [x] M10.6 testes (abaixo). M10.7 prints. M10.8 esta seção.

Chaves, ações e opções novas:

| Seção / lista | Chave | Tipo | Padrão |
| --- | --- | --- | --- |
| `[keys]` | `scroll_to_prev_prompt` | ação | `ctrl+shift+up` |
| `[keys]` | `scroll_to_next_prompt` | ação | `ctrl+shift+down` |
| `[keys]` | `copy_last_output` | ação | `ctrl+shift+o` |
| `[keys]` | `select_last_output` | ação | (nenhum) |
| `[shell_integration]` | `marks` | bool | `true` |
| `[shell_integration]` | `notify_after_secs` | inteiro 0–86400 (0 desliga) | `10` |
| `[shell_integration]` | `editor` | texto (`{path}`, `{line}`, `{col}`; vazio desliga) | `""` |

Decisões:
- **Pontos de entrada de teste (`RTERM_FEED=1`, `RTERM_OPEN_LOG=1`):** o conhost do Wine 9 descarta e muda de lugar as sequências OSC (medido: de
  `A B C D` por comando só chegavam alguns `D` e o último `B`, em linhas deslocadas), então um filho real não consegue imprimir marcas de forma confiável
  sob o Wine. Com `RTERM_FEED=1` a janela aceita `WM_COPYDATA` (`dwData` = aba de 1 a N, 0 = a ativa) e alimenta o painel como se o programa tivesse
  escrito; sem a variável a mensagem é ignorada. `poke.exe feed` usa isso nos prints. Com `RTERM_OPEN_LOG=1` o clique num link só registra
  `rterm: open url: ...` em vez de abrir (os testes nunca lançam navegador nem editor). Ambos funcionam em qualquer build.
- **Alerta decidido em `alert_for`:** nada se a janela tem foco e a aba está na frente; senão, comando ≥ `notify_after_secs` (ou notificação) pisca o
  botão se a janela está sem foco e acende a bolinha se a aba está atrás. A espera entre `C` e `D` sobrevive ao esvaziar a fila (`ShellWatch::take`).
- **Underline sobreposto, não no desenho do texto:** `Renderer::underline_cells` pinta depois das linhas (o caminho de texto/fontes não foi tocado) e uma linha é
  repintada quando seu trecho difere do desenhado (mesma ideia da seleção e da busca); a recomputação roda no `invalidate_dirty`, então saída e
  rolagem movem o link sem timer. Ctrl vem do `MK_CONTROL` da mensagem do mouse e das mensagens da tecla Ctrl.
- **`file:`**: só máquina vazia ou `localhost` (o nome do computador do `ls --hyperlink` não é aceito ainda), caminho tem que existir e não ser programa.
  O editor de `path:linha:col` não passa por shell; caminhos relativos usam a pasta do OSC 7.
- Tamanho: o M10a custou ~42 KB no `.exe` (919.552 → 962.048 bytes; `shell32`, `path_at`, links e alertas); depois do rebase no M10b (fallback de fonte)
  `rterm.exe` = 981.504 bytes (limite 1.048.576, sobram ~66 KB).

Testes: `core/shellui/tests.rs` (esquemas, `file:` e programas, espaços/controles/aspas, `path:linha:col`, comando do editor com caminhos hostis, tracinhos,
`ShellWatch`, `alert_for`), `core/selection/tests.rs` (`path_at`), `core/config.rs` e `platform/keyboard/tests.rs` (seção, ações, atalhos), `render/chrome.rs`
(pixels dos tracinhos e da bolinha vermelha), `window/links.rs` (linhas repintadas) e `tests/shell_ui.rs` na janela real sob o Wine: prompts (andar, parar,
voltar à tela viva), cópia da última saída pela área de transferência, tracinhos (`n=3 failed=1`, e nenhum com `marks = false`), alertas (bolinha vermelha, flash só
sem foco e uma vez, parar ao ganhar foco, OSC 9/777, limite, desligado), links (URL, `www.`, OSC 8, `file:` existente/inexistente/programa, outros esquemas, `path:linha:col`
com editor, Ctrl solto tira o hover, sem Ctrl o clique é normal).

Validar no Windows real: `FlashWindowEx` de verdade (botão laranja na barra, parar ao ativar), o `ShellExecuteW` de `http`, `mailto` e `file:`, `IDC_HAND` na tela, Ctrl+clique com um
programa que usa o mouse (Ctrl+Shift), `editor = "code -g {path}:{line}:{col}"`, marcas OSC 133 chegando pelo ConPTY real (versões antigas do conhost as descartam), e os
tracinhos nos 4 DPIs.

## M12 — robustez (estresse)

Testes de estresse do núcleo e da janela, com sementes fixas, para o "sem bugs" do pedido do usuário: `tests/stress_core.rs`
(28 testes, nativo e sob o Wine no gate), `tests/stress_window.rs` (14 testes + o filho auxiliar `__stress_child` + 2 `#[ignore = "BUG: ..."]`, janela real
sob o Wine no gate com tamanhos pequenos) e `scripts/stress.sh` (os mesmos testes em tamanho cheio, mais o núcleo em release, os bugs
pendentes e a inundação contra o `rterm.exe` de release). Os números saem com `eprintln!` (rodar com `--nocapture`).

**O que cobre (núcleo, `stress_core.rs`)**
- Linhas longas sem `\n`: 1 MiB de `x` (13 108 linhas visuais, histórico no limite, seleção de tudo = uma linha lógica sem quebra, reflow
  para 1, 2, 7, 300, 2000 colunas), 200 000 caracteres com reflow que conserva o texto, e linhas de 1 MiB de largos / combinantes / ZWJ /
  indicadores regionais / espaços / C0.
- 10^6 linhas pelo scrollback com o limite mudando (0, 1, 3, 5, 100, 10 000, 50 000, 200 000, 10^6) e a vista rolada para trás; a memória
  do histórico acompanha o limite (300 000 linhas: 1,7 MiB; limite 100: 23 KiB).
- Tela alternativa em tempestade (`?1049`, `?47`, `?1047`, com resize, `3J`, `S`/`T`, `r`): nada entra no scrollback; 50 000 linhas na alt: 0 B.
- Bytes inválidos: cada byte (0..=255) depois de 23 prefixos (ESC, CSI, OSC, DCS, APC, PM, SOS, `ESC (`, UTF-8 cortado...) e 4 sufixos, com
  o fluxo cortado em todos os pontos (23 552 combinações x cortes: mesma tela do fluxo inteiro); todos os 65 536 pares; todos os triplos de
  39 bytes "que importam" (líderes, bordas, C1); 19 codificações ruins famosas; UTF-8 cortado em blocos de 1 a 64 bytes.
- CSI com 500 000 parâmetros (`1;`), 200 000 `38:2:...`, 2 milhões de dígitos e 1 milhão de intermediários, para 12 finais: o parser volta ao
  estado inicial e a memória não se mexe (0 KiB). OSC de 10 MiB para 17 números e 3 terminadores: pico 2 MiB (teto de 1 MiB do parser + cópia).
  DCS/APC/PM/SOS (inclusive o formato `\x90`...) de 4 MiB com 7 finais: pico 44 KiB. Consultas (DSR, DA, XTVERSION, DECRQSS, `?u`...):
  amplificação ≤ 3,2x (DA1: 3 bytes -> 9,6 bytes).
- Resize em tempestade com saída, reflow em fatias, rolagem, seleção (4 modos), busca (8 consultas, `Count` até o teto) em cada passo:
  1x1, 1x500, 2000x1, 2000x500, 40x100... 3 sementes x 110 passos (pico 17 a 31 MiB, quase tudo é a grade 2000x500); 200 resizes seguidos
  (o mais lento 39 a 52 ms em debug, em 2000x500 não, na faixa 20 a 200 colunas).
- Marcas OSC 133 (30 000 passos aleatórios com `2J`, `3J`, `L`/`M`, `S`/`T`, `?1049`, `RIS`, limites do scrollback, resize, navegação de prompts)
  e 100 000 prompts: tabela de marcas no teto (`MAX_MARKS`), filas do host ≤ 64, memória 1 MiB.
- Vazamento: 12 rodadas de 150 000 tokens que criam estilos, clusters e links o mais rápido possível (heap plano em 1,2 a 3,8 MiB), 24 MiB
  de bytes aleatórios (0,9 -> 0,7 MiB), 50 terminais abertos e fechados (0 B retidos), `ShellWatch` com 2 000 comandos+notificações x 50 (460 KiB).

**O que cobre (janela, `stress_window.rs`; executável de debug sob o Wine 9)**
- Inundação por `WM_COPYDATA` (blocos de 512 KiB, o mais rápido que a janela aceita) com digitação: 83 MiB em 6 s (~14 MiB/s no debug),
  `SendMessage(WM_NULL)` p50 14 ms / p95 19 ms / máx 62 ms, caractere digitado até o log de entrada p50 1,2 ms / máx 37 ms, memória plana
  depois do histórico encher. Filhos que inundam o console (aba ativa e aba de fundo): ping p50 0,25 ms, máx 19 a 79 ms.
- 60 `SetWindowPos` aleatórios (de 100x80 a 1270x790) com 46 MiB entrando + `WM_SIZE` cru 0x0, 1x1, 0x300, 8000x2000 + minimizar/maximizar/restaurar:
  resize p50 52 ms, p95 76 ms, máx 82 ms; os timers acabam todos desarmados.
- Abas e splits em laço: 20 abas x 2 rodadas + 2 abas divididas até caber (4 painéis) por rodada; 56 sessões criadas = 57 descartadas (contador
  `dropped=`), processos filho 22 no pico -> 1, **threads 4 -> 4, descritores 25 -> 25, bytes privados +2,5 MB** (Linux lado do Wine, ver abaixo).
- Filhos mortos por `TerminateProcess` (Toolhelp, um executável por aba): aba de fundo, aba de fundo inundando, painel de aba de fundo, aba ativa,
  último filho (a janela termina com sucesso) e aba ativa morrendo no meio de inundação + resize.
- Tempestades: 500 `^C` (`WM_CHAR` 0x03) com saída entrando (sob o Wine o conhost mata os filhos; janela viva ou fechada com sucesso, sem pânico);
  400 pares de foco com `?1004` (~1 900 mensagens postadas, a janela leva ~0,9 s para vencer a fila; o timer do cursor é armado/morto em par e o último evento é `KillTimer`; atenção: mensagens postadas só são tratadas depois das enviadas, então um `SendMessage` de teste NÃO prova que a fila esvaziou: o teste digita um caractere e espera o log de entrada); 20 `WM_DPICHANGED` com retângulo
  sugerido escrito no espaço da janela (`VirtualAllocEx`), DPIs 96 a 384, e 12 DPIs absurdos (0, 1, 2, 7, 24, 600, 1000, 4000, 65535) + retângulos
  vazio e invertido: nenhum derruba.
- Colar 5 MiB (com e sem colagem entre colchetes), busca aberta durante 38 MiB de inundação (ping p50 61 ms, máx 122 ms, contagem em fatias, timers
  em dia), 14 reescritas do config alternando válido/inválido (8 recargas, 3 rejeitadas, termina no último válido, nenhum timer) e o "macaco":
  4 000 mensagens aleatórias (mouse com coordenadas absurdas, 256 teclas virtuais, `WM_CHAR` com meios substitutos, foco, captura, timers que
  ninguém armou, `WM_SIZE`, IME) + saída aleatória com escapes em painéis que existem e que não existem; memória +16 a 31 MB, sem pânico.

**Números em release** (`scripts/stress.sh nucleo` e `release`): núcleo: 24 MiB de bytes aleatórios em 1,1 s, 200 resizes seguidos com o mais lento em 4,2 ms,
3 tempestades de resize em 2,1 s, os 28 testes em 12,8 s. Janela (`rterm.exe` de release, Wine, `RTERM_STRESS_FULL=1`): inundação de `WM_COPYDATA` com digitação por 30 s =
**2 516 MiB processados (~84 MiB/s)**, `SendMessage(WM_NULL)` p50 2,7 ms / p95 4,2 ms / **máx 7,0 ms**, caractere digitado até o log de entrada p50 1,0 ms / máx 6,9 ms,
memória privada plana (11 340 KB aos 2 s, 11 392 KB no fim).

**Bugs achados**
- *Corrigidos no núcleo (cada um com teste de regressão)*:
  1. **Tabela de hyperlinks cheia para sempre** (`grid.rs` `intern_link`): os 4096 ids nunca eram liberados; depois de 4096 links (`ls --hyperlink` numa
     pasta grande, `git log` com links) todo OSC 8 novo virava texto sem link até o fim da sessão. Agora a coleta de lixo de estilos também compacta a tabela
     (estilos vivos, caneta e canetas salvas por DECSC mantêm os seus; ids renumerados), com limite de 2048 e recuo exponencial quando a tabela está cheia de links vivos.
     Testes: `handler::dead_hyperlinks_are_recycled_and_live_ones_keep_their_targets`, `an_open_link_survives_compactions_in_the_pen`,
     `a_table_full_of_live_links_does_not_collect_on_every_sequence`.
  2. **URI de OSC 8 sem limite** (`handler.rs` `set_hyperlink`): 64 links de 900 KiB seguravam 57,6 MiB (4096 x 1 MiB = 4 GB possíveis). Alvo acima de 8192 bytes
     não vira link (o texto sai igual), `id=` cortado em 256. Teste: `overlong_hyperlink_targets_are_not_links`.
  3. **ST em UTF-8 (U+009C) não terminava string nenhuma** (`parser.rs`): `U+009D`, `U+0090`, `U+0098`, `U+009E`, `U+009F` abriam OSC/DCS/SOS/PM/APC mas só `ESC \`, BEL,
     CAN e SUB fechavam, então um texto com um desses (arquivo binário, Latin-1 mal lido) engolia o resto do fluxo. Agora `C2 9C` termina qualquer string.
     Testes: `utf8_st_ends_every_kind_of_string`, `utf8_st_dispatches_the_osc_without_its_lead_byte`, `a_stale_c2_does_not_end_the_next_string`.
  4. **OSC de separadores = lista de 1 milhão de fatias** (`parser.rs` `dispatch_osc`): 1 MiB de `;` custava 18 MiB transitórios por sequência (16x) e ~0,4 s em debug.
     O OSC passa a ser dividido em no máximo 64 partes (a última guarda o resto com os `;`, os tratadores já juntam o que sobra). Teste: `an_osc_is_split_into_a_bounded_number_of_parts`.
  5. Histórico que encolhe não devolvia o bookkeeping (`scrollback.rs` `set_limit`): 300 000 linhas -> limite 100 deixavam 215 KiB (fila de 2 400 blocos); agora 23 KiB.
     Teste: `a_shrinking_limit_gives_the_bookkeeping_back`.
- *Pendentes na plataforma (não corrigidos; `#[ignore = "BUG: ..."]` que falha ao ser reativado)*:
  1. `src/platform/window.rs:803` `on_dpi_changed`: `*(lparam as *const Rect)` sem checar nulo — qualquer processo pode postar `WM_DPICHANGED` com `lParam = 0` e o
     rterm morre (debug: "null pointer dereference occurred" e abort; release: violação de acesso). Sugestão: `if lparam == 0 { return Outcome::default() }` (e ignorar `dpi == 0`).
     Teste: `a_dpi_change_message_without_its_rectangle_does_not_crash_the_window`.
  2. `src/platform/window/clip.rs:102` `paste` -> `src/platform/pty.rs:447` `write_input`: colar 5 MiB faz um `WriteFile` síncrono no thread da interface; a digitação
     seguinte espera 8,1 s e 4,2 s (debug, Wine; no Windows real depende da velocidade do conhost, mas o thread da interface nunca deveria esperar o filho).
     Sugestão: um thread escritor por sessão (fila de bytes, `core::chan`) para a entrada do PTY, mantendo a ordem teclas/colagem.
     Teste: `pasting_five_megabytes_leaves_the_window_deaf_for_less_than_a_second`.
  3. Sem rede de segurança contra pânico: nenhum `catch_unwind` na janela (o HANDOFF previa), e `panic = "abort"` em release; qualquer pânico futuro no thread da interface
     derruba todas as abas (o log de debug mostra "thread caused non-unwinding panic. aborting"). Não há teste: fica como recomendação.

**Limitações do Wine** (`BLOCKED.md`, entrada [M12]): `GetGuiResources` e `GetProcessHandleCount` devolvem 0 (o teste usa os números quando são > 0 e, sob Wine, threads/descritores
em `Z:\proc` + bytes privados + processos filho); filhos que escrevem no console não inundam de verdade (a inundação vem do `WM_COPYDATA`); Ctrl+C mata o filho; `GetProcessTimes` parado.
Objetos GDI/USER de verdade só no Windows real (`cargo test --test stress_window opening_and_closing`).

**Gate**: o núcleo roda ~45 s (debug, 4 threads) em cada alvo (a memória só é medida fora do Windows: a biblioteca instala o alocador próprio de `sys/alloc.rs` lá e o binário de teste não pode ter dois); a janela ~110 s sob o Wine (cada teste 4 a 15 s). `scripts/stress.sh` roda tudo em tamanho cheio.

## Imagens inline na plataforma (GDI)

Desenho dos placements do núcleo (`core/graphics`) com GDI, em `src/platform/render/images.rs`:

- Cada placement visível é escalado **uma vez** para o tamanho em pixels (`scaled_bgra`, premultiplicado) e guardado num DIB section; o desenho usa `AlphaBlend` de `msimg32.dll`, carregado em tempo de execução (`src/sys/msimg32.rs`; sem a exportação, nenhuma imagem é desenhada e o resto segue). Cache limitado a 64 MiB de pixels, o menos usado sai primeiro; cópias de placements que saíram da grade são liberadas ao redesenhar a grade, e as de lojas descartadas (painel ou aba fechados) em `reap_images`, no pintar.
- Por linha: z < 0 vai **sob o texto** (a linha recebe o fundo, depois a imagem, depois o texto; as células com o fundo comum são desenhadas sem fundo, `SetBkMode(TRANSPARENT)`, para a imagem aparecer; células com outra cor de fundo a cobrem, como no kitty). z >= 0 vai **sobre** o texto. Tudo recortado às células da linha, então painéis (splits, abas) e o padding não recebem desenho alheio.
- Sem imagens: nenhuma alocação (o DC e o cache nascem vazios). Tamanho do `.exe`: 892 928 -> 927 232 bytes (+34 304, +3,8%; `check-size` avisa acima de 900 KiB, o limite de 1 MiB segue).
- Tamanho da célula: o núcleo recebe `set_cell_pixels` em `apply_pane_geometry` (todos os painéis, os estacionados também), então `CSI 14 t` / `CSI 16 t` e os placements usam a célula real. Em `--screenshot` o renderer é criado antes da sessão.
- `--screenshot` aceita `RTERM_SCREENSHOT_FEED=<arquivo>`: os bytes do arquivo entram no terminal antes da captura (o conhost do Wine não repassa APC/DCS de forma confiável, então é assim que as imagens entram nos testes e nas capturas; mesmo caminho de render).
- Testes: `tests/screenshot.rs` (kitty PNG sobre o texto, kitty PNG sob o texto com texto por cima, sixel; PNG escrito à mão em `tests/support/png.rs`), `tests/window_images.rs` (as mesmas imagens na janela real, lidas de volta do DC da janela: o caminho da superfície de janela, não o DIB), `tests/stress_window.rs` (`images_in_tabs_that_open_and_close_in_a_loop_give_their_copies_back`: abas com imagens que abrem e fecham; GDI/USER/handles conferidos quando o sistema os informa), e testes unitários do recorte. Conferido: trocar a condição do fundo transparente faz `screenshot_draws_kitty_images...` falhar em "the image under the text shows through empty cells".
- Capturas: `docs/screenshots/ui-images-kitty.png` e `ui-images-sixel.png` (`--screenshot` com o feed; a imagem do sixel usa P2=1, fundo transparente).
- Pendências: validar no Windows real (sobreposição com a sombra do DWM, DPI misto, `AlphaBlend` com o driver de vídeo real); o cursor de bloco é desenhado antes das imagens com z >= 0 (uma imagem sobre o cursor o esconde); os glifos desenhados pelo próprio Rusty (caixas, blocos) são retângulos da cor misturada entre fundo e texto, sem alfa; sobre uma imagem sob o texto as bordas antialiasadas desses glifos ficam com a cor do fundo do tema.

## Paridade Windows (scripts PowerShell, log de falhas, roteiro de validação)

Objetivo: o gate e os benchmarks do Windows nativo fazem **os mesmos passos, limiares e saídas** que os `.sh` (Linux + Wine), para
que a primeira sessão num Windows real só precise rodar `.\verify.ps1` e `.\scripts\bench.ps1`. Nada daqui roda neste container
(sem `pwsh`): a garantia é estática (`scripts/check-ps1-parity.sh`, abaixo) e o roteiro manual é `docs/WINDOWS-CHECKLIST.md`.

**Scripts (Windows PowerShell 5.1 e pwsh 7: sem ternário, `??`, `&&`/`||`; só ASCII; `$ErrorActionPreference = 'Stop'`; `$LASTEXITCODE`
conferido; `exit` explícito no fim)**
- `scripts/lib.ps1` (equivalente de `lib.sh`): milestone atual, limite de `ram-limits.txt`, pasta de release (`RTERM_TARGET` escolhe o alvo do
  cargo, ex. `x86_64-pc-windows-gnu`; padrão `target\release`), `Invoke-Rterm` (stdout/stderr de um `.exe` GUI por redirecionamento do
  `Start-Process`), estatísticas (mediana/p95 com os mesmos índices dos `awk`) e `Invoke-Step`/`Invoke-Logged` (log por passo em
  `target\verify-logs\`, `PASS`/`FAIL` e a cauda do log, como o `step` do `verify.sh`; stderr de programa nativo não derruba o passo no 5.1).
- `verify.ps1` (+ o da raiz, que repassa os argumentos): `build-release` (`cargo build --release --workspace`), `test`, `clippy`
  (`--workspace --all-targets -- -D warnings`), `fmt`, `check-deps`, `check-ram`, `check-size`, `install-check` (Python, se houver; senão `SKIP`
  com aviso) e `check-core-purity` (mesmo padrão `unsafe|windows|win32` + `#![forbid(unsafe_code)]`). Os passos só de Linux
  (`build-native`, `test-native`, `clippy-native`: o duplicado do host, e `check-ps1-parity`) não existem aqui, porque o alvo nativo **é** o Windows.
- `check-ram.ps1`: working set **absoluto** contra `ram-limits.txt` (sem o desconto da "janela vazia do Wine") e a mesma regra de **+10 %**
  contra a última linha com Ambiente `windows` do `BENCHMARKS.md` (working set e private; só no cenário padrão `--measure-ram 2000`). Sem linha
  `windows` ainda, só o limite vale; a primeira `bench.ps1` num Windows real cria a referência. `check-ram-splits.ps1` (4 abas x 2 painéis, chave
  `M8-splits` de 25 600 KB), `check-size.ps1` (falha em 1 048 576, aviso em 921 600; `rusty-utils.exe` 1 572 864), `check-deps.ps1` (agora
  também lê `utils/Cargo.toml`, como o `.sh`).
- `bench.ps1` (linha `windows` no `BENCHMARKS.md`, mesmas colunas) + `bench-startup.ps1`, `bench-idle.ps1`, `bench-flood.ps1`,
  `bench-latency.ps1` (a parte de latência do `bench.sh`/`keyecho.sh`: `keyecho.exe` + `keyinject.exe` compilados com o `rustc` do host a partir
  de `scripts/demo/`, `SendInput` na janela em primeiro plano) e `stress.ps1` (`nucleo|janela|bugs|release|tudo`).
- Diferenças que o Windows impõe: `FLOOD_KEYS='0'` desliga o teclado do `bench-flood` (o Windows não guarda variável de ambiente vazia; no `.sh`
  é `FLOOD_KEYS=`); `install-check` pode ser pulado sem Python; as frases "limite do conhost do Wine" saem do texto; `screenshot.sh` (Xvfb/ImageMagick) não tem par.

**Checador estático** (`scripts/check-ps1-parity.sh` -> `scripts/check-ps1-parity.rs`, só std, compilado com `rustc` em `target/check-ps1-parity/`;
passo `check-ps1-parity` do `verify.sh`, ~2 s): todo `scripts/X.sh` tem `X.ps1`; os passos do `verify.sh` existem no `verify.ps1`, na mesma ordem e com
os mesmos argumentos do cargo, RUSTFLAGS e padrão de pureza; limiares e argumentos numa tabela (`1048576`, `921600`, `1572864`, `110 / 100`,
`--measure-ram 2000/5000/1200`, `IDLE_*`, `FLOOD_*`, `--test-threads=4/1`, ...), mais **todo número de 4+ dígitos e toda variável de ambiente
(`RTERM_*`, `BENCH_*`, `FLOOD_*`, `IDLE_*`, `STARTUP_*`, `KEYECHO_*`, `EXE`, `RAM_ARGS`, `MILESTONE`)** do `.sh` precisam existir no(s) `.ps1`; o `.ps1` não pode
repetir os limites de `ram-limits.txt`. Lint de sintaxe: ASCII, aspas, `{}` `()` `[]` balanceados (com `$( )` dentro de strings, here-strings,
`<# #>`, `${var}`), sem bashismos (`fi`, `then`, `[[ ]]`, `$1`, `/dev/null`, `export`...) nem operadores do PowerShell 7 (`&&`, `||`, `??`, `?.`, ternário,
`-Parallel`, `utf8NoBOM`...), `$ErrorActionPreference = 'Stop'`, `exit` explícito, `$LASTEXITCODE` depois de comando nativo (a menos que esteja dentro de
`Invoke-Step`/`Invoke-Logged`), cmdlets conhecidos ou funções definidas (pega erro de digitação) e `lib.ps1` carregado quando usado. Um auto-teste com 14 trechos
ruins roda antes de cada conferência (e mutações manuais nos scripts foram todas pegas: limiar trocado, passo removido, flag do cargo, `&&`, variável renomeada, padrão de pureza, `.ps1` ausente).
Limite do checador: não executa PowerShell; confere estrutura, não semântica. Um cmdlet novo precisa entrar em `KNOWN_CMDLETS` depois de conferido.

**Log de falhas** (`src/platform/crash.rs` + `src/sys/diag.rs`, `MessageBoxW`/`GetLocalTime`): o hook de pânico só é instalado nos modos de janela
(`rterm.exe` normal com caixa de mensagem; `--measure-ram` sem caixa; `--headless`, `--screenshot` e os testes ficam com o comportamento padrão). Acrescenta a
`%LOCALAPPDATA%\Rusty\crash.log` uma entrada com data/hora local, versão, thread, mensagem, `arquivo:linha` e os argumentos (sem backtrace), gira para
`crash.log.old` (uma geração) acima de 256 KB, escreve também no stderr, mostra **uma** caixa com o caminho do log (pulada com `RTERM_NO_DIALOG=1`) e termina com
**status 101** em vez de abortar (no release `panic = "abort"` ia para o "parou de funcionar" do sistema). `RTERM_TEST_PANIC=1` (oculta, sem documentação além daqui)
faz uma thread entrar em pânico 0,5 s depois da partida. Testes: unidades em `crash.rs` (formato, criação da pasta, rotação) e `tests/crash_log.rs` sob o Wine (pânico no
`rterm.exe` real: status 101, conteúdo do log, rotação de um log de 300 KB, segunda entrada acrescentada); a caixa foi vista num print sob Wine (OK) mas não tem teste automático.
Custo: `rterm.exe` release **836 096 -> 847 360 bytes (+11 264)**, limite 1 048 576. Não cobre pânico de outros binários (`rusty-config`, `rusty-prompt`, `rusty-utils`).

**Roteiro manual** (`docs/WINDOWS-CHECKLIST.md`, em português): preparação, `verify.ps1`/`bench.ps1`/`stress.ps1`, instalador (5.1 e 7), teclado/PSReadLine/win32-input-mode/AltGr/IME,
vim/less/fzf/nvim/btop/lazygit/helix, janela/DPI misto/Snap Layouts/DWM, abas/splits/`ResizePseudoConsole`, mouse/clipboard/links, fontes, utilitários, log de falhas; cada item
com id (`W-x.y`), resultado esperado e como reportar (issue `[windows] W-x.y`, `BLOCKED.md` para limitações do Windows).

**Não validado**: nenhum `.ps1` foi executado (sem `pwsh` aqui). Riscos conhecidos para a primeira rodada: aspas do `--cmd` no `bench-flood.ps1`/`bench-latency.ps1`
(escapadas com `\"`), `Start-Process -NoNewWindow` com o `.exe` GUI (redirecionamento de stdout/stderr), `install-check.py` com `autocrlf`, primeiro plano da janela no `SendInput`.
## Win32-input-mode (DECSET `?9001`) — PSReadLine (validado sob Wine; falta PSReadLine/ConPTY no Windows real)

Resumo do estado: **validado sob Wine** = núcleo (encoder, bits de `Cs`, DECSET/DECRQM), mapeamento da mensagem de tecla,
bytes que o rterm escreve no pty (`scripts/demo/check-keys.sh` rodada 3, `RTERM_INPUT_LOG=1`) e a janela real no gate.
**Falta Windows real** = PSReadLine e ConPTY reais recebendo as sequências, `Uc` exato de Ctrl+Backspace (127), AltGr/teclas
mortas/IME/`VK_PACKET` em layouts reais, e que o ConPTY emite `CSI ? 9001 h`. Lista completa em `docs/KEYS.md`.

Objetivo: o Rusty ser a janela diária do PowerShell. O ConPTY pede o `?9001` ao terminal e o PSReadLine só distingue
Ctrl+C de Ctrl+Break, Shift+Enter de Enter, Ctrl+Backspace de Backspace etc. com eventos de tecla (soltura, scan code, estado
de controle). Documento completo, precedência e matriz de teclas: `docs/KEYS.md`.

- **Núcleo (puro, sem `unsafe`):** `Modes::win32_input` (`core/grid.rs`), DECSET/DECRST e DECRQM `?9001` em `core/vt/handler.rs`
  (um modo para as duas telas; `RIS` desliga, `DECSTR` não mexe); `InputModes::win32_input`; codificador
  `core/input/win32_input.rs` (`KeyEvent`, `KeyState::bits`, `encode_text`): `CSI Vk ; Sc ; Uc ; Kd ; Cs ; Rc _`, sempre a forma
  completa (omitir padrões é opcional na especificação e o formato dos padrões é de memória). Testes de tabela (24 eventos),
  bits de `Cs`, contagem de repetição, pares de texto/substitutos, modo no VT.
- **Plataforma:** `keyboard::process_key_win32` (atalhos do Rusty primeiro, teclas do sistema — Alt+F4, Alt+Espaço, Alt+numpad,
  Windows/Apps/IME — para o sistema, todo o resto vira evento), `win32_event` (campos da mensagem), `PressedUnits` (o `Uc` da
  soltura é o da pressão; também faz a soltura de uma tecla com atalho que não rodou chegar ao programa), `keylayout::key_state`
  (`GetKeyState` por lado + bits de alternância). Em `window.rs`: `KeyRoute::KeyEvent`; o laço de mensagens traduz o key-down,
  tira os `WM_CHAR`/`WM_DEADCHAR` (ou os `SYS`) da fila e manda o evento (`report_key`, fora do empréstimo do estado); acento morto
  = `Uc=0`; caracteres extras e resultado de IME/`WM_CHAR` solto = pares `Vk=0 Sc=0`; modificadores sozinhos e soltura são enviados
  mas não limpam a seleção nem rolam a tela. Colar, foco e mouse inalterados (colar continua texto, bracketed se `?2004`).
- **Testes:** `tests/window.rs` (gate, Wine): `mode_9001_reports_key_events_and_turning_it_off_restores_the_plain_bytes`;
  `tests/keyboard_e2e.rs` (gate): consistência de `keys-win32.txt`/`.expected` e leitura semântica dos eventos;
  `scripts/demo/check-keys.sh` rodada 3 (fora do gate): 33 casos com `SendInput` reais, `keyecho` liga o modo
  (`RTERM_KEYECHO_WIN32=1`), `keyinject` sem sincronização (`KEYINJECT_NOSYNC=1`), confere os bytes do pty.
- **Wine x Windows:** o conhost do Wine repassa `CSI ? 9001 h` ao terminal, mas não entende a entrada nesse formato (a rodada confere só
  os bytes que o rterm escreve). O `Uc` de Ctrl+Backspace é 8 no Wine (127 no Windows). PSReadLine e ConPTY reais: só no Windows
  (lista em `docs/KEYS.md`).
- **Tamanho:** `rterm.exe` 836.096 -> 840.192 bytes (+4.096).
## Mods (Luau): engine

Motor dos mods, separado do terminal. `vendor/luau` é o Luau 0.745 sem alterações; `mods/engine/shim.cpp` implementa a ABI C de `mods/engine/rusty_luau.h` (o lado Rust vem depois, em `src/platform/mods/`). `scripts/build-luau.sh` compila tudo com mingw-w64 (`-O2`, `--gc-sections`, `strip`) em `target/mods/rusty-luau.dll`, só recompilando quando `vendor/luau`, `shim.cpp`, o header ou o script mudam. `scripts/build-luau.ps1` é o equivalente para Windows (MinGW ou `cl`); não foi executado aqui (sem PowerShell no container). O `rterm.exe` não linka nada disso e `[dependencies]` segue vazio.

- **Tamanho:** `rusty-luau.dll` = 1 305 600 bytes (`-O2`, gc-sections, strip). Sem strip: ~2,77 MB (o strip é quase todo o ganho; gc-sections pesa pouco). Com `-Os`: ~1,03 MB; mantido `-O2` porque os laços de mod rodam sob orçamento. Importa só `KERNEL32.dll` e `msvcrt.dll`; exporta só os 12 `rl_*`.
- **Sandbox:** sem `os` nem `debug`; Luau 0.745 não tem `io`, `load` nem `loadstring`. `print`, `warn` e `require` são nativos e falam com o host (ids `RL_HOST_PRINT`, `RL_HOST_WARN`, `RL_HOST_REQUIRE`); `util` (clamp, trim, split) é Luau do prelúdio. Bibliotecas e globais em `luaL_sandbox`; o registro do host (`rusty.*`) fica somente-leitura no `rl_seal`. O mod roda numa thread com `luaL_sandboxthread`: escrever num global cai no proxy do mod, nunca no ambiente de outra VM.
- **Orçamento de tempo:** hook `interrupt` nos safepoints do VM, com o relógio lido a cada 1024 safepoints. Estouro → `RL_ERR_BUDGET`, mesmo dentro de `pcall`. Medido sob Wine: `while true do end` com 100 ms abortado em ~100 ms.
- **Memória:** o alocador próprio conta cada bloco do VM; `memory_limit` (0 = 8 MiB). Estouro → `RL_ERR_MEMORY`. Não conta os buffers de codificação do shim (memória C++ do DLL).
- **Erros:** toda entrada no Lua passa por `lua_cpcall`; exceção C++ não cruza a fronteira (`std::bad_alloc` vira erro, as outras não são capturadas). Erro de compilação sai como `<chunk>: <mensagem>`.
- **Teste:** `scripts/test-luau-engine.sh` compila `mods/engine/test_engine.cpp`, carrega o DLL como o rterm (LoadLibrary + GetProcAddress) e roda sob Wine. Cobre ABI, valores e tabelas pela fronteira, chamada de função Lua com argumentos, erros (sintaxe, execução, host), sandbox, isolamento entre VMs, cap de memória, orçamento (inclusive `pcall` e handle que gira), `require` e `util`. Passo `luau-engine` do `verify.sh`: com o DLL em cache leva segundos; o primeiro build leva ~80 s.
- **Decisões:** a ABI é a do header (valores codificados e handles de função), não um contexto por chamada. Chave de mapa é string sem tag. Um mod só enxerga `rusty.*` registrado antes do `rl_seal`.
- **Pendências:** o lado Rust (`src/platform/mods/ffi.rs`, `src/core/mods/value.rs`); `verify.ps1` ainda não tem o passo `luau-engine` (fora do escopo desta frente).
## Mods (Luau): núcleo (puro, sem VM)

Modelo puro dos mods em `src/core/mods/`: só dados e regras, sem Luau, sem Win32 e sem `unsafe`. A VM fica numa DLL à parte e o host liga estes tipos depois (`mods/engine`, `docs/MODS.md`). Testes: 93 em `core::mods`, rodando nativos (`cargo test --lib core::mods`) e no gate.

| Arquivo | Conteúdo |
| --- | --- |
| `manifest.rs` | `mod.ini` no estilo do `config.rs`: `#`/`;` comentam, `key = value`, `"texto"` com escapes (`\" \\ \n \t \r`) ou palavra solta até `#`/`;` (assim `permissions = clipboard, spawn` não precisa de aspas). Obrigatórias: `name`, `version`, `main` (caminho relativo terminado em `.luau`) e `api` (só `1`). Opcionais: `author`, `description`, `permissions` (`clipboard`, `fs_read`, `spawn`), `memory_mb` (padrão 8, de 1 a 64) e `time_ms` (padrão 20, de 1 a 200, por callback). Seção, chave desconhecida, chave repetida e valor inválido são erro, com a linha (0 = arquivo inteiro). Todos os erros saem numa passada. |
| `events.rs` | `EventKind` com os 18 nomes Luau (`tab_opened`, …, `output_line`), `Event` com os payloads, `Verdict` (`Pass`/`Consume`, para `key`) e `Subscriptions`: uma máscara de bits por mod, `listens(kind)` em O(1) para o host pular o despacho e `listeners(kind)` na ordem de inclusão. Nada é inscrito por padrão, `output_line` inclusive. |
| `actions.rs` | `Action` (pedidos ao host), `Action::validate` (tamanhos, caracteres, esquemas de link, forma do chord, schema de setting) e `Action::check(granted)`, que devolve `Refusal::Invalid` ou `Refusal::Denied(Permission)`. `spawn`: `open_tab`, `split`, `send_text` e `run_action` de `new_tab*`/`split_*`. `clipboard`: `copy_text` e `run_action` de `copy*`/`paste`. `fs_read`: `open_url` com `file:`. `http:`, `https:` e `mailto:` não pedem permissão. |
| `widgets.rs` | `Widget` (Text, Row, Column, List, Input, Progress, Spacer), `layout(root, area)` em células (a raiz fica no tamanho natural limitado à área; linhas e colunas esticam no eixo transversal; spacers dividem a sobra), `hit(nodes, x, y)` (nó mais interno e item da lista), `Widget::node(i)` (mesma ordem do layout) e `filled_cells` para barras. |
| `store.rs` | Armazenamento por mod: texto, número e booleano. Número é o `f64` gravado em bits hex (ida e volta exata; NaN e infinito são recusados). Limites: 256 chaves e 64 KiB (chaves + valores). Arquivo `rusty-store 1`, uma entrada por linha, ordenado por chave (sempre os mesmos bytes). `parse` nunca entra em pânico (testes de corrupção por linha e de mutação determinística). |

Decisões:
- `config::parse_action` e `parse_chord` são privados e este trabalho não mexe em `config.rs`. Por isso `run_action` só valida o formato do nome (`a-z0-9_-`) e `register_keybinding` só a forma do chord; o host resolve o nome contra a config e recusa o que não existe.
- As ações built-in com permissão são casadas pelo começo do nome, na tabela `GATED_ACTIONS` de `actions.rs`. Uma ação nova com efeito sensível precisa de entrada nessa tabela.
- Manifesto sem seções e com chave desconhecida é erro: um `memory_mb` digitado errado não passa em silêncio. Mudanças incompatíveis passam por `api`.
- O número do store é o padrão de bits, não texto: formatar `f64` custa binário (ver "Passe de tamanho do binário"), e aqui o round-trip é exato sem formatar float.

Gate: `CHECK_DISPLAY=75 scripts/verify.sh` verde (`VERIFY: PASS`). `rterm.exe` = 836 096 bytes, igual ao build de referência do mesmo commit (o código novo não entra no binário sem uso). `check-core-purity` passa.
## Mods (Luau): host

Host Rust dos mods (`src/platform/mods/`), ainda sem ligação com a janela (fase 2). Parte pura: `core::mods::value` (codificação do ABI), `core::mods::limits` (limites e contadores), permissão `pane_text` (`actions.rs`, `events.rs`), payload dos eventos, `Store::keys`, `manifest::module_file`.

- **Arquivos.** `platform/mods/ffi.rs`: as 10 funções de `mods/engine/rusty_luau.h` via `LoadLibraryW`/`GetProcAddress`; `Engine` (a DLL, `FreeLibrary` no drop) e `Vm` (um `rl_vm`, destruído no drop; guarda um `Rc<Engine>`, então a DLL fica carregada enquanto houver VM). `platform/mods/host.rs`: `Host` (carga, despacho, pedidos, avisos, store) e o `trampoline`, a única função que roda dentro de uma chamada ao Luau. `sys/kernel32.rs`: `FreeLibrary`. `tests/mods_host.rs`: 15 testes sob Wine, com a DLL real.
- **Carga sob demanda.** `Host::new` não carrega nada. `enable(nomes)` com lista vazia não toca a DLL; com nomes, procura `rusty-luau.dll` ao lado do `rterm.exe` e depois em `%LOCALAPPDATA%\Rusty\`, confere `rl_abi_version() == 1` e carrega. Sem mod habilitado: nenhuma DLL, thread ou timer.
- **Ciclo.** `mod.ini` (o `name` tem de ser o nome da pasta) → VM com `memory_mb` → API registrada → `rl_seal` → `init.luau` com `time_ms` → evento `startup`. Ao sair do host (`Drop`): `shutdown` com orçamento, store salvo, VM destruída. A desativação não chama `shutdown`.
- **Desativação** (`disable`): orçamento de tempo, memória e erro interno desativam na hora. Erro de execução conta numa janela de 60 s e o quinto desativa (`docs/MODS.md` 6.4). Erro de compilação ou no `init.luau` deixa o mod desativado com a linha do erro. Cada caso gera um `Notice` (para a janela consultar com `take_notices`) e uma linha em `mods.log`. Os outros mods seguem.
- **Pedidos.** `rusty.action`, `rusty.notify` e `rusty.pane.send_text` viram `Action` e passam por `Action::check(permissions)` antes da fila (64 por mod). Negado vira erro Lua (`permission `spawn` was not granted`, decisão D11). Notificação: 1 por segundo por mod, texto `nome: ...`. Pedido feito antes de o mod ser desativado continua saindo (`take_requests`).
- **Store.** `%LOCALAPPDATA%\Rusty\mod-data\<nome>\store.txt`, formato do núcleo, escrita por arquivo temporário e renomeação. Arquivo danificado vai para `store.corrupt.txt`, o mod começa vazio e o aviso aparece. Salvo no descarregamento, na desativação e em `flush()`.
- **API desta fase.** `rusty.on(evento, fn) -> id`, `rusty.off(id) -> boolean`, `rusty.log(texto, nivel?)` (`info` | `warn` | `error`; `print` e `warn` do Luau caem aqui), `rusty.api.version()`, `rusty.mod.info()` (mapa com `name`, `version`, `dir`, `api`), `rusty.store.get/set/delete/keys`, `rusty.action(nome)`, `rusty.notify(texto)`, `rusty.pane.send_text(texto, painel)`, e `require` (só `nome.luau` dentro da pasta do mod). Sandbox: `os`, `io`, `debug` e `load` são nil (testado).
- **Permissões.** Ler texto de painel exige `pane_text`. Como nenhuma leitura de texto existe nesta fase, a checagem está na assinatura de `output_line` (`EventKind::missing`), e o teste `pane_text_events_need_the_pane_text_permission` a cobre.
- **Ficou para a fase 2.** `rusty.pane.text`, `last_output`, `selection`; abas e painéis; barra de status, paleta, overlay e menus; timers; `fs`; `spawn`; `rusty.open_url`; recarga a quente; opções de `rusty.notify`; resolução do painel focado; `[mods]` no `rusty.conf` (o host recebe a lista de nomes por `enable`).
- **Desvios de `docs/MODS.md` (aceitos pelo orquestrador em 2026-11-02; a lista está em 9.0).** (1) `rusty.on` devolve um número e `rusty.off(id)` remove; o ABI só registra funções, então não há objeto `Sub`. (2) Constantes viram funções (`rusty.api.version()`, `rusty.mod.info()`): o ABI 1 só registra funções; um `rl_set_value` no ABI 2 resolveria. (3) `rusty.log.warn`/`error` viram o segundo argumento de `rusty.log`, porque um caminho não pode ser função e tabela ao mesmo tempo. (4) `rusty.store.set` devolve `false` quando a store está cheia, não `nil, motivo` (o ABI devolve um valor só). (5) `rusty.pane.send_text` exige o número do painel nesta fase. (6) Store em `%LOCALAPPDATA%\Rusty\mod-data\<nome>\store.txt`, como decidido pelo orquestrador (D7 atualizado). (7) Campos de evento que o núcleo ainda não carrega ficam de fora (`tab` em `resize`, `title_changed`, `cwd_changed` e `selection_changed`; `repeat` e `text` em `key`; `dropped` em `output_line`). (8) Limite de texto de notificação: 512 bytes (núcleo), não 200.
- **Decisões do orquestrador (2026-11-02).** Erro de execução segue `docs/MODS.md` 6.4 (cinco em 60 s); orçamento, memória e erro interno desativam na hora. Store em `mod-data`. Linha do Luau aprovada em `DEPS.md`.
- **Testes.** `cargo test --target x86_64-pc-windows-gnu --test mods_host` sob Wine (passo `test-windows` do gate): 15 testes com a DLL real. Cobrem: assinatura e log, store que sobrevive a um reinício, ação negada e ação aceita, `pane_text`, laço infinito abortado dentro do orçamento com os outros mods seguindo, pedido feito antes de desativar, quinto erro desativa, limite de memória, `require`, erro de compilação, API e sandbox, tecla consumida, `rusty.off`, host sem mods e host sem DLL. Conferido com uma mutação (expectativa errada falha). Sem a DLL o teste imprime `SKIP` e passa; o gate constrói a DLL antes (`build-luau`).
- **Exemplos.** `tests/mods_examples.rs` (2 testes, sob Wine): cada chamada que a fase não registra tem a nota "Needs phase 2" no `init.luau`; cada `mod.ini` sem seções é válido; cada `init.luau` compila com o motor (os com `[setting.*]` são compilados sem as seções). Conferido com um erro de sintaxe injetado: o teste falha com "syntax error".
- **Tamanho.** `rterm.exe` 850 944 bytes, igual à base (o código de mods não é usado pelo binário e o linker o descarta). `rusty-luau.dll` 1 305 600 bytes (`scripts/build-luau.sh`), fora do `.exe`.
- **Testes do núcleo.** `cargo test --lib core::mods`: 117 (eram 93).
- **Gate.** `CHECK_DISPLAY=76 scripts/verify.sh` verde (`VERIFY: PASS`).

## Segundo CI em Windows real e diagnostico do gate (2026-11-03)

- **Run `41662689045` (commit 67ffb0d):** `verify.ps1` no Windows real. PASS: build-release, build-luau, clippy, fmt, check-deps,
  check-size, install-check, luau-engine, check-core-purity. FAIL: `test` (12 alvos), `check-ram` (16 388 KB absolutos contra
  10 240; medicao real, limite intacto), `msi-check` (PowerShell chama `bash` = launcher do WSL sem distribuicao). Detalhes em
  `docs/WINDOWS-CHECKLIST.md` e `BLOCKED.md` ("CI real 2").
- **Fim de linha:** `.gitattributes` com `* text=auto eol=lf` (binarios marcados, `*.reg` e os dois demos com CRLF de proposito
  em `-text`, `*.cmd`/`*.bat` em CRLF). Sem isto, `core.autocrlf=true` do runner grava CRLF nos `.out` e 3 alvos falham
  (`golden`, `modal_dll`, `rusty-config`), o que foi reproduzido sob Wine com um clone em CRLF. Teste novo
  `golden::fixtures_have_lf_line_endings` diz o arquivo exato se o checkout voltar a ter CRLF.
- **Diagnostico no log do CI:** `scripts/lib.ps1` (`Invoke-Step`) mostra, numa falha, as ultimas 60 linhas, as linhas de causa
  (`DIAG| `, ate 250) e os nomes dos testes que falharam (`FAILED TEST| `). Com `VERIFY_RERUN_FAILED=1` (ligado no job
  `windows-verify`), `verify.ps1` roda de novo cada alvo que falhou com `--test-threads=1` e imprime ate 120 linhas por alvo.
  O veredito nao muda. `scripts/check-ps1-parity` segue verde (o `verify.sh` nao mudou).
- **Ainda sem causa:** 9 dos 12 alvos passam sob Wine com CRLF; sao os de ConPTY, janela, pixel exato e `utils --test windows`.
  Precisam do log do proximo run.

## Teste de abas e splits em laço (`stress_window`): falha intermitente, corrigida no teste

- **Sintoma:** `opening_and_closing_tabs_and_splits_in_a_loop_releases_everything` falhava (`no log line with "tab closed: count=1"`, `tests/stress_window.rs`) de forma intermitente sob Wine 9 + Xvfb, também rodando sozinho.
- **Causa: o teste, não o app.** O laço de splits contava as linhas `pane split` com `any(...)` numa janela fixa de 80 ms e somava no máximo 1 por iteração. Com a máquina carregada a janela do Rusty atrasa: uma linha chega depois do pump (não conta) ou duas caem na mesma janela (contam como uma). Resultado: o teste achava 3 painéis, o rterm tinha 4, F17 foi apertada 3 vezes e a aba com 1 painel nunca fechou. No log da falha as três linhas `pane split: count=2,3,4` existem e as teclas F15/F16/F17 chegam à fila; `ping` no fim da falha respondeu (janela viva).
- **Não é regressão de commit.** O mesmo sintoma, com a mesma mensagem, aparece em d415df6 (2 de 4 execuções falharam), em 32050f1 (merge M11 parte B, 1 de 4) e em HEAD antes da correção (2 de 4). Um bisect por commit não tem sinal útil com um teste intermitente, e a taxa depende da carga do host (load ~4 em 4 núcleos durante a medição). O win32-input-mode (`?9001`) não entra no caminho: nenhum filho ativa o modo.
- **Correção (`tests/stress_window.rs`, só o laço de splits):** o número de painéis não é mais previsto pelo tempo. Aperta-se F15/F16 e depois F17 até chegar `tab closed:` (cada fechamento é esperado com `expect`, sem tempo fixo). Conta-se então as linhas `pane split:` do log (uma por split bem-sucedido, pela ordem das teclas na fila) e confere-se que `pane closed` == splits. `created` soma esse número exato, então a conferência `sessões criadas == descartadas` continua valendo. Asserções mantidas: pelo menos 2 splits (antes `panes >= 3`), cada painel fechado, contagem das abas, drop == created + 1, filhos e recursos.
- **Validação:** 6 de 6 verdes em HEAD sem carga extra e 3 de 3 com 4 processos de CPU em volta.

## Mods (Luau): fase 2a — os mods rodam na janela

Ligação dos mods à janela (`src/platform/window/mods.rs` e ganchos em `tabs.rs`, `panes.rs`, `shellint.rs`, `reload.rs`, `window.rs`). Detalhes e a lista do que fica de fora estão em `docs/MODS.md`, seção 9.0 (fase 2a).

- **Config.** `[mods] enabled = a, b` (`src/core/config.rs`, schema em `src/core/settings/schema.rs`, `config.example.ini`). Vazio por padrão: sem mod, nada carrega (sem DLL, sem thread, sem evento).
- **Núcleo.** Eventos de painel ganham `tab` (resize, title_changed, cwd_changed, command_*, bell, selection_changed). `ShellWatch` registra bell, cwd e comandos para os mods só quando há mod ativo. Ids de painel começam em 1 (`core::layout`): mods usam o número como id positivo. Teste de `splits.rs` passa a usar a constante `FIRST_PANE`, e o golden das configurações ganha a linha Mods.
- **Janela.** Dispara startup, tab_opened/closed/focused, pane_opened/closed/focused, resize, title_changed, bell, cwd_changed, command_started/finished, key (consume engole a tecla), selection_changed, config_reloaded. Pedidos executados: run_action (tabela real de ações), send_text (painel focado ou em segundo plano), notify (pisca a barra de tarefas quando a janela não está em primeiro plano, e uma linha em stderr). open_tab, split, set_title, copy_text e open_url estão implementados, mas o Luau ainda não os alcança (fase 2b).
- **Recarga.** Uma thread de observação por pasta (a da pasta `mods\` e a de cada mod habilitado), não recursiva: a recursiva não avisa de arquivos em subpastas sob Wine. Mudança reinicia os mods.
- **Depuração.** `RTERM_MODS_LOG=1` imprime uma linha por evento entregue, por pedido executado e por recusa.
- **Testes.** `tests/mods_window.rs` (3 testes sob Wine): nenhum mod habilitado nunca carrega o motor; mods recebem eventos, fazem pedidos e um pedido negado é recusado; editar um mod recarrega. `core::shellui` ganha teste de eventos gravados, e `core::config` de `[mods]`.
- **Tamanho.** `rterm.exe` (release, x86_64-pc-windows-gnu) = 1 035 776 bytes no commit 93f9fb9. Limite de 1 MiB (1 048 576): folga de 12,8 KB. Delta contra a base 9a3612d não medido.
- **Ficou para a fase 2b.** Ações de abas/painéis/clipboard/links na API do Luau, barra de status, overlays, paleta, timers, `rusty.pane.text`, `output_line`, fusão de `resize`, aviso visual (toast), e a regra do 6.2 de manter a versão antiga quando a nova falha.

## Modal: geometria, DPI e fechamento (2026-11-03)

Relato do usuário (alpha.2, Windows real): o modal quebra a tela atrás e o painel fica deslocado. Detalhes e o
que não foi reproduzido em `BLOCKED.md` ("[UI.2] Modal ... no Windows real").

- **Corrigido.** Ao fechar, o fundo escurecido ficava no padding e nas sobras da grade (`modal_close` não apagava
  o fundo). Agora `modal_wipe_backdrop` apaga antes de repintar. Medido sob Wine: 22,24,29 -> 13,14,16 sem a correção.
- **Uma fonte de geometria.** `core::modal::panel_in_client` e `backdrop_rect` (pura, sobre `ChromeMetrics::scaled`
  e a célula medida no DPI da janela) são usadas por `modal_panel`, `modal_paint` e `modal_close`. `modal_relayout`
  não tem mais retorno antecipado e invalida a janela (um DPI novo com o mesmo tamanho também refaz o fundo).
- **Testes.** `core/modal.rs`: centralização em 100/125/150/200 %, painel dentro da área de conteúdo, células escaladas
  sem mistura de unidades, mínimo em janela pequena. `tests/modal_dpi.rs` (Wine, pixels por `GetPixel`): faixa intacta,
  corpo escurecido, painel no lugar do log e de `panel_in_client`, fechamento igual ao de antes (falha sem a correção:
  verificado com um mutante), redimensionar com o modal aberto. `scripts/modal-dpi.sh` roda o teste em 96, 144 e 192 DPI.
- **Ferramenta.** Build de depuração: `rterm: modal open panel=CxR outer=x,y,w,h backdrop=x,y,w,h cell=WxH dpi=N client=WxH`.
- **Limite do Wine.** `ShowWindow(SW_MAXIMIZE)` sob Xvfb sem gerenciador não redimensiona a janela X; a maximização real
  só se confere no Windows real (W-6.14).
- **Tamanho.** `rterm.exe` (release, x86_64-pc-windows-gnu) inalterado em bytes (984 576 antes e depois): alinhamento de 512 B.

## Terceiro CI em Windows real (run `41726037237`, 2026-11-04)

Registro completo: `docs/WINDOWS-CHECKLIST.md` ("Resultados do terceiro CI") e `BLOCKED.md` ("[CI real 3]").

- **Corrigido (a validar no próximo run).** `utils/tests/windows.rs`: hard link entre unidades (o teste linkava de D:
  para C:). `scripts/msi-check.py` (o que falhava no runner): versão do MSI no Windows pelo `build-msi.ps1`, não pelo
  `bash` (WSL). Tabela única da versão em `scripts/msi-version.ps1`, usada por `build-msi.ps1` e `msi-check.ps1`.
- **Premissas de teste ajustadas, sem relaxar a intenção.** `tests/fallback_render.rs`: a comparação de glifo é dos
  traços (caixa e até 10 % de diferença), o "sem lista" usa caracteres não atribuídos (a cadeia embutida é do produto),
  e a cor de "glifo no fundo" é "pixel mais perto do fundo". `search.rs`: a seleção é contada na linha de baixo.
  Sob Wine: 7 + 33 (lib `platform::render`) + 17 (`utils --test windows`) passam.
- **Retry.** `tests/window.rs`: `set_clipboard` tenta `OpenClipboard` com backoff por 2 s e então falha com a causa.
- **Aberto, não relaxado.** `mark_tests::a_wide_character_under_a_match_is_tinted_whole`: suspeita de o GDI não pintar a
  borda direita de um `ETO_OPAQUE` (defeito de produto, 1 px por run destacado). A falha agora imprime a medição.
- **Análise.** As esperas de log de `tests/window.rs` e `tests/mods_window.rs:245` apontam para `find_window()` (primeira
  janela da classe `rtermWindow`, de qualquer processo; filho órfão de teste que falhou) e para a saída do filho (ConPTY).
  Nada corrigido: falta a medição do PID da janela (BLOCKED "[CI real 3]", itens 4 e 5).

## Sessão de 2026-12-03: texto deslocado depois do modal, suavização da fonte, menu de contexto

Três relatos do usuário (Windows real). O container era novo: ver `docs/ENVIRONMENT.md`, "Container novo".

- **Texto deslocado depois de abrir e fechar as configurações (corrigido).** `modal_paint` apontava o renderizador para o
  painel do modal (`set_pane`) e não o devolvia; com um painel só, `with_pane` não reaplica a geometria, e as linhas do
  shell passavam a sair na origem do painel. Correção: `apply_pane_geometry` no fim de `modal_paint`. O teste antigo não
  via porque o filho não escrevia nada; `tests/modal_dpi.rs` ganhou um com três linhas de texto, que falha sem a correção
  (`pixel (15,44) (22,24,29) != (215,218,224)`). É o "deslocado" da alpha.2 (`BLOCKED.md`, "[UI.2] Modal").
- **Letras serrilhadas.** O código já pedia `CLEARTYPE_QUALITY`; o ClearType do GDI não suaviza no eixo vertical, e é isso
  que aparece como degrau nas curvas (pior na Cascadia, pouco hintada). Sem DirectWrite, a saída é a suavização em cinza
  do GDI, que amostra nos dois eixos: `[font] antialias = grayscale | cleartype | none`, padrão `grayscale`, no modal em
  Font > Smoothing, aplicada na hora. `fonts::gray_allowed` lê a tabela `gasp` (`GetFontData`) e volta ao ClearType quando
  a fonte recusa cinza naquele tamanho (senão sairia sem suavização). A faixa de abas segue a mesma opção.
  **Não validado visualmente:** o Wine rasteriza com FreeType; o resultado só se vê no Windows real (W-6.8).
- **Menu de contexto.** `core/menu.rs` (tabela de ações, quais entram e quais ficam cinza, atalho ao lado) e
  `frame::show_context_menu` (`TrackPopupMenu`, depois do borrow; a escolha volta como `WM_MENU_ACTION` e passa por
  `run_action`). `[mouse] right_click = menu` é o novo padrão; abre na soltura do botão; tecla Menu abre no cursor.
  Teste em `tests/window.rs` (duplo clique, botão direito, Down, Enter: a palavra vai para o clipboard).
- **Menus com o tema e sensíveis ao contexto.** Os itens passaram a `MF_OWNERDRAW`: `window/popup.rs` (o que mostrar,
  `WM_MEASUREITEM`/`WM_DRAWITEM`, execução do `Command` escolhido) e `render/chrome/menu.rs` (pintura no DC do popup
  com a paleta e a fonte da faixa). `core/menu.rs` virou o modelo dos três menus (`pane_menu` com Open/Copy link,
  `tab_menu`, `profile_menu`) e das medidas (`Sizes`). O menu de perfis antigo (`show_profile_menu`, `WM_NEW_TAB`) saiu.
  Testes: `core::menu` (7), `tests/tabs.rs` (clique direito na aba: cor do tema nos pixels do popup e Close other
  tabs) e o de `tests/window.rs`. As varreduras de `tests/window.rs` começam abaixo da faixa (y = 36), porque o clique
  direito numa aba agora abre um menu modal. **A validar no Windows real:** W-6.8c (moldura do popup no Windows 11,
  150 %). **Fica na fila** (`docs/HANDOFF.md`): moldura/sombra próprias, submenus, entradas extras, imagem, mods e
  `[context_menu]`.


- **Paleta de comandos (`Ctrl+Shift+P`).** `core/commands.rs` (linhas: outras abas, perfis, ações de `ACTIONS`, cada uma com
  o atalho; texto `grupo<TAB>texto<TAB>tecla` para a DLL), `ui/commands.rs` (campo, filtro por `fuzzy_score`, lista,
  rodapé com as teclas, mouse), `ui/host.rs` (`Host::commands`, `ACTION_PICK`), ABI 3 (`FLAG_COMMANDS`),
  `core/modal.rs::commands_layout` (72x18 perto do topo) e `window/modal.rs` (`open_commands`, `modal_pick`: fecha e
  roda `run_command`, o mesmo dos menus). Entrada "Command palette" no menu do painel. Testes: `core::commands` (4),
  `ui::commands` (6), `ui::host` (2), `core::modal` (1) e `tests/modal_window.rs` (abre, Esc, digita "new tab", Enter:
  a aba abre). Goldens de atalhos do rusty-config regenerados (linha nova). A validar no Windows real: W-6.8d.

- **Perfis: tema próprio e entradas automáticas na paleta.** `Profile.theme` + `Profile.colors` (resolvido no fim do
  parse por `theme_colors`: `[themes.X]` do arquivo ou embutido; desconhecido = aviso). `TabInfo.colors` e
  `tabs.rs::apply_tab_theme` (chamado em `enter_tab`, depois de abrir a aba e no fim de `apply_config`): troca
  `set_palette_colors` + DWM + repinta; não faz nada enquanto nenhuma aba teve tema. `shell::ssh_hosts`,
  `extra_entries`/`extras_for` (shells escondidos pelos perfis, WSL, `ssh <host>`) viram linhas `open` da paleta
  (`Command::Launch`, `State::launchers`). O "+" e `new_tab_profile_N` não mudaram (perfis continuam substituindo os
  shells detectados ali). Testes: config (1), shell (2), commands, `tests/tabs.rs` (pixel do fundo: campbell na aba do
  perfil, rusty-dark de volta). Falta: tela para criar/editar perfis no rusty-config (hoje é no arquivo), distros do
  WSL uma a uma, Git Bash, cor só da aba. A validar no Windows real: W-6.8e.

- **Tela de perfis.** Categoria `Profiles` na TUI de configurações (`src/ui/profiles.rs`): lista + formulário
  (`Mode::Profile`); `Store::{profiles, save_profile, delete_profile}` e `IniDoc::{rename_section, remove_section}`
  editam as seções no lugar. `Command::EditProfiles` (menu do "+" e paleta) abre o modal já nessa página.
- **Instalador com janela.** Crate `setup/` (`rusty-setup.exe`): tela única desenhada à mão (formas com antialiasing
  num DIB, texto pelo GDI), que leva o MSI dentro (`build.rs`, `RUSTY_SETUP_MSI`) e roda `msiexec /qn` com as features
  escolhidas. Lógica pura em `setup/src/{plan,draw}.rs`, janela em `src/platform/setup/window.rs`. Testado no Wine
  (abre, instala os arquivos, fecha); no Windows real falta conferir (job `msi-smoke` do CI roda o `/quiet`).
- **Modo Quake.** Ação `toggle_quake` (sem tecla padrão): a tecla ligada a ela em `[keys]` é registrada como tecla
  global. `config::quake_rect` (metade de cima da área de trabalho) + `window/quake.rs` (`RegisterHotKey` no
  `on_deferred` e quando a tecla muda no config; `WM_HOTKEY` e a própria ação viram `Outcome::quake`, e o `toggle` roda
  depois do borrow: na frente esconde, escondida ancora no topo e mostra, minimizada restaura, atrás só traz para a
  frente). Aparece na tela Keys do rusty-config e na paleta. A primeira versão era um texto `[window] quake_key`; o
  `tests/settings_sync.rs` recusou (um `Kind::Text` tem de aceitar qualquer texto), e virou uma ação de atalho.
  Teste em `tests/modal_window.rs` (`WM_HOTKEY` postado: esconde, processo vivo, volta com o retângulo da metade de
  cima). Limite: só o monitor principal. A validar no Windows real: W-6.8f.
- **Visual das Configurações sem molduras.** `ui/view.rs`: `card` (superfície preenchida, última linha de meia altura
  com `▀`), barra lateral sem caixa (dois por linha quando `h >= 2 * itens`), `detail_rule`, interruptor em pílula, toast
  com faixa; `dialogs.rs::frame` com barra de título. Realce sob o ponteiro: `App::hover` (evento `Moved`), `Painter::hot`;
  o modal passou a `MouseTracking::AnyEvent` e o `modal_mouse` não redesenha quando o movimento fica na mesma célula;
  o rusty-config liga o modo 1003. Goldens de `tests/golden_settings` e `tests/golden_modal` regenerados.
- **Quake configurável.** `[window] quake_height|quake_width|quake_monitor` (`config::Quake`, `Window::quake()`,
  `quake_rect(area, quake)` centraliza a largura); `Outcome::quake` leva o lugar; `quake.rs::dock` usa a área de
  trabalho da tela do ponteiro (`MonitorFromPoint` + `GetMonitorInfoW`, bindings novos) ou da principal. Teste em
  `tests/modal_window.rs` (troca o config com a janela aberta e confere o retângulo). Sem animação: precisa de
  Windows real para validar. A validar no Windows real com dois monitores: W-6.8f.
- **Cantos e histórico.** `render/chrome.rs`: `corner_cover` (cobertura por pixel do quarto de círculo) no
  `round_rect`; a linha de destaque da aba ativa é um retângulo próprio entre os cantos. `rusty-init.ps1`: setas em
  `HistorySearchBackward/Forward` e `rhistory` (`Install-Module PSReadLine` para o usuário, sob pedido). Não testado
  num PowerShell real daqui (sem pwsh no container): conferir no Windows.
- **Sugestões de comando.** `core/suggest.rs` (histórico sem repetição, `matches`: prefixo e depois substring, mais
  recentes primeiro, até 10; `rest`; `place`), `Grid::input_line`/`take_command` (posição do `B` do OSC 133 em
  `ShellMarks::input`, esquecida no `C`, no RIS e no reflow), `window/suggest.rs` (estado por painel, teclas, leitura
  do fim do `ConsoleHost_history.txt` uma vez) e `render/chrome/suggest.rs`. `[shell] suggestions` (padrão ligado);
  o `rusty-init.ps1` desliga a predição do PSReadLine quando `RUSTY_SUGGEST=1`. Comparação sem diferenciar
  maiúsculas só em ASCII (a tabela Unicode custava 8 KB no `rterm.exe`). Teste de ponta a ponta em
  `tests/shell_ui.rs`. Não testado num PowerShell real: conferir no Windows (W-10).
- **Tema padrão do prompt.** `prompt/themes/rusty.theme` passou a ser o de blocos com setas (estilo `powerline`, sem
  ícones de uso privado além de U+E0B0, duração e código de saída à esquerda); o antigo virou `quiet.theme`. Testes:
  `default_theme_is_arrow_blocks_over_the_prompt_character` e o do `quiet`. Capturas `m14-prompt*.png` refeitas.
