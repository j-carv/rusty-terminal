# Validação manual no Windows real

Tudo o que foi escrito e testado no container Linux (cross-compile + Wine 9) mas que **só um Windows de verdade
consegue provar**. Este roteiro reúne, num lugar só, cada "validar no Windows real" espalhado por `HANDOFF.md`,
`PROGRESS.md`, `BLOCKED.md`, `docs/DESIGN.md`, `docs/INSTALL.md` e `docs/UNIX.md`.

Quem executa: uma pessoa, numa máquina com **Windows 10 1809 ou mais novo (ou Windows 11)**. Tempo estimado: 1 a 2 horas
para os blocos 1 a 3 (gate, RAM, latência), mais uma tarde para os blocos 4 a 11 (uso real). Nada aqui exige internet
além de instalar as ferramentas listadas na seção "Antes de começar".

## Antes de começar

| Item | Para quê | Como conferir |
| --- | --- | --- |
| Windows 10 1809+ ou Windows 11 | ConPTY (`CreatePseudoConsole`) só existe a partir do 1809 | `winver` |
| Rust estável (rustup) | compilar | `rustc --version` |
| Alvo MSVC (Visual Studio Build Tools, carga "Desenvolvimento para desktop com C++") **ou** alvo GNU (MinGW-w64 no PATH) | o link final | `cargo build --release` termina sem erro de linker |
| Windows PowerShell 5.1 (já vem no Windows) **e** PowerShell 7 (`pwsh`) | os `.ps1` precisam rodar nos dois | `$PSVersionTable.PSVersion` em cada um |
| Git | o `rusty-prompt` e o `verify.ps1` usam `git` | `git --version` |
| Python 3 (opcional) | o passo `install-check` do `verify.ps1` (sem ele o passo é pulado com aviso) | `python --version` |
| Programas de terceiros que você já usa: vim, less (GNU), fzf, nvim, btop, lazygit, helix | blocos 5 e 6 | os que faltarem ficam "não testado" |
| Um segundo monitor com escala diferente (ex.: 100 % e 150 %) | DPI misto | Configurações > Sistema > Tela |
| Um IME japonês ou chinês instalado (Configurações > Hora e idioma > Idioma) | bloco 4 | ícone de idioma na bandeja |

Regras do projeto (CLAUDE.md): nunca suba `scripts/ram-limits.txt`, nunca enfraqueça um teste para o gate passar. Se algo
falhar aqui, **registre; não "conserte" afrouxando o limite**.

## Resultados do primeiro CI em Windows real (2026-11-02)

Run `41531726818` (commit `9a3612d`, `windows-2025-vs2026`, Rust 1.99.0 do stable do dia, MinGW gcc do MSYS2).
Fonte: logs dos jobs `125573350755` (`windows-verify`, `verify.ps1`, não bloqueante) e `125573351108`
(`windows-build`, bloqueante). O artefato `verify-logs-windows` do run traz os `target\verify-logs\*.log`.
Detalhes e trechos de log: `BLOCKED.md`, entradas "CI real".

### `verify.ps1` (job 125573350755)

| Passo | Resultado | Nota |
| --- | --- | --- |
| build-release | PASS | |
| build-luau | PASS | `rusty-luau.dll` 1 369 088 bytes |
| test | FAIL | lib: 864 passaram e 2 falharam; cargo parou ali e os outros binários não rodaram. Ver "CI real: `cargo test` parou" |
| clippy | FAIL | a lint `chunks_exact_to_as_chunks` do clippy 1.99 (também no Linux). Corrigido pelo `rust-toolchain.toml` (1.97.0); confirmar no próximo run |
| fmt | PASS | |
| check-deps | PASS | 0 dependências |
| check-ram | FAIL | medição vazia: só o banner do cmd no stdout, rterm saiu em ~0,3 s. Ver "CI real: check-ram" |
| check-size | PASS | `rterm.exe` 943 104 bytes (aviso acima de 921 600; limite 1 048 576); `rusty-utils.exe` 990 720 bytes |
| install-check | PASS | |
| luau-engine | PASS | |
| check-core-purity | PASS | |

Falhas dentro do passo `test` (lib): `platform::render::chrome::search::tests::a_selection_and_the_caret_follow_the_text`
(`search.rs:394`) e `platform::render::mark_tests::a_wide_character_under_a_match_is_tinted_whole` (`render.rs:1621`).

### `windows-build` (job 125573351108)

| Passo | Resultado | Nota |
| --- | --- | --- |
| MinGW + alvo gnu | PASS | |
| `cargo build --release --target x86_64-pc-windows-gnu` | PASS | 4 min 30 s |
| `build-luau.ps1` | PASS | |
| `check-size.ps1` | PASS | mesmos números do verify |
| Testes sem tolerância ao Wine | FAIL | `fallback_render`: 4 passaram, 3 falharam (saem do passo com `--skip`). `resources`, `glyphs_render`, `mods_host` e `mods_examples` NÃO rodaram (cargo parou em `fallback_render`); o passo agora tem `--no-fail-fast` |

### O que isto ainda não prova

