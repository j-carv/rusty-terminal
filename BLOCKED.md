# Tarefas bloqueadas

Uma entrada por tarefa travada. Se houver 3 ou mais entradas do mesmo milestone, o agente para
e espera o humano (ver `prompts/session.md`).

Modelo:

```text
## [Mx] Título da tarefa
- Data: AAAA-MM-DD
- O que foi tentado:
- Erro (saída relevante):
- Hipótese:
```

## [M1] ConPTY: stdio do filho. No Windows real era BUG NOSSO (corrigido em 2026-11-04); o Wine 9 ainda nao anexa handles padrao nulos
- Data: 2026-11-01 (diagnostico e correcao: 2026-11-04)
- **Atualizacao (2026-11-04), causa no Windows real:** a CI de Windows real (run `41726037237`, job `126230932643`,
  linhas `DIAG|`) mostrou o mesmo sintoma descrito abaixo: `marker123` impresso RAW no stdout do processo de teste e
  a grade vazia (`pty_headless`), e saida do PTY so com `?9001h ?1004h` (`pty_conpty`, `spawn_cwd`). Isso **nao** e
  so Wine: o filho herdava os handles padrao do PAI. A `CreateProcessW` de `src/platform/pty.rs` ja tinha
  `bInheritHandles = FALSE`, mas **sem `STARTF_USESTDHANDLES`**; sem essa flag o filho usa os std handles do processo
  que o criou (um pipe, quando o teste ou a CI redireciona a saida), e a saida do `cmd` nunca chega ao pseudo console.
  Confirmado sob Wine 9 (sem tolerancia): `cmd /c echo marker123` sem a flag vai para o stdout do pai; com
  `STARTF_USESTDHANDLES` e `hStd*` NULL o vazamento some.
  **Correcao (`src/platform/pty.rs`, `spawn_in_list`):** `STARTUPINFOEXW.dwFlags = STARTF_USESTDHANDLES` com `hStdInput`,
  `hStdOutput` e `hStdError` NULL, `bInheritHandles = FALSE`, atributo `PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE`. O filho
  nao recebe nenhum std handle de quem o criou, e o conhost preenche os tres com o pseudo console, o mesmo caminho que
  ja funciona quando o `rterm.exe` (subsistema GUI, sem std handles) cria o shell. Os pontos de `CreatePipe` do lado do
  PTY continuam nao herdaveis e sao fechados depois de criar o filho. Para o Wine nada muda na conclusao abaixo: ele
  continua sem anexar o filho aos handles NULL (a saida some em vez de ir para o stdout do pai).
  **Teste de regressao:** `tests/pty_conpty.rs::child_output_stays_on_the_pty_and_off_our_stdout` roda o proprio
  binario com stdout em pipe e confere que o marcador nao aparece no stdout bruto; sob Wine checa isso, e no Windows
  real tambem confere que o marcador chega pelo PTY. Sem a correcao ele falha sob Wine (verificado).
  **Consequencia sob Wine (2026-11-04):** com handles NULL o `cmd.exe` ocioso sai no EOF do stdin, a janela de
  `--measure-ram` fecha antes de medir e `check-ram.sh` falhava. O gate agora mede um filho que espera sem ler o stdin
  (`ping.exe -n 61 127.0.0.1`, mesma ordem de memoria: cmd 30836/12028 KB, ping 30644/11996 KB). Outros scripts que medem
  `cmd.exe` ocioso sob Wine (`scripts/bench.sh`, `bench-idle.sh`, `bench-startup.sh`, `check-ram-splits.sh`) continuam
  com o cenario antigo e precisam da mesma troca antes de uma nova linha em `BENCHMARKS.md` (nao estao no gate).
  **Status:** so a proxima CI em Windows real confirma o efeito no PTY (`cmd_c_echo_marker`, `interactive_input_roundtrip`,
  `notifier_called_after_chunks`, `no_handle_leak_over_spawn_drop_cycles`, `spawn_cwd` x2, `pty_headless` x2).
  Se o marcador continuar ausente no Windows real, a hipotese (NULL + `STARTF_USESTDHANDLES` faz o conhost preencher
  os handles) esta errada: nesse caso ver `docs/WINDOWS-CHECKLIST.md`, secao "Diagnostico e correcao do ConPTY".
- O que foi tentado (historico, Wine 9, antes de 2026-11-04): `Pty::spawn("cmd.exe ...")` com `CreatePseudoConsole` + `PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE`
  sob Wine 9.0. Variantes testadas para o stdio do filho: padrao (sem `STARTF_USESTDHANDLES`),
  `bInheritHandles=TRUE`, `STARTF_USESTDHANDLES` com handles NULL e com `INVALID_HANDLE_VALUE`, e
  zerar os std handles do pai durante o `CreateProcessW`.
- Erro (saida relevante):
  1. O filho no pseudo console continua com os std handles **do pai** (traco `+console`:
     `WriteConsoleW(0000000000000000, ...)` quando o pai tem handles nulos; com stdout redirecionado,
     o banner do `cmd` sai no stdout do pai). Logo `cmd /c echo marker123` nao passa pelo PTY sob Wine.
     Escrever explicitamente no console (`echo marker123 >CON`) funciona de ponta a ponta (conhost do Wine
     -> pipe de saida -> thread de leitura), e entrada pelo pipe chega ao conhost. (Premissa desfeita em
     2026-11-04: no Windows real o filho tambem herdava os handles do pai, por falta de `STARTF_USESTDHANDLES`;
     ver a atualizacao no topo.)
  2. `ResizePseudoConsole` devolve `E_NOTIMPL` (0x80004001) no Wine 9 (stub).
- Hipotese: lacunas do conhost/kernelbase do Wine 9 (stdio de filho de pseudo console herdado do pai;
  resize nao implementado). Os testes (`tests/pty_conpty.rs`, `tests/pty_headless.rs`) detectam Wine
  via `wine_get_version` em ntdll (`sys::is_wine`) e SO la usam `>CON`/`<CON` e aceitam `E_NOTIMPL` no
  resize, com mensagem `NOTE:` no log; no Windows real rodam os comandos simples (`cmd /c echo marker123`,
  `cmd.exe` + `echo marker^123`) e exigem sucesso no resize. Revalidar com `verify.ps1` em Windows real.
  Consequencia para M3+: capturas sob Wine de programas que escrevem em stdout (ex.: `dir`) nao mostram
  o texto; usar `>CON` ou aguardar um Wine mais novo.

## [M3] RAM sob Wine: o piso de uma janela vazia ja passa de 10 MB (limite intacto; gate relativo)
- Data: 2026-11-01
- O que foi tentado: `--measure-ram` agora abre a janela real com `cmd.exe` (120x30, 2 s ocioso). Medido sob Wine 9 + Xvfb
  (release, 452 KB): working set **~27,0 MB**, private **~10,0 MB**. Um processo trivial (`scripts/ram-baseline/empty_window.rs`:
  user32+gdi32 ligados, uma janela 1208x548 mostrada, nada desenhado) ja da working set **~22,7 MB**, private **~8,0 MB**; so de
  ligar user32/gdi32 (antes de criar janela) o rterm esta em ~13,3 MB. Ou seja, o piso do Wine para qualquer programa com janela e
  mais que o dobro do limite de 10 MB, e o custo proprio do rterm e ~4,3 MB de working set / ~2 MB private. Onde vai o nosso:
  back buffer 1208x548x32 bpp (2,6 MB, so aparece no working set depois do primeiro preenchimento), mais a superficie de
  janela/desktop que o Wine aloca no primeiro paint (~2,4 MB por GetDC(NULL), contado tambem em qualquer janela que pinte).
  Minimizacoes feitas: um unico back buffer (sem realocar quando WM_SIZE repete o tamanho), fontes bold/italico criadas sob demanda,
  scrollback alocado so quando as linhas chegam, sem timers em repouso, threads minimas (leitor, espera de saida do filho).
