# Handoff — estado atual do projeto (para retomar em outra sessão)

Atualizado pelo orquestrador a cada milestone. Repo no GitHub: `j-carv/rusty-terminal`.

**Branch de integração desta sessão (2026-11-01, sessão 2): `claude/rusty-terminal-handoff-5tehp2`**, criada a partir da `agent`
(da42170). O ambiente desta sessão só permite push nela; o trabalho novo fica lá até alguém fazer merge na `agent`.

## Como o trabalho está organizado
- Plano: `PLAN.md`. Regras: `CLAUDE.md`. Ambiente (Linux + cross-compile + Wine): `docs/ENVIRONMENT.md`.
- Progresso detalhado por milestone: `PROGRESS.md`. Travas conhecidas: `BLOCKED.md`.
- Gate: `scripts/verify.sh` (build Windows via mingw, testes nativos + Wine, clippy, fmt, deps, RAM, tamanho, pureza do core).
- Prints: `scripts/screenshot.sh <out.png> <seg> -- <args>` (Xvfb + Wine + ImageMagick) → `docs/screenshots/`.
- Setup do container: `rustup target add x86_64-pc-windows-gnu`; `apt-get install mingw-w64 wine` (Wine 9).

## Regras de trabalho (definidas pelo usuário)
- **Autonomia total:** trabalhar do início ao fim sem pedir permissão nem confirmação; tomar as decisões
  sozinho e documentá-las (`docs/ENVIRONMENT.md`, `PROGRESS.md`, `BLOCKED.md`).
- **O orquestrador nunca coda:** planeja, delega para subagentes, revisa, faz merge e push. Código,
  scripts e testes são sempre escritos por subagentes.
- **Modelos dos subagentes:** Haiku 5.5 com effort `xhigh` ou Sonnet 5.5 com effort `medium`/`high`.
  Opus 5.5 **somente** para bugs extremos.
  - **ATUALIZAÇÃO (2026-11-02, pedido do usuário): daqui em diante SOMENTE subagentes Haiku 5.5 com effort `high`**
    (nada de Sonnet/Opus nos subagentes). Tarefas grandes devem ser quebradas em pedaços menores e bem especificados
    para caber no Haiku.
  - Uso atual: Sonnet `high` para milestones grandes/arriscados (Win32, parser, render);
    Sonnet `medium` ou Haiku `xhigh` para módulos puros e bem especificados.
- **Paralelismo:** módulos com arquivos disjuntos rodam em paralelo, cada subagente num git worktree
  (`isolation: worktree`); o orquestrador faz o merge na `agent`, resolve conflitos (normalmente só
  `PROGRESS.md`), roda os testes e faz push. Cada prompt diz exatamente quais arquivos o subagente possui.
- **Commits dos subagentes:** só com `scripts/verify.sh` verde, um por tarefa, sem push (o orquestrador
  faz o push). Mensagens terminam com os trailers `Co-Authored-By` e `Claude-Session` da sessão.
- **Prints do progresso:** a cada milestone visual, capturar a janela via `scripts/screenshot.sh` e
  salvar em `docs/screenshots/`.
- **Interface moderna e bonita é prioridade** (pedido do usuário, sessão 2): direção visual em `docs/DESIGN.md`
  (estilo Windows 11, abas na barra de título desenhada pelo próprio Rusty, botões de janela próprios, tema "Rusty Dark"
  com destaque laranja-ferrugem, padding, barra de rolagem fina sobreposta). **Mandar prints ao usuário a cada passo visual**
  (`docs/screenshots/ui-*.png`, enviados também no chat).
- **Comandos Unix nativos** (pedido do usuário, sessão 2): binário multi-call próprio `rusty-utils` (workspace `utils/`,
  zero crates, regex própria, testes diferenciais contra o GNU coreutils), instalado com hard links em
  `%LOCALAPPDATA%\Programs\Rusty\bin`; nas sessões do Rusty o terminal prefixa o PATH e remove os aliases conflitantes
  do PowerShell (`utils/shell/rusty-unix.ps1`). Ver `docs/UNIX.md` e a seção M13 do `PROGRESS.md`.
- **QoL estilo Oh My Posh** (pedido do usuário, sessão 2): prompt próprio `rusty-prompt` (workspace `prompt/`, git lido
  direto do `.git` sem processo, temas rusty/powerline/minimal) + `shell/rusty-init.ps1` (OSC 133/OSC 7, PSReadLine com
  predição e cores do tema, `z` com frecência). Ver `docs/PROMPT.md` e a seção M14 do `PROGRESS.md`. QoL do lado do
  terminal (fila da UI): glifos powerline/caixa desenhados nativamente, navegação entre prompts e marcas de status
  (OSC 133) na barra de rolagem, nova aba na mesma pasta (OSC 7/9;9), Ctrl+clique em URL/caminho, aviso quando um comando
  longo termina numa aba em segundo plano, modo quake (atalho global), opacidade da janela, paleta de comandos.
- **UI enxuta e linha de comando limpa** (pedido do usuário, sessão 2): não poluir a interface nem o prompt; o tema padrão do
  `rusty-prompt` mostra só pasta, branch com um marcador de mudanças, setas só quando há ahead/behind e o `❯` colorido pelo
  status (duração só > 5 s, código só quando ≠ 0); o visual rico vira o tema `full`.
- **Logo RUSTY** da TUI de configurações: bem mais detalhada (pixel art em meio-blocos, metal forjado com chanfro, pátina,
  brasa), sem crescer o cabeçalho, original (sem logo do Rust, engrenagem ou caranguejo), sem slogan.
- **Produto em inglês, sem "dicas" na tela** (pedido do usuário, sessão 2): todo texto que o usuário vê no terminal, na TUI de
  configurações, no prompt, nos utilitários e no instalador ("Open in Rusty") fica em inglês; nada de banners, dicas ou textos
  explicativos na tela (na TUI só um `? help` discreto; o init do PowerShell não imprime nada). Os prints mostram sessões reais
  e limpas, sem títulos nem instruções dentro do terminal. A documentação do repositório continua em português.
- **Configurações interativas** (pedido do usuário, sessão 2): TUI `rusty-config` (bin `src/bin/rusty-config.rs`, schema
  + edição do arquivo preservando comentários em `src/core/settings.rs`), visual Rusty Dark/ferrugem; abre com `Ctrl+,`
  (janela pequena do Rusty rodando a TUI — integração no UI.2), `rusty config` e `/config` no PowerShell; o terminal
  recarrega a config na hora (hot reload entra no UI.2). Ver `docs/CONFIG-TUI.md`.