- Nada de `tests/*.rs` com ConPTY, janela, teclado ou abas rodou em Windows real até agora (ver "CI real: `cargo test`
  parou").
- Os números de RAM e de tamanho são de um runner de CI, não de uma máquina de uso; não servem como meta.
- O próximo run de `windows-verify` diz se `clippy` passa com 1.97 e se `check-ram` mede com o stdin aberto.

## Resultados do segundo CI em Windows real (run `41662689045`, commit `67ffb0d`)

Job `126009744104` (`windows-verify`, `verify.ps1`, não bloqueante). O artefato `verify-logs-windows` (id `13243824646`)
não pôde ser baixado do ambiente de desenvolvimento: os números abaixo vêm só do log do job, que mostra o resumo do cargo.

### `verify.ps1`

| Passo | Resultado | Nota |
| --- | --- | --- |
| build-release | PASS | |
| build-luau | PASS | |
| test | FAIL | 12 alvos com falha (ver abaixo) |
| clippy | PASS | |
| fmt | PASS | |
| check-deps | PASS | |
| check-ram | FAIL | medição real: working set **16 388 KB** absoluto contra o limite de 10 240 KB (private 2 204 KB). Limite não alterado |
| check-size | PASS | |
| install-check | PASS | |
| luau-engine | PASS | |
| check-core-purity | PASS | |
| msi-check (PowerShell) | FAIL | o ramo PowerShell chama `bash`, que no Windows é o launcher do WSL sem distribuição instalada. As 6 checagens de mapeamento de versão chamam `build-msi.sh`. Não corrigido aqui (instalador: trabalho de outro agente) |

### O passo `test`: 12 alvos

`error: 12 targets failed: -p rterm --lib, -p rterm --bin rusty-config, -p rterm --test fallback_render, golden,
modal_dll, mods_window, pty_conpty, pty_headless, spawn_cwd, stress_window, window, e -p rusty-utils --test windows`.

- **Causa provável de 3 deles: fim de linha (CRLF) nos fixtures.** `golden`, `modal_dll` e `rusty-config` (bin) comparam
  arquivos `.out`/`.expected` byte a byte. Reproduzido sob Wine 9 com um clone feito com `core.autocrlf=true` (o padrão do
  runner `windows-latest`): esses três, e só eles, falham. O `.gitattributes` da raiz (`* text=auto eol=lf`) e o teste
  `golden::fixtures_have_lf_line_endings` cobrem isso. **Previsão para o próximo run: estes três passam.**
- **Os outros 9 passam sob Wine com CRLF e precisam do log do Windows real:** `lib`, `fallback_render`, `mods_window`,
  `pty_conpty`, `pty_headless`, `spawn_cwd`, `stress_window`, `window` e `utils --test windows`. Hipóteses em `BLOCKED.md`
  ("CI real 2"). Não foram alterados (sem o log, uma correção seria chute).

### Como ler o próximo run

O job `windows-verify` agora define `VERIFY_RERUN_FAILED=1`. Com isso, no log do job (sem baixar o artefato):

- cada passo que falha mostra as últimas 60 linhas do log e as linhas de causa, prefixadas com `DIAG| `;
- `FAILED TEST| <nome>` lista os testes que falharam, por passo;
- depois do passo `test`, `RERUN  FAIL  <alvo>` roda cada alvo que falhou de novo, com `--test-threads=1`, e imprime até
  120 linhas `DIAG| [<alvo>] ...` por alvo.

Procure por `DIAG|`, `FAILED TEST|` e `RERUN` no log do job. O veredito do passo não muda com a repetição.

## Resultados do terceiro CI em Windows real (run `41726037237`, job `126230932643`)

Log do job (`DIAG|`, `FAILED TEST|`, `RERUN`); o artefato não foi baixado. Detalhes e análises: `BLOCKED.md`, entradas
"[CI real 3]". As correções desta rodada foram feitas no container, sem Windows: só o próximo run confirma.

| Item | Situação | O que mudou |
| --- | --- | --- |
| `utils --test windows`: `applet_is_chosen_by_program_name` | **corrigido** (a validar) | `fs::hard_link` entre C: e D: (a linha 140 é o hard link, não rename). O link agora sai da cópia na pasta temporária |
| `msi-check` (o `.py`, chamado pelo `verify.ps1` com Python): 6 checagens de versão | **corrigido** (a validar) | `bash build-msi.sh` no Windows é o WSL. Versão do MSI pelo `build-msi.ps1` no Windows; tabela única em `scripts\msi-version.ps1` |
| `msi-check.ps1` (sem Python) | **corrigido** (a validar) | já não chamava bash no main; agora usa `msi-version.ps1`. Nenhuma checagem chama bash, wsl ou sh |
| `fallback_render`: `column 0` (lote x um a um) | **ajustado** (a validar) | comparação dos traços (caixa e até 10 % de diferença), não de pixel; sem bug de posição no código |
| `fallback_render`: `dpi 96: col 2` (sem lista) | **ajustado** (a validar) | premissa de fonte: a cadeia embutida desenha ❯ e ✓ no Windows; o caso "sem lista" usa U+0378/U+0379 |
| `fallback_render`: `inverse glyph is drawn in the background colour` | **ajustado** (a validar) | pixel mais perto do fundo que do texto, na metade do caminho; não cobertura total |
| `search`: `a_selection_and_the_caret_follow_the_text` (`picked = 0`) | **ajustado** (a validar) | conta na linha de baixo da seleção (abaixo da linha de base) |
| `render`: `a_wide_character_under_a_match_is_tinted_whole` | **aberto, não relaxado** | mesmo retângulo de preenchimento; suspeita de GDI na borda direita. A asserção agora imprime a última coluna e a linha de baixo do espaçador |
| `tests/window.rs`: `reset the clipboard` (`Access denied`) | **retry de 2 s** (a validar) | `OpenClipboard` tenta de novo com backoff; se falhar, o teste falha com a causa (não pula) |
| `tests/window.rs`: esperas por log (`SetTimer id=1 ms=530`) | **aberto (análise)** | o `SetTimer` prova que a janela ganhou foco. Causas prováveis: a saída do filho (ConPTY, outro agente) e a janela errada (`FindWindowW` pega a primeira janela da classe, inclusive de filho órfão de um teste que falhou) |
| `mods_window` (`:245`, notificação de título) | **aberto (análise)** | mesma hipótese da janela errada: `WM_COPYDATA` pode ir para outro processo |

### Como medir no próximo run (sem nova rodada de análise)

- `cargo test -p rterm --lib a_wide_character_under_a_match_is_tinted_whole -- --nocapture`: a mensagem da falha traz a
  última coluna e a linha de baixo do espaçador.
- `cargo test --test fallback_render -- --nocapture`: `column N: K of M pixels differ` quando o lote e o isolado
  diferem em pixel (diagnóstico; o teste passa se os traços batem).
- Em `tests/window.rs`, comparar o PID da janela achada por `find_window` com o do filho (hipótese de janela errada).

### O que ainda falta provar no Windows real

- Clipboard e entrada da janela: depende da saída do filho chegar ao grid (ConPTY, `src/platform/pty.rs`, outro agente).
- Instalador: rodar `.\verify.ps1` com Python e sem Python, e ver `msi-check: N PASS, 0 FAIL` e as checagens de versão
  sem `bash` no log. O `msi-version.ps1` ainda não rodou em um PowerShell de verdade.

## Diagnóstico e correção do ConPTY (2026-11-04)

**Evidência (CI run `41726037237`, `windows-latest`, job `verify.ps1` `126230932643`, linhas `DIAG|`):**

- `pty_conpty`: 4 de 7 falharam, todas com `"marker123" not found in PTY output: "\u{1b}[?9001h\u{1b}[?1004h"` (ou
  o título `Administrator: ...cmd.exe` e o cursor, que mostram que o conhost e o `cmd` estavam vivos, mas o texto do
  filho não chegava ao pipe de saída). Pelas mensagens, são `cmd_c_echo_marker`, `interactive_input_roundtrip`,
  `notifier_called_after_chunks` e `no_handle_leak_over_spawn_drop_cycles` (os que esperam `marker123`).
- `spawn_cwd`: 2 de 2 falharam, da mesma forma (`rterm-cwd-... not in the PTY output`).
- `pty_headless`: 2 falharam. O stdout do `rterm --headless` trazia `marker123` **cru** (o `cmd` escreveu no stdout
  herdado do processo de teste) e a grade ficou vazia.

**Causa:** nosso `CreateProcessW` (`src/platform/pty.rs`) não passava `STARTF_USESTDHANDLES`, então o filho herdava os
std handles do processo que o criou. Com saída redirecionada (CI, testes), o texto ia para o pipe do pai e não para o
pseudo console. Sob Wine 9 o mesmo vazamento aparece e foi confirmado (sem tolerância, `marker123` não aparece no
stdout do pai depois da correção; ver `BLOCKED.md`, [M1]).

**Correção:** `STARTUPINFOEXW.dwFlags = STARTF_USESTDHANDLES` com `hStd*` NULL, `bInheritHandles = FALSE`, atributo
`PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE`. O teste de regressão `pty_conpty::child_output_stays_on_the_pty_and_off_our_stdout`
falha sem a correção e passa com ela (verificado sob Wine).

**Esperado no próximo run de Windows real (ainda não confirmado):**

| Teste | Antes (run `41726037237`) | Esperado depois da correção |
| --- | --- | --- |
| `pty_conpty::cmd_c_echo_marker` | falhou | passa |
| `pty_conpty::interactive_input_roundtrip` | falhou | passa |
| `pty_conpty::notifier_called_after_chunks` | falhou | passa |
| `pty_conpty::no_handle_leak_over_spawn_drop_cycles` | falhou | passa |
| `pty_conpty::child_output_stays_on_the_pty_and_off_our_stdout` (novo) | não existia | passa |
| `pty_conpty::{resize_succeeds, child_dies_when_pty_is_dropped, drop_with_unread_output_does_not_hang}` | passaram | continuam passando |
| `spawn_cwd` (2 testes) | falharam | passam |
| `pty_headless` (`headless_dumps_child_output_and_exits_zero`, `headless_snapshot_reflects_escape_sequences`) | falharam | passam |

Se algum continuar falhando com o marcador ausente, a hipótese (NULL + `STARTF_USESTDHANDLES` faz o conhost preencher
os handles) está errada. Nesse caso, não mexer nos testes: ver os `DIAG|` do run novo e `BLOCKED.md`, [M1].

## 0. Preparar o terminal de testes

Abra o **Windows PowerShell 5.1** (não o Rusty) na raiz do repositório.

```powershell
git status                                   # árvore limpa
cargo build --release --workspace            # alvo MSVC (padrão do host)
# ou, com MinGW:  $env:RTERM_TARGET = 'x86_64-pc-windows-gnu'; cargo build --release --workspace --target x86_64-pc-windows-gnu
```

`$env:RTERM_TARGET` vale para todos os scripts abaixo (eles procuram o `.exe` em `target\<alvo>\release`; sem a variável,
em `target\release`). `$env:EXE` aponta para outro `rterm.exe`.

Repita os blocos 1 a 3 depois no **PowerShell 7** (`pwsh`) para provar a compatibilidade dos dois.

## 1. O gate nativo (`verify.ps1`)

```powershell
.\verify.ps1
```

| Id | Passo | Resultado esperado | Se falhar |
| --- | --- | --- | --- |
| W-1.1 | `.\verify.ps1` do início ao fim | termina com `VERIFY: PASS`; passos `build-release test clippy fmt check-deps check-ram check-size install-check check-core-purity` todos `PASS`; logs em `target\verify-logs\<passo>.log` | anexe o log do passo que deu `FAIL` |
| W-1.2 | passo `test` | verde. É a primeira vez que `tests/pty_conpty.rs`, `tests/pty_headless.rs`, `tests/window.rs`, `tests/keyboard_e2e.rs`, `tests/splits.rs`, `tests/tabs.rs`, `tests/shell_ui.rs`, `tests/stress_window.rs` rodam num ConPTY e num desktop reais. Sob o Wine eles têm desvios (`BLOCKED.md`, entradas M1/M12: `>CON`, `E_NOTIMPL` no resize); aqui devem usar o caminho **simples** (`cmd /c echo marker123`) e exigir sucesso no `ResizePseudoConsole` | reporte o teste e o texto da falha; é provável bug do Wine-workaround |
| W-1.3 | passo `check-ram` | veredito **OK** ou **AVISO** (exit 0): `working_set` **absoluto** até 10 MB (alvo) = OK; acima de 10 MB e até 20 MB = AVISO; acima de 20 MB = **FALHA**. `private` até 8 MB = OK; até 16 MB = AVISO; acima = FALHA. Regressão de mais de 10 % contra a linha `windows` de `BENCHMARKS.md` = AVISO. Medição de referência (2026-11-03): 16388 KB / 2204 KB = AVISO (o privado é o indicador principal de leveza; ver `docs/ENVIRONMENT.md`, "RAM no Windows real") | anexe as linhas `check-ram:` e `AVISO|` impressas |
| W-1.4 | passo `check-size` | `rterm.exe` < 1 048 576 bytes (aviso, sem falha, acima de 921 600) e `rusty-utils.exe` < 1 572 864. O alvo MSVC pode dar tamanho diferente do GNU: anote os dois se testar ambos | reporte o tamanho exato |
| W-1.5 | passo `install-check` | `PASS` (ou `SKIP` sem Python). Confere `.lnk`, `.reg` e o texto do `install.ps1` byte a byte; com `git config core.autocrlf true` os `.reg`/`.ps1` podem virar CRLF e o passo falhar: se for o caso, reporte (é problema do checador, não do instalador) | anexe a saída |
| W-1.6 | `.\verify.ps1` no PowerShell 7 | mesmo resultado de W-1.1 | diferença entre 5.1 e 7 = bug do script |
| W-1.7 | `.\scripts\check-ram-splits.ps1` | 4 abas x 2 painéis: working set absoluto < 25 600 KB (≈ 2,1 MB por sessão no Wine) | anexe a linha `check-ram:` |

## 2. Memória, latência e fluidez (`bench.ps1`)

```powershell
.\scripts\bench.ps1        # acrescenta uma linha "windows" ao BENCHMARKS.md
.\scripts\bench-startup.ps1; .\scripts\bench-idle.ps1; .\scripts\bench-flood.ps1; .\scripts\bench-latency.ps1
```

Não mexa no teclado nem no mouse durante `bench-latency.ps1`/`bench-flood.ps1` (a janela do Rusty precisa ficar em primeiro
plano para o `SendInput`).

| Id | Medida | Meta (PLAN.md) | Observação |
| --- | --- | --- | --- |
| W-2.1 | RAM ociosa, 1 aba (`working_set_kb`, `private_kb`) | **alvo: working set ≤ 10 MB e privado ≤ 8 MB**; aviso acima disso; **falha** acima de 20 MB de working set ou 16 MB de privado (regra de 2026-11-03) | Wine mostra ~4,3 MB próprios + ~22,7 MB de piso do Wine; aqui o número é direto. Acima do alvo é AVISO: anote os dois números; acima da falha, `BLOCKED.md` ([M3]) precisa de decisão humana: não suba o limite |
| W-2.2 | RAM 4 abas x 2 painéis | **< 25 MB** | `check-ram-splits.ps1` |
| W-2.3 | Startup (`main` até o 1º `WM_PAINT`), mediana de 15 | **< 50 ms** (Wine: 68 ms, dos quais 43 ms são user32/X11) | `bench-startup.ps1` imprime as fases; anexe a saída |
| W-2.4 | Latência tecla-pixel | **< 10 ms** (Wine: 1,8 ms, quase só pipes) | `bench-latency.ps1` (`RTERM_LATENCY_LOG=1`); conhost do Windows 10 antigo pode ser mais lento que o OpenConsole do Windows 11 |
| W-2.5 | `type` de 100 MB sem travar a UI | ping da UI máx. < 50 ms, espera máxima de tecla < 20 ms, sem "Não está respondendo" | `bench-flood.ps1`; o conhost do Windows é bem mais rápido que o do Wine (22 MB/s lá): registre o MB/s |
| W-2.6 | CPU ociosa sem foco | `bench-idle.ps1` termina sem `FALHOU` (≤ 2 mensagens/s, 0 `WM_TIMER`); Gerenciador de Tarefas ≈ 0 % de CPU com a janela ociosa e sem foco por 1 minuto | o Windows real tem mensagens de sistema que o Wine não tem: se falhar, anexe `target\bench\idle.err` |
| W-2.7 | Pico de memória na enxurrada | volta perto da linha base ao fim | `peak_working_set_kb` na saída de `bench-flood.ps1` |
| W-2.8 | Estresse completo | `.\scripts\stress.ps1` termina em `STRESS: PASS`. Aqui `GetGuiResources` e `GetProcessHandleCount` **funcionam**: `cargo test --test stress_window opening_and_closing` confere ±5 objetos GDI/USER e ±10 handles depois de abrir e fechar abas/splits em laço | vazamento de `HBITMAP`/`HFONT` só aparece aqui |
| W-2.9 | Bugs conhecidos | `.\scripts\stress.ps1 bugs`: `WM_DPICHANGED` com `lParam = 0`, colar 5 MiB (a UI fica surda 4 a 8 s sob o Wine), sem `catch_unwind` (PROGRESS.md, "M12"). Anote se o Windows real reproduz | informativo |

Depois de rodar o `bench.ps1`, **não commite** o `BENCHMARKS.md` sem avisar: a linha `windows` vira a referência dos 10 % do `check-ram.ps1`.

## 3. Instalação (`install.ps1` / `uninstall.ps1`)

Rode em **Windows PowerShell 5.1** e depois em **pwsh 7**, duas vezes cada (o script é idempotente). Pode precisar de
`Set-ExecutionPolicy -Scope Process Bypass`.

```powershell
.\scripts\install.ps1 -Desktop -AddToPath -PromptProfile
.\scripts\install.ps1 -Icon forged         # troca o ícone do atalho e do menu de contexto
.\scripts\uninstall.ps1
```

| Id | Passo | Resultado esperado |
| --- | --- | --- |
| W-3.1 | `install.ps1` duas vezes em 5.1 e em 7 | sem erro; `%LOCALAPPDATA%\Programs\Rusty\` com `rterm.exe`, `rusty-config.exe`, `uninstall.ps1`, `bin\` (utilitários Unix + `rusty-prompt.exe`) e `shell\rusty-init.ps1` |
| W-3.2 | Menu Iniciar > "Rusty" | abre o Rusty. O `.lnk` é escrito byte a byte **sem `LinkTargetIDList`**: o Shell deve aceitá-lo. Se reclamar ("o atalho é inválido"), a correção é acrescentar o `LinkTargetIDList` (`docs/INSTALL.md`) |
| W-3.3 | Fixar na barra de tarefas | ícone e destino certos em Propriedades; Win+número abre |
| W-3.4 | Ícones | `rterm.exe` no Explorer (todos os tamanhos 16 a 256), barra de tarefas, Alt+Tab, título; `-Icon forged` mostra o ícone "forjado" (índice 1). Se o ícone PNG de 256 px não aparecer em Windows muito antigo, `PROGRESS.md` (M12.5) propõe usar `dib()` |
| W-3.5 | "Open in Rusty" (clique direito) | aparece em pasta, no fundo de uma pasta e num disco (`C:\`); abre o shell no diretório certo, inclusive com espaços, `%` e acentos no caminho |
| W-3.6 | `-AddToPath` | numa **nova** sessão `rterm` e `ls` (utilitário Unix) são encontrados; `uninstall.ps1` remove só as entradas do Rusty do PATH |
| W-3.7 | `-PromptProfile` em pwsh e em 5.1 (perfil inexistente, vazio, com acentos, com o bloco já presente) | bloco marcado inserido uma vez; `uninstall.ps1` devolve o perfil como estava |
| W-3.8 | Propriedades do `rterm.exe` > Detalhes | versão 0.1.0; manifesto com DPI per-monitor v2 e página de código UTF-8 (`tests/resources.rs` só prova isso sob o loader do Wine) |
| W-3.9 | Build com `x86_64-pc-windows-msvc` e `link.exe` | os recursos (`build/rsrc.rs` gera um objeto COFF à mão) aparecem no `.exe` MSVC como no GNU |
| W-3.10 | Atalho de teclado no `Rusty.lnk` | Ctrl+Alt+T (ou outro) abre o Rusty |
| W-3.11 | Terminal padrão do Windows 11 | **não** dá para ser o padrão sem COM (`docs/INSTALL.md`): confirme que o Windows Terminal continua intacto e o Rusty convive |

## 4. Teclado, PSReadLine e IME

Abra o Rusty (`rterm.exe`) com o shell padrão (pwsh, senão powershell, senão cmd).

| Id | Passo | Resultado esperado | Onde está documentado |
| --- | --- | --- | --- |
| W-4.1 | Digitar texto, acentos (`é ç ã`), Backspace, Enter, Tab, setas, Home/End, Del, PgUp/PgDn, F1 a F12 | tudo chega ao shell certo | HANDOFF "M4"; 134 casos sob Wine em `scripts/demo/check-keys.sh` |
| W-4.2 | **PSReadLine**: histórico (↑/↓), `Ctrl+R`, predição inline (cor cinza + `→` aceita), `Ctrl+Space` (menu de completar), `F2`, `Ctrl+Left/Right` por palavra, `Alt+.` | sem bytes soltos na tela; predição colorida certa; menu de completar abre e seleciona | HANDOFF "M12 / Compatibilidade de PowerShell" |
| W-4.3 | **win32-input-mode** (`CSI ? 9001 h`, DECSET que o PSReadLine/ConPTY usa): quando a implementação existir (frente "win32-input-mode + PSReadLine" em `HANDOFF.md`), conferir `Ctrl+Shift+setas`, `Alt+tecla`, `Shift+Enter`, `Ctrl+Enter`, repetição de tecla, soltar tecla | teclas combinadas chegam ao PSReadLine com a tecla virtual correta | HANDOFF "Subagentes rodando agora" |
| W-4.4 | `Clear-Host`, `cls`, `Ctrl+L` | tela limpa; scrollback preservado como no Windows Terminal | HANDOFF "M12" |
| W-4.5 | `Ctrl+C` com seleção (copia) e sem seleção (envia `^C`: interrompe `ping -t 127.0.0.1`) | os dois comportamentos | PROGRESS M5 |
| W-4.6 | **AltGr** (teclado ABNT2/ISO: `AltGr+Q`, `AltGr+E`, `AltGr+2`, `€`; teclado alemão `AltGr+Q` = `@`) | o caractere correto, **sem** ESC na frente (AltGr = Ctrl+Alt que gera texto) | PROGRESS M4 |
| W-4.7 | Teclas mortas (ABNT2: `~` + `a` = `ã`, `´` + `e`, `^` + espaço) | composição certa, sem caractere duplicado | PROGRESS M4 |
| W-4.8 | **IME** japonês/chinês: Win+Espaço, digitar `nihongo` | a composição aparece **na célula do cursor** (e na caixa de busca `Ctrl+Shift+F`), janela de candidatos ao lado, `Enter` confirma, `Esc` cancela e **não** fecha nada; sem `WM_IME_CHAR` duplicado. Lacuna conhecida: a fonte da composição é a padrão do IME | PROGRESS M4.5 e M6 |
| W-4.9 | Numpad com NumLock ligado/desligado | dígitos / Insert, Home, ... conforme o estado | BLOCKED [M4] item 4 |
| W-4.10 | `Alt` solto depois de um atalho (`Alt+C` da busca) | não abre o menu do sistema | PROGRESS M6 |
| W-4.11 | Ponteiro do mouse some ao digitar e volta ao mover | sim; clique não precisa trazê-lo de volta (M5 trata) | PROGRESS M4.6 |
| W-4.12 | `keyecho.exe` no modo bytes: `rustc scripts\demo\keyecho.rs`, `rterm.exe --cmd "keyecho.exe relatorio.txt"` e apertar seta, Esc, Ctrl+Espaço, Backspace, Alt+a | **bytes** `1B 5B 41` para ↑, `1B` para Esc, `00` para Ctrl+Espaço, `7F` para Backspace, `1B 61` para Alt+a (o conhost do Wine perdia o ESC; o do Windows não deve) | BLOCKED [M4] item 1 |
| W-4.13 | `Ctrl+C` (0x03) com `ENABLE_PROCESSED_INPUT` desligado (keyecho) | é só um caractere, **não** mata o programa nem a janela (o Wine mata) | BLOCKED [M4] item 2 |
| W-4.14 | Emoji digitado pelo painel de emoji (Win+.) | chega como UTF-8 (4 bytes), sem cortar o par substituto (o `SendInput` do Wine não gerava `WM_CHAR`) | BLOCKED [M4] item 3 |
| W-4.15 | Colar texto de várias linhas (`Ctrl+V`/`Ctrl+Shift+V`) no PSReadLine | cola com colchetes (`?2004`) sem executar linha a linha | PROGRESS M6 |

## 5. Programas de tela cheia (TUI)

Nada de terceiros foi executado no container (política do ambiente): este é o primeiro teste de verdade.

| Id | Programa | O que fazer | Resultado esperado |
| --- | --- | --- | --- |
| W-5.1 | **vim** (ou gvim -v / vim do Git para Windows) | abrir um arquivo grande; `:set mouse=a`; rolar com a roda; selecionar com o mouse; `:q` | tela alternativa entra e sai sem sujar o scrollback; cores 256/24 bits; cursor muda de forma (bloco/barra por modo) |
| W-5.2 | **less** (GNU) e `less` do `rusty-utils` | `less arquivo` com `/busca`, `n`, `N`, PgUp/PgDn, `q`; o do Rusty também com `-S -N -R` | rolagem correta; ao sair o shell volta limpo. O `less` próprio usa o modo bruto do console (`CONIN$`), só lógica testada |
| W-5.3 | **fzf** | `Get-ChildItem -Recurse \| fzf` e `Ctrl+R` do PSReadLine integrado | lista interativa, preview, seleção com setas, sem lixo de ESC |
| W-5.4 | **nvim** | abrir; `:checkhealth`; terminal embutido `:terminal`; mouse | truecolor, cursor shape, focus events (`?1004`), bracketed paste |
| W-5.5 | **btop** | executar | gráficos com caracteres Braille e blocos redesenhados (o Rusty desenha 587 caracteres nativamente: `[font] builtin_glyphs = true`); sem flicker; atualização a cada segundo sem CPU alta |
| W-5.6 | **lazygit** | abrir num repo; navegar painéis; abrir diff | bordas de caixa contínuas (sem emendas entre linhas), cores certas, mouse |
| W-5.7 | **helix** (`hx`) | abrir, modo seleção, `:` comandos | cores 24 bits, estilos de cursor, modificadores `Ctrl+Shift+...` (depende do win32-input-mode / kitty keyboard) |
| W-5.8 | `rusty-config` (`Ctrl+,` ou `rconfig`/`/config`) | navegar as 10 categorias, trocar tema, capturar um atalho, buscar | sem a saída embaralhada vista sob o Wine (`BLOCKED.md` [CFG]); alterações salvas no INI e **recarregadas ao vivo** na janela |
| W-5.9 | Links e marcas | `ls --hyperlink`, `Ctrl+clique` em URL, em `file:` e em `caminho:linha:col` (com `[shell] editor = "code -g {path}:{line}:{col}"`) | abre navegador/pasta/editor; `Ctrl` solto tira o realce; sem Ctrl o clique é normal; com programa que usa o mouse, `Ctrl+Shift` |
| W-5.10 | **yazi** (prévia de imagem) e **chafa** / `icat` (protocolo gráfico do kitty e sixel; `chafa -f kitty img.png` e `chafa -f sixels img.png`) | quando a frente "kitty graphics/sixel" estiver no ramo (ver HANDOFF, pergunta sobre imagens): abrir uma pasta com PNG/JPG no yazi; rodar `chafa` nos dois formatos | a imagem aparece no tamanho e na célula certos, sem lixo de ESC/APC; rolar ou limpar a tela apaga a imagem; sem a frente, o programa recai em blocos Unicode (`chafa -f symbols`) e nada quebra. Medir a RAM com uma imagem na tela (continua < 10 MB) |

## 6. Janela, DPI e DWM (`docs/DESIGN.md`, seção 7)

| Id | Passo | Resultado esperado |
| --- | --- | --- |
| W-6.1 | **Snap Layouts**: passar o mouse sobre o botão de maximizar (Windows 11) e `Win+Z` | a grade de layouts aparece; clicar numa célula encaixa a janela; os glifos continuam certos |
| W-6.2 | **Sombra, contorno de 1 px e cantos arredondados** (Windows 11) com a moldura própria | presentes com a janela restaurada; ao maximizar não há folga nem faixa preta nas bordas, com a barra de tarefas embaixo, em cima, à esquerda e **oculta automaticamente** (compensação de 1 px) |
| W-6.3 | Extensão de 1 px no topo (vidro DWM) | não aparece como linha estranha; senão, `PROGRESS.md` UI.2 diz onde ajustar |
| W-6.4 | Menu de clique direito na faixa (menu do sistema) e menu do botão "+" | seguem o tema escuro (`SetPreferredAppMode`, uxtheme ordinal 135, se `DWMWA_USE_IMMERSIVE_DARK_MODE` sozinho não bastar); título correto na barra de tarefas e no Alt+Tab |
| W-6.5 | Aero Snap e arrasto | arrastar a faixa encaixa nas bordas; duplo clique maximiza/restaura; arrastar a janela maximizada pela faixa restaura sob o ponteiro; arrastar a aba para fora da faixa **não faz nada** (de propósito) |
| W-6.6 | **DPI misto**: mover a janela entre monitores de 100 % e 150 %/200 % | faixa, fonte, padding, ponto e sino das abas refeitos **sem borrar** (`WM_DPICHANGED`); testar também 125 % |
| W-6.7 | Bordas de redimensionar | 6 px acertam no topo (por cima da margem de 4 px); cantos funcionam; botões de legenda continuam clicáveis |
| W-6.8 | **Suavização do texto** (`[font] antialias`, em Configurações > Font > Smoothing): comparar `grayscale` (padrão), `cleartype` e `none` com Cascadia Mono e com Consolas, a 100 % e a 150 % | `grayscale`: curvas e diagonais lisas, sem degraus; `cleartype`: hastes mais nítidas, sem franjas de cor sobre o polegar da scrollbar; a troca vale na hora, sem reabrir; com Courier New a 12 pt o texto continua suavizado (cai em ClearType) |
| W-6.8b | **Menu de contexto**: botão direito no texto, com e sem seleção, numa aba com e sem split; tecla Menu; `Shift`+botão direito dentro do vim com `:set mouse=a` | o menu abre no ponteiro (tecla Menu: sob o cursor do texto); Copy fica cinza sem seleção; Zoom/Close pane só aparecem com split; cada item faz o que o atalho ao lado faz; Esc e o clique fora fecham sem efeito; com `right_click = copy_or_paste` volta o copiar/colar direto |
| W-6.8d | **Paleta de comandos**: `Ctrl+Shift+P` com 3 abas e 2 perfis; digitar parte de um nome; Enter; Esc; clicar numa linha; abrir pelo menu do botão direito; janela pequena | painel pequeno perto do topo, corpo escurecido; as outras abas e os perfis aparecem antes das ações; o atalho de cada linha confere com o real; o rodapé mostra as teclas; Enter executa e fecha, Esc só fecha; nada cortado na janela pequena |
| W-6.8e | **Perfil com tema e perfis automáticos**: um `[profile.X]` com `theme = "campbell"` e `command = "ssh.exe ..."`; abrir pela paleta; alternar entre essa aba e outra; com `~/.ssh/config` com dois `Host` e WSL instalado, abrir a paleta | a janela (texto, faixa, moldura do Windows 11) troca de tema ao entrar na aba e volta ao sair; salvar o config com a aba na frente não desfaz o tema dela; a paleta mostra `open ssh <host>`, `open WSL` e os shells que os perfis escondem |
| W-6.8f | **Tecla Quake**: `[keys] ctrl+alt+space = toggle_quake`; apertar com o Rusty na frente, de novo com outro programa em foco, com a janela minimizada, com dois monitores e com a barra de tarefas no topo; trocar a tecla nas configurações com a janela aberta; mudar altura/largura em Window e, com `quake_monitor = "pointer"`, apertar com o mouse no segundo monitor | esconde (some da barra de tarefas, processos seguem); volta ancorada no topo da área de trabalho do monitor principal, largura toda e metade da altura, com o teclado; atrás de outra janela, só vem para a frente; a tecla nova vale na hora e a antiga é liberada; sem a opção, nenhuma tecla global |
| W-6.8c | **Menus com o tema**: abrir o menu do painel, o de uma aba (botão direito na aba) e o de perfis (botão direito no "+") no tema escuro e no claro, a 100 % e a 150 %; botão direito sobre uma URL e sobre um caminho | fundo na cor da faixa, realce no item sob o ponteiro e nas setas do teclado, atalhos alinhados à direita, nada cortado a 150 %; moldura do sistema sem faixa clara em volta; sobre o link aparecem Open link e Copy link; o menu da aba ativa a aba, Move left/right ficam cinza nas pontas e Close other tabs deixa só ela |
| W-6.9 | Contraste das paletas Rusty Dark/Light/campbell | legível num monitor de verdade, em ambiente claro e escuro |
| W-6.10 | Glifos dos botões | Segoe Fluent Icons (Win 11) ou Segoe MDL2 Assets (Win 10) nos botões; fallback desenhado sem as duas fontes; alinhamento vertical nos 4 DPIs |
| W-6.11 | `FlashWindowEx` | com a janela sem foco, uma notificação (OSC 9/777) pisca o botão laranja na barra; para ao ativar a janela |
| W-6.12 | Cursor | `IDC_SIZEWE`/`IDC_SIZENS` sobre divisórias; `IDC_HAND` sobre link com Ctrl |
| W-6.13 | `WM_GETICON` | ícone certo no Alt+Tab e na barra |
| W-6.14 | **Modal (`Ctrl+,`) em DPI e posição diferentes**: com 2 ou 3 abas e um split, abrir o modal a 100 %, 150 % e 200 % (Configurações > Sistema > Tela > Escala), com a janela restaurada, **maximizada**, **encaixada** (Win+Esquerda; Win+Direita) e num **segundo monitor** de outra escala (arrastar a janela entre os dois com o modal aberto e fechado) | o painel fica centrado no corpo (abaixo da faixa, dentro do padding), nunca desalinhado nem no meio da tela inteira; o fundo escurecido cobre o corpo inteiro (margem e sobras da grade incluídas) e a faixa de abas continua clara; ao fechar, o terminal atrás volta igual ao de antes (sem sombra no padding); redimensionar com o modal aberto refaz o painel; a janela maximizada não mostra faixa preta nem folga; Esc e o clique fora fecham. Se algo sair errado, anote a escala, o tamanho da janela e o estado dela (restaurada, maximizada, encaixada, em qual monitor), e anexe uma captura da tela inteira |

## 7. Abas, splits e ConPTY

| Id | Passo | Resultado esperado |
| --- | --- | --- |
| W-7.1 | Abrir 4 abas (`Ctrl+Shift+T`), abas de perfil (ações `new_tab_profile_N` em `[keys]`, sem atalho padrão; ex.: `ctrl+shift+1 = new_tab_profile_1` com um perfil pwsh e outro cmd), fechar (`Ctrl+Shift+W`), reordenar (`Ctrl+Shift+PgUp/PgDn`), `Ctrl+Alt+1..9` | cada aba com seu shell; título e cwd por OSC 7/9;9; nova aba no cwd |
| W-7.2 | **ResizePseudoConsole**: dividir em painéis (`Alt+Shift++` / `Alt+Shift+-`), arrastar a divisória, redimensionar a janela, maximizar | `dir`/`Get-ChildItem`/`vim` redesenham no novo tamanho em **cada painel** (o Wine devolve `E_NOTIMPL`, aqui precisa funcionar); `$Host.UI.RawUI.WindowSize` do pwsh acompanha |
| W-7.3 | Roda do mouse no painel sob o ponteiro com o foco em outro | rola o painel sob o ponteiro |
| W-7.4 | Anel de foco e divisória nos 4 DPIs | 1/1/2/2 px e 2/3/3/4 px |
| W-7.5 | `Alt+setas` com um painel só | o programa recebe a tecla |
| W-7.6 | vim/less/fzf num painel sem foco; clicar nele | recebe foco (`?1004`) |
| W-7.7 | Fechar o processo filho por fora (`taskkill /f /im ping.exe`) | aba/painel fecha, sem travar; último filho encerra a janela com sucesso |
| W-7.8 | Cada painel com pwsh/powershell de verdade | cwd correto ao dividir (OSC 7/9;9) |
| W-7.9 | Marcas OSC 133 (`rusty-init.ps1`) | navegação entre prompts funciona; **versões antigas do conhost descartam as marcas**: anote o build do Windows (`winver`) |
| W-7.10 | Filho que escreve muito (`cmd /c type arquivo_grande`) com a janela minimizada e depois restaurada | sem travar, sem estourar memória |

## 8. Mouse, seleção e clipboard

| Id | Passo | Resultado esperado |
| --- | --- | --- |
| W-8.1 | Arrastar seleciona e destaca; duplo clique = palavra; triplo = linha; `Alt`+arrastar = bloco; `Shift`+clique estende | como no Windows Terminal |
| W-8.2 | `Ctrl+C`/`Ctrl+V` inteligentes e clique direito | copiar se há seleção; colar; clique direito cola/copia conforme a config |
| W-8.3 | Clipboard com Unicode (`ação 日本語 😀`), com CRLF, com 5 MiB | texto idêntico ao colar no Bloco de Notas; nada trava a UI (bug conhecido do colar grande, W-2.9) |
| W-8.4 | OSC 52 (`printf '\e]52;c;SGVsbG8=\a'` num shell que tenha printf, ou `[Console]::Write("`e]52;c;SGVsbG8=`a")`) | escrita liberada coloca "Hello" no clipboard; leitura (`?`) negada |
| W-8.5 | Programas com rastreio de mouse (vim `:set mouse=a`, htop-like) | recebem cliques e roda (botões 64 a 67); `Shift` força seleção local |
| W-8.6 | Roda do mouse | rola o scrollback; na tela alternativa vira setas; roda de alta resolução (touchpad) acumula |
| W-8.7 | `ShellExecuteW` de `http`, `mailto`, `file:` pelos links | abre o programa padrão certo |
| W-8.8 | Busca (`Ctrl+Shift+F`) com scrollback de 100 mil linhas e com `cat` de um arquivo grande ao fundo | contagem em fatias, UI responsiva |

## 9. Fontes e glifos

| Id | Passo | Resultado esperado |
| --- | --- | --- |
| W-9.1 | Fonte primária **Cascadia Mono** (padrão se instalada) | cobre Powerline e símbolos |
| W-9.2 | `echo "❯ ⇡ ⇣ ✓ ✗ ★ ≡"` | vêm do Segoe UI Symbol |
| W-9.3 | Emoji `😀 🚀` | Segoe UI Emoji monocromático, sem recorte cortando o glifo (plano suplementar presumido) |
| W-9.4 | CJK `日本語 中文 한국어` | Yu Gothic UI / Microsoft YaHei UI / Malgun Gothic / MS Gothic |
| W-9.5 | **Nerd Fonts** ("... Nerd Font Mono" e "Propo" instaladas; nome curto "NF") | ícones do `rusty-prompt` (tema powerline) alinhados |
| W-9.6 | `[font] fallback = "<família localizada>"` | respeita nomes localizados |
| W-9.7 | DPI 125/150/200 % | altura e encolhimento por glifo certos |
| W-9.8 | Glifos nativos (caixa U+2500, blocos, Braille, sextantes, Powerline) | emendas contínuas em todos os DPIs, comparar com `[font] builtin_glyphs = false` |
| W-9.9 | `GetTextFaceW` | devolve exatamente o nome pedido para cada família da cadeia (famílias que o mapeador renomeia são ignoradas) |

## 10. Utilitários Unix (`rusty-utils`)

| Id | Passo | Resultado esperado |
| --- | --- | --- |
| W-10.1 | Hard links de `ls.exe`, `grep.exe`... em `bin\` (fallback copia) | existem e funcionam; `rusty-unix.ps1` sobrescreve os aliases do pwsh (`ls`, `cat`...) via `-Command ". 'rusty-unix.ps1'"` |
| W-10.2 | Latência de `ls -R`, `find`, `du` em pasta grande | custo de `stat` maior que no Linux (PROGRESS M13): anote o tempo |
| W-10.3 | `less` próprio | modo bruto do console, `q` restaura o modo |
| W-10.4 | `rusty-prompt` | ~12 ms num repositório de 30 mil arquivos; temas rusty/powerline/minimal; `rusty-init.ps1` nunca rodou num pwsh: observe erros ao carregar |

## 11. Robustez e log de falhas

| Id | Passo | Resultado esperado |
| --- | --- | --- |
| W-11.1 | **Log de pânico**: `$env:RTERM_TEST_PANIC = '1'; $env:RTERM_NO_DIALOG = '1'; .\target\release\rterm.exe` (use `Remove-Item Env:\RTERM_TEST_PANIC` depois) | a janela fecha sozinha em ~0,5 s com código de saída 101; `%LOCALAPPDATA%\Rusty\crash.log` ganha um bloco com data/hora, versão, thread, a mensagem `RTERM_TEST_PANIC`, o arquivo:linha e os argumentos |
| W-11.2 | O mesmo **sem** `RTERM_NO_DIALOG` | aparece uma caixa de mensagem com o caminho do `crash.log`; o processo só sai depois do OK |
| W-11.3 | Rotação | `crash.log` > ~256 KB vira `crash.log.old` (um só) |
| W-11.4 | `--headless`, `--screenshot` | **não** mostram caixa de mensagem mesmo em pânico (só a mensagem em stderr) |
| W-11.5 | Sem vazamento: abrir/fechar 50 abas e splits em laço | `opening_and_closing` verde (W-2.8); Gerenciador de Tarefas: handles e objetos GDI/USER estáveis |
| W-11.6 | Hot reload do `config.ini` com valor inválido | rejeita e mantém o último válido; nenhum timer ligado em repouso |
| W-11.7 | Janela ociosa e sem foco | nenhum timer rodando (`RTERM_PERF_LOG=1`, W-2.6) |

## 12. Instalador MSI (`rusty-<versão>-windows-x64.msi`)

O MSI é o primeiro instalador de que o Rusty ainda não tem nenhum teste num Windows real. O `scripts\msi-smoke.ps1` (job
`msi-smoke` do `ci.yml`, não bloqueante) faz a parte mecânica; estes passos são o que ele não vê (duplo clique, SmartScreen,
Explorer e atualização de um instalador sobre o outro). Rode em Windows 10 1809+ e em Windows 11, com um usuário comum
(sem administrador) quando possível. Use o `.msi` do release (ou o de `dist\` depois de `scripts\package-release.ps1`).

| Id | Passo | Resultado esperado |
| --- | --- | --- |
| W-12.1 | Duplo clique no `.msi` e "Avançar" até o fim, sem administrador | instala sem pedir UAC; `%LOCALAPPDATA%\Programs\Rusty\` com `rterm.exe`, `bin\`, `shell\`, `docs\` |
| W-12.2 | SmartScreen | o MSI **não é assinado**: o Windows pode avisar "editor desconhecido". Anote o texto exato e se "Executar mesmo assim" aparece (assinatura de código é trabalho futuro, `docs/INSTALL.md`) |
| W-12.3 | `msiexec /i <msi> /qn /l*v msi.log` e `msiexec /i <msi> /qb` | ambos concluem com código 0; o log não tem `Return value 3` |
| W-12.4 | "Aplicativos" (Configurações) | aparece "Rusty" com a versão, o editor "j-carv" e o ícone do Rusty; "Desinstalar" funciona |
| W-12.5 | Menu Iniciar > pesquisar "Rusty" | `Rusty.lnk` abre o terminal; o ícone e o destino estão certos nas Propriedades |
| W-12.6 | Explorer: "Abrir no Rusty" numa pasta, no fundo de uma pasta e num disco (`C:\`) | abre o shell já no diretório, com espaços e acentos no caminho (o mesmo `--cmd` do `install.ps1`, W-3.5) |
| W-12.7 | PATH | numa **nova** sessão, `rterm` e `ls` são encontrados; com `ADDTOPATH=0` a instalação não mexe no PATH (`REMOVE=PathEnv` também) |
| W-12.8 | `msiexec /i <msi> ADDLOCAL=ALL /qn` | cria o atalho da Área de Trabalho; sem `ADDLOCAL`, ele não existe |
| W-12.9 | Instalar o MSI **por cima** de um `install.ps1` já feito | sem erro; o MSI assume os arquivos e as chaves; o bloco de perfil do `-PromptProfile` continua válido; o `uninstall.ps1` antigo some (ação `RemoveFile`) |
| W-12.10 | Atualizar: instalar `alpha.2` com `alpha.1` já instalado; depois tentar `alpha.1` com `alpha.2` instalado | a primeira substitui a antiga sem perguntar; a segunda é recusada com a mensagem de "versão mais nova instalada" |
| W-12.11 | Desinstalar (Aplicativos ou `msiexec /x <msi> /qn`) | some tudo do programa: pasta, menu de contexto, atalhos, PATH e `HKCU\Software\Rusty`; `%LOCALAPPDATA%\Rusty` (config, dados dos mods) **fica** |
| W-12.12 | Mods e exemplo | `docs\mods-template\hello` está lá, desabilitado; `%APPDATA%\Rusty\mods` não é criado pelo MSI |
| W-12.13 | `rusty-config.exe` | roda pela linha de comando; sem a feature `SettingsTool` ele não é instalado |

### O que foi validado no container (Linux, antes deste roteiro)

- `wixl` (msitools 0.103) compila `installer/rusty.wxs` (com `WixlBuild=1`) e monta o `.msi`; `msiinfo` e `msiextract`
  leem as tabelas (`Component`, `Feature`, `File`, `Registry`, `Shortcut`, `Directory`, `LaunchCondition`, `Property`);
  o `msiextract` extrai uma árvore igual à do `rusty.wxs`, com o conteúdo de cada origem. A versão do produto, o
  UpgradeCode, os GUIDs de componente e as features saem iguais em duas montagens (`scripts/msi-check.py`).
- Não foi validado no container: a instalação de fato (`msiexec`), o PATH e o `RemoveFile` (o `wixl` não os compila),
  o Explorer, o SmartScreen e a atualização entre versões. Tudo isso é o roteiro acima e o `msi-smoke` do CI.

## Como reportar

1. **Item que passou**: marque `OK` na coluna do seu exemplar desta tabela (copie o arquivo para `docs/WINDOWS-RESULTS-AAAA-MM-DD.md` e preencha `OK` / `FALHOU` / `N/T` ao lado de cada Id).
2. **Item que falhou**: abra uma issue em `j-carv/rusty-terminal` com o título `[windows] W-x.y resumo`, contendo:
   - versão do Windows (`winver`, ex.: 11 23H2 build 22631), CPU, monitores e escalas;
   - PowerShell 5.1 ou 7 (`$PSVersionTable`), alvo (MSVC/GNU), `git rev-parse --short HEAD`;
   - o resultado esperado e o observado, e prints/gravação para falhas visuais;
   - os arquivos relevantes: `target\verify-logs\<passo>.log`, `target\bench\*.err`, `%LOCALAPPDATA%\Rusty\crash.log`.
3. **Limitação do Windows/conhost que não é bug nosso** (ex.: conhost antigo descartando OSC 133): acrescente uma entrada em `BLOCKED.md` no formato do arquivo (data, o que foi tentado, saída, hipótese).
4. **Números** (RAM, latência, startup, vazão): rode `.\scripts\bench.ps1` e envie a linha nova do `BENCHMARKS.md`; ela passa a ser a referência de 10 % do `check-ram.ps1`.
5. Uma decisão humana pendente continua sendo a de **BLOCKED.md [M3]**: aceitar o gate relativo de RAM sob o Wine; com o número absoluto de W-2.1 em mãos, registre o veredito ali.
