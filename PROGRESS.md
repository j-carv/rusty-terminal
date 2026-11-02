# Progresso

**Milestone atual:** M4

(`scripts/check-ram.sh` e `scripts/check-ram.ps1` leem a linha acima para escolher o limite em `scripts/ram-limits.txt`; mantenha o formato.)

## Última sessão

M3 concluído (janela Win32 + GDI): `--headless` alimenta `vt::Terminal` e imprime o snapshot; `sys/{user32,gdi32}.rs`; `platform/{render,window,session,screenshot}.rs` (back buffer persistente, só linhas sujas, cursor piscante só com foco e sem timers ociosos, modo 2026 com timeout de 150 ms, DPI per-monitor v2 dinâmico, `--screenshot` em BMP sem janela, `--measure-ram` com a janela real). Capturas em `docs/screenshots/m3-*.png` (`scripts/demo/shots.sh`).
Sob Wine uma janela vazia já passa de 10 MB (~22,7 MB de working set; rterm ~27,0 MB, ~4,3 MB acima do piso): `check-ram.sh` agora mede relativo a esse piso, limite intacto (ver `BLOCKED.md`, decisão humana pendente). `.exe` release 453 KB. Falta validar no Windows real (`verify.ps1`, DPI, fontes, ConPTY).

## M4 — Teclado completo (em andamento)

Aceite: tabela de testes tecla -> bytes cobrindo todas as combinações; vim, less e fzf utilizáveis (a validação com esses
programas fica para o Windows real: aqui não é permitido rodar binários de terceiros; ver "Validação" abaixo).

- [x] 1. Núcleo: `Key::KpBegin` (numpad 5 sem NumLock), texto associado do kitty (flag 16) separado do código da tecla, ações de rolagem no config (`scroll_page_up/down`, `scroll_to_top/bottom`, padrões `shift+pageup/pagedown/home/end`).
- [x] 2. `platform/keyboard.rs` puro (sem unsafe): VK -> `Key`, VK -> `KeyName` (atalhos), decisão por evento (`decide`: texto via WM_CHAR, tecla especial, AltGr, Alt+char, kitty), montagem de pares substitutos UTF-16, testes de tabela exaustivos (rodam também no Wine).
- [x] 3. Bindings user32 (PeekMessageW, ToUnicodeEx, MapVirtualKeyExW, GetKeyboardLayout, SetCursor, GetCursorPos, QueryPerformanceCounter) e ligação no `window.rs`: WM_KEYDOWN/UP, WM_SYSKEYDOWN/UP, WM_CHAR, WM_SYSCHAR, WM_DEADCHAR, atalhos (`Config::action_for`) antes do PTY, ações de fonte e de rolagem.
- [ ] 4. Núcleo VT: pilha do kitty keyboard protocol (`CSI > u`, `CSI < u`, `CSI = u`, `CSI ? u`), uma por tela (principal/alternativa), RIS zera; goldens.
- [x] 5. IME: bindings imm32 carregados dinamicamente, janela de composição/candidatos na célula do cursor, resultado via `WM_IME_COMPOSITION` sem envio duplo.
- [x] 6. Responsividade: escrita imediata no PTY, rolagem volta ao fim ao digitar, pintura imediata da saída, log de latência (`RTERM_LATENCY_LOG=1`, só debug), ponteiro some ao digitar.
- [ ] 7. Verificação ponta a ponta no Wine: `scripts/demo/keyecho.rs` (console em modo VT bruto, imprime os bytes) + injetor de teclas; `docs/screenshots/m4-keyecho.png` e `m4-cmd-history.png`.
- [ ] 8. Fechamento: PROGRESS/BLOCKED/ENVIRONMENT, linha no `BENCHMARKS.md` via `scripts/bench.sh`.

Notas do M4.2: `platform/keyboard.rs` é puro (sem Win32, sem unsafe; o layout entra pelo trait `Layout`); a parte de sistema fica em `platform/keylayout.rs` (M4.3). A decisão é tomada antes do `TranslateMessage` (`process_key`): teclas especiais/atalhos/Alt+char não geram WM_CHAR, teclas de texto (inclusive AltGr e mortas) são traduzidas e enviadas só pelo WM_CHAR, então nunca há envio duplo e não é preciso espiar a fila. Alt sozinho é ignorado (não vai ao `DefWindowProc`, para não abrir o menu do sistema depois de um Alt+tecla engolido); Alt+F4 e Alt+Espaço seguem o padrão do sistema. Atalhos de `Config::keys` vêm antes do PTY; `+`/`-` aceitam Shift a mais. Padrões de rolagem: `shift+pageup/pagedown` e `ctrl+shift+home/end` (Shift+Home/End pertencem aos editores de linha). Correção no núcleo: o encoder kitty re-enviava a sequência legada na liberação de teclas quando só a flag 1 estava ativa (agora só a flag 2 reporta liberações).