- **Ícones (decisão do usuário)**: dois ícones embutidos — "ferro enferrujado" (variante A, **padrão**, grupo 1) e "ferro
  forjado incandescente" (variante B, grupo 2); o terminal troca o ícone da janela pela config (`[window] icon = rusted |
  forged`, `LoadImageW` + `WM_SETICON`) — entra no UI.2; o instalador ganha `-Icon rusted|forged` depois do M13.
- **Ícone**: original, remetendo a ferrugem/metal oxidado; proibido usar o logo da linguagem Rust (engrenagem com R) ou o
  Ferris/caranguejo.
- **Limite de uso:** se o limite de 5h estiver perto de 90%, parar tudo, atualizar este arquivo e
  entregar um resumo ao usuário para continuar em outra sessão.

## ESTADO ATUAL (leia isto primeiro) — atualizado em 2026-11-04

**Repositório:** `j-carv/rusty-terminal`. Branch de trabalho = integração: `claude/rusty-terminal-handoff-5tehp2`; `main` é avançada por fast-forward/push da integração **depois de gate verde** (`main` = `5cf890f`). Tags de release saem da `main` **por `workflow_dispatch`** (push de tag é bloqueado neste ambiente).

**Releases publicadas (pré-lançamentos, sem licença):**
- `v0.1.0-alpha.1` (2026-11-03): zip + `rterm.exe`.
- `v0.1.0-alpha.2` (2026-11-03): **MSI** + zip + `rterm.exe` + `SHA256SUMS.txt` — modal de configurações ao vivo (`Ctrl+,`, `rusty_ui.dll`), host de mods em `rusty_mods.dll`, imagens kitty/sixel, modo de teclado `?9001`, log de falhas. O MSI **instala/atualiza/desinstala num Windows real** (job `msi-smoke` verde no CI em `5cf890f`).
- Próxima: `v0.1.0-alpha.3` (ver "Fila").

**O que está na `main` e verificado (gate Linux/Wine 18 passos + CI GitHub):** núcleo VT/grid/scrollback/busca/seleção/reflow, janela GDI com abas/splits/chrome próprio, teclado completo (xterm/kitty/win32-input-mode), mouse/clipboard/OSC 52, imagens (kitty graphics + sixel), `rusty-config` (TUI) + **modal em processo** (`rusty_ui.dll`, ABI 2, aplicação ao vivo, host único escritor do arquivo), `rusty-prompt`, `rusty-utils` (42 comandos, agora com `--help`/`--version`), instalador `install.ps1` **e MSI** (`installer/rusty.wxs`, WiX v3; `scripts/build-msi.*`, `msi-check`, `msi-smoke`), host de mods Luau (fase 2a: eventos, ações, store, hot reload; UI dos mods = fase 2b pendente), guia `docs/MODDING*.md`, README pt/en, workflows `ci.yml` e `release.yml`.
**Tamanhos:** `rterm.exe` ~981 KB (limite duro 1.048.576; aviso > 900 KiB), `rusty_ui.dll` 543 KB, `rusty_mods.dll` 340 KB, `rusty-luau.dll` ~1,3 MB, MSI 2,1 MB (WiX) / 26 MB (wixl, sem compressão).
**RAM (Windows real, medida pelo CI):** 16,4 MB working set / 2,2 MB privado → AVISO (regra do usuário abaixo), não falha.

**CI do GitHub (run 41726037237 em `5cf890f`):** Linux ✅; Windows build+testes portáveis ✅; MSI (build WiX + instalar/conferir/desinstalar) ✅; `verify.ps1` (não bloqueante, ~35 min) ❌ com diagnóstico no log do job (linhas `DIAG|`, `FAILED TEST|`, `RERUN`). **Falhas reais no Windows e causa provável:**
1. **Bug de produto no ConPTY (a mais importante):** `pty_conpty`, `pty_headless`, `spawn_cwd` (+ vários de `window`/`stress_window`): a saída do filho NÃO chega pelo pseudoconsole quando o stdio do pai é redirecionado (o filho herda os handles do pai; `marker123` aparece cru no stdout do teste). Hipótese: `CreateProcessW` com `bInheritHandles=TRUE`/handles herdáveis; receita correta = `bInheritHandles=FALSE`, sem `STARTF_USESTDHANDLES`, pipes do PTY não herdáveis. **Em andamento** (agente `a724c10b…`). Era atribuído ao "Wine 9" em BLOCKED.md — provavelmente era bug nosso. No exe gráfico (stdio nulo) o terminal funciona, por isso o usuário vê o shell.
2. `utils --test windows::applet_is_chosen_by_program_name`: `rename` entre discos (C:/D:) — defeito do teste. **Em andamento** (agente `a2bd3e63…`).
3. `msi-check.ps1`: 6 checagens chamam `bash` (= WSL no Windows) — reescrever o mapa de versões em PowerShell. **Em andamento** (mesmo agente).
4. `fallback_render` (3), e 2 testes de pixel exato (`search.rs:394`, `render.rs:1621`): diferenças de fonte/ClearType do Windows real vs Wine. **Em andamento** (mesmo agente; tolerância sem enfraquecer; investigar se lote vs um-a-um revela bug real).
5. `window`/`stress_window`/`mods_window`: clipboard "Access denied" no runner + teclas que não chegam ao filho (consequência do item 1 e/ou sessão sem desktop interativo). Aguardar a correção do item 1.

**Bug reportado pelo usuário em Windows real (alpha.2):** "ao abrir o rusty-config como modal, quebra o display atrás e o modal fica deslocado no meio da tela". Corrigida a sombra residual ao fechar (`modal_wipe_backdrop`) e a geometria do painel/fundo unificada (`core::modal::panel_in_client`/`backdrop_rect`); **o deslocamento NÃO foi reproduzido** (Wine 96/144/192 DPI ok). **Pedi ao usuário:** print, estado da janela (normal/maximizada/encaixada), escala e nº de monitores. Hipóteses: janela maior que a área útil, moldura DWM/`WM_NCCALCSIZE` maximizada, `WM_DPICHANGED` entre monitores. Roteiro: `docs/WINDOWS-CHECKLIST.md` W-6.14. Entra em `alpha.3` o que já foi corrigido.

**Decisões/regras do usuário vigentes (também em `CLAUDE.md`/seções abaixo):** orquestrador nunca coda, só delega e integra; **subagentes só Haiku 5.5 `high`**; autonomia total; interface bonita e enxuta, produto em inglês, docs em português; Luau para mods (vendorizado, aprovado); **exceção de COM só para `IDropTarget`** (drag & drop com indicador ao vivo); **RAM**: passar alguns MB das metas é aceitável (Windows real: aviso > 10 MB, falha > 20 MB de working set; privado alvo ≤ 8 MB, falha > 16 MB); `rterm.exe` < 1 MiB inegociável; sem dependências Rust; cada commit só com gate verde.

**PEDIDO DO USUÁRIO (2026-12-03), em andamento, um commit por item:** (feito) paleta de comandos `Ctrl+Shift+P`; blocos de comando (pular entre prompts, copiar a saída, recolher, marca de erro, duração); sessões que sobrevivem (restaurar abas/divisões/pastas/scrollback; depois, fechar a janela sem matar os processos); modo Quake (tecla global); **prompt nativo estilo Oh My Posh**, ligável nas configs e, quando ligado, com prioridade sobre as outras customizações do pwsh; aviso de comando longo + indicador na aba; busca melhor (regex, todas as abas, filtro, gatilhos); colar com segurança; perfis automáticos (WSL, SSH, Git Bash, VS) **e perfis criados pelo usuário abertos pela paleta, já entrando numa VPS e com tema próprio**; broadcast e layouts salvos; exportar/gravar; mods fase 2b. **Princípio pedido para tudo:** interação fluida e descobrível, sem depender da memória do usuário (atalho visível ao lado de cada comando, dicas de teclas na própria tela, tudo alcançável pela paleta e pelos menus). Restrição: `rterm.exe` perto de 1 MiB, então interface nova vai para a `rusty_ui.dll`.

**Fila de trabalho (ordem):**
1. (em andamento) correção ConPTY + correções de testes no Windows real → rodar o CI e ler os `DIAG|` do `verify.ps1`; iterar até o job ficar verde.
2. **`v0.1.0-alpha.3`**: seção `## [0.1.0-alpha.3] - <data>` no `CHANGELOG.md`, gate verde, disparar `release.yml` por `workflow_dispatch` (tag `v0.1.0-alpha.3`, ref `main`) com `mcp__github__actions_run_trigger`; conferir assets com `get_release_by_tag`.
3. Investigar o deslocamento do modal quando o usuário mandar print/estado (ou clamping da janela à área útil por precaução).
4. Menu de contexto do botão direito (spec abaixo), colar imagem com Ctrl+V (`[paste] images = auto|inline|path|both|passthrough`), drag & drop com `IDropTarget` + animações (spec abaixo).
5. Mods fase 2b (barra de status, overlays, paleta, timers, `rusty.pane.text`, API de abas), divergências MODS.md×código, decisões P13–P15.
6. **Licença** (aguarda escolha do usuário), assinatura do MSI (SmartScreen), investigar o flake de `tests/window.rs` (timer da barra de rolagem), passe de tamanho/RAM se necessário.