- Erro (saida relevante): `check-ram: working_set=26992KB` contra limite 10240KB se medido de forma absoluta.
- Hipotese / decisao: o working set absoluto sob Wine nao e comparavel ao do Windows real (DLLs do Wine e do X11 contam). Sem
  subir o limite de `scripts/ram-limits.txt` (continua 10240 KB), `scripts/check-ram.sh` (so o gate Linux+Wine) passou a comparar
  `working_set do rterm - working_set da janela vazia medida na hora`; o valor absoluto continua impresso. Em Windows real o
  `scripts/check-ram.ps1` segue comparando o valor absoluto com 10 MB e precisa ser validado la. **Decisao humana pendente**: aceitar
  o gate relativo sob Wine ou definir outro criterio.

## [M4] Verificacao de teclado ponta a ponta sob Wine 9: o que o console host do Wine nao deixa ver (limitacoes do Wine, nao bloqueiam)
- Data: 2026-11-01
- O que foi tentado: `scripts/demo/check-keys.sh` roda o rterm real sob Wine+Xvfb com `keyecho.exe` dentro (programa de console que liga
  `ENABLE_VIRTUAL_TERMINAL_INPUT` e lista o que le) e injeta teclas com `SendInput` (`keyinject.rs`: caminho de teclado de verdade, passa pelo
  laco de mensagens, `route_key` e `TranslateMessage`; `PostMessage` nao serve porque nao muda o estado de `GetKeyState`, que o rterm usa para
  Ctrl/Alt/Shift). Os bytes que o rterm escreve no PTY sao conferidos exatamente pelo log `RTERM_INPUT_LOG=1` (uma linha `rterm: input HH HH`
  por escrita do usuario) e comparados com `scripts/demo/keys.expected` (109 casos); o que o programa de console enxerga fica em duas rodadas.
- Erro (saida relevante), por limitacao:
  1. **ESC e teclas sem caractere nao chegam por `ReadFile`.** O conhost do Wine 9 decodifica a entrada VT do pseudo console em registros de
     tecla (`ESC [ A` vira `vk=26 ch=00`, `ESC O P` vira `vk=70`, `ESC` sozinho vira `vk=1B ch=00`) e, com `ENABLE_VIRTUAL_TERMINAL_INPUT`, o
     `ReadFile` devolve so os caracteres desses registros. Em `scripts/demo/keys-bytes.expected`: `up`, `f1`, `ctrl-up`, `escape` e
     `ctrl-space` (NUL) leem **nada**; `alt-a` (rterm enviou `1B 61`) le so `61`; `ctrl-alt-a` (`1B 01`) le `01`; `backspace` (`7F`) le `08`.
     A resposta do terminal a `ESC [ 5 n` (`ESC [ 0 n`) chega como `5B 30 6E` (sem o ESC) em modo bytes e some em modo registros. Por isso a
     rodada principal le **registros** (`ReadConsoleInputW`, `keys.expected`): lá `vk`, caractere e estado de Ctrl/Alt/Shift de cada tecla
     batem com o que o rterm enviou (ex.: `ctrl-up` = `ESC [ 1 ; 5 A` aparece como `vk=26 ctl=08`), exceto que `ESC O A` e `ESC [ A` (modo
     de cursor normal x aplicacao) sao o mesmo registro; essa diferenca so aparece no log de bytes do rterm, que a confere.
  2. **Ctrl+C (`0x03`) mata o programa de console e a janela**, mesmo com `ENABLE_PROCESSED_INPUT` desligado (no Windows real, sem entrada
     processada, o `0x03` e so um caractere). Depois do `03` o keyecho nao escreve mais nada (nem `DONE`) e o rterm sai com status 0 porque o
     filho terminou; um `SetConsoleCtrlHandler` no filho nao evita. Por isso o caso `ctrl-c` e o ultimo de `keys.txt` e o esperado e
     `03` enviado + `TIMEOUT` (o rterm enviou o byte certo; o resto nao e observavel).
  3. **Pares substitutos injetados como `VK_PACKET` (emoji) nao viram `WM_CHAR`.** `SendInput` com `KEYEVENTF_UNICODE` de `U+1F600` (os dois
     `u16`, no mesmo `SendInput` ou separados) nao produz nenhum `WM_CHAR` na janela (log de depuracao em `on_char` no teste; zero chamadas);
     `U+00E9` e `U+00E7 U+00E3` funcionam (`C3 A9`, `C3 A7 C3 A3`). O tratamento de pares substitutos no rterm (`Utf16Assembler`) continua
     coberto pelos testes unitarios e por `tests/window.rs` (que posta os dois `WM_CHAR` direto).
  4. **`VK_NUMPAD0..9` nao geram texto com NumLock desligado** (estado inicial sob Xvfb): `ToUnicodeEx` devolve nada e o rterm nao envia
     nada. O Windows real so envia `VK_NUMPAD0..9` com NumLock ligado (desligado manda `VK_INSERT`, ...), entao o injetor liga o NumLock
     (`numlock`) antes de apertar o teclado numerico; `kp0` `kp5` `kp9` entao saem `30` `35` `39`.
- Funciona e e verificado (assercoes que passam sob Wine): texto ASCII e acentuado (UTF-8: `é` = `C3 A9`), Shift+letra, Enter `0D`, Backspace `7F`,
  Tab `09`, Shift+Tab `1B 5B 5A`, Esc `1B`, setas/Home/End/Insert/Delete/PgUp/PgDn, F1-F12, Shift/Ctrl/Alt+F, Ctrl+letra e pontuacao
  (`ctrl+2` = `00`, `ctrl+8` = `7F`), Alt+tecla (`ESC` + tecla), Ctrl+Alt+letra, Ctrl/Shift/Alt+setas e Home/End/Delete/PgUp, teclado
  numerico (NumLock ligado), modo de cursor de aplicacao (DECCKM: `ESC [ ? 1 h` escrito pelo filho **chega ao rterm** pelo conhost do
  Wine e as setas passam a sair `ESC O A`; `ESC [ ? 1 l` volta ao normal) e teclado numerico de aplicacao (`ESC =`: `ESC O p` ...).
  Ctrl+`-` e Ctrl+Shift+`-` nao enviam nada porque sao a acao `font_decrease` do config padrao (atalho consumido).
