# Terminal leve — regras do projeto

Emulador de terminal para Windows em Rust. O plano completo está em PLAN.md.

## Regras inegociáveis
- [dependencies] e [build-dependencies] vazios. Nova dependência só com entrada aprovada em DEPS.md. Se achar que precisa de uma, proponha no BLOCKED.md e siga sem ela.
- Nada de GPU, COM, DirectWrite, webview, async runtime ou framework de UI.
  - **Única exceção aprovada pelo usuário (2026-11-03): `IDropTarget` do OLE para arrastar e soltar com indicador ao vivo.**
    Escrita à mão (vtable `#[repr(C)]`, sem crates) em `src/sys/ole.rs` + `src/platform/dnd.rs`, só `OleInitialize`/`RegisterDragDrop`/`RevokeDragDrop`/`ReleaseStgMedium`
    e a leitura de `CF_HDROP`; carregada de forma dinâmica (`ole32.dll` via `GetProcAddress`) e só inicializada quando `[window] drag_drop = true` (padrão). Qualquer outro uso de COM continua proibido.
    **Ainda não implementado:** em 2026-12-04 não há `src/sys/ole.rs`, `src/platform/dnd.rs` nem a chave `drag_drop` no código.
- Bindings Win32 escritos à mão em src/sys/. Todo unsafe fica em src/sys/ ou src/platform/, com comentário // SAFETY:.
- O núcleo (src/core/) não chama Win32 e não usa unsafe.
- Nunca enfraqueça, pule ou apague um teste para fazer o verify passar.
- Nunca aumente a meta de RAM em check-ram.ps1.
  - **Ajuste aprovado pelo usuário (2026-11-03):** passar alguns MB das metas numéricas é aceitável; o que importa é continuar leve. No **Windows real**
    (`check-ram.ps1`, working set absoluto, janela + shell ocioso) a meta continua **10 MB**, mas passa a valer **aviso acima de 10 MB e falha acima de 20 MB**
    (medido: 16,4 MB working set, 2,2 MB privado em 2026-11-03, CI run 41662689045). A memória **privada** é o indicador principal de leveza e deve ficar
    pequena (alvo ≤ 8 MB, falha > 16 MB). O limite duro de **1 MiB** do `rterm.exe` não muda. Qualquer outro aumento de meta continua exigindo aprovação.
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

## Ambiente
- Este repositório é desenvolvido num container Linux com cross-compile para Windows e Wine; leia `docs/ENVIRONMENT.md`.
- O gate aqui é `scripts/verify.sh` (Linux + Wine); no Windows nativo é `.\verify.ps1`. Onde as regras acima dizem `verify.ps1`, vale o gate do ambiente em que você está.
- Dados Unicode vendorizados em `data/` (usados pelo `build.rs`); não baixe nada em tempo de build.