**Como operar neste ambiente (pegadinhas):** (a) `CHECK_DISPLAY=<número>` (sem `:`) distinto por gate paralelo; no máximo 3–4 gates ao mesmo tempo; o disco enche (`target/` de worktrees 2–5 GB: apagar o `target/` de agentes terminados, nunca o fonte). (b) Push de **branch** funciona; push de **tag** e `git push -f`, `kill` de processos e `stash drop` de outro worktree são negados pelo classificador — não contornar. (c) Artefatos do GitHub **não** são baixáveis (proxy bloqueia o blob); ler **logs de jobs** com `mcp__github__get_job_logs` (o `verify.ps1`/`msi-smoke` já imprimem diagnóstico no log). (d) `actions_run_trigger` dispara `ci.yml`/`release.yml` (ambos têm `workflow_dispatch`). (e) Agentes às vezes terminam sem relatório: mande `SendMessage` pedindo o relatório; avisos "waiting on its own background work" são provisórios. (f) Após limite de uso de 5 h os agentes caem: retomar com `SendMessage`; trabalho não commitado fica no worktree (salvar em branch `wip/*` antes de parar). (g) O Wine **não** reproduz DPI/DWM/ClearType do Windows real: o CI (`windows-latest`) é a fonte de verdade para o que é específico do Windows.

---

## Estado
| Milestone | Estado |
| --- | --- |
| M0 esqueleto + verify | concluído |
| M1 ConPTY headless | concluído (Wine 9: filho escreve no stdout herdado; `ResizePseudoConsole` = E_NOTIMPL — ver BLOCKED.md) |
| M2 parser VT + grid | concluído (96 goldens, fuzz, Cell = 8 bytes) |
| Núcleo antecipado: `input.rs` (teclado/mouse/kitty/paste), `layout.rs` (abas/splits), `config.rs` | concluídos, ainda não ligados à janela |
| M3 janela + GDI | concluído (prints em `docs/screenshots/m3-*.png`; RAM sob Wine = working set − janela vazia do Wine: ~4,2 MB líquidos; .exe 456 KB) |
| M6 núcleo (scrollback compacto + busca) | concluído e mergeado (100k linhas = 3,5 MB); falta UI (roda, PgUp/PgDn, busca com destaque) |
| M4 teclado completo | concluído (sessão 2); verificação ponta a ponta `scripts/demo/check-keys.sh` (134 casos); prints `m4-*.png`; vim/less/fzf, IME e AltGr: validar no Windows real |
| Núcleo: seleção + reflow (parte pura do M5) | concluído e mergeado (sessão 2); reflow de 100k linhas ~3 ms por resize |
| M5 mouse/seleção/clipboard | concluído (sessão 2); validar mouse/DPI/clipboard reais no Windows |
| M7 abas | concluído (sessão 2) |
| M8 splits | concluído (sessão 2) |
| M6 UI da busca, M9 | concluídos (sessão 2) |
| M11 | concluído (partes A e B; validar tempos no Windows real) |
| M10, M12 | parciais (M10a/M10b, M12 A/ícones/robustez) |

**Última atualização:** 2026-11-04 (sessão 3) — orquestrador; ver "ESTADO ATUAL".

### Histórico detalhado da sessão 3 (cronologia misturada; o estado vigente está em "ESTADO ATUAL" acima)
Sessão 2 (2026-11-01). Mergeado e verificado na branch de integração:
- M4 itens 2, 3, 5 e 6 (teclado na janela, atalhos/rolagem da viewport, IME imm32 dinâmico, `RTERM_LATENCY_LOG=1`).
- M4.4: pilha de flags do kitty keyboard protocol por tela (`core/vt/kitty.rs`), ligada no `input_modes` da janela.
- M12.4: ícone novo "ferro forjado" (variante B; `scripts/icon/gen_icon.rs b`), 63 KB.
- Gate: `scripts/lib.sh` usa um prefixo do Wine por checkout (`target/wineprefix`, criado na 1ª vez em ~10 s), então
  worktrees em paralelo não colidem; ainda é preciso `CHECK_DISPLAY` diferente por gate paralelo.
- **M5 concluído**: mouse (X10/1000/1002/1003/SGR, roda, SetCapture), seleção (arrastar/duplo/triplo/Alt bloco/Shift) com
  destaque, clipboard (Ctrl+C/V inteligentes, botão direito, Ctrl/Shift+Insert), OSC 52 (escrita sim, leitura não), reflow
  preguiçoso com timer de um disparo, foco; prints `m5-*.png`. Lacunas: modo 1016 (SGR-pixels) não rastreado no VT, sem 1015.
  **Milestone atual = M6.**
- **M10a (shell na janela + links)**: `ctrl+shift+up/down` entre prompts, `ctrl+shift+o` copia a saída do último comando,
  marcas de status na scrollbar (vermelho = falha; `[shell_integration] marks`), aviso de comando longo/OSC 9/777 com
  `FlashWindowEx` + ponto na aba (`notify_after_secs = 10`), Ctrl+clique em OSC 8/URL/`caminho:linha:col` (só http/https/
  file/mailto; `editor` opcional); prints `ui-marks.png`, `ui-link-hover.png`. Ganchos de teste opt-in em qualquer build:
  `RTERM_FEED=1` (WM_COPYDATA injeta saída num painel) e `RTERM_OPEN_LOG=1` (não abre links). `.exe` 982 KB (66 KB de folga).
- **Passe de tamanho B**: `rterm.exe` 981.504 → 807.936 bytes (−17,7%): quadros 16–48 px dos ícones em PNG (pixels
  idênticos, `tests/resources.rs` lê PNG), alocador global em `src/sys/alloc.rs` (liberação fora de linha), `IdMap`/cache
  ordenado no lugar de `HashMap`, `with_pane` sem genéricos, `opt-level = "s"` com laços quentes escritos à mão (SWAR
  `ascii_run_len`, preenchimento de 4 células, `lz_compress` com mesma saída). Vazão: ASCII −2% (borda), SGR +7%,
  Unicode +9%, TUI +10%. `rusty-utils.exe` 983 KB. Fallback documentado: `opt-level = 2` (+116 KB, +3–8% de vazão).
- **M11 parte B (desempenho da janela)**: startup 92–99 → 68 ms sob Wine (~43 ms são do próprio Wine; shell sobe numa
  thread em paralelo, ícones/watcher adiados; `RTERM_STARTUP_LOG`/`RTERM_PERF_LOG`), fatias de 8 ms por `WM_PTY`, quadros
  coalescidos a 16 ms (eco de tecla imediato), entrada antes da saída na bomba de mensagens, fila de saída limitada a 1 MiB
  (contrapressão), escrita no filho numa thread sob demanda + colar lendo o clipboard numa thread (colar 5 MB: tecla
  seguinte em 1,5 ms), `WM_DPICHANGED` sem retângulo corrigido (os 2 testes BUG do M12 ligados). `type` 100 MB: 3819 → ~300
  pinturas, CPU 5,3 → 2,7 s; ociosa sem foco: 0 `WM_TIMER`. `check-ram.sh` falha com +10% contra a última linha Wine do
  `BENCHMARKS.md` (subida legítima = nova linha via `scripts/bench.sh`). Scripts `bench-{startup,flood,idle}.sh`.
  `.exe` 836 KB; RAM líquida 7,3 MB (thread do shell custa ~1 MB no Wine; `early = None` em `window::run` remove).
- **M12 robustez (estresse)**: `tests/stress_core.rs` (28) e `tests/stress_window.rs` (14, Wine), `scripts/stress.sh`
  (`RTERM_STRESS_FULL=1` = tamanhos cheios). Núcleo: 5 bugs corrigidos (tabela de hyperlinks cheia para sempre, URI OSC 8
  sem limite, ST em UTF-8 `C2 9C`, OSC de `;`, `set_limit` do scrollback). Plataforma: 2 testes `#[ignore = "BUG: ..."]`
  — `WM_DPICHANGED` com `lParam = 0` derruba a janela; colar 5 MB bloqueia a thread da UI (precisa de thread escritora
  por sessão). Release sob flood de 30 s: 84 MiB/s, ping p95 4,2 ms, privada 11,3 MB estável. Gate agora ~9 min.
- **M10b (fallback de fonte)**: `core/fallback.rs` + `platform/fonts.rs`; caractere ausente (`GetGlyphIndicesW`) → lista
  `[font] fallback` → Nerd Fonts (PUA) → cadeia por script (Segoe UI Symbol, Fluent/MDL2, Segoe UI Emoji monocromático,
  Yu Gothic/YaHei/Malgun/MS Gothic…); fonte criada sob demanda, glifo ajustado e recortado na célula; `.exe` 940 KB (aviso
  > 900 KiB); print `ui-fallback.png`. Limite: planos suplementares (emoji, U+F0000+) sem checagem de cobertura.
