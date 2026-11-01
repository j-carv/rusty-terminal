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
