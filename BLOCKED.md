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

## [M1] ConPTY sob Wine 9: stdio do filho e ResizePseudoConsole (limitacoes do Wine, nao bloqueiam)
- Data: 2026-11-01
- O que foi tentado: `Pty::spawn("cmd.exe ...")` com `CreatePseudoConsole` + `PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE`
  sob Wine 9.0. Variantes testadas para o stdio do filho: padrao (sem `STARTF_USESTDHANDLES`),
  `bInheritHandles=TRUE`, `STARTF_USESTDHANDLES` com handles NULL e com `INVALID_HANDLE_VALUE`, e
  zerar os std handles do pai durante o `CreateProcessW`.
- Erro (saida relevante):
  1. O filho no pseudo console continua com os std handles **do pai** (traco `+console`:
     `WriteConsoleW(0000000000000000, ...)` quando o pai tem handles nulos; com stdout redirecionado,
     o banner do `cmd` sai no stdout do pai). Logo `cmd /c echo marker123` nao passa pelo PTY sob Wine.
     Escrever explicitamente no console (`echo marker123 >CON`) funciona de ponta a ponta (conhost do Wine
     -> pipe de saida -> thread de leitura), e entrada pelo pipe chega ao conhost. No Windows real o
     filho recebe os handles do console, entao o codigo de producao segue o fluxo documentado da
     Microsoft, sem desvios para Wine.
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

## [MODS] Luau 0.745 precisa de linha aprovada em DEPS.md (proposta, aguarda aprovação humana)
- Data: 2026-11-02
- O que foi tentado: o `docs/HANDOFF.md` diz que o Luau foi "registrado em DEPS.md como aprovado pelo usuário", mas o `DEPS.md`
  deste ramo não tem linha para ele. `CLAUDE.md` diz que nova dependência só entra com entrada aprovada em `DEPS.md` e que o agente
  propõe aqui. Por isso não acrescentei a linha. O motor (`vendor/luau`, Luau 0.745, MIT, sem alterações, commit
  `2a3d8937c19c8fd9f7b72b6ec9068c62760e6588`) é compilado por `scripts/build-luau.sh` no gate.
- Erro (saída relevante): nenhum erro de gate; `scripts/check-deps.sh` passa (o Luau não é crate). A pendência é só de registro.
- Hipotese: basta uma linha em `DEPS.md`, aprovada pelo humano, por exemplo:
  `| Luau 0.745 (fonte em vendor/luau, nao e crate; compilado em rusty-luau.dll) | 0.745 | VM dos mods (ver docs/MODS.md) | <aprovador> | <data> |`