- Hipotese: lacunas do conhost do Wine 9 (decodificacao VT de entrada incompleta em modo `ENABLE_VIRTUAL_TERMINAL_INPUT`, sinal de Ctrl+C
  ignorando o modo, `NtUserSendInput` sem pares substitutos). Revalidar `keyecho.exe` no Windows real: la o modo bytes mostra `1B 5B 41` para a
  seta (o `scripts/demo/keyecho.rs` ja serve, `keyecho.exe relatorio.txt`).

## [CFG] rusty-config dentro da janela do Rusty sob Wine 9: o conhost do Wine embaralha a saída de TUIs (limitação do Wine, não bloqueia)
- Data: 2026-11-02
- O que foi tentado: `scripts/screenshot.sh` com `rterm.exe --cmd rusty-config.exe` (o programa abre `CONIN$`/`CONOUT$`, que ligam ao
  pseudo console) e, depois, um reprodutor (`scripts/demo/playvt.rs`) que escreve um quadro VT gerado por `--dump-vt` em pedaços que
  nunca cortam uma sequência (16 a 80 bytes, pausas de 1 a 25 ms), com e sem as cores e sem o modo `?2026`.
- Erro (saída relevante): a tela sai incompleta e fora de lugar (linhas faltando, trechos de sequências como `;1H` ou `29m`
  impressos como texto). Sem cores o resultado melhora mas ainda perde posicionamentos de cursor; a demo antiga `m3-tui` (poucas
  sequências, linha a linha) continua certa. O mesmo quadro alimentado direto no núcleo do terminal sai perfeito (goldens).
- Hipótese: o conhost do Wine 9 reemite o próprio buffer e se perde com muitas sequências de posicionamento de cursor
  (já descrito em `docs/ENVIRONMENT.md`). Contorno: as capturas usam o renderizador GDI do Rusty alimentado direto com o quadro
  (`examples/config_shot.rs`, `scripts/demo/config-shots.sh`). A interação de ponta a ponta (teclas reais no ConPTY) fica para o
  Windows real; o mapeamento de registros do console é coberto por testes puros e a CLI real por `tests/settings_cli.rs`.

## [M12] Estresse sob Wine 9: sem contadores GDI/USER, sem inundacao real pelo console, Ctrl+C mata o filho (limitacoes do Wine, nao bloqueiam)
- Data: 2026-11-02
- O que foi tentado: `tests/stress_window.rs` (janela real sob Wine 9 + Xvfb) pedindo recursos do processo do `rterm.exe` ao sistema e
  empurrando saida pelo console.
- Erro (saida relevante):
  1. **`GetGuiResources` (GDI e USER) e `GetProcessHandleCount` devolvem 0 sempre** (um processo com 50 janelas e 100 objetos GDI
     abertos continua em 0; medido com um programa de teste descartavel). O teste de abrir e fechar abas/splits em laco confere os numeros
     quando o sistema os da (baseline > 0, no Windows real: tolerancia de 5 objetos GDI/USER e 10 handles) e, sob Wine, usa como
     substituto o **lado Linux do processo** lido em `Z:\proc\<pid>` (o `cmdline` de um processo Wine e a linha de comando do Windows):
     threads (`task`) e descritores (`fd`), mais os bytes privados (`K32GetProcessMemoryInfo`) e a contagem de processos filho
     (Toolhelp). Nao vê objetos GDI de verdade: um vazamento so de `HBITMAP`/`HFONT` passaria; validar no Windows real
     (`cargo test --test stress_window opening_and_closing`).
  2. **Um filho que escreve no console (`CONOUT$`) nao gera inundacao de verdade**: 16 MiB escritos em 0,1 s chegam ao rterm como um
     fio de saida (o conhost do Wine reemite o proprio buffer; um ConPTY real tambem coalesce). A inundacao que estressa o parser e o
     orcamento de `WM_PTY` vem do `WM_COPYDATA` com `RTERM_FEED=1` (83 MiB em 6 s no executavel de debug); o teste dos filhos prova que
     a saida chega (`tab activity` da aba de fundo) e que digitar continua rapido.
  3. **Ctrl+C (`WM_CHAR` 0x03) mata o filho do pseudo console mesmo com `SetConsoleCtrlHandler(NULL, TRUE)`** (ja descrito na secao
     [M4] deste arquivo): o teste da tempestade de Ctrl+C aceita as duas saidas (janela viva, ou filhos mortos e janela fechada com
     sucesso) e exige so "sem panico, sem travar".
  4. `GetProcessTimes` sob Wine nao anda (40 ms parados mesmo depois de 80 MiB processados): o uso de CPU nao serve de medida aqui.
- Hipotese: lacunas do Wine 9 (`NtUserGetGuiResources` e contagem de handles sao stubs; conhost proprio). No Windows real os testes
  usam os contadores de verdade. Nada disso bloqueia o gate.

## [KEYS] Modo de eventos de tecla (`?9001`) sob Wine 9: o conhost do Wine repassa o modo mas nao entende a entrada (limitacao do Wine, nao bloqueia)
- Data: 2026-11-02
- O que foi tentado: `keyecho.exe` com `RTERM_KEYECHO_WIN32=1` escreve `ESC [ ? 9001 h` no console; o rterm roda no modo e `scripts/demo/check-keys.sh`
  (rodada 3) injeta teclas com `SendInput` e confere os bytes do log `RTERM_INPUT_LOG=1`.
- Resultado: a sequencia **chega** ao rterm (como DECCKM) e as 33 sequencias `CSI Vk;Sc;Uc;Kd;Cs;Rc _` saem como esperado. O que o conhost do Wine faz com essa
  entrada nao e conferido: ele nao a converte em registros (o `keyecho` nao teria como ver nada), por isso a rodada nao usa a sincronizacao Ctrl+] nem lê o `keyecho`
  (`KEYINJECT_NOSYNC=1`). `Uc` de Ctrl+Backspace sai 8 sob Wine (o `TranslateMessage` do Windows real da 127).
- Hipotese: o conhost do Wine 9 nao implementa o parser de entrada do modo `?9001`. PSReadLine, ConPTY e o `Uc` real: validar no Windows real (`docs/KEYS.md`).

## [M12] Teste de abas/splits em laço sob Wine: falha intermitente com a máquina carregada (corrigido no teste, não no app)
- Data: 2026-11-02
- Sintoma: `opening_and_closing_tabs_and_splits_in_a_loop_releases_everything` falhava com `no log line with "tab closed: count=1"` em cerca de metade das execuções sob Wine + Xvfb.
- Causa: o teste previa o número de painéis por uma janela fixa de 80 ms; sob carga, a linha `pane split` chega atrasada e a conta fica um painel abaixo. O app estava certo (ver PROGRESS.md, "Teste de abas e splits em laço").
- Não é regressão: o mesmo sintoma aparece em d415df6 e em 32050f1. Corrigido no teste (sem enfraquecer asserções).