- **M6 concluído (UI da busca)**: caixa flutuante por painel (`ctrl+shift+f`; Enter/F3/↓ próxima, Shift+Enter/↑ anterior,
  Alt+C maiúsculas, Esc fecha), destaques (atual em laranja), marcas na scrollbar, contagem até 999 com orçamento (timer só
  enquanto incompleta); prints `ui-search*.png`. **M9** (config/temas/atalhos/hot reload) coberto pelo UI.2 + rusty-config.
  **Milestone atual = M10** (polimento de TUI: OSC 8 clicável, fallback de fonte; validar nvim/btop/lazygit/helix no Windows).
- **Passe de tamanho**: −91 KB (ícones com deflate ótimo, config sem `f64` fmt/parse e sem `BTreeMap`, `core::chan`);
  `rterm.exe` 913 KB; `check-size.sh` avisa acima de 900 KiB (limite de 1 MB intocado). Falta trocar `std::sync::mpsc` por
  `core::chan` em `platform/pty.rs` (−33 KB, linha no relatório). Ideias futuras: `opt-level "s"` + `#[inline(always)]` nos
  helpers quentes (−123 KB, mas −11% de vazão hoje); `std` backtrace = 139 KB (só com nightly).
- **M8 concluído (splits)**: painéis por aba (`window/panes.rs`), dividir/fechar/foco/redimensionar/zoom (`alt+shift+z`)
  por teclado e mouse (arrastar divisória ±3 px), anel de foco de 2 px só com ≥ 2 painéis, divisória de 1 px, cursor oco
  fora de foco; RAM 4 abas × 2 splits ≈ 20,6 MB líquidos (Wine; meta 25 MB, `scripts/check-ram-splits.sh`); prints
  `ui-splits*.png`. `.exe` 1.004 KB (44 KB do limite) — passe de tamanho em andamento. **Milestone atual = M6 (UI da busca).**
