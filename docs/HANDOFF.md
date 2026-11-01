# Handoff — estado atual do projeto (para retomar em outra sessão)

Atualizado pelo orquestrador a cada milestone. Branch: `agent` (no GitHub `j-carv/rusty-terminal`).

## Como o trabalho está organizado
- Plano: `PLAN.md`. Regras: `CLAUDE.md`. Ambiente (Linux + cross-compile + Wine): `docs/ENVIRONMENT.md`.
- Progresso detalhado por milestone: `PROGRESS.md`. Travas conhecidas: `BLOCKED.md`.
- Gate: `scripts/verify.sh` (build Windows via mingw, testes nativos + Wine, clippy, fmt, deps, RAM, tamanho, pureza do core).
- Prints: `scripts/screenshot.sh <out.png> <seg> -- <args>` (Xvfb + Wine + ImageMagick) → `docs/screenshots/`.
- Setup do container: `rustup target add x86_64-pc-windows-gnu`; `apt-get install mingw-w64 wine` (Wine 9).

## Estado
| Milestone | Estado |
| --- | --- |
| M0 esqueleto + verify | concluído |
| M1 ConPTY headless | concluído (Wine 9: filho escreve no stdout herdado; `ResizePseudoConsole` = E_NOTIMPL — ver BLOCKED.md) |
| M2 parser VT + grid | em andamento (worktree separado) |
| Núcleo antecipado: `input.rs` (teclado/mouse/kitty/paste), `layout.rs` (abas/splits), `config.rs` | concluídos, ainda não ligados à janela |
| M3–M11 | pendentes |

## Próximos passos
1. Merge do M2; ligar o parser ao `--headless` (despejar grid em texto).
2. M3: janela Win32 + GDI, DPI v2, double buffer, linhas sujas, cursor piscando só com foco; prints via `screenshot.sh`.
3. M4/M5: ligar `core::input` às mensagens Win32 (VK → Key, mouse, seleção, clipboard, OSC 52).
4. M6 scrollback compacto + busca; M7/M8 ligar `core::layout` (abas desenhadas em GDI, splits); M9 config + hot reload;
   M10 polimento de TUI; M11 performance + BENCHMARKS.md.