## [CI real 2] 9 alvos de `cargo test` falham so no Windows real (sem log; nao reproduzidos sob Wine)
- Data: 2026-11-03
- O que foi tentado: run `41662689045` (commit 67ffb0d, job `126009744104`, `windows-verify`): o passo `test` falhou com 12 alvos
  (`-p rterm --lib`, `--bin rusty-config`, `--test fallback_render golden modal_dll mods_window pty_conpty pty_headless spawn_cwd
  stress_window window`, `-p rusty-utils --test windows`). O artefato `verify-logs-windows` (id 13243824646) nao foi baixado daqui;
  so o resumo do cargo esta no log do job.
  Reproducao: clone com `core.autocrlf=true` (fixtures em CRLF, como no runner) e `cargo test --workspace --no-fail-fast --target
  x86_64-pc-windows-gnu` sob Wine 9 + Xvfb. Falharam **so** `golden`, `modal_dll` e `rusty-config` (bin): comparacao byte a byte de
  `.out`/`.expected`. Correcao: `.gitattributes` com `eol=lf` e o teste `golden::fixtures_have_lf_line_endings`. Os outros 9 passaram
  sob Wine com CRLF.
- Erro (saida relevante): nao disponivel para os 9. Ver a nota de cada um abaixo.
- Hipotese, por alvo (nada foi alterado nele):
  - `lib`: no run 41531726818 falhavam `platform::render::chrome::search::tests::a_selection_and_the_caret_follow_the_text` e
    `platform::render::mark_tests::a_wide_character_under_a_match_is_tinted_whole`. Sao comparacoes de **pixel exato** (cor de selecao,
    cor do caret) com GDI: o antialiasing/ClearType do Windows real pode diferir do Wine. Nao afrouxar: precisa do log.
  - `pty_conpty`, `pty_headless`, `spawn_cwd`, `window`, `stress_window`: primeira execucao em ConPTY e desktop reais. Podem ser bug do
    produto ou premissa do teste (cwd/PATH impressos pelo cmd, tempo de inicio do ConPTY, `ping` com saida em linhas com `\r`).
    Se o log mostrar um bug claro, registrar aqui com a reproducao exata.
  - `mods_window`, `fallback_render`, `utils --test windows`: sem hipotese verificada.
- Proximo passo: o job `windows-verify` agora define `VERIFY_RERUN_FAILED=1`. O log do job traz `DIAG|` (linhas de causa),
  `FAILED TEST|` (nomes) e `RERUN` (cada alvo rodado de novo com `--test-threads=1`, ate 120 linhas por alvo). Ver
  `docs/WINDOWS-CHECKLIST.md`, "Como ler o proximo run".

## [CI real] fallback_render no Windows de verdade: 3 testes fora do bloco bloqueante (premissas so valem sob Wine)
- Data: 2026-11-02
- O que foi tentado: primeiro CI em Windows real (run 41531726818, commit 9a3612d, job "Windows (release gnu e testes portaveis)",
  id 125573351108). Passo "Testes do Windows sem tolerancia ao Wine", `cargo test --target x86_64-pc-windows-gnu --test fallback_render ...`.
  Os 4 testes que passam (`ascii_and_known_glyphs...`, `ideographic_space...`, `a_glyph_wider...`, `fallback_glyphs_stay_inside...`) ficam no bloco.
- Erro (saida relevante):
  ```
  test a_batch_of_cells_draws_like_the_cells_one_by_one ... FAILED
  thread '...' panicked at tests\fallback_render.rs:236:9:
  assertion `left == right` failed: column 0
  test missing_glyphs_come_from_the_fallback_list_not_the_primary_box ... FAILED
  thread '...' panicked at tests\fallback_render.rs:172:13:
  assertion `left == right` failed: dpi 96: col 2
  test style_inverse_and_the_block_cursor_apply_to_fallback_glyphs ... FAILED
  thread '...' panicked at tests\fallback_render.rs:291:5:
  inverse glyph is drawn in the background colour
  test result: FAILED. 4 passed; 3 failed
  ```
- Analise (sem Windows interativo; so pelo codigo e pelo log):
  1. `missing_glyphs...` (config sem lista do usuario): o caractere `❯` (U+276F, coluna 2) NAO sai como a caixa do fonte primario.
     `Fallback::choose` (src/platform/fonts.rs) procura na cadeia EMBUTIDA (`builtin_chain`) quando a lista do usuario nao tem o glifo.
     Sob Wine (Liberation/DejaVu/WenQuanYi) a cadeia embutida nao acha o `❯`, por isso o teste passava; no Windows ela pode achar
     (ex.: Segoe UI Symbol), e aí o teste nao vale. A premissa
     "sem lista, tudo e a caixa" e font-dependente. O teste precisa de uma linha de base sem cadeia (ou de caracteres que nenhuma fonte
     da cadeia tenha).
  2. `style_inverse...`: `any(|p| *p == bg())` exige um pixel de cobertura total na cor de fundo dentro do glifo do U+2713 (fino). Com
     Segoe UI Symbol e antialias de GDI pode nao existir; sob Wine (DejaVu) existe. Asserção frágil, nao prova a cor do glifo invertido.
  3. `a_batch_of_cells_draws_like_the_cells_one_by_one`: a coluna 0 desenhada no lote difere da desenhada sozinha. Pode ser (a) do GDI
     no Windows real (ETO_CLIPPED/dx com glifos de fonte diferente na mesma corrida; ou o "font linking" do GDI que o Wine nao faz) ou
     (b) bug real do lote. NAO classificado. Repro: `cargo test --test fallback_render a_batch_of_cells -- --nocapture` no Windows
     real, com `FALLBACK_SHOT_OUT=<pasta>` para salvar os BMPs (`fallback-batch-96.bmp` e `fallback-single-96.bmp`) e comparar.
- Correcao aplicada (CI): os tres testes saem do passo bloqueante com `-- --skip <nome>` no `ci.yml`, com o motivo no comentario do
  passo. Continuam rodando no gate Wine (`scripts/verify.sh`) e no `windows-verify` (nao bloqueante). Nada foi enfraquecido nem marcado
  `#[ignore]`.
- Hipotese: parte e premissa de teste (1 e 2); 3 precisa de medicao no Windows real. Proximo passo: corrigir 1 e 2 para cadeia
  explicita (lista vazia nao pode depender da cadeia embutida) e investigar 3 com os BMPs.

## [CI real] Sem lista de fallback, `❯` sai como glifo (nao caixa) no Windows: cadeia embutida ou font linking do GDI - a confirmar
- Data: 2026-11-02
- O que foi tentado: mesmo teste do bloco anterior (`missing_glyphs...`), sob o fonte do Windows.
- Erro (saida relevante): `left` (sem lista, coluna 2 = `❯`) tem pixels de glifo (ex.: `[95, 129, 166]`, `[157, 160, 166]`); `right`
  (a caixa `tofu`) tem `[21, 97, 166], [215, 218, 224]...`.
- Hipotese: pode ser a cadeia embutida (item 1 do bloco acima) ou o "font linking" do GDI no Windows (`ExtTextOutW` com caractere sem
  glifo no fonte primario). Nao da para separar sem depurar no Windows real. Se for o linking, o terminal desenha glifos de fontes do sistema que o usuario nao listou, e o comportamento depende da
  maquina. Decidir: manter (e documentar) ou desligar o linking (`GetGlyphIndicesW` + caixa propria para o que nao existe). Decisao de
  produto; fica para o proximo milestone de fontes.