- **M7 concluído (abas)**: sessões múltiplas (`window/tabs.rs`), barra enxuta (ícone + título, × no hover/ativa, ponto de
  atividade e sino discretos no lugar do ícone), arrastar (Esc desfaz), overflow, perfis `[profile.<nome>]` (menu no clique
  direito do "+"), `select_tab_1..9`/`new_tab_profile_1..9`, shell `auto` (pwsh→powershell→cmd), nova aba no cwd,
  `bin\` dos utilitários no PATH + `rusty-unix.ps1`, `rconfig`//`/config`; RAM 1 aba 5,7 MB, 4 abas ~11,9 MB líquidos (Wine);
  `.exe` 958 KB (perto do limite de 1 MB — passe de tamanho necessário). **Milestone atual = M8.**
- **Prompt enxuto + logo**: tema padrão `rusty` numa linha (pasta, branch + `*`, setas, duração > 5 s, `✗ código`, `❯`),
  visual rico no tema `full`; wordmark RUSTY 39×7 em ferro forjado (quadrantes/meio-blocos, rebites, brasa) no `rusty-config`
  (`src/bin/rusty_config/logo.rs`), versões compacta e de uma linha. Limite: resolução de célula de texto (2×2 por célula).
- **Glifos nativos** (`core/glyphs.rs` + `platform/glyphs_gdi.rs`): 587 caracteres desenhados pelo Rusty (caixa U+2500–257F,
  blocos, sombras, Powerline U+E0B0–E0BF, Braille, sextantes), `[font] builtin_glyphs = true`; print `ui-glyphs.png`.
- **UI.2 (janela moderna)**: tema Rusty Dark padrão (+ Light, campbell), moldura própria (WM_NCCALCSIZE/NCHITTEST, botões
  desenhados, HTMAXBUTTON p/ Snap Layouts, DWM dinâmico), aba única com ícone + "+", padding 8, scrollbar sobreposta,
  `[window] icon = rusted|forged`, hot reload (thread com notificação de diretório), `Ctrl+,` abre o `rusty-config`, flags
  `--cwd`/`--size`; prints `ui-*.png`. `.exe` 847 KB, RAM líquida 5,6 MB (Wine). Validar no Windows real: Snap Layouts,
  sombra/cantos do DWM, maximizar com barra de tarefas, menu do sistema escuro, Segoe Fluent Icons, DPI misto.
- **M13**: `rusty-utils` (42 comandos, regex própria, testes diferenciais contra GNU), instalador completo (`-PromptProfile`,
  `-Icon`, rusty-config, rusty-prompt, "Open in Rusty"); scripts PowerShell nunca executados (validar no Windows real).
- **Integração com o shell (núcleo)**: marcas OSC 133 por linha absoluta (sobrevivem ao reflow; `marks_in`, `prev_prompt`,
  `next_prompt`, `last_command_output`, filas `command_started`/`command_finished`), cwd por OSC 7/9;9 (`grid.cwd`),
  notificações OSC 9/777 (`grid.notifications`), mouse 1016 (`modes.mouse_pixels`) e 1015 (urxvt). Falta na janela:
  `pointer.rs` usar `m.input_mouse_encoding()`; navegação entre prompts, marcas na scrollbar, nova aba no cwd, avisos.
- **rusty-config** (TUI de configurações, `src/bin/rusty-config.rs` + `src/core/settings/**`): 10 categorias, toggles,
  sliders, temas com prévia (10 temas), editor de cor, captura de atalho, busca, mouse, edição do INI preservando comentários;
  `tests/settings_sync.rs` falha se `config.rs` ganhar chave/seção/atalho padrão que o schema não tem (cada chave nova = uma
  linha `setting(...)`, ver `docs/CONFIG-TUI.md`). Prints `config-tui-*.png` (renderizados pelo GDI do Rusty a partir do VT;
  sob Wine a TUI interativa dentro do Rusty não roda: o conhost do Wine embaralha a saída — `BLOCKED.md`).
  Falta: `Ctrl+,` (UI.2), subcomando `rusty config`, `/config`/`rconfig` no `rusty-init.ps1`, instalador.
- **M14**: `rusty-prompt` (workspace `prompt/`; git nativo com 23 cenários diferenciais contra `git status`; ~2,7 ms por
  prompt no Linux, ~12 ms num repo de 30k arquivos; temas rusty/powerline/minimal) + `shell/rusty-init.ps1` (nunca executado:
  sem pwsh aqui) + `docs/PROMPT.md`; prints `m14-prompt*.png`. Falta: linhas no `install.ps1` (relatório do M14, aplicar depois
  do M13), glifos powerline nativos no render, OSC 133/7 no terminal.
- M12.5: dois ícones embutidos — `RT_GROUP_ICON` 1 = enferrujado (`res/rterm-rusted.ico`, padrão, `RT_ICON` 1..6) e
  2 = forjado (`res/rterm-forged.ico`, `RT_ICON` 7..12); atalhos usam índice 0/1; `.exe` 728 KB. Falta a troca em tempo de
  execução (`[window] icon`, `LoadImageW` + `WM_SETICON`) no UI.2 e `-Icon` no instalador.
- M11 parte A: núcleo 4-6x mais rápido (100 MB em 0,42 s; ASCII 252 MB/s), `opt-level = 2`, `.exe` 660 KB; benchmarks
  em `tests/throughput.rs` (`cargo test --release --test throughput -- --ignored --nocapture`).
- UI.1: `docs/DESIGN.md` (paletas Rusty Dark/Light com contraste, métricas, componentes) + `src/core/chrome.rs` (geometria
  pura da barra de título/abas/botões/hit-test/conteúdo/scrollbar, 70 testes) + `chrome/palette.rs`.
- M12 parte A: ícone/manifesto/versão embutidos (`build/rsrc.rs`), `install.ps1`/`uninstall.ps1`, `.reg`, `docs/INSTALL.md`.
  Falta no `src/`: flag `--cwd` (menu de contexto) e `LoadIconW` na classe da janela (linhas propostas no relatório do M12 A).
- M4.7/M4.8: `scripts/demo/check-keys.sh` (keyecho + injetor `SendInput`, 134 casos, fora do `verify.sh`), prints
  `m4-keyecho.png`/`m4-cmd-history.png`, diagnóstico `RTERM_INPUT_LOG=1`. **M4 concluído; milestone atual = M5.**
- Núcleo seleção + reflow (`core/selection.rs`, `core/grid/reflow.rs`): reflow limitado (tela + 2048 linhas mais novas
  do scrollback, ~3 ms; o resto via `Grid::reflow_step` em fatias), `CELL_PAD`, property test `tests/reflow.rs`.
Subagentes rodando agora (worktrees locais; commits sem push; o orquestrador faz merge e push):
- **Paridade Windows mergeada (sessão 3):** `.ps1` iguais aos `.sh` + `check-ps1-parity` no gate, crash log
  (`%LOCALAPPDATA%\Rusty\crash.log`, `tests/crash_log.rs`), `docs/WINDOWS-CHECKLIST.md`. `.exe` 847 KB.
- **Pedido novo do usuário (2026-11-02): mods em Luau** — terminal totalmente extensível (UI, config, QoL, qualquer coisa).
  Decisões do orquestrador: VM/compilador oficial do Luau vendorizado como fonte em `vendor/luau/` (registrado em DEPS.md
  como aprovado pelo usuário; não é crate), compilado numa `rusty-luau.dll` separada (mingw g++), carregada só quando há
  mod habilitado (sem mods: RAM/startup/tamanho do `.exe` inalterados, regra de 1 MB mantida); sandbox do Luau, limite de
  memória e de tempo por mod (mod travado é abortado e desativado), permissões no manifesto, sem timers salvo pedido
  explícito. Fase 1 (em andamento num worktree): `docs/MODS.md` (API completa + exemplos), DLL + shim C, host em
  `src/core/mods/` e `src/platform/mods/`, testes. Fase 2 (depois do merge de imagens e win32-input): ligar eventos/ações/UI
  (barra de status, overlays, paleta, menus, seção no rusty-config, hot reload) na janela.
- **RETOMADO (2026-11-02, sessão 3) só com Haiku 5.5 high, em pedaços pequenos (5 subagentes em worktrees, sem push):**
  (1) fechar o gate do win32-input-mode (`wip/win32-input-mode`); (2) imagens: desenho GDI das colocações + prints
  (`wip/terminal-images-v2`); (3) Luau: `shim.cpp` + `build-luau.sh` + DLL + testes do motor (`wip/luau-mods`); (4) Luau: núcleo
  puro `src/core/mods/` (manifesto, eventos, ações, widgets, store); (5) Luau: `docs/MODS.md` + exemplos. O fonte do Luau 0.745 já
  está vendorizado em `vendor/luau/` na `wip/luau-mods`. Próximo depois: host `src/platform/mods/` (carregar a DLL, FFI), fase 2
  (ligar na janela), logo em alta resolução no rusty-config, config `[graphics]` + schema. Se a sessão cair, ver as branches `wip/*`.
- **Decisões do orquestrador sobre `docs/MODS.md` (agente de docs, commit `9494611` em `worktree-agent-a7a8a9f873d9c71b2`, a ser mergeado na `wip/luau-mods`):**
  D1 `fs_read` vale para a pasta do mod **e** para as pastas de projeto dos painéis abertos (do cwd até a raiz `.git` mais próxima), só leitura — aprovado;
  `rusty.pane.send_text` exige `spawn` — aprovado; `rusty.open_url` só por gesto do usuário — aprovado; ler texto do painel passa a exigir a
  permissão **`pane_text`** (decisão: mais seguro que o rascunho, ajustar MODS.md e o modelo de permissões em `src/core/mods`); configurações de mod no
  `mod.ini` `[setting.<key>]` — aprovado; entrada do Luau em `DEPS.md` é obrigatória (conferir se a `wip/luau-mods` já tem).
  Paleta de comandos, barra de status, overlays e `[mods]` no `config.rs` ainda não existem: são a fase 2.
- **win32-input-mode (?9001) mergeado (sessão 3)** na branch de integração: núcleo + janela + `docs/KEYS.md` + passo ?9001 em
  `scripts/demo/check-keys.sh`; gate verde no worktree (`.exe` 840 KB); testes nativos verdes após o merge. Falta só o Windows real
  (PSReadLine, ConPTY emitindo `CSI ?9001 h`, Uc exato de Ctrl+Backspace, AltGr/IME/dead keys, colar com ?9001).
  **Pegadinha do gate:** `CHECK_DISPLAY` recebe só o número (`61`, não `:61`); um socket velho em `/tmp/.X11-unix/X<n>` sem Xvfb faz o
  `lib.sh` achar que o display existe e os passos com janela falham — usar um número sem socket. TODO: `lib.sh` deve testar se o
  display responde antes de confiar no socket.
- **Luau mergeado na branch de integração (sessão 3):** motor C++ (`mods/engine/`, `scripts/build-luau.sh`; `rusty-luau.dll` 1,3 MB com -O2, 80 checagens no Wine, loop infinito cortado em ~100 ms), núcleo puro `src/core/mods/` (93 testes), `docs/MODS.md` + 9 exemplos
  e `vendor/luau/` (0.745). fmt/clippy limpos e 607 testes da lib verdes após o merge (o gate completo rodou em cada worktree). **Em andamento
  (Haiku high):** host Rust `src/platform/mods/` (carregar a DLL só com mod habilitado, FFI, eventos, fila de ações, orçamento) + permissão `pane_text` + `value.rs`;
  paridade `.ps1` do passo luau-engine + `ensure_display` robusto (socket velho) + doc do CONFIG-TUI. **Depois (fase 2):** ligar na janela (barra de status,
  overlays, paleta, menus, `[mods]` no config + rusty-config, hot reload). Pendente: imagens (desenho GDI em andamento; logo alta resolução; `[graphics]` + schema).
- **`main` atualizada (2026-11-02, pedido do usuário):** `main` foi avançada (fast-forward) até `3b4171f` = tudo da branch de integração
  `claude/rusty-terminal-handoff-5tehp2` (249 commits; gate completo verde em `c81b77c`, depois só docs). A partir daqui: trabalho novo na branch de integração
  (ou numa branch nova a partir da `main`), merge na `main` por fast-forward depois do gate verde; tags de release saem da `main`.
- **PEDIDO DO USUÁRIO (2026-11-02): colar imagem com Ctrl+V.** Ao colar, imagem na área de transferência (CF_DIB/CF_DIBV5/formato "PNG") ou arquivo(s) de imagem (CF_HDROP)
  deve ser **renderizada inline** (colocação na posição do cursor, reaproveitando `core::graphics`: rola com o texto, vai ao scrollback, respeita `[graphics] memory_mb`) em vez de colar o caminho como texto.
  **ATUALIZAÇÃO (compat. com Claude Code etc.):** o Claude Code lê a imagem da área de transferência por conta própria quando recebe a tecla de colar (Ctrl+V / Alt+V no Windows, a confirmar) ou aceita o caminho do arquivo colado como texto;
  se o Rusty capturar o Ctrl+V e só desenhar, o programa não recebe nada. Por isso a opção é `[paste] images = auto | inline | path | both | passthrough` com padrão **`auto`**: no prompt do shell mostra a imagem (inline);
  se o programa em primeiro plano ativou modo de teclado avançado (kitty keyboard / ?9001 / outros sinais) ou for TUI em tela alternativa, repassa o Ctrl+V como tecla (passthrough). `passthrough` nunca captura. Validar com o Claude Code no Windows real (checklist).
  Texto e arquivos que não são imagem seguem colando como hoje. Decodificação: GDI+ **flat API** carregado dinamicamente (`gdiplus.dll`, sem COM; JPEG/GIF/PNG/BMP/TIFF sem aumentar o `.exe`) e,
  como fallback, o decodificador PNG/BMP próprio. Opção `[paste] images = inline | path | both` (padrão `inline` = só mostra, não envia nada ao programa; `path` = cola o caminho como hoje;
  `both` = mostra e cola o caminho; para bitmap sem arquivo, `path`/`both` salvam `%TEMP%\Rusty\paste-<ts>.png`). Chave no config + schema do rusty-config + docs. Limites: imagem só na tela, o programa não a recebe.
  **PRÉ-REQUISITO: passe de tamanho do `rterm.exe`** (1.035.776 bytes na fase 2a dos mods, limite 1.048.576) antes de acrescentar código. Rodar depois dos mods na janela.
- **Guia de modding mergeado (2026-11-02):** `docs/MODDING.md`/`MODDING.en.md` + `docs/mods-template/hello/` + links nos READMEs (docs-only; `main` @ `12ab555`). O teste `tests/mods_guide.rs` (7 testes: template, 4 receitas, blocos lua/ini, links, tabela de status) está **só** em
  `/tmp/claude-0/.../scratchpad/mods_guide.rs` (cópia) e no worktree do agente (untracked) — adicionar ao repo depois do merge dos mods na janela (precisa da DLL: o gate já roda `build-luau` antes). 
  **Divergências MODS.md × código a corrigir (o código manda; ajustar a spec ou o código):** (1) `paste`/`copy`/`copy_last_output` exigem `clipboard` (GATED_ACTIONS), spec diz que `paste` não exige; (2) `permissions =` vazio é erro, o exemplo da spec 4.3 usa e é inválido;
  (3) `getfenv`/`setfenv` ainda registradas no motor (spec manda sumirem) e a global `util` do prelude não está na spec; (4) `rusty.pane.send_text` exige o nº do painel (spec 9.4 mostra opcional); (5) `rusty.notify("")` aceito; (6) `rusty.store.set` recusa tabelas (spec admite); (7) `open_url` com `file:` exige `fs_read` (spec omite);
  (8) teto de 300 ms no `shutdown` (spec 6.3) não implementado. Os 9 exemplos em `docs/mods-examples/` não rodam inteiros hoje (dependem da fase 2b / `[setting.*]` não suportado no parser).
- **ALERTA DE DISCO:** vários gates paralelos enchem o volume (`target/` por worktree 2–5 GB). Apagar `target/` de worktrees de agentes terminados; no máximo 3–4 gates paralelos.
- **Estado 2026-11-03 02:50 UTC:** `main` = `9e61aa8` (mods fase 2a na janela, instalador com `rusty-luau.dll`, correções de CI com Rust fixado 1.97.0, chave `[graphics] logo`, guia de modding, prints finais; CI do GitHub verde em `bec2d13` e `b1addbd`).
  **Release v0.1.0-alpha.1:** a tag existe só localmente (push de tag é bloqueado pelo ambiente: "remote end hung up"). Em andamento: `release.yml` com `workflow_dispatch` (cria tag+release no GitHub); depois disparar pelas ferramentas do GitHub (`actions_run_trigger`) ou o usuário cria a release pela página do repo.
  **TAMANHO (crítico):** `rterm.exe` = 1.017.856 B (limite 1.048.576). Passe C só rendeu −18 KB. Em andamento (Haiku): spike A = host dos mods numa `rusty-mods.dll` (cdylib Rust, carregada só com mod ativo) e B = crate frio com `opt-level "z"`; meta ≤ 940.000 B. Bloqueia: colar imagem (Ctrl+V), barra de status, UI dos mods.
  Divergências MODS.md×código e TODO `nul)` seguem abertos (ver itens abaixo).
- **PEDIDO DO USUÁRIO (2026-11-03): arrastar e soltar (drag & drop) com indicador visual animado.**
  Fatos: soltar arquivos sem COM é viável (`DragAcceptFiles` + `WM_DROPFILES`, shell32, funções planas) mas o Windows **não avisa o app durante o arrasto**; indicador *enquanto* arrasta (zona de soltar que acende ao passar o mouse) exige OLE `IDropTarget` (`RegisterDragDrop`) = **COM, proibido por CLAUDE.md**.
  Plano padrão (sem COM): ao soltar, inserir o(s) caminho(s) no prompt (aspas/escape conforme o shell: pwsh `'...'`/`& ` , cmd `"..."`, pasta com espaços; vários separados por espaço; Shift = só caminho), imagens seguem `[paste] images` (render inline quando `inline`/`both`), e **animação pós-soltar** (ondulação/anel laranja no ponto do drop + chip com o nome do arquivo que some em ~600 ms, só com timers de disparo único durante a animação; zero timers ocioso; respeitar `prefers-reduced-motion`/config `[window] animations`).
  **DECISÃO TOMADA (2026-11-03): o usuário ABRIU a exceção** (registrada em `CLAUDE.md`, regras inegociáveis): `IDropTarget` escrito à mão, ole32 carregado dinamicamente, só esse uso. Implementar o indicador ao vivo (zona de soltar que acende e anima durante o arrasto: borda laranja pulsando + rótulo "Drop to paste N files"/"Drop to preview image" + realce do painel sob o cursor; `DROPEFFECT_COPY`; cancelar ao sair) além da animação pós-soltar. (Texto antigo:) permitir uma exceção estreita à regra "sem COM" para `IDropTarget` escrito à mão (vtable `#[repr(C)]`, ole32 `OleInitialize`/`RegisterDragDrop`, ~10–15 KB) para ter o indicador ao vivo durante o arrasto. Sem exceção: só animação depois de soltar. **Pré-requisito:** passe de tamanho D.
- **Passe de tamanho D mergeado (2026-11-03):** o host dos mods agora vive em `rusty_mods.dll` (workspace member `mods-dll/`, cdylib sem crates, 342.528 B; carregada só com mod ativo; ABI 1) ao lado de `rusty-luau.dll`; `rterm.exe` = **965.120 B** (de 1.017.856; limite 1.048.576; folga ~83 KB). Meta 940.000 não atingida; o que resta (std ~156 KB, backtrace ~90 KB, window ~118 KB, render ~50 KB, ícones 96 KB) exigiria mudança de comportamento ou 2ª DLL (decodificadores de imagem ~30 KB).
  Empacotamento/instalador/CI/docs atualizados para a nova DLL. **Risco:** `panic = "abort"` é do workspace todo: um panic na `rusty_mods.dll` derruba o terminal (mitigado: sem unwrap em dados externos, entradas validadas). Flakes vistos no Wine: `tests/window.rs` (1 asserção de SetTimer, 1 vez em 3) e `tests/crash_log.rs` (travou 1 vez por diálogo de crash residual). A branch `wip/size-pass-d` no GitHub é uma cópia antiga: ignorar/apagar.
  **Fila agora:** (1) colar imagem com Ctrl+V (`[paste] images = auto|inline|path|both|passthrough`, GDI+ dinâmico); (2) drag & drop com `IDropTarget` (exceção aprovada) + animações; (3) barra de status/overlays/paleta dos mods (fase 2b); (4) licença (aguarda escolha do usuário); (5) validação em Windows real (WINDOWS-CHECKLIST).
- **PEDIDOS DO USUÁRIO (2026-11-03) — prioridade máxima, nesta ordem:** (1) **instalador MSI** (per-user, sem administrador, atalhos, PATH, "Open in Rusty", atualização por MajorUpgrade, DLLs/scripts/docs do zip; construído com WiX no runner Windows do GitHub e validável aqui com `wixl`/msitools);
  (2) **nada de apps separados para configuração e afins**: o `rusty-config` (e o que mais tiver interface) passa a abrir como **modal dentro do próprio terminal** (Ctrl+, / paleta), desenhado sobre o painel com fundo escurecido, mouse+teclado, em processo (sem janela nova nem PTY); `rusty-prompt` e `rusty-utils` continuam binários porque são chamados pelo shell, não "apps" de uso direto;
  (3) **configurações em tempo real**: cada mudança no modal é aplicada na hora na janela (tema, fonte, tamanho, cursor, opacidade, atalhos...) e gravada no arquivo (edição preservando comentários); o hot reload do arquivo segue valendo para edição externa; (4) **lançar a próxima release** (`v0.1.0-alpha.2`, via `workflow_dispatch`) com MSI + modal, assim que (1) e (2)/(3) passarem no gate; se o modal demorar, publicar alpha.2 só com o MSI e o modal em alpha.3.
  Arquitetura do modal (restrição de tamanho: `rterm.exe` 965.120 B, limite 1.048.576): a lógica da TUI sai do `rusty-config.exe` e vai para uma **`rusty-ui.dll`** (cdylib, carregada sob demanda ao abrir o modal) com ABI mínima (create/feed_input/resize/take_actions/close); o `rterm.exe` hospeda um `vt::Terminal` virtual e o desenha como overlay GDI; as mudanças voltam como "ações" (patch de config) que a janela aplica em memória e persiste. Reutilizável depois para gerenciador de mods, paleta de comandos e sobre.
  Fila depois disso: colar imagem (Ctrl+V), drag & drop com `IDropTarget`, barra de status/overlays dos mods (fase 2b), licença.
- **Estado em 2026-12-03:** os menus de contexto do painel, da aba e de perfis ("+") existem e são **desenhados pelo Rusty com o tema** (itens owner-draw num popup do sistema: `core/menu.rs`, `window/popup.rs`, `render/chrome/menu.rs`), com `right_click = menu` (padrão), tecla Menu, atalhos à direita e as entradas Open link/Copy link sobre um link. **Ainda falta** do item abaixo: cantos arredondados/sombra/animação próprios (a moldura é a do sistema), submenus, ícones, as entradas extras (Copy as plain text, Search for selection, Paste as path, Select all, Clear), o contexto de imagem, renomear/duplicar aba, itens de mods e `[context_menu]`.
- **PEDIDO DO USUÁRIO (2026-11-03): ações no botão direito (context menu).** Menu de contexto desenhado pelo próprio Rusty (GDI, tema Rusty Dark/Light, cantos arredondados, sombra, animação curta de abertura, mouse + teclado ↑↓ Enter Esc, submenus, ícones/atalhos à direita), **sensível ao contexto**:
  no texto (com seleção: Copy, Copy as plain text, Search for selection, Open link/path, Paste; sem seleção: Paste, Paste as path, Select all, Clear scrollback/Clear terminal); sobre link/OSC 8/caminho:linha (Open, Copy link); sobre painel (Split right/down, Close pane, Zoom pane, Move to new tab); sobre aba (Rename, Duplicate, Close, Close others, Move left/right, Change color); sobre a barra de título (New tab ▸ perfis, Settings, About); sobre imagem inline (Copy image, Save image as…, Open). Fora dessas, itens contribuídos por **mods** (`rusty.ui.context_menu`, spec em MODS.md) e por config `[context_menu]` (lista de itens/ações/separadores; chave `right_click = menu | paste | copy_paste | none`, padrão `menu` sem seleção=menu e com Shift+clique forçando menu quando o app captura o mouse; o comportamento atual de colar com botão direito vira `copy_paste`). Teclas: tecla Menu / Shift+F10 abre no cursor. Tudo configurável no modal de configurações.
  Restrições: sem COM, sem timers ociosos, custo em `rterm.exe` ≤ ~20 KB (se passar, mover a renderização para a `rusty_ui.dll`), ações = as mesmas do `Config::action_for`/`run_action` (nomes estáveis). Pré-requisito: modal/overlay host já mergeado (reaproveitar o desenho de painel + sombra).
- **DECISÃO DO USUÁRIO (2026-11-03) sobre metas:** "não tem problema passar alguns MB das metas, o importante é continuar leve". Aplicado em `CLAUDE.md` (RAM no Windows real: aviso > 10 MB, falha > 20 MB de working set; privado alvo ≤ 8 MB, falha > 16 MB; `rterm.exe` < 1 MiB inalterado). Medição real: 16,4 MB WS / 2,2 MB privado.
  Falta implementar no `scripts/check-ram.ps1` (+ `ram-limits.txt` com colunas aviso/falha) e relatar ambos os números; o gate Linux/Wine (líquido sobre a janela vazia do Wine) segue com 10 MB.
- **TODO pequeno (bug de teste):** os testes `tests/window.rs`/`tests/tabs.rs` usam `ping.exe ... >nul)` dentro de `cmd /c "..."`; sob o Wine o `cmd`
  cria um arquivo chamado `nul)` no diretório de trabalho (removido do repo em 2026-11-02). Trocar por `>nul )` ou `>NUL 2>&1 )` e adicionar `nul)` ao `.gitignore`.
- **Estado em 2026-11-02 21:15 UTC (sessão 3):** branch de integração `claude/rusty-terminal-handoff-5tehp2` @ `c81b77c` com gate completo verde (15 passos): win32-input-mode, paridade Windows + crash log,
  imagens (kitty + sixel, GDI), Luau (motor, núcleo, docs, host Rust; `DEPS.md` com a linha do Luau), README pt/en, teste de abas/splits corrigido. `rterm.exe` 942.592 bytes (aviso 900 KiB, limite 1 MiB).
  **Em andamento (Haiku high, worktrees, sem push):** (a) prints finais `final-*.png` (`scripts/demo/final-shots.sh`); (b) `[graphics]` na config + schema e logo RUSTY em alta resolução no rusty-config (`res/rusty-logo.png`, `RUSTY_GRAPHICS=1`);
  (c) mods fase 2a: `[mods] enabled`, host criado só com mod habilitado, eventos reais despachados, pedidos executados, hot reload.
  **Fase 2b depois:** barra de status, overlays/popups, paleta de comandos, menus, timers opt-in, `rusty.pane.text` (permissão `pane_text`), API de abas/painéis, seção Mods no rusty-config.
  **Decisões abertas (fase 2):** limite do store (64 KB no código vs 1 MB na spec P15), o host conferir nomes de ação (P14), constantes via ABI 2 `rl_set_value` (P13).
  Se o limite de uso de 5 h bater de novo: os subagentes guardam o trabalho nos worktrees; as branches `worktree-agent-*` locais se perdem com o container, então recomeçar pelos prompts acima.
- (Histórico) **PARADO a pedido do usuário (2026-11-02, sessão 3), nenhum subagente rodando.** Estado das frentes (branches no GitHub):
  - `wip/win32-input-mode` — WIP não verificado (continuação do trabalho de ?9001 + PSReadLine).
  - `wip/terminal-images-v2` — imagens (kitty graphics + sixel + logo alta resolução): o agente refez o histórico em commits
    menores (1º: `0a050ea` núcleo de imagens); a `wip/terminal-images` antiga é o WIP original (histórico diferente, não sobrescrita).
    Pode haver trabalho posterior não commitado que se perdeu com o container; conferir.
  - `wip/luau-mods` — fase 1 dos mods em Luau, WIP não verificado (checar se o fonte do Luau em `vendor/luau/` foi baixado;
    se o download foi bloqueado, ver `BLOCKED.md`).
  - Retomar cada uma com **Haiku 5.5 high**, em pedaços pequenos, rodando `scripts/verify.sh` antes de cada commit.
- (Histórico) **Retomado (2026-11-02, sessão 3):** três subagentes terminando as branches `wip/*` abaixo em worktrees (commits sem push; o orquestrador faz o merge). Se a sessão cair, retomar a partir das branches `wip/*` no GitHub conforme a lista.
- (Histórico) **PAUSADO de novo a pedido do usuário (2026-11-02, sessão 3).** Três frentes ficaram pela
  metade, cada uma salva numa branch própria no GitHub (base: esta branch de integração). Nada delas foi mergeado aqui.
  Retomar cada uma num worktree: `git checkout -b <nova> origin/<wip>`, rodar `scripts/verify.sh`, terminar o que falta,
  e só então mergear na `claude/rusty-terminal-handoff-5tehp2`. Para gates em paralelo, usar `CHECK_DISPLAY` distinto.
  - **`wip/win32-input-mode`** (1 commit WIP, NÃO verificado): modo ?9001 no núcleo (rastreamento, DECRQM, RIS),
    codificador puro `CSI Vk;Sc;Uc;Kd;Cs;Rc _`, eventos de tecla com scan code/estado de controle na janela, `docs/KEYS.md`.
    O agente estava prestes a rodar o gate. Falta: gate verde, extensão do `scripts/demo/check-keys.sh` para ?9001
    (validar via `RTERM_INPUT_LOG=1`), seção "Win32-input-mode" no PROGRESS.md. PSReadLine só se valida no Windows real.
  - **`wip/windows-parity`**: 2 commits verificados (`8d28fc8` scripts `.ps1` iguais aos `.sh` — verify, bench, ram, size,
    deps, stress — compatíveis com PS 5.1 e 7; `d232a94` `check-ps1-parity` estático dentro do `verify.sh`) + 1 WIP NÃO
    verificado (crash log: panic hook → `%LOCALAPPDATA%\Rusty\crash.log` com rotação em 256 KB + MessageBoxW; faltava o
    gancho no `main.rs`, teste `RTERM_TEST_PANIC=1`/`RTERM_NO_DIALOG=1`). Falta também `docs/WINDOWS-CHECKLIST.md`
    (checklist de tudo que diz "validar no Windows real" em HANDOFF/PROGRESS/BLOCKED).
  - **`wip/terminal-images`** (1 commit WIP grande, ~6,8k linhas, NÃO verificado): decisão do usuário = imagens em
    **alta resolução**. Contém `core/graphics/` (protocolo gráfico do kitty via APC: transmit/display/query/delete, f=24/32/100,
    o=z, chunks, z-index; sixel via DCS; inflate/zlib e PNG próprios; orçamento de memória com LRU; placements por linha
    absoluta), render GDI das imagens, `[graphics] enabled/memory_mb` no config + schema, `tests/graphics.rs`, goldens do
    rusty-config atualizados, e o logo RUSTY em alta resolução (gerador procedural original, 780×280, paleta escura) embutido
    no `rusty-config` com detecção de suporte e fallback para o logo em texto. Falta: gate verde, conferir tamanho do `.exe`
    (< 1 MB; estava ~836 KB antes), prints `ui-images-logo.png`, `ui-images-kitty.png`, `ui-images-sixel.png`
    (mandar ao usuário), seção "Imagens no terminal" no PROGRESS.md.
- (Histórico) Retomado em 2026-11-02 (sessão 3, orquestrador da sessão 1): **win32-input-mode (?9001) + PSReadLine** e **paridade Windows** (scripts `.ps1` iguais aos `.sh`, checador estático, crash log, `docs/WINDOWS-CHECKLIST.md`) rodando em worktrees. Se a sessão cair, relançar a partir da descrição abaixo.
- (Histórico) Pausado a pedido do usuário (2026-11-02, "pode parar"). Próximas frentes já planejadas, sem nenhum commit
  feito (relançar do zero quando o usuário retomar): **win32-input-mode (?9001) + PSReadLine** (codificador puro no
  núcleo, key up/down com scan code e estado de controle na janela, `docs/KEYS.md`) — maior bloqueio para usar o Rusty
  como janela diária do PowerShell; **paridade Windows** (`verify.ps1`/`bench.ps1` iguais ao `.sh` com checador estático,
  log de pânico em `%LOCALAPPDATA%\Rusty\crash.log`, `docs/WINDOWS-CHECKLIST.md`).
Respondida (2026-11-02): o usuário quer imagens em **alta resolução** — protocolo gráfico do kitty + sixel, inflate/PNG próprios, logo RUSTY em alta resolução no `rusty-config` (com fallback para o logo em texto); em andamento num worktree.
(Histórico) Pergunta ao usuário: implementar imagens no terminal (protocolo gráfico do kitty/sixel) para a logo em alta
resolução no `rusty-config` (e prévias de imagem em yazi/chafa/icat)?
Se a sessão cair: os worktrees locais se perdem com o container; refazer a partir desta lista.
Depois: fechamento do M5, M6 UI (busca com destaque), M7 abas, M8 splits, M9, M10, M11, M12.
- Não baixar/rodar binários de terceiros (vim/less/fzf): o classificador de permissões bloqueia; validar no Windows real.

## Decisões do orquestrador
- Gate de RAM sob Wine: `check-ram.sh` mede working set do rterm menos o de uma janela vazia do Wine (~22,7 MB), limite de 10 MB inalterado; no Windows real `check-ram.ps1` mede o valor absoluto.
- Demos no Wine usam `cmd /k ... <CON >CON` por causa da limitação de stdio do ConPTY no Wine 9 (sem código de Wine em produção).

## Próximos passos
2. M4/M5: ligar `core::input` às mensagens Win32 (VK → Key, mouse, seleção, clipboard, OSC 52).
3. M6 scrollback compacto + busca; M7/M8 ligar `core::layout` (abas desenhadas em GDI, splits); M9 config + hot reload;
   M10 polimento de TUI; M11 performance + BENCHMARKS.md.
4. M12 (pedido do usuário): pronto para substituir o terminal do PowerShell no dia a dia (ver abaixo).

## M12 — Uso diário no lugar da janela do PowerShell (pedido do usuário)
Objetivo do usuário: "sem bugs, responsividade incrível, fluidez surreal", dar para trocar a janela do
PowerShell pelo Rusty. Critérios a cumprir e verificar:
- **Shell padrão:** detectar `pwsh.exe` → `powershell.exe` → `cmd.exe` (configurável em `[shell]`),
  com perfis por aba (ex.: `ctrl+shift+1` = pwsh, `ctrl+shift+2` = cmd) e diretório inicial.
- **Integração:** atalho no Menu Iniciar/Área de Trabalho, "Abrir Rusty aqui" no menu de contexto
  do Explorer (script `.reg`/PowerShell de instalação e desinstalação, sem COM), ícone e manifesto
  (DPI v2, UTF-8 codepage, common controls) embutidos via recurso compilado sem crates.
  Obs.: virar o "terminal padrão" do Windows 11 exige a interface COM de handoff — proibido pelas regras;
  documentar a alternativa.
- **Fluidez:** latência tecla→pixel < 10 ms, render só das linhas sujas, scroll suave da roda
  (acumular deltas de alta resolução), redimensionamento sem flicker (WM_ERASEBKGND ignorado, back-buffer),
  `type` de 100 MB sem travar a UI (orçamento de parse por mensagem + coalescência de redraw).
- **Robustez:** fuzz do parser, testes de estresse (saída enorme, resize rápido repetido, abrir/fechar
  abas em loop, filho que morre, unicode inválido), sem panics (tratar `catch_unwind` nas bordas da UI
  só como rede de segurança), sem vazamento de handles/GDI objects (contadores `GetGuiResources` em teste).
- **Compatibilidade de PowerShell/PSReadLine:** cores, predição inline, `Clear-Host`, `cls`, seleção
  de menu (`Ctrl+Space`), atalhos `Ctrl+C/V` inteligentes (copiar se há seleção, senão enviar ^C).
- **Limitação deste ambiente:** aqui só existe Wine 9; a validação final (RAM real, latência, pwsh,
  PSReadLine, IME, DPI multi-monitor) precisa de um Windows real: rodar `verify.ps1` e `bench.ps1` lá.

## Subseção do agente win32-input-mode (para o orquestrador reconciliar)
- **Em voo/estado:** win32-input-mode (`?9001`) implementado e verificado no worktree `agent-ae1e612d6c8c8a017` (branch
  `worktree-agent-ae1e612d6c8c8a017`, a partir de `claude/rusty-terminal-handoff-5tehp2` 3b15e0b); commits sem push. Docs: `docs/KEYS.md`
  (caminhos legado/kitty/eventos de tecla, precedência, matriz PSReadLine) e a seção "Win32-input-mode" do `PROGRESS.md`.
- **Arquivos tocados** (para o merge): `src/core/{grid.rs,input.rs,vt/handler.rs}`, `src/core/input/win32_input{.rs,/tests.rs}`,
  `src/platform/{keyboard.rs,keyboard/tests.rs,keylayout.rs,window.rs}`, `tests/{window.rs,keyboard_e2e.rs}`,
  `scripts/demo/{check-keys.sh,keyecho.rs,keyinject.rs,keys-win32.txt,keys-win32.expected}`, `docs/KEYS.md`, `PROGRESS.md`, `BLOCKED.md`.
- **Falta (Windows real):** PSReadLine/pwsh através do ConPTY, `Uc` de Ctrl+Backspace (127), AltGr/teclas mortas/IME/teclado de toque,
  confirmar que o ConPTY emite `?9001 h` na saída.
