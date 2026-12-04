# Teclado: como uma tecla vira bytes no Rusty

Três codificações convivem; qual vale depende do que o programa no terminal pediu. Este documento descreve o
caminho de cada uma, a precedência, o modo de eventos de tecla (DECSET `?9001`, o "win32-input-mode" do Windows
Terminal) e uma matriz de teclas relevantes para o PSReadLine.

Código: `src/core/input.rs` (xterm e kitty), `src/core/input/win32_input.rs` (codificador do `?9001`),
`src/platform/keyboard.rs` (decisão pura por mensagem de tecla), `src/platform/keylayout.rs` (layout e estado do
teclado via Win32) e `src/platform/window.rs` (`route_key`, `key_event_route`, `report_key`).

## Os três caminhos

| Caminho | Quando vale | O que o programa recebe |
| --- | --- | --- |
| **Legado (xterm)** | padrão | texto (UTF-8) e sequências `CSI`/`SS3` do xterm; Ctrl+letra = byte de controle; Alt = `ESC` + tecla |
| **Kitty** | `CSI > flags u` (flags 1, 2, 8, 16) | `CSI código ; mods : evento ; texto u`; desambigua Ctrl/Alt/Esc, solturas com a flag 2 |
| **Eventos de tecla (`?9001`)** | `CSI ? 9001 h` | uma sequência por evento de tecla, **inclusive soltura e teclas modificadoras**, com código virtual, scan code e estado de controle |

### Precedência

1. **Atalhos do Rusty** (`[keys]` do config: copiar/colar, abas, splits, fonte, busca, rolagem...). Sempre vencem, em
   qualquer modo. Um atalho que a janela não consegue executar (por exemplo `alt+setas` = foco de painel quando só há
   um painel, ou rolagem na tela alternativa) cai para o programa como se não existisse. A soltura de uma tecla com
   atalho é engolida, exceto se a pressão dela foi entregue ao programa no modo `?9001` (aí a soltura vai junto, para
   o programa nunca ficar com uma tecla "presa").
2. **Teclas do sistema**: Alt+F4, Alt+Espaço (menu da janela), códigos Alt+numpad, teclas Windows/Apps, `VK_PROCESSKEY`
   (IME). São traduzidas e despachadas ao sistema nos três modos.
3. Modo `?9001` ligado: **evento de tecla**. As flags kitty e o xterm não são consultados.
4. Senão, kitty (flags diferentes de zero) e por fim legado.

O Ctrl+C e o Ctrl+V "inteligentes" (copiam/colam quando há seleção) vêm antes de tudo isso e não dependem do modo.

## Modo de eventos de tecla (`?9001`)

O ConPTY do Windows pede esse modo ao terminal (`CSI ? 9001 h` na saída) e o Windows Terminal o liga. Com ele o
terminal deixa de converter teclas em texto e manda o **evento**, do jeito que um `KEY_EVENT_RECORD` do console o
descreve; o conhost do outro lado do pty reconstrói o registro. É isso que deixa o PSReadLine distinguir Ctrl+C de
Ctrl+Break, Enter de Shift+Enter, Backspace de Ctrl+Backspace, etc., o que um fluxo de bytes não carrega.

### Formato

```
CSI Vk ; Sc ; Uc ; Kd ; Cs ; Rc _
```

| Campo | Significado |
| --- | --- |
| `Vk` | código de tecla virtual (`0` para texto sem tecla, por exemplo o resultado de um IME) |
| `Sc` | scan code (bits 16 a 23 do `lParam`; `0` para texto) |
| `Uc` | unidade UTF-16 do caractere que a tecla produziu (`0` se nenhum). Fora do plano básico são dois eventos |
| `Kd` | `1` tecla pressionada, `0` solta |
| `Cs` | estado de controle (bits abaixo) |
| `Rc` | contagem de repetição (bits 0 a 15 do `lParam`, no mínimo 1) |

Bits de `Cs` (os de `dwControlKeyState` do console): `RIGHT_ALT` 0x1, `LEFT_ALT` 0x2, `RIGHT_CTRL` 0x4, `LEFT_CTRL` 0x8,
`SHIFT` 0x10, `NUMLOCK` 0x20, `SCROLLLOCK` 0x40, `CAPSLOCK` 0x80, `ENHANCED_KEY` 0x100 (setas, Home/End, Insert/Delete,
PgUp/PgDn do bloco cinza, Ctrl/Alt direitos, `/` e Enter do teclado numérico). AltGr é `LEFT_CTRL | RIGHT_ALT` (0x9),
como o `GetKeyState` o reporta.