## [CI real] Destaque de marcas de busca: caractere largo sob um resultado sem o espaco (spacer) tingido no Windows
- Data: 2026-11-02
- O que foi tentado: `verify.ps1` (job 125573350755, "Windows nativo: scripts\verify.ps1 (nao bloqueante)"), passo `test`,
  `platform::render::mark_tests::a_wide_character_under_a_match_is_tinted_whole` (`tests` do lib, `src/platform/render.rs:1621`).
- Erro (log do job, verbatim):
  ```
  thread 'platform::render::mark_tests::a_wide_character_under_a_match_is_tinted_whole' (7116) panicked at src\platform\render.rs:1621:9:
  assertion `left == right` failed
    left: (3896552, 1906710)
   right: (3896552, 3896552)
  ```
  Decodificado (cor empacotada como 0xBBGGRR, como em `rgb()` de render.rs): `3896552` = 0x3B74E8 = accent `(232,116,59)`;
  `1906710` = 0x1D1816 = fundo do tema `(22,24,29)`. O teste compara `at(1), at(2)`: a celula do lider (col 1) esta com o accent;
  a celula do espaco (col 2), amostrada no canto inferior direito dela (`x = origin(0,2) + cw - 1`, `y = ch - 1`), esta com o FUNDO.
- Rastreio no codigo (feito sem Windows, so leitura):
  - `draw_row` junta as celulas 1 e 2 num run so (mesmo estilo, `marked == 2` nas duas). O run cobre `[col1, col3)`.
  - Caminho de fonte de fallback (`fallback_cell` escolhe face): `layout_text` manda `" "` com `dx = 2*cw`; `draw_run` faz
    `ExtTextOutW` com `ETO_OPAQUE` no retangulo do run; `paint_fallback` desenha o glifo com `ETO_OPAQUE|ETO_CLIPPED` no
    retangulo `[col1, col3)`. Os dois preenchem o retangulo com o `bg` da marca (accent).
  - Caminho sem fallback (texto normal): mesmo retangulo, `ExtTextOutW` com `ETO_OPAQUE`.
  - Caminho `!visible`: `fill(&rect, bg)` do run inteiro, com `bg = accent` para `mark == 2`.
  - Nenhum caminho pinta a col 2 com o fundo depois disso, e o `draw_decorations` e vazio para estilo padrao. Logo a
    divergencia NAO e uma pintura explicita do fundo; esta dentro do que o GDI faz com o retangulo do run no Windows real.
- Hipoteses (nao confirmadas), em ordem:
  - (a) Borda do retangulo: o pixel amostrado e o canto inferior direito do run (`3cw-1`, `ch-1`), que e o ultimo pixel
    de `[col1, col3)`. Se o GDI deixa fora a ultima coluna/linha de um `ETO_OPAQUE` quando o texto tem `dx` e `ETO_CLIPPED`,
    so esse canto fica com o fundo. Confere com o fato de o pixel interno da col 1 (`2cw-1`) passar.
  - (b) A fonte de fallback escolhida no Windows (`Fallback::choose('中')`) e outra, e `place()` devolve `offset`/`dy` que
    fazem o GDI desenhar fora do retangulo. Menos provavel, porque o retangulo do run nao depende do glifo.
- Repro para separar (a) de (b), no Windows real, sem mudar `src/`: num teste temporario (ou no proprio
  `a_wide_character_under_a_match_is_tinted_whole`, imprimindo antes do `assert_eq!`), escrever a cor de cada pixel de
  `[origin(0,1), origin(0,3)) x [origin(0,0).y, +ch)` e a fonte de `Fallback::choose('中')` com seu `place()`.
  Se so o canto `(3cw-1, ch-1)` e fundo, e (a) (borda do GDI); se a coluna 2 inteira e fundo, e (b).
  Comando: `cargo test -p rterm --lib a_wide_character_under_a_match_is_tinted_whole -- --nocapture`.
- Status: aberto. Nao afeta o gate Wine (passa la). Esta no `windows-verify` (nao bloqueante). Nada foi alterado em `src/`:
  sem a medicao, uma correcao seria chute, e o teste so mede o canto.

## [CI real] Busca: selecao do texto com `picked == 0` no Windows (asserção de pixel exato em entrelinha fina)
- Data: 2026-11-02
- O que foi tentado: `verify.ps1` (job 125573350755) passo `test`,
  `platform::render::chrome::search::tests::a_selection_and_the_caret_follow_the_text` (`src/platform/render/chrome/search.rs:394`).
- Erro (log do job, verbatim):
  ```
  thread 'platform::render::chrome::search::tests::a_selection_and_the_caret_follow_the_text' (1376) panicked at src\platform\render\chrome\search.rs:394:9:
  0
  ```
  A mensagem e `"{picked}"`: nenhum pixel na linha do meio do campo, entre `x2` e `x4` (o "ll" de "hello"), tem a cor exata
  `p.selection`. O teste exige `picked > 2`.
- Analise (leitura do codigo):
  - `paint_search_field` (`search.rs:169`) pinta a selecao como um retangulo solido `(xa, y, xb-xa, text_h)` com `p.selection`,
    e depois o texto por cima com `draw_text_clipped` (GDI, `CLEARTYPE_QUALITY`, ver `src/platform/fonts.rs:56` e
    `src/platform/render/chrome.rs:241`).
  - O teste conta pixels de cor EXATA na linha do meio (`y = inp.y + inp.h/2`). Essa linha corta os dois tracos verticais do "l".
    As frestas entre os tracos tem 1 a 3 px. Com ClearType, cada traco espalha cobertura parcial (franjas coloridas) pelos
    vizinhos; se a fresta inteira fica com franja, nenhum pixel e exatamente `p.selection`, e o contador da zero. Com a
    rasterizacao do Wine, que e em tons de cinza, a fresta sobra com a cor pura e o teste passa.
  - Hipotese forte, nao confirmada: premissa de rasterizacao da fonte (ClearType no Windows, cinza no Wine), como no bloco
    do fallback_render. Nao ha evidencia de que a selecao nao foi pintada: o retangulo e preenchido antes do texto.
- Repro para confirmar, no Windows real, sem mudar o teste: imprimir, para `x` em `x2..x4` e `y` em todas as linhas do campo,
  a cor do pixel (`pixel(&r, x, y)`) e marcar quais sao `p.selection`. Se as frestas sao franjas ClearType (cores fora de
  `p.selection` e de `p.foreground`), e a hipotese. Se ha linhas inteiras de `p.selection` fora do meio, o contador so
  precisava olhar outra linha.
- Correcao proposta (NAO aplicada, precisa do Windows para validar): amostrar a linha de baixo do retangulo de selecao
  (`y + text_h - 1`), que fica abaixo da linha de base de "hello" (nenhuma letra tem descendente, e o "l" termina na
  linha de base) e portanto nao tem tinta do texto; manter `picked > 2` no mesmo intervalo `x2..x4`. Isso nao enfraquece a
  asserção: a prova de que a selecao aparece dentro do texto continua sendo a contagem de pixels exatos no span.
- Status: aberto; so no `windows-verify` (nao bloqueante). Nada foi alterado em `src/` nem no teste.

