# Progresso

**Milestone atual:** M1

(`scripts/check-ram.sh` e `scripts/check-ram.ps1` leem a linha acima para escolher o limite em `scripts/ram-limits.txt`; mantenha o formato.)

## Última sessão

M0 concluído: esqueleto completo da arquitetura do PLAN.md, `build.rs` gerando a tabela de largura Unicode 16.0.0 a partir de `data/`,
`--measure-ram` funcionando e `scripts/verify.sh` verde (build, testes nativos e sob Wine, clippy, deps, RAM, tamanho, pureza do `core`).
Medidas sob Wine: `.exe` de 262144 bytes; working set ~7,7 MB e private ~1,8 MB (limite 10 MB).
O gate de RAM usa working set; a decisão está em `docs/ENVIRONMENT.md`.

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

## M1 — ConPTY headless

Aceite: teste automatizado manda `echo marker123` e lê `marker123` de volta; o processo filho morre
junto com o terminal; nenhum handle vazado.

- [ ] 1. `src/sys/`: bindings de `CreatePipe`, `CloseHandle`, `ReadFile`, `WriteFile`, `CreatePseudoConsole`, `ResizePseudoConsole`, `ClosePseudoConsole` (kernel32) e tipos `COORD`/`HANDLE`. Testes de tamanho/layout das structs.
- [ ] 2. `src/sys/`: `STARTUPINFOEXW`, `InitializeProcThreadAttributeList`, `UpdateProcThreadAttribute` (`PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE`), `CreateProcessW`, `PROCESS_INFORMATION`, `WaitForSingleObject`, `TerminateProcess`.
- [ ] 3. `platform/pty.rs`: `Pty::spawn(cmdline, cols, rows)` com pipes, pseudo console e processo filho; fechar as pontas do lado do PTY depois do `CreateProcessW`; strings W com terminador nulo.
- [ ] 4. `platform/pty.rs`: thread de leitura contínua que envia chunks por `std::sync::mpsc`; `write_input(&[u8])`; `resize(cols, rows)`.
- [ ] 5. Encerramento limpo: `Drop` fecha o pseudo console, mata o filho (Job Object com `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` para o filho morrer junto com o terminal), junta a thread de leitura, sem vazar handles.
- [ ] 6. Teste de integração (`tests/pty_conpty.rs`, `cfg(windows)`): `cmd /c echo marker123` e leitura de `marker123`; teste do filho morrendo ao dropar o `Pty`; contagem de handles (`GetProcessHandleCount`) antes/depois. Obs.: ConPTY exige Windows 10 1809+ e **pode não funcionar sob Wine 9**. Se não funcionar, registrar em `BLOCKED.md` e marcar o teste `#[ignore]` apenas com motivo documentado e rodá-lo no `verify.ps1`.
- [ ] 7. `main.rs`: **TODO do M0** — chamar `AttachConsole(ATTACH_PARENT_PROCESS)` nos modos `--headless`/`--screenshot` (o release usa o subsistema GUI, então hoje stdout/stderr só funcionam quando redirecionados). Implementar `--headless` básico: sobe o PTY, despeja a saída crua em stdout por N segundos/até o filho sair.
- [ ] 8. Atualizar `bench.sh`/`check-ram.sh` se o `--headless` virar o modo de medição de RAM do milestone; rodar `verify.sh` e (quando houver Windows) `verify.ps1`.

## Pendências de milestones futuros (anotadas no M0)

- Falha do `verify` por regressão de RAM > 10% em relação ao `BENCHMARKS.md` (PLAN.md, Testes): não implementado no M0 para não prender o baseline; fazer no M11 junto do passe de performance.
- Os `.ps1` nunca foram executados (sem pwsh aqui): validar na primeira oportunidade em Windows.

## Núcleo antecipado (layout/config)

Núcleo puro de M7/M8/M9, feito fora da ordem do PLAN (sem Win32, sem `unsafe`). Ainda não está ligado à janela.

- `src/core/layout.rs`: `Tabs` (nova aba, fechar, mover, selecionar, próxima/anterior, renomear), árvore de splits (`Node`, `Dir`, `Direction`) e `PaneId` opaco. Operações: dividir o foco, fechar painel (o irmão assume o lugar; o último painel fecha a aba), foco por direção e por ponto, redimensionar pelo teclado (ajusta o split ancestral mais próximo que tem a borda), divisórias (`divider_at`/`drag_divider`), `layout`/`dividers` em inteiros. Mínimo de painel via `Geometry::min_pane`. `Dir::Vertical` é divisória vertical (lado a lado) e `Dir::Horizontal` é horizontal (empilhado).
- `src/core/config.rs`: parser `chave = valor` com seções (`parse`, `parse_report`, `reload`), valores tipados com erro por linha, temas (`[themes.<nome>]` sobre o tema embutido `campbell`), atalhos (`KeyChord`, `KeyName`, `Action`) e `none` para desligar um atalho padrão. Erro rejeita o arquivo inteiro e `reload` mantém a configuração anterior. Chave ou seção desconhecida só gera aviso.
- `config.example.ini` na raiz documenta todas as chaves com os valores padrão. Um teste garante que ele equivale a `Config::default()`.