O formato aceita omitir campos com valor padrão (`0`, e `1` para `Rc`); o Rusty **sempre escreve a forma completa**, que
qualquer leitor aceita. (A lista de padrões acima é de memória da especificação do Windows Terminal; por isso não se
omite nada.)

### De onde vem cada número (janela)

- `Vk`, `Sc`, `Rc`, `ENHANCED_KEY`: da própria mensagem (`wParam`, bits 16 a 23 do `lParam`, bits 0 a 15, bit 24).
  A transição vem do **tipo** da mensagem (`WM_KEYUP`/`WM_SYSKEYUP`), não do bit 31 (injeções sem ele existem).
- `Cs`: `GetKeyState` por lado (`VK_LMENU`, `VK_RMENU`, `VK_LCONTROL`, `VK_RCONTROL`, `VK_SHIFT`) e o bit de alternância
  de NumLock, ScrollLock e CapsLock (`keylayout::key_state`). O estado é o da mensagem sendo processada.
- `Uc`: o laço de mensagens decide a tecla **antes** de `TranslateMessage`. No modo `?9001`, para um key-down ele chama
  `TranslateMessage` e tira da fila (`PeekMessageW` com `PM_REMOVE`) as mensagens de caractere que ela gerou: `WM_CHAR` e
  `WM_DEADCHAR` para `WM_KEYDOWN`, `WM_SYSCHAR` e `WM_SYSDEADCHAR` para `WM_SYSKEYDOWN` (dois intervalos separados, porque
  o intervalo contínuo `0x102..0x107` engoliria um `WM_SYSKEYDOWN` seguinte). Isso é feito fora do empréstimo do estado
  da janela (o `PeekMessageW` pode despachar mensagens enviadas).
  - o primeiro caractere vai no evento da tecla; se a tecla produziu mais de um (acento morto seguido de letra que não
    compõe, par substituto), os demais saem como pares de eventos **sem tecla** (`Vk=0 Sc=0`, down + up);
  - **tecla morta**: `WM_DEADCHAR` é descartado, o evento sai com `Uc=0`; a letra seguinte já traz o caractere composto
    (`é`) no próprio `WM_CHAR`;
  - **AltGr**: o layout monta o texto (`@` num teclado PT/DE) e o evento leva `LEFT_CTRL | RIGHT_ALT` com `Uc='@'`; nunca vira
    um chord Ctrl+Alt (a regra do `bound()` em `keyboard.rs`, igual aos outros modos);
  - **soltura**: a mensagem não traz caractere; o evento repete o `Uc` da pressão (como um registro do console faz), guardado
    em `PressedUnits`;
  - **`VK_PACKET`** (IME/teclado de toque injetando texto): `Vk=0xE7`, `Sc=0`, `Uc` = palavra alta do `wParam`;
  - **resultado de IME** (`WM_IME_COMPOSITION` com a string final) e `WM_CHAR` solto (sem mensagem de tecla antes): pares
    `Vk=0 Sc=0 Uc=unidade Kd=1` e `Kd=0`, uma unidade UTF-16 por par.
- Teclas modificadoras sozinhas (Shift, Ctrl, Alt, Caps Lock...) **são enviadas** (pressão e soltura). Elas não limpam a
  seleção nem rolam a tela (só uma tecla "de digitação" faz isso), para o Shift+clique e o Ctrl+C inteligente continuarem
  funcionando.

### Colar, foco, mouse, modos

- **Colar** continua sendo texto: bracketed paste (`?2004`) se o programa pediu, senão o texto cru (CR no lugar de quebras de
  linha). Não vira um evento por caractere. É o que o Windows Terminal faz, até onde me lembro (decisão de memória, não
  conferida); o conhost interpreta o texto colado como entrada VT de qualquer forma.
- **Colagem segura** (`[clipboard] safe_paste`, ligada por padrão): quando o programa não pediu bracketed paste, a
  quebra de linha depois da última linha não é enviada (uma linha colada espera o `Enter`) e um texto com várias linhas
  é mostrado antes, numa lista junto do cursor: `Enter` cola, `Esc` desiste, as outras teclas são ignoradas até a
  resposta. Texto com caracteres de controle (um `ESC`, por exemplo) pergunta sempre.