## [CI real] check-ram no Windows: medicao vazia, o cmd.exe aparece no stdout e o rterm sai em ~0,3 s
- Data: 2026-11-02
- O que foi tentado: `verify.ps1` passo `check-ram` (job 125573350755): `Start-Process rterm.exe --measure-ram 2000 -Wait -RedirectStandardOutput`.
- Erro (saida relevante): `check-ram: nao foi possivel obter a medicao (saida: 'Microsoft Windows [Version 10.0.26100.33674]`
  `(c) Microsoft Corporation. All rights reserved.` `D:\a\rusty-terminal\rusty-terminal>', erro: '')`. Os horarios do log mostram o
  passo com ~0,27 s, abaixo dos 2000 ms da medicao: o rterm saiu antes de imprimir `working_set_kb=`.
- Analise: a mesma assinatura do BLOCKED.md, entrada [M1]: o filho do pseudo console recebe os handles padrao do PAI, e o banner do cmd
  vai para o stdout do pai. Sob Wine, `lib.sh` (`wine_with_open_stdin`) resolve mantendo o stdin aberto; com stdin em EOF o cmd.exe
  sai na hora e o rterm (que fecha quando o shell termina) nao chega a medir. O `Start-Process` do `check-ram.ps1` deixava o stdin
  herdado do runner.
- Correcao aplicada (nao verificada no Windows): `Invoke-Rterm` (scripts/lib.ps1) passou a usar `System.Diagnostics.Process` com o
  stdin redirecionado e nunca fechado (mesma ideia do `wine_with_open_stdin`), stdout/stderr lidos de forma assincrona, espera com
  limite (120 s; mata o processo se estourar), e o codigo de saida entrou na mensagem de falha do `check-ram`. Afeta tambem `bench.ps1`
  e `bench-startup.ps1` (mesmo helper). Nao rodei PowerShell aqui (nao ha `pwsh` no container): so a checagem estatica do `check-ps1-parity`.
- Confirmar no proximo CI: se a linha `check-ram:` com `working_set=` aparece. Se a mensagem ainda mostrar so o banner, o problema e
  o pseudo console do Windows real (o M1 deixou de ser so Wine): nesse caso e BUG DE PRODUTO em `src/platform/pty.rs`. Hoje
  `spawn_in_list` zera o `STARTUPINFOEXW` e nao passa `STARTF_USESTDHANDLES`, entao em tese o filho deveria ir para o pseudo console;
  investigar com um teste que escreve `echo marker` e le o pipe de saida do `Pty` (tests/pty_headless.rs), sem o wrapper do PowerShell.
  - Status (2026-11-04): era exatamente isso. Sem `STARTF_USESTDHANDLES` o filho herda os std handles do processo
    que o criou (ver [M1], topo). Corrigido em `spawn_in_list`; o teste de regressao esta em `tests/pty_conpty.rs`.
    O `Invoke-Rterm` com stdin aberto continua valendo (e o pipe de saida nao e mais vazado para o `check-ram`).

## [CI real] `cargo test` parou no primeiro binario com falha: a maior parte da suite nunca rodou no Windows real
- Data: 2026-11-02
- O que foi tentado: os dois passos de teste em Windows real (`verify.ps1` passo `test`; e o passo bloqueante do `windows-build`).
- Erro (saida relevante): no `verify.ps1`, a ultima linha de teste e `error: test failed, to rerun pass `-p rterm --lib``; nao aparece
  nenhum `Running tests\<arquivo>` de `tests\pty_conpty.rs`, `tests\window.rs`, `tests\keyboard_e2e.rs`, `tests\splits.rs`, `tests\tabs.rs`,
  `tests\shell_ui.rs`, `tests\stress_window.rs`, `tests\pty_headless.rs`. No passo bloqueante, so `fallback_render` rodou; `resources`,
  `glyphs_render`, `mods_host` e `mods_examples` tambem nao rodaram.
- Correcao aplicada: `--no-fail-fast` nos passos de teste de `verify.sh`, `verify.ps1` e `ci.yml`. Sem isso, a proxima rodada em Windows
  real continua escondendo binarios. O status real desses testes em Windows continua DESCONHECIDO ate o proximo run.
- Status: aberto (medir no proximo run). Os integration tests com ConPTY/janela sao exatamente os que o BLOCKED.md do M1/M12 disse que
  so um Windows real prova.

## [UI.2] Modal (`Ctrl+,`) no Windows real: "quebra a tela atrás e fica deslocado" (v0.1.0-alpha.2)
- Data: 2026-11-03
- O que foi tentado: relato de usuário em Windows real (alpha.2): ao abrir o modal, o terminal atrás quebra e o
  painel aparece deslocado, no meio da tela. Reproduzido sob Wine 9 + Xvfb com `LogPixels` 96, 144 e 192 (janela
  restaurada, com 1 aba e com split, redimensionada com o modal aberto; `scripts/modal-dpi.sh`). Medido por
  `GetPixel` na janela e pelo log do build de depuração (`rterm: modal open ... outer= backdrop= cell= dpi=`).
  O painel cai exatamente em `core::modal::panel_layout` em todos os casos, e a faixa de abas não é tocada.
- Achado real (reproduzido e corrigido): ao fechar, o fundo escurecido ficava no padding e nas sobras da grade
  (um pixel do padding ia de (22,24,29) para (13,14,16)). Corrigido em `modal_close` (`modal_wipe_backdrop`).
  `tests/modal_dpi.rs` falha sem a correção.
- **Resolvido em 2026-12-03 (a "tela quebrada"):** depois de desenhar o painel, `modal_paint` deixava o renderizador
  apontado para ele; numa janela de um painel só, `with_pane` não reaplica a geometria, e todas as linhas do shell
  passavam a sair na origem do painel (texto deslocado para baixo e para a direita, durante o modal depois de uma
  mudança e para sempre depois de fechar). Não aparecia nos testes porque o filho deles não escrevia nada na tela
  (só o cursor, que as comparações ignoram). Corrigido com `apply_pane_geometry` no fim de `modal_paint`; teste com
  texto em `tests/modal_dpi.rs`. O texto abaixo fica como registro do que tinha sido descartado.
- Não reproduzido: o deslocamento do painel e a "tela quebrada" vistos no Windows real. Causas testadas e descartadas
  sob Wine: unidades mistas (lógico x físico; o app é per-monitor v2, e cada cálculo usa `ChromeMetrics::scaled` e a
  célula medida no mesmo DPI); origem da pintura do corpo (a sombra é sobre a mesma área que as linhas); painel
  com split (o anel e o cursor do painel da direita ficam escurecidos como os da esquerda); janela de tamanho
  diferente do padrão e redimensionar com o modal aberto (o painel e o fundo seguem o tamanho novo).
  Limites do Wine: `ShowWindow(SW_MAXIMIZE)` não redimensiona a janela X no Xvfb sem gerenciador de janelas
  (a captura mostra só o retângulo antigo, com ou sem modal), então a maximização real e o `WM_NCCALCSIZE` com a
  moldura sumida não foram testados; `WM_DPICHANGED` real (entre monitores de escala diferente) também não.
- Erro (saída relevante): nenhum erro de geometria sob Wine. Sob Windows real, o relato não traz log nem captura.
- Hipótese (não confirmada): o que o usuário viu como deslocamento vem de uma destas causas, que só o Windows real
  mostra: (a) a janela maior que a tela (`--size` ou janela salva com mais que a área de trabalho): o painel é
  centrado na janela, e parte dela fica fora da tela; (b) a moldura do DWM na maximização (`extend_top_one_pixel`,
  `nc_calc_size`), que mudaria a área do cliente; (c) `WM_DPICHANGED` entre monitores, com o modal aberto.
