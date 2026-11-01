# Terminal leve em Rust — Plano para agente 24/7

Nov 1, 2026 · @FL4K

## Objetivo e metas

Um emulador de terminal nativo pra Windows 10 1809+ / 11, em Rust só com `std` + FFI Win32, com mouse e teclado completos, TUIs rodando perfeitas, abas e splits. Toda meta abaixo tem que ser medida por script, não por impressão.

| Métrica | Meta | Como medir |
| --- | --- | --- |
| Working set, 1 aba ociosa | < 10 MB | `GetProcessMemoryInfo` no próprio processo (sem contar conhost e shell) |
| Working set, 4 abas × 2 splits | < 25 MB | mesmo, após abrir 8 painéis com scrollback cheio |
| CPU ociosa | \~0% (sem timers acordando à toa) | Process Explorer / contador de wakeups |
| Startup até 1º frame | < 50 ms | timestamp no `main` vs primeiro `WM_PAINT` |
| Latência tecla → pixel | < 10 ms | log de timestamp do `WM_KEYDOWN` ao `BitBlt` |
| Throughput | `type` de 100 MB sem congelar a UI | script de benchmark com arquivo gerado |
| Binário release | < 1 MB | tamanho do `.exe` |

**Funcionalidades obrigatórias:**

- Teclado: todos os modificadores, teclas de função, numpad, AltGr, IME, modo de aplicação de cursor/teclado, *bracketed paste*, kitty keyboard protocol (fase final).
- Mouse: reporte X10, 1002, 1003 e SGR 1006; roda; seleção com clique duplo/triplo; Shift ignora o app e seleciona.
- TUI: alternate screen, truecolor, 256 cores, estilos de cursor (DECSCUSR), *synchronized output* (modo 2026), focus events, OSC 52 (clipboard), OSC 8 (hyperlinks), largura correta de CJK/emoji.
- Abas e splits: árvore de layout com splits H/V, redimensionar por teclado e mouse, foco por clique, atalhos configuráveis.
- Scrollback com limite configurável, busca e seleção.
- Config em arquivo texto simples, recarregado sem reiniciar.

## Política de dependências

Padrão é zero crates. Uma dependência só entra se cumprir as três regras abaixo, e cada uma fica registrada em `DEPS.md` com o motivo.

1. Reimplementar custaria mais de \~2 semanas de trabalho do agente ou é área de alto risco de bug sutil.
2. Não aumenta a RAM ociosa em mais de 1 MB nem puxa dependências transitivas pesadas.
3. Não traz runtime async, GPU, webview nem framework de UI.

| Peça | Decisão | Motivo |
| --- | --- | --- |
| Bindings Win32 | Feito à mão (`extern "system"`, `#[repr(C)]`) | \~60–80 funções, controle total |
| Janela e loop de mensagens | Win32 cru | `winit` não ajuda nada aqui |
| Renderização | GDI (`ExtTextOutW`, `BitBlt`) | API C plana, leve; DirectWrite exige COM |
| Parser VT | Próprio (state machine do Paul Williams) | Pequeno e testável |
| Largura Unicode | Tabela gerada por `build.rs` sem deps a partir do `EastAsianWidth.txt` | Evita `unicode-width` |
| Config | Parser próprio estilo `chave = valor` com seções | TOML não vale o custo |
| Única exceção cogitável | Nenhuma no início; reavaliar só no milestone de ligaduras/emoji colorido | Shaping completo (HarfBuzz) é onde a regra 1 pode valer |

O `Cargo.toml` tem que ter `[dependencies]` vazio, checado por script a cada commit (ver Testes).

## Arquitetura

A regra central: tudo que é lógica (parser, grid, layout, encoding de input) vive em `src/core/`, sem Win32 e sem `unsafe`. A camada Win32 só move bytes e pixels, o que deixa quase tudo testável sem janela.

&#91;embedded content: fluxo de dados · núcleo puro vs camada Win32\]

