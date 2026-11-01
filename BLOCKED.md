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
