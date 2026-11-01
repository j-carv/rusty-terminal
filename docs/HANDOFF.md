# Handoff — estado atual do projeto (para retomar em outra sessão)

Atualizado pelo orquestrador a cada milestone. Branch: `agent` (no GitHub `j-carv/rusty-terminal`).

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
| M3 janela + GDI | em andamento na branch `agent` (M3.1 `--headless` com grid e M3.2 bindings user32/gdi32 commitados; janela, render, `--screenshot` e prints em curso) |
| M6 núcleo (scrollback compacto + busca) | em andamento num worktree separado (merge pendente) |
| M4, M5, M7–M12 | pendentes |

**Última atualização:** 2026-11-01 — orquestrador.

### Em voo agora (se a sessão cair, retomar assim)
- M3: ver checklist do M3 em `PROGRESS.md`; arquivos não commitados na `agent` são trabalho em curso —
  rodar `scripts/verify.sh`; se verde, commitar por tarefa; se não, terminar a tarefa correspondente.
- M6 núcleo: branch `worktree-agent-*` local (não enviada); se perdida, refazer a partir do
  prompt: armazenamento compacto (100k linhas < 8 MB), `display_offset`, busca através de linhas quebradas.

## Próximos passos
1. M3: janela Win32 + GDI, DPI v2, double buffer, linhas sujas, cursor piscando só com foco; prints via `screenshot.sh`.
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