- Próximo passo (humano): em Windows real, rodar o roteiro W-6.14 (docs/WINDOWS-CHECKLIST.md) e, se o problema
  voltar, anexar captura da tela inteira, a escala, o tamanho da janela e se ela estava maximizada ou fora da tela.
  Se for (a), a correção é limitar a janela à área de trabalho na criação e no `WM_DPICHANGED`; não foi feita aqui
  porque não há prova de que seja a causa.

## [CI real 3] Terceiro CI em Windows real (run `41726037237`, job `126230932643`): o que mudou e o que segue aberto
- Data: 2026-11-04. Log: `DIAG|` / `FAILED TEST|` / `RERUN` do job (o artefato não foi baixado; só o log do job).
- Status por item (detalhe nas seções abaixo):
  1. `utils --test windows` (`applet_is_chosen_by_program_name`): **corrigido** (teste; asserção igual).
  2. Instalador (`msi-check`): **corrigido** (o script que falhava era `msi-check.py`, chamado pelo `verify.ps1`
     quando há Python; `msi-check.ps1` já não chamava `bash` no main). Versão do MSI nativa no Windows.
  3. `fallback_render` (3 testes) e os 2 testes de pixel exato de `src/`: **corrigidos** o que era premissa de
     teste (fonte, ClearType, cadeia embutida); **um** caso (`a_wide_character_under_a_match_is_tinted_whole`) segue
     aberto e NÃO foi relaxado. Batch x one-by-one: sem bug de deslocamento no código (ver abaixo).
  4. `tests/window.rs` clipboard: **retry com backoff** (2 s) e falha com mensagem clara. A causa do `SetTimer` como
     "último log" **não** é foco: ver a análise abaixo.
  5. `mods_window` (`tests/mods_window.rs:245`): **só análise**.
  6. Registro: `docs/WINDOWS-CHECKLIST.md` (terceiro CI), `PROGRESS.md`.

### [CI real 3] 1. `applet_is_chosen_by_program_name`: não era rename; era `fs::hard_link` entre unidades
- O erro está em `utils/tests/windows.rs:140:31`: é `fs::hard_link(BIN, &link).unwrap()` (o pedido falava de rename; a
  linha 140 é o hard link). `BIN` fica na pasta de build (D:) e a pasta temporária na do sistema (C:): hard link não
  cruza unidades (`ERROR_NOT_SAME_DEVICE`, 17).
- Correção: o hard link sai da cópia `cat.exe` que o próprio teste já cria na pasta temporária (`fs::hard_link(&exe, &link)`).
  A asserção (`WC.EXE` -> applet `wc`) não mudou. Sob Wine: `utils --test windows` 17 passam.

### [CI real 3] 2. `msi-check`: onde estava o `bash`
- O log `64 PASS, 6 FAIL, 1 SKIP` tem o formato de `scripts/msi-check.py` (não do `.ps1`). `verify.ps1` roda o `.py`
  quando há Python (no runner há). As 6 checagens de versão chamavam `bash scripts/build-msi.sh --product-version`;
  no Windows `bash` é o launcher do WSL, sem distribuição, e falha. O `.ps1` do main já chamava `build-msi.ps1` nativo.
  (O registro do CI anterior chamou essa linha de "msi-check (PowerShell)": o nome estava errado.)
- Correção: `scripts/msi-version.ps1` (nova): a função `Get-MsiProductVersion`, a tabela única do lado PowerShell.
  `build-msi.ps1` faz dot-source dela (mesma tabela, mesma mensagem de erro). `msi-check.ps1` checa os vetores e as
  versões recusadas pela função e, de novo, pelo `build-msi.ps1 -ProductVersionOnly`; nenhuma checagem chama bash, wsl ou sh.
  `msi-check.py`: no Linux o caminho é o mesmo (`bash build-msi.sh --product-version`); no Windows (`os.name == "nt"`)
  roda `powershell -File build-msi.ps1 -Version <v> -ProductVersionOnly`. A checagem "tabela igual nos dois scripts"
  lê `msi-version.ps1` (a tabela saiu do `build-msi.ps1`).
- Verificado: `python3 -I scripts/msi-check.py` (Linux, com wixl) 95 PASS; `scripts/check-ps1-parity.sh` ok (290).
  NÃO verificado: nenhum PowerShell neste container (`pwsh` ausente). Os `.ps1` novos só foram lintados pelo
  check-ps1-parity. Confirmar no próximo run do `windows-verify`.

### [CI real 3] 3. `fallback_render` e os pixels exatos: o que era premissa e o que segue aberto
- **`missing_glyphs_come_from_the_fallback_list_not_the_primary_box` (`:172`, `dpi 96: col 2`)**: premissa de fonte.
  Sem lista, `Fallback::choose` usa a cadeia EMBUTIDA do produto (`core/fallback.rs`, `builtin_chain`), que no Windows
  tem Segoe UI Symbol: ela desenha U+276F e U+2713 mesmo sem lista. Isso é comportamento de produto, não bug. O caso
  "sem lista" agora usa U+0378/U+0379 (não atribuídos: nenhuma fonte tem). O caso "com lista" não mudou.
- **`a_batch_of_cells_draws_like_the_cells_one_by_one` (`:236`, `column 0`)**: leitura do código, sem bug de posição:
  em `paint_fallback`, a origem do glifo `k` é `x + col_k*cw + offset_k` tanto no lote quanto sozinho (o `dx` do
  glifo anterior recebe `offset_k+1 - offset_k`, e `col_k+1 - col_k == cells_k`; conferido à mão para dois glifos e
  para um par substituto). O `ETO_CLIPPED` usa o retângulo do lote, que é mais largo que o da célula sozinha: a
  franja de ClearType na borda da célula pode diferir, e o glifo não. A comparação agora é dos traços (pixels mais da
  metade do caminho do fundo até o texto): mesma caixa (bounding box) e até 10 % dos traços diferentes. Um deslocamento de
  1 px muda a caixa. Se o Windows ainda falhar aqui, a diferença é de posição: é BUG REAL; o teste imprime, com
  `--nocapture`, quantos pixels diferem no total.
- **`style_inverse_and_the_block_cursor_apply_to_fallback_glyphs` (`:291`)**: `any(p == bg)` exigia um pixel com
  cobertura total, que um traço fino de ClearType pode não ter. Agora: algum pixel mais perto do fundo do que do
  texto na metade do caminho (`nearer`). O mesmo no cursor de bloco. Ainda não alcançado no Windows: a asserção de
  borda `4*cw-1` do cursor (linha ~316), que vem depois.
- **`search::...a_selection_and_the_caret_follow_the_text` (`search.rs:394`, `picked == 0`)**: aplicada a proposta
  deste bloco: a contagem agora é na linha de baixo do retângulo de seleção (`top + text_h - 1`, abaixo da linha de
  base de "hello", sem descendentes; nenhum traço chega lá). O intervalo `x2..x4` e `picked > 2` não mudaram. O caret
  continua na linha do meio.