Cada painel de split é uma sessão própria (ConPTY + parser + grid); o Layout só decide quem tem foco e onde cada grid é desenhado.

```text
src/
  main.rs             args: --headless, --screenshot, --config
  core/               puro, sem unsafe, testável em qualquer SO
    vt/parser.rs      state machine (Paul Williams)
    vt/handler.rs     aplica ações do parser no grid
    grid.rs           células de 8 bytes, cursor, modos
    scrollback.rs     linhas antigas compactadas
    input.rs          teclado e mouse → sequências
    layout.rs         árvore de abas e splits
    config.rs         parser chave = valor
    width.rs          inclui a tabela gerada pelo build.rs
  platform/           Win32, todo o unsafe fica aqui ou em sys/
    window.rs         janela, loop de mensagens, DPI
    render.rs         GDI, double buffer, linhas sujas
    pty.rs            ConPTY + thread de leitura
    clipboard.rs
  sys/                bindings extern "system" escritos à mão
build.rs              gera tabela de largura (sem deps)
tests/golden/         *.in / *.out
scripts/              verify.ps1, check-deps.ps1, check-ram.ps1, bench.ps1
```

## Milestones

São 12 milestones em ordem estrita. O agente só passa pro próximo quando o `verify.ps1` está verde e todos os critérios de aceite do atual estão marcados no `PROGRESS.md`.

1. **M0 — Esqueleto e verificação.** Workspace, profile de release, `verify.ps1`, `check-deps.ps1`, `check-ram.ps1`.
   - Aceite: `verify.ps1` roda build + testes + clippy + checagem de deps e sai com código 0.
2. **M1 — ConPTY headless.** Spawn de `cmd`/`pwsh` via ConPTY, thread de leitura, escrita de input, `ResizePseudoConsole`, encerramento limpo.
   - Aceite: teste automatizado manda `echo marker123` e lê `marker123` de volta; o processo filho morre junto com o terminal; nenhum handle vazado.
3. **M2 — Parser VT + grid (núcleo puro).** Sem nenhuma chamada Win32. CSI, ESC, OSC, DCS (ignorado), SGR completo, scroll regions, insert/delete de linha e caractere, wrap pendente, origin mode, save/restore de cursor, tabs, alternate screen.
   - Aceite: testes golden (bytes de entrada → snapshot do grid em texto) passando; zero `unsafe` neste módulo.
4. **M3 — Janela + render GDI.** Janela Win32, DPI per-monitor v2, double buffer, redesenho só das linhas sujas, cursor piscando com timer só quando focado.
   - Aceite: `dir`, `git log` e um TUI simples renderizam certo; RAM ociosa < 10 MB; CPU ociosa \~0%.
5. **M4 — Teclado completo.** Tradução de virtual keys pra sequências, modificadores, AltGr, IME, modos DECCKM/DECKPAM.
   - Aceite: tabela de testes tecla → bytes cobrindo todas as combinações; vim, less e fzf utilizáveis.
6. **M5 — Mouse, seleção e clipboard.** Modos de reporte X10/1000/1002/1003, codificação SGR 1006, seleção (duplo e triplo clique, Shift força seleção), copiar/colar, bracketed paste, OSC 52.
   - Aceite: testes de encoding de mouse; seleção funciona dentro e fora de apps com mouse ativo.
7. **M6 — Scrollback e busca.** Armazenamento compacto das linhas antigas, limite configurável, busca incremental.
   - Aceite: 100 mil linhas de scrollback ocupando < 8 MB; busca acha texto que quebrou entre linhas.
8. **M7 — Abas.** Barra de abas desenhada em GDI, cada aba é uma sessão independente.
   - Aceite: abrir/fechar/reordenar por teclado e mouse; fechar aba libera a memória da sessão.
9. **M8 — Splits.** Árvore binária de layout, divisões H/V, resize por teclado e arrastando, foco por clique.
   - Aceite: testes da árvore de layout (puro, sem Win32); 4 abas × 2 splits < 25 MB.