- **Foco** (`?1004`), **mouse** (todos os formatos) e a roda como setas na tela alternativa (`?1007`) não mudam: continuam
  `CSI I`/`CSI O`, relatórios de mouse e setas legadas. O ConPTY entende todos.
- **Estado do modo:** `Modes::win32_input` no `core::grid`. Um modo só para as duas telas (alternativa e principal), como no
  Windows Terminal. `RIS` (`ESC c`) desliga; `DECSTR` (`CSI ! p`) não mexe (quem pede o modo é o conhost, uma vez, na
  inicialização, e uma "soft reset" do aplicativo não deveria desfazer isso). `DECRQM` (`CSI ? 9001 $ p`) responde `1` ou `2`.

## Matriz de teclas do PSReadLine

Coluna "Legado": o que o PSReadLine receberia **sem** o `?9001` (o ConPTY converte os bytes em registros). Coluna `?9001`:
a sequência de **pressão** da tecla principal, sem as teclas modificadoras que a precedem (`Vk;Sc;Uc;1;Cs;1`), teclado
americano, NumLock desligado. Ações do PSReadLine são as do modo Windows e servem de orientação (conferir no PSReadLine
instalado: `Get-PSReadLineKeyHandler`). Os valores das duas últimas colunas são os da execução real no Wine
(`scripts/demo/keys-win32.expected`), exceto onde há nota.

| Tecla | Ação do PSReadLine | Legado | `?9001` (`Vk;Sc;Uc;Kd;Cs;Rc`) |
| --- | --- | --- | --- |
| Enter | AcceptLine | `0D` | `13;28;13;1;0;1` |
| Shift+Enter | AddLine | `0D` (igual ao Enter) | `13;28;13;1;16;1` |
| Ctrl+Enter | InsertLineAbove | `0D` (igual ao Enter) | `13;28;10;1;8;1` |
| Backspace | BackwardDeleteChar | `7F` | `8;14;8;1;0;1` |
| Ctrl+Backspace | BackwardKillWord | `08` | `8;14;8;1;8;1` (no Windows real `Uc` = 127) |
| Tab / Shift+Tab | TabCompleteNext / Previous | `09` / `ESC [ Z` | `9;15;9;1;0;1` / `9;15;9;1;16;1` |
| Esc | RevertLine | `1B` | `27;1;27;1;0;1` |
| Ctrl+C | CopyOrCancelLine | `03` | `67;46;3;1;8;1` |
| Ctrl+Break | (o ConPTY gera `CTRL_BREAK_EVENT`) | **nada** | `3;70;0;1;264;1` (`VK_CANCEL`, enhanced) |
| Ctrl+Espaço | MenuComplete | `00` | `32;57;32;1;8;1` |
| Ctrl+D / Ctrl+R | (delete/exit) / ReverseSearchHistory | `04` / `12` | `68;32;4;1;8;1` / `82;19;18;1;8;1` |
| Alt+B | BackwardWord (modo Emacs) | `1B 62` | `66;48;98;1;2;1` |
| Alt+Esquerda / Alt+Direita | (livres no PSReadLine) | `ESC [ 1 ; 3 D` / `C` | `37;75;0;1;258;1` / `39;77;0;1;258;1` |
| Ctrl+Esquerda / Ctrl+Direita | BackwardWord / NextWord | `ESC [ 1 ; 5 D` / `C` | `37;75;0;1;264;1` / `39;77;0;1;264;1` |
| Ctrl+Shift+Direita | SelectNextWord | `ESC [ 1 ; 6 C` | `39;77;0;1;280;1` |
| Cima / Baixo | PreviousHistory / NextHistory | `ESC [ A` / `B` | `38;72;0;1;256;1` / `40;80;0;1;256;1` |
| Home / End / Delete / PgUp | BeginningOfLine / EndOfLine / DeleteChar / ScrollDisplayUp | `ESC [ H` / `F` / `3 ~` / `5 ~` | `36;71;…;256` / `35;79;…;256` / `46;83;…;256` / `33;73;…;256` |
| F1 / F12 | (ajuda) | `ESC O P` / `ESC [ 24 ~` | `112;59;0;1;0;1` / `123;88;0;1;0;1` |
| Enter do teclado numérico | AcceptLine | `0D` | `13;28;13;1;256;1` |
| `é` (pacote de texto, IME) | texto | `C3 A9` | `231;0;233;1;0;1` e a soltura |
| `a` segurado | repetição | `61 61 61` | três pressões `65;30;97;1;0;1` e uma soltura |