- **`mark_tests::a_wide_character_under_a_match_is_tinted_whole` (`render.rs:1621`)**: NÃO relaxado. Leitura do código:
  o run `[col1, col3)` é preenchido por `fill` (ETO_OPAQUE) e por `paint_fallback` (ETO_OPAQUE|ETO_CLIPPED) no MESMO
  retângulo. O pixel `(3cw-1, ch-1)` (canto que o teste lê) e o `(2cw-1, ch-1)` (que passa no Windows) estão nesse
  retângulo. Logo, a evidência (só a última coluna do run fica com o fundo) aponta para o GDI: ETO_OPAQUE não pinta a
  coluna da borda direita, ou algo a sobrepõe. Se for isso, é **BUG REAL DE PRODUTO**: uma faixa de 1 px com a cor de
  fundo na borda direita de cada run destacado (seleção e marca). Não é fonte nem AA, e afrouxar o teste esconderia o
  defeito. A mensagem da asserção agora imprime a última coluna do espaçador (de cima para baixo) e a linha de baixo
  (da esquerda para a direita): é a medição que faltava. Próximo passo: `cargo test -p rterm --lib
  a_wide_character_under_a_match_is_tinted_whole -- --nocapture` no Windows real; se a coluna `3cw-1` é a única com o
  fundo, o defeito é esse; se a faixa é a célula inteira, é outro caminho (ver a análise acima).

### [CI real 3] 4. `tests/window.rs`: clipboard e "último log" `SetTimer id=1 ms=530`
- **Clipboard (`:525`, `reset the clipboard`, `Access denied`)**: `OpenClipboard` devolve `ERROR_ACCESS_DENIED` quando
  outro processo tem o clipboard aberto. Os testes da janela já são serializados pelo `ONE_WINDOW_AT_A_TIME` (os 17
  testes que abrem janela pegam o lock; conferido em `tests/window.rs`), então não é concorrência dentro do binário.
  Quem segura é outro processo: o próprio `rterm` (um clique direito copia e abre o clipboard) ou um gerenciador. Por
  isso `set_clipboard` (novo) tenta de novo com backoff (10 ms dobrando, até 200 ms) por até 2 s; se ainda falhar, o
  teste falha com "OpenClipboard failed for 2 s ... The test is not skipped". Os 4 `set_text` do arquivo passam por ele.
  `tests/shell_ui.rs:316` tem o mesmo padrão (`expect`), fora do escopo desta rodada.
- **O `SetTimer id=1 ms=530` NÃO prova que a janela não tem foco.** Esse log sai em `update_blink_timer`, que só arma o
  timer de piscada com `self.focused` (`WM_SETFOCUS`, `src/platform/window.rs`). A linha no stderr prova que a janela
  RECEBEU foco no runner. O que o stderr de um build de depuração traz são só `SetTimer`/`KillTimer` (e `rterm: input`
  e `latency` só com `RTERM_INPUT_LOG`/`RTERM_LATENCY_LOG`). Então "último log = SetTimer" quer dizer só que nada mais
  foi logado, não que a entrada não chegou.
- Quais esperas faltam, e o que cada uma depende:
  - Os testes de clipboard (duplo/triplo clique, arrastar, colar, OSC 52) esperam um texto que o CHILD escreve
    (`echo MARKERWORD>CON`) e que o `rterm` põe no grid antes de o clique selecionar. Se a saída do filho não chega ao
    grid, nenhum clique copia. Isso é o bug de herança de handles do ConPTY (BLOCKED "[M1]" e o trabalho do outro agente
    em `src/platform/pty.rs`): a causa provável, não o foco.
  - Os de entrada (`mode_9001...`, `latency_log...`) esperam linhas `rterm: input` que saem quando a tecla vira bytes
    para o PTY. Mensagens postadas com `PostMessageW` vão para o `WndProc` sem precisar de foco; então, pelo código, a
    entrada não depende do foco. Não dá para separar, sem log no WndProc, entrada que não chega de entrada que não gera
    bytes (WM_KEYDOWN sem WM_CHAR, e `TranslateMessage` usa o estado do teclado da thread do runner).
- **Hipótese que segue (não confirmada, sem correção aplicada): janela errada.** `find_window()` usa `FindWindowW` com
  a classe `rtermWindow` e nome nulo: devolve a PRIMEIRA janela da classe no desktop, de qualquer processo. Um teste que
  falha por `expect` (ex.: o do clipboard, `:525`) sai SEM matar o filho (`Child` não tem `Drop` que mate; só
  `give_up` mata), e o `rterm` do filho segue vivo até o fim do `--measure-ram` (40 s nos testes de clipboard). Os
  testes seguintes podem então postar mensagens na janela desse filho órfão, e o filho do próprio teste nunca recebe
  nada. Isso explica "espera linhas que não chegam" sem ter de culpar o foco. Teste que separa: no `find_window`,
  logar `GetWindowThreadProcessId` da janela achada e comparar com `child.id()`; e ver se a janela de cada teste bate com
  o PID do filho. Correção provável (NÃO aplicada, sem a medição): achar a janela pelo PID do filho e matar o filho num
  `Drop` de guarda.
- Próximo passo: em Windows real, medir o PID da janela achada por `find_window` contra o do filho, e a cor da
  primeira célula do grid depois do `echo` (para o item do ConPTY).

### [CI real 3] 5. `mods_window::enabled_mods_see_events_make_requests_and_a_denied_request_is_refused` (`:245`): só análise
- A linha 245 é a asserção da notificação `rterm: mods: probe: notify probe: title hello title`. As asserções antes dela
  (`engine loaded`, `enabled probe, denied`, e `send_text pane=` ao menos duas vezes) PASSARAM no runner. Então o
  engine carrega e os pedidos de `pane_opened` são executados, no mesmo processo do teste.
- A notificação vem de outro caminho: o teste manda `\x1b]0;hello title\x07` com `WM_COPYDATA` (`feed_active_tab`, que
  exige `RTERM_FEED=1`), o `after_output` põe o `title_changed`, `mods_title` dispara o evento, e o mod chama
  `rusty.notify`. Esse caminho depende de a mensagem `WM_COPYDATA` chegar à janela DESTE processo.
- Hipótese forte, consistente com o log: `wait_for_window()` usa o mesmo `find_window()` (primeira janela da classe, de
  qualquer processo, ver item 4). Se a janela achada é de outro processo, os `send_text` (que vêm de `pane_opened`, sem
  feed) saem deste processo, mas o `WM_COPYDATA` vai para o outro. Mesmo mecanismo do item 4. Teste que separa: logar o
  PID da janela de `wait_for_window` contra `child.id()`.
- Nenhum código alterado. Mesma correção sugerida no item 4 (achar a janela pelo PID do filho).

### [CI real 3] O que não foi possível medir neste container
- Nenhum Windows, nenhum PowerShell (`pwsh`), nenhum log do artefato. Tudo acima é leitura de código, mais o Wine 9
  (Xvfb). Sob Wine: `fallback_render` 7 passam; `utils --test windows` 17 passam; `platform::render` (lib) 33 passam;
  `window` e `mods_window` compilam (não rodados aqui: exigem o display e os processos de janela).