10. **M9 — Config, temas e atalhos.** Arquivo de config, temas de cores, keybinds, hot reload.
    - Aceite: config inválida não derruba o terminal, só loga e mantém a anterior.
11. **M10 — Polimento de TUI.** Synchronized output (2026), focus events, DECSCUSR, OSC 8 clicável, kitty keyboard protocol, fallback de fonte sob demanda.
    - Aceite: nvim, btop, lazygit e helix sem artefatos visuais.
12. **M11 — Passe de performance.** Benchmarks de throughput e latência, profiling, corte de alocações.
    - Aceite: todas as metas da tabela de Objetivo batidas e registradas em `BENCHMARKS.md`.

## Testes e verificação

O agente não enxerga a janela, então tudo que importa tem que ser verificável sem olhar: a lógica fica num núcleo puro testável e o Win32 vira uma casca fina.

- **Núcleo puro** (parser, grid, scrollback, layout de splits, encoding de teclado e mouse, config): testes unitários e golden comuns, rodam em qualquer plataforma.
- **Testes golden do grid:** arquivos `tests/golden/*.in` com bytes de entrada e `*.out` com o snapshot esperado do grid (texto + atributos resumidos). Bug corrigido vira um caso novo.
- **Modo `--headless`:** roda o ConPTY + parser sem janela e despeja o grid em texto. Permite testar comandos reais (`cmd /c dir`, scripts de escape) ponta a ponta.
- **Screenshot de verificação:** `--screenshot out.bmp` renderiza o grid via GDI num bitmap fora da tela e salva. Serve pra comparar render contra referência sem precisar de olho humano.
- **Fuzz caseiro do parser:** gerador de bytes aleatórios com seed fixa (sem crate), checando que nunca dá panic e o cursor fica sempre dentro do grid.
- **Benchmarks:** `bench.ps1` mede RAM, startup, throughput e latência e grava em `BENCHMARKS.md`. Regressão > 10% em RAM falha o `verify.ps1`.

**`verify.ps1` — gate de todo commit, nesta ordem:**

1. `cargo build --release` sem warnings.
2. `cargo test` (unitários + golden + headless).
3. `cargo clippy -- -D warnings`.
4. `check-deps.ps1`: falha se `[dependencies]` ou `[build-dependencies]` tiver qualquer entrada fora do `DEPS.md`.
5. `check-ram.ps1`: sobe o terminal, espera 2 s, lê o working set e compara com a meta do milestone.

Requisito de ambiente: o agente precisa rodar numa máquina **Windows** (ConPTY e GDI não existem em Linux). Uma VM Windows dedicada é o mais seguro pra 24/7.

## Como rodar o agente 24/7

O agente roda em sessões curtas e independentes, uma tarefa por sessão, com todo o estado em arquivos do repo e no git. Sessão longa acumula contexto, degrada e trava; sessão curta que relê o estado nunca perde o fio.

**Arquivos de estado no repo:**

| Arquivo | Pra que serve | Quem escreve |
| --- | --- | --- |
| `CLAUDE.md` | Regras fixas do projeto (seção abaixo) | Você |
| `PLAN.md` | Este plano exportado | Você |
| `PROGRESS.md` | Milestone atual, checklist de tarefas pequenas, o que foi feito na última sessão | Agente |
| `BLOCKED.md` | Tarefas travadas: o que tentou, erro, hipótese | Agente |
| `DEPS.md` | Dependências aprovadas e motivo (começa vazio) | Você aprova, agente propõe |
| `BENCHMARKS.md` | Histórico de RAM, startup, throughput, latência | `bench.ps1` |

**Ciclo de cada sessão:**

1. Ler `CLAUDE.md`, `PROGRESS.md`, `BLOCKED.md` e o `git log` recente.
2. Pegar a próxima tarefa não marcada do milestone atual. Se o milestone não tem tarefas, quebrar em tarefas de no máximo \~1 hora e gravar no `PROGRESS.md`.
3. Implementar com testes.
4. Rodar `verify.ps1`. Verde → commit com mensagem descritiva e marcar a tarefa. Vermelho → corrigir; após 3 tentativas falhas, reverter (`git restore`), registrar em `BLOCKED.md` e encerrar a sessão.
5. Atualizar `PROGRESS.md` com um resumo de 2–3 linhas e encerrar.