Cada linha de pressão tem a soltura correspondente (`Kd=0`), e Shift/Ctrl/Alt geram os próprios eventos antes e depois
(`16;42;0;1;16;1`, `17;29;0;1;8;1`, `18;56;0;1;2;1`, com `Cs` refletindo o estado no momento).

Observação: Alt+setas são, por padrão, foco de painel do Rusty (`alt+up/down/left/right`). Com um único painel a ação não
se aplica e a tecla vai ao programa (como na tabela). Com splits abertos o atalho vence nos três modos.

## O que foi validado e onde

Validado neste ambiente (Linux + Wine 9 + Xvfb):

- **Núcleo puro** (`src/core/input/win32_input/tests.rs`, `src/core/vt/handler.rs`): formato exato de 24 eventos (tabela),
  bits de `Cs`, contagem de repetição mínima, pares de eventos para texto e pares substitutos; modo `?9001` ligado/
  desligado por DECSET/DECRST, relatado pelo DECRQM, global entre as duas telas, desligado por RIS e preservado por DECSTR.
- **Mapeamento da plataforma** (`src/platform/keyboard/tests.rs`): decisão (atalhos primeiro, teclas do sistema, evento para
  todo o resto, AltGr não é atalho), campos da mensagem (`Vk`, `Sc`, `Rc`, `ENHANCED_KEY`, soltura, `VK_PACKET`),
  memória do caractere da pressão (`PressedUnits`).
- **Janela real** (`tests/window.rs`, no gate): `?9001` ligado por saída do programa (`RTERM_FEED`), `WM_KEYDOWN`/`WM_KEYUP`
  postados, `WM_CHAR` solto e par substituto, e a volta aos bytes comuns depois de `?9001 l`, conferidos pelo log
  `RTERM_INPUT_LOG=1`.
- **Ponta a ponta com `SendInput`** (`scripts/demo/check-keys.sh`, rodada 3; fora do gate): 33 casos (a tabela acima é um subconjunto) com teclas
  reais no teclado do X server, no `rterm.exe` real. O `keyecho.exe` liga o modo escrevendo `CSI ? 9001 h` (o conhost do Wine
  repassa a sequência ao terminal, como já fazia com DECCKM) e o que se confere são os bytes escritos no pty. O conhost do
  Wine **não** entende a entrada em formato `?9001`, então o que o `keyecho` leria não é conferido nessa rodada.

Precisa de Windows real (nada disso roda aqui; o PSReadLine em si também não):

- PowerShell/PSReadLine de verdade recebendo as sequências através do ConPTY real (Ctrl+C, Ctrl+Break, Shift+Enter,
  Ctrl+Backspace, menu com Ctrl+Espaço, predição inline, seleção com Shift+setas).
- `Uc` exato de Ctrl+Backspace (127 no Windows; o Wine dá 8), de Ctrl+Enter e de outras combinações que dependem do
  `TranslateMessage` do sistema; AltGr em PT/DE; teclas mortas (`'` + `e`) em layout internacional; IME de verdade (japonês/
  chinês: `VK_PROCESSKEY` e `WM_IME_COMPOSITION`); teclado de toque (`VK_PACKET`); repetição com contagem maior que 1.
- Que o ConPTY realmente emite `CSI ? 9001 h` na saída (o Windows Terminal depende disso) e que o Rusty o recebe nessa ordem.
- Colar (bracketed ou texto cru) dentro do PSReadLine com o `?9001` ligado.

## Como rodar a conferência ponta a ponta

```
cargo build --release --workspace --target x86_64-pc-windows-gnu
CHECK_DISPLAY=71 scripts/demo/check-keys.sh        # rodadas: registros, bytes VT e eventos de tecla (?9001)
```

Para só a rodada do `?9001`: `RTERM_KEYECHO_WIN32=1 KEYINJECT_NOSYNC=1 scripts/demo/keyecho.sh scripts/demo/keys-win32.txt
target/demo/keys-win32.result`. O esperado está em `scripts/demo/keys-win32.expected` (em hexadecimal, como as outras rodadas; a
matriz acima é a tradução legível).
