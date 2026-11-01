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
  - Uso atual: Sonnet `high` para milestones grandes/arriscados (Win32, parser, render);
    Sonnet `medium` ou Haiku `xhigh` para módulos puros e bem especificados.
- **Paralelismo:** módulos com arquivos disjuntos rodam em paralelo, cada subagente num git worktree
  (`isolation: worktree`); o orquestrador faz o merge na `agent`, resolve conflitos (normalmente só
  `PROGRESS.md`), roda os testes e faz push. Cada prompt diz exatamente quais arquivos o subagente possui.
- **Commits dos subagentes:** só com `scripts/verify.sh` verde, um por tarefa, sem push (o orquestrador
  faz o push). Mensagens terminam com os trailers `Co-Authored-By` e `Claude-Session` da sessão.
- **Prints do progresso:** a cada milestone visual, capturar a janela via `scripts/screenshot.sh` e
  salvar em `docs/screenshots/`.
- **Limite de uso:** se o limite de 5h estiver perto de 90%, parar tudo, atualizar este arquivo e
  entregar um resumo ao usuário para continuar em outra sessão.

## Estado
| Milestone | Estado |
| --- | --- |
| M0 esqueleto + verify | concluído |
| M1 ConPTY headless | concluído (Wine 9: filho escreve no stdout herdado; `ResizePseudoConsole` = E_NOTIMPL — ver BLOCKED.md) |
| M2 parser VT + grid | concluído (96 goldens, fuzz, Cell = 8 bytes) |
| Núcleo antecipado: `input.rs` (teclado/mouse/kitty/paste), `layout.rs` (abas/splits), `config.rs` | concluídos, ainda não ligados à janela |
| M3 janela + GDI | concluído (prints em `docs/screenshots/m3-*.png`; RAM sob Wine = working set − janela vazia do Wine: ~4,2 MB líquidos; .exe 456 KB) |
| M6 núcleo (scrollback compacto + busca) | concluído e mergeado (100k linhas = 3,5 MB); falta UI (roda, PgUp/PgDn, busca com destaque) |
| M4 teclado completo | em andamento: M4.1 commitado na `agent` (Key::KpBegin, texto associado kitty, ações de rolagem no config); resto do trabalho interrompido salvo na branch `wip/m4-keyboard` (NÃO verificado) |
| Núcleo: seleção + reflow (parte pura do M5) | interrompido; salvo na branch `wip/selection-reflow` (NÃO verificado) |
| M5, M7–M12 | pendentes |

**Última atualização:** 2026-11-01 (sessão 2) — orquestrador.

### Em voo agora (se a sessão cair, retomar assim)
Sessão 2 (2026-11-01) retomou o trabalho. Base verificada: `scripts/verify.sh` verde em da42170.
Dois subagentes Sonnet `high` rodando em paralelo, cada um num worktree (commits locais, sem push; o orquestrador faz merge e push):
- **M4 teclado (itens 2, 3, 5 e 6 do PROGRESS)**: parte de `wip/m4-keyboard` (squash), termina `platform/keyboard.rs`,
  bindings, ligação no `window.rs` (atalhos, rolagem da viewport, voltar ao fim ao digitar), IME (imm32 dinâmico),
  latência (`RTERM_LATENCY_LOG=1`) e ponteiro escondido ao digitar. Gate com `CHECK_DISPLAY=101`.
- **Núcleo seleção + reflow**: parte de `wip/selection-reflow` (cherry-pick), revisa goldens, property test de reflow,
  mede o custo do reflow com 10k/100k linhas de scrollback, API de seleção pronta para o M5. Gate com `CHECK_DISPLAY=102`.
Se a sessão cair: as branches `wip/*` continuam no GitHub; os worktrees locais se perdem com o container.
Próximo depois desses dois: M4.4 (pilha kitty no VT), M4.7 (keyecho + prints), M4.8 (fechamento), depois M5 na janela.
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