**Script de loop (`run-agent.ps1`), esboço:**

```powershell
while ($true) {
    if (Test-Path STOP) { break }
    claude -p (Get-Content prompts/session.md -Raw) --dangerously-skip-permissions
    if ($LASTEXITCODE -ne 0) { Start-Sleep -Seconds 300 }  # limite de uso / erro: espera
    git push origin HEAD 2>$null
    Start-Sleep -Seconds 10
}
```

**Proteções:**

- Rodar numa VM Windows isolada, sem credenciais pessoais, porque o modo sem permissões deixa o agente executar qualquer comando.
- Trabalhar numa branch `agent`; você faz merge na `main` depois de revisar.
- Criar um arquivo `STOP` na raiz para parar o loop limpo ao fim da sessão.
- Se `BLOCKED.md` tiver 3 entradas do mesmo milestone, o agente para e espera você (evita queimar uso girando em falso).
- Revisar o `git log` e o `BENCHMARKS.md` uma vez por dia.

## CLAUDE.md e prompt de sessão

Cole o primeiro bloco como `CLAUDE.md` na raiz e o segundo como `prompts/session.md`.

```markdown
# Terminal leve — regras do projeto

Emulador de terminal para Windows em Rust. O plano completo está em PLAN.md.

## Regras inegociáveis
- [dependencies] e [build-dependencies] vazios. Nova dependência só com entrada aprovada em DEPS.md. Se achar que precisa de uma, proponha no BLOCKED.md e siga sem ela.
- Nada de GPU, COM, DirectWrite, webview, async runtime ou framework de UI.
- Bindings Win32 escritos à mão em src/sys/. Todo unsafe fica em src/sys/ ou src/platform/, com comentário // SAFETY:.
- O núcleo (src/core/) não chama Win32 e não usa unsafe.
- Nunca enfraqueça, pule ou apague um teste para fazer o verify passar.
- Nunca aumente a meta de RAM em check-ram.ps1.
- Um commit por tarefa, só com verify.ps1 verde.

## Pegadinhas conhecidas
- Fechar as pontas dos pipes do lado do PTY depois de CreateProcessW.
- Ler a saída do ConPTY continuamente numa thread dedicada.
- ResizePseudoConsole em todo WM_SIZE / mudança de layout.
- Strings para APIs W: encode_utf16 + terminador nulo.
- Nenhum timer rodando com a janela ociosa e sem foco.

## Estilo
- Funções pequenas, sem abstração especulativa.
- Cada célula do grid com no máximo 8 bytes.
```

```markdown
Você está numa sessão autônoma do projeto de terminal. Faça UMA tarefa e encerre.

1. Leia CLAUDE.md, PROGRESS.md, BLOCKED.md e git log -20.
2. Se BLOCKED.md tiver 3 ou mais entradas do milestone atual, escreva "AGUARDANDO HUMANO" no topo do PROGRESS.md e encerre sem mudar código.
3. Pegue a próxima tarefa não marcada do milestone atual em PROGRESS.md. Se não houver tarefas, quebre o próximo milestone do PLAN.md em tarefas de no máximo ~1 hora, grave no PROGRESS.md e encerre.
4. Implemente com testes.
5. Rode .\verify.ps1. Se falhar, corrija. Após 3 tentativas falhas: git restore ., registre em BLOCKED.md (tarefa, erro, hipótese) e encerre.
6. Verde: git commit com mensagem descritiva, marque a tarefa, escreva 2-3 linhas do que fez em PROGRESS.md, commit, encerre.
7. Se todos os critérios de aceite do milestone estiverem cumpridos, marque o milestone como concluído e avance o "milestone atual".
```