Notas do M4.3: o `window.rs` decide as mensagens de tecla no laço (`route_key`, antes do `TranslateMessage`) com `keyboard::process_key`; o sistema entra por `platform/keylayout.rs` (`ToUnicodeEx` com a flag 4, que não mexe no estado das teclas mortas, e `GetKeyState`). Por isso `PeekMessageW`/`MapVirtualKeyExW` não foram necessários e não foram declarados. WM_CHAR agora repassa qualquer unidade (Enter/Tab/Esc deixam de ser filtrados: as teclas nomeadas nunca viram WM_CHAR); WM_SYSCHAR só é texto logo depois de uma tecla de texto com Alt no contexto (AltGr), senão vai ao `DefWindowProc` (Alt+Espaço abre o menu do sistema); WM_DEADCHAR é engolido. Ações: `font_increase/decrease/reset` (passo de 1 pt, 4..100; a janela mantém o tamanho em pixels e o grid/PTY recalculam colunas e linhas) e as quatro de rolagem (desligadas na tela alternativa, onde a tecla vai ao programa; página = linhas - 1). O renderizador desenha a viewport por `Grid::view_row` (cursor escondido quando rolado) e digitar volta ao fim. As demais ações (abas, split, copiar/colar, busca) ainda não existem: a tecla segue para o programa como se não houvesse atalho. `tests/window.rs` ganhou um teste que posta teclas na janela real (e os testes de janela passaram a ser serializados).

Notas do M4.5: `sys/imm32.rs` carrega imm32 com `LoadLibraryW`/`GetProcAddress` (nunca em tempo de link; sem a DLL tudo vira no-op e o caminho padrão do sistema fica valendo). O texto final vem só de `WM_IME_COMPOSITION` (`GCS_RESULTSTR`); a mensagem segue para o `DefWindowProc` sem os bits `GCS_RESULT*` (o sistema continua desenhando a composição, mas não gera `WM_IME_CHAR`/`WM_CHAR` duplicados) e um `WM_IME_CHAR` solto é engolido. As janelas de composição e de candidatos ficam na célula do cursor (início da composição e a cada saída enquanto compõe). A escolha está documentada no módulo `platform/ime.rs`. Não testável aqui com um IME de verdade (Wine sem IME): os testes cobrem layouts, remoção dos bits, conversão UTF-16 e mensagens IME postadas na janela real; validar no Windows com um IME japonês/chinês. Lacuna: a fonte da composição ainda é a padrão do IME (sem `ImmSetCompositionFont`).

Notas do M4.6: a tecla é escrita no PTY dentro do laço de mensagens, assim que decidida, e a saída do programa é pintada por `UpdateWindow` logo depois de alimentar o terminal (caminho que já existia). `RTERM_LATENCY_LOG=1` (lida uma vez na abertura; sem a variável o custo é um `if`) liga `platform/latency.rs`: timestamp (`QueryPerformanceCounter`) no WM_KEYDOWN e linha `rterm: latency key-to-pixel N us` no stderr ao fim do BitBlt do WM_PAINT que mostra a próxima saída do PTY (um paint anterior à saída não conta; com várias teclas antes do eco vale a última); testado de ponta a ponta em `tests/window.rs`. O ponteiro some ao digitar (`SetCursor(NULL)` + `WM_SETCURSOR` na área cliente) e volta num `WM_MOUSEMOVE` com posição diferente da de quando sumiu (o sistema manda `WM_MOUSEMOVE` espúrio) ou ao perder o foco; sem teste automático (precisa de ponteiro real): validar no Windows. Cliques ainda não trazem o ponteiro de volta (mouse é do M5).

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

- Falha do `verify` por regressão de RAM > 10% em relação ao `BENCHMARKS.md` (PLAN.md, Testes): não implementado no M0 para não prender o baseline; fazer no M11 junto do passe de performance.
- Os `.ps1` nunca foram executados (sem pwsh aqui): validar na primeira oportunidade em Windows.


## Núcleo antecipado (input)

`src/core/input.rs` (+ `src/core/input/tests.rs`) implementa a parte pura de M4/M5, sem Win32 e sem unsafe:
- Tipos: `InputModes`, `Mods`, `Key`, `KeyEventKind`, `MouseTracking`, `MouseEncoding`, `Button`, `MouseKind`, `MouseEvent`.
- Teclado: `encode_key`, `encode_key_event` (xterm legado + kitty flags 1/2/8/16), `kitty_query_response`. F13-F24 seguem a convenção xterm (Shift+F1-F12); com kitty usam 57376+. AltGr: a camada de plataforma deve passar o texto já resolvido como `Key::Char` sem ctrl/alt.
- Colar/foco: `encode_paste` (CRLF/LF -> CR; bracketed remove `ESC[201~` repetidamente), `encode_focus`.
- Mouse: `encode_mouse` (X10/1000/1002/1003; Default/UTF-8/SGR/SGR-pixels; dedupe de movimento por célula/pixel), `should_app_receive_mouse`.
- Testes: tabela literal (~80 casos), modelo de referência independente (todas as teclas nomeadas x 16 modificadores x DECCKM x DECKPAM), kitty, paste, mouse com limites de coordenada.
- Pendente na camada de plataforma: traduzir VK -> `Key`/`Mods`, pixels em `MouseEvent::pixel`, push/pop de flags kitty (`CSI > u`, `CSI < u`, `CSI = u`) no parser VT.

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
