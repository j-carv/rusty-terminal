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
| M3–M11 | pendentes |

## Próximos passos
1. Merge do M2; ligar o parser ao `--headless` (despejar grid em texto).
2. M3: janela Win32 + GDI, DPI v2, double buffer, linhas sujas, cursor piscando só com foco; prints via `screenshot.sh`.
3. M4/M5: ligar `core::input` às mensagens Win32 (VK → Key, mouse, seleção, clipboard, OSC 52).
4. M6 scrollback compacto + busca; M7/M8 ligar `core::layout` (abas desenhadas em GDI, splits); M9 config + hot reload;
   M10 polimento de TUI; M11 performance + BENCHMARKS.md.
