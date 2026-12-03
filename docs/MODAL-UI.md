# Modal de configuração dentro do terminal

Status: **fatia 2 implementada** (ABI 2): cada mudança no modal aparece na janela na hora e é
gravada no arquivo 150 ms depois. **O host é o único que grava o arquivo**: a DLL só informa o
texto novo. Data: 2026-11-03.

Pedido do usuário (HANDOFF, "PEDIDOS DO USUÁRIO", item 2 e 3): nada de programa separado para
configuração e afins. A interface abre **como modal dentro da janela**, sobre o painel, com
fundo escurecido, mouse e teclado; cada mudança vira efeito na hora e é gravada no arquivo
preservando comentários; o hot reload de edição externa continua valendo.

## 1. Ponto de partida (o que o `rusty-config` já é)

O `rusty-config` é uma máquina de estados pura. `ui::App::handle(Event)` muda o estado,
`App::render()` devolve um `Buffer` de células e `screen::Presenter::render(&Buffer)` devolve
bytes VT (diferença em relação ao quadro anterior). Só `term.rs` fala com o sistema operacional.
Há um modo sem terminal (`--script` com eventos escritos à mão, `--dump` e `--dump-vt`), e os
goldens (`tests/golden_settings/`) passam esses bytes por `core::vt::Terminal` e comparam a grade.

Ou seja: a TUI já é exatamente o que o modal precisa, um programa que recebe bytes de teclado e
mouse e devolve bytes VT. O que muda é onde ela roda (numa DLL, carregada sob demanda) e o que
ela devolve além da tela (ações).

## 2. Arquitetura

| Peça | Onde | Compilada em | Custo no `rterm.exe` |
| --- | --- | --- | --- |
| Contrato: registros de ação, geometria do painel | `src/core/modal.rs` | `rterm.exe` e `rusty_ui.dll` | dentro dos +9 728 B (§11) |
| TUI compartilhada (`App`, telas, `Presenter`, decodificador) | `src/ui/` | `rusty-config.exe` e `rusty_ui.dll` | 0 (não entra no `rterm.exe`) |
| Sessão da TUI (`Host`): bytes entram, VT e ações saem | `src/ui/host.rs` | `rusty_ui.dll` | 0 |
| Casca C da DLL (`ru_*`) | `src/platform/ui/dll/exports.rs` (`unsafe` aqui, em `platform/`) | `rusty_ui.dll` | 0 |
| DLL | `ui-dll/` (cdylib `rusty_ui`, sem dependências) | próprio | 544 256 bytes |
| Carregador (LoadLibrary, GetProcAddress, versão do ABI) | `src/platform/ui/loader.rs` | `rterm.exe` | dentro dos +9 728 B (§11) |
| Modal na janela (estado, roteamento, pintura do painel) | `src/platform/window/modal.rs` | `rterm.exe` | dentro dos +9 728 B (§11) |
| Escurecimento do fundo (`AlphaBlend` de um pixel preto de 1x1) | `src/platform/render/shade.rs` | `rterm.exe` | dentro dos +9 728 B (§11) |
| Chave `[window] settings_ui` | `core/config.rs`, `core/settings/schema.rs` | `rterm.exe` | dentro dos +9 728 B (§11) |

`rusty-config.exe` continua existindo nesta fatia (ele é o fallback e os testes de golden da TUI).
Ele sai quando o modal estiver validado no Windows real.

## 3. ABI da `rusty_ui.dll` (versão 2)

Versão 2 (fatia 2): a DLL não grava mais o arquivo; `ru_set_text` e `ru_notice` são novos, e a ação
de gravação virou `ACTION_CHANGED` (com o texto inteiro, a cada mudança confirmada).

Todas as funções são `extern "C"`. O identificador é opaco (`ru_open` o devolve, `ru_close` o libera).

| Export | Assinatura (resumo) | Função |
| --- | --- | --- |
| `ru_abi_version` | `() -> u32` | versão do ABI; o host recusa outra |
| `ru_open` | `(cfg, cfg_len, path, path_len, cols, rows, flags) -> handle` | sessão sobre o texto do arquivo; `path` só aparece no cabeçalho (quem grava é o host); nulo se não abrir |
| `ru_input` | `(h, bytes, len) -> i32` | uma tecla ou um relatório de mouse, como bytes VT (o mesmo que um terminal enviaria) |
| `ru_resize` | `(h, cols, rows) -> i32` | tamanho da tela virtual, em células |
| `ru_output` | `(h, &ptr, &len) -> i32` | bytes VT que redesenham o que mudou (vazio se nada) |
| `ru_take_actions` | `(h, &ptr, &len) -> i32` | registros de ação da fila (abaixo) |
| `ru_set_text` | `(h, cfg, cfg_len) -> i32` | troca o texto de trabalho (o arquivo mudou, ou reverter); o cursor e a lista ficam; não gera ação |
| `ru_notice` | `(h, kind, msg, len) -> i32` | um aviso na tela (`NOTICE_OK`/`WARN`/`ERR`): o host avisa erro de gravação ou de texto |
| `ru_close` | `(h)` | libera a sessão |

Regras:

* Buffers devolvidos (`ru_output`, `ru_take_actions`) pertencem à sessão e valem até a próxima
  chamada na mesma sessão; o host copia na hora (`Session::copy_out`).
* Códigos: 0 ok; -1 handle nulo; -2 entrada inválida.
* `flags`: bit 0 (`FLAG_PICTURES`) diz que o host desenha imagens. Hoje o host manda 0, e o logo
  do cabeçalho é texto (sem consulta de imagem pelo caminho VT).
* `ru_input` decodifica a entrada com `ui::decode` e descarrega a decodificação ao fim da
  chamada: um Esc sozinho vira `Esc` na hora (não há espera por bytes seguintes). Cada chamada é
  uma entrada completa.

### Ações (`core/modal.rs`)

Registros `tipo (u8) | tamanho (u32 little endian) | conteúdo`.

| Tipo | Conteúdo | Quem usa |
| --- | --- | --- |
| `ACTION_CHANGED` (1) | o texto inteiro da configuração depois da mudança | o host aplica (§7) e grava 150 ms depois |
| `ACTION_CLOSE` (2) | vazio | fecha o modal (o host grava o que estiver pendente antes) |
| `ACTION_WAKE` (3) | u32 em ms, ou `NO_WAKE` (`u32::MAX`) | um `SetTimer` de uso único (`TIMER_MODAL`) para tirar um aviso expirado; sem timer quando ocioso |
| `ACTION_FLUSH` (4) | vazio | Ctrl+S: o host grava o pendente agora |
| `ACTION_PICK` (6) | lugar da linha, u32 LE | só na paleta de comandos (`ru_open` com `FLAG_COMMANDS` = 2, ABI 3: o texto entregue é a lista de `core::commands::encode`, não um config). O host fecha o painel e executa o comando daquela linha. Um `ACTION_CLOSE` vem em seguida |
| `ACTION_REVERT` (5) | vazio | F5: o host devolve à DLL o texto com que o modal abriu (`ru_set_text`) e aplica e grava esse texto |

Tipos novos entram no fim (o formato é extensível). `records()` rejeita registros truncados (testado
em cada corte).

### Por que o texto inteiro, e não "patches"

A ação de mudança leva o arquivo inteiro. O `IniDoc` (que preserva comentários e a ordem) fica
dentro da DLL, então o host não precisa conhecer o formato. O custo é pequeno (um arquivo de
configuração tem poucos KB), e o host aplica o mesmo caminho que o hot reload já usa
(`config::reload`). Um `key=value` seria mais fino, mas duplicaria a lógica de edição no host.

## 4. Fluxo de dados

```
teclado/mouse (WM_*) ──► window: modal_key/modal_button/... ──► bytes VT ──► ru_input
                                                                              │
                         ui::host::Host  (App → Store → IniDoc; Presenter) ◄──┘
                                       │ ru_output (VT)              │ ru_take_actions (registros)
                                       ▼                             ▼
                 core::vt::Terminal (tamanho do painel)   fechar / gravar / acordar
                                       │
                                       ▼
            renderer (set_pane = painel; draw_rows das linhas sujas) sobre o fundo escurecido
```

Passos no `rterm.exe` (`platform/window/modal.rs`):

1. `Ctrl+,` (`open_settings`, ação ligada por padrão): carrega a DLL (uma vez; fica até a janela
   fechar), lê o arquivo do disco, abre a sessão com o tamanho do painel e cria o `Terminal`
   virtual do mesmo tamanho. `modal_pump` drena a primeira saída.
2. A cada evento: o host codifica o evento, chama `ru_input`, depois `modal_pump`
   (`ru_output` → `feed`, `ru_take_actions` → agir).
3. Pintura (`render_dirty`): com o modal aberto, o corpo não é redesenhado a cada quadro, só
   quando o fundo muda: na abertura, no redimensionamento e **depois de cada mudança aplicada**
   (`modal_refresh`, pelo `apply_config`). Então o corpo é apagado (`clear_area`), os painéis
   são pintados de novo e escurecidos (`Renderer::shade`, `AlphaBlend`); depois só as linhas
   sujas do painel são redesenhadas. A saída do shell **não** atualiza o fundo enquanto o modal
   está aberto (decisão: zero CPU ociosa; o fundo volta a acompanhar o shell ao fechar).
4. Redimensionamento e mudança de célula (`WM_SIZE`, DPI, recarga de config): `modal_relayout`
   recalcula o painel (`core::modal::panel_layout`), redimensiona o `Terminal` e a sessão só se
   as células mudarem, e pede pintura de janela inteira.

Tamanho do painel (`core::modal::panel_layout`): o corpo (abaixo da faixa de abas) menos uma
margem de 3 colunas e 2 linhas de cada lado, no máximo 100 x 34 células, e no mínimo 2 x 1
(a TUI desenha "janela pequena" sozinha). O painel fica centrado.

### Coordenadas e DPI

Todo número do modal está em **pixels físicos da janela**, no DPI que o Windows dá a ela
(`GetDpiForWindow`; o manifesto é per-monitor v2, então a janela e o `WM_SIZE` falam em pixels
físicos). Só há uma fonte de verdade para o retângulo do painel e o do fundo, e as duas saem da
mesma função pura de `core/modal.rs`:

* `ChromeMetrics::default().with_padding(p).scaled(dpi)`: faixa, padding, barra etc. escalados do
  padrão de 96 DPI (arredondamento de `scale`). O padding vem de `[window] padding`, em 96 DPI.
* a célula: `GetTextMetricsW` da fonte **no DPI atual** (`Renderer::set_dpi` refaz as fontes; a célula
  de 150 % e de 200 % não é exatamente 1,5 e 2 vezes a de 100 %: a fonte arredonda). O painel usa a
  célula medida, não uma conta a partir do DPI.
* `backdrop_rect(w, h, m)` = o corpo: tudo abaixo da faixa (`body_rect`), **padding incluído**. A faixa
  de abas fica clara (é cromo da janela, não conteúdo); o corpo inteiro escurece, inclusive a margem
  e as sobras de pixels da grade (`grid_fit`), que não são desenhadas por linhas.
* `panel_in_client(w, h, m, cw, ch)` = `panel_layout(backdrop_rect(...), cw, ch)`: o painel centrado no
  fundo. Como o padding é simétrico, centrar no corpo é centrar na área de conteúdo
  (`content_rect`); o teste `the_panel_stays_inside_the_content_area_at_every_scale` prova isso.
  Com sobras ímpares, a folga da esquerda pode ser 1 px menor que a da direita, nunca mais.

`modal_panel()` (platform/window/modal.rs) chama `panel_in_client` com o tamanho da superfície, as
métricas e a célula atuais; `modal_paint` apaga e escurece `backdrop_rect`; `modal_close` apaga o
mesmo retângulo antes de repintar a grade (ver "Fechamento" abaixo). Não há imagem guardada do corpo
(“snapshot”): o fundo é refeito do estado vivo das abas a cada abertura, redimensionamento e mudança
aplicada, então não há origem de snapshot que possa divergir da origem da pintura.

Quando o layout muda: `WM_SIZE` (`on_size` → `modal_relayout`: recalcula o painel, redimensiona o
`Terminal` e a sessão só se as colunas/linhas mudarem, e invalida a janela inteira); `WM_DPICHANGED`
(`on_dpi_changed` troca as fontes e métricas e pede o retângulo sugerido; a janela muda de tamanho e o
`WM_SIZE` seguinte faz o resto). Um `WM_DPICHANGED` que não muda o tamanho da janela também invalida,
porque `modal_relayout` não depende do tamanho.

**Fechamento (correção de 2026-11-03).** O fundo escurecido fica na memória de trás. Ao fechar, as
linhas do shell são repintadas (`mark_all_dirty`), mas a margem e as sobras da grade não são
linhas: antes da correção ficavam escurecidas para sempre (medido sob Wine a 96 DPI: um pixel do
padding ia de (22,24,29), antes de abrir, para (13,14,16), depois de fechar). `modal_close` agora apaga o fundo antes de
repintar. `tests/modal_dpi.rs` confere que a janela fechada é igual à de antes de abrir, pixel a
pixel, e o teste falha sem a correção.

Testes: `core/modal.rs` (centralização em 100/125/150/200 %, painel dentro da área de conteúdo,
células escaladas sem mistura de unidades, mínimo em janela pequena) e `tests/modal_dpi.rs` (sob
Wine, pixels da janela via `GetPixel`: faixa intacta, corpo escurecido fora do painel, painel onde o
log diz e onde `panel_in_client` diz, fechamento sem sombra, redimensionar com o modal aberto).
`scripts/modal-dpi.sh` roda esse teste com `LogPixels` 96, 144 e 192 (reinicia o wineserver do
checkout a cada DPI: o Wine só lê `LogPixels` ao subir).

Limite conhecido sob Wine: `ShowWindow(SW_MAXIMIZE)` no Xvfb (sem gerenciador de janelas) não redimensiona
a janela X: a captura mostra só o retângulo antigo, com ou sem modal. Redimensionar por
`SetWindowPos` até o tamanho da tela funciona e mostra o painel exatamente onde `panel_layout` manda.
A maximização real, com a moldura sumida (`WM_NCCALCSIZE`), só se confere no Windows real (W-6.14).

## 5. Roteamento de entrada com o modal aberto

O modal recebe **todas** as teclas, antes de atalhos, mods e do PTY (`route_key`, gate logo após
`links_modifiers`).

Teclado (`modal_key`):

* liberações (`released`) são ignoradas; a TUI só lê pressionamentos;
* a própria tecla do atalho `open_settings` (padrão `Ctrl+,`) fecha: envia Esc;
* o resto passa por `keyboard::decide` com modos padrão (setas normais, sem kitty): `Send(bytes)`
  vai para `ru_input`; `Text` devolve `Translate` e o `WM_CHAR` seguinte chega a `on_char` →
  `modal_text` (UTF-8 para a DLL);
* `Default` (teclas do sistema, como Alt+F4) segue para o sistema.

Mouse (`modal_button`, `modal_motion`, `modal_wheel`, gate em `pointer.rs`):

* clique **fora** do painel com botão esquerdo = Esc (a TUI fecha, ou pergunta se há alterações);
* clique **dentro**: relatório SGR (`core::input::encode_mouse`, rastreamento de eventos de
  botão, o mesmo que a `ui::decode` lê), com a célula do painel; arrasto enquanto um botão está
  preso; roda do mouse: um relatório por marca;
* o PTY não recebe nada enquanto o modal está aberto; a saída dele continua sendo lida (a aba
  guarda o estado), mas não é pintada até o modal fechar;
* o movimento sem botão não é reportado (sem rastreamento de movimento total: menos bytes).

Foco: o modal não tem foco próprio; a janela tem o foco, como sempre. Ao perder a captura do
mouse, o botão preso é solto (`modal_release_held`). Enquanto o modal está aberto o cursor do
PTY não é desenhado (a pintura do painel não passa cursor).

Timers: nenhum timer roda sem aviso pendente. `TIMER_MODAL` é de uso único e só existe quando
a DLL pediu um `ACTION_WAKE` com tempo.

## 6. Esc e fechamento

* Esc numa tela sem alterações: `ACTION_CLOSE`; o host libera a sessão (`ru_close`) e repinta
  a janela inteira.
* Esc com alterações: **fecha sem perguntar**. As mudanças já estão aplicadas e gravadas (§7); o
  diálogo "Salvar / Descartar" só existe no `rusty-config.exe` avulso (`App::autosave = false`).
  O fechamento grava antes o que estiver pendente (`modal_flush`).
* F5 (ou o aviso "F5 revert session", clicável no canto de status): **reverter a sessão**. A DLL
  pede (`ACTION_REVERT`); o host devolve à DLL o texto com que o modal abriu (`ru_set_text`), e
  esse texto é aplicado e gravado como uma mudança comum. Descartar a sessão inteira não
  desfaz edições de outra sessão ou do editor.
* Ctrl+S: pede a gravação agora (`ACTION_FLUSH`); o host grava o pendente na hora. As mudanças já
  se gravam sozinhas (§7), então Ctrl+S só antecipa.
* Clique fora ou o atalho de novo: como Esc.
* Fechar a janela com o modal aberto: a sessão é liberada antes do módulo (ordem de `Drop`).

## 7. Persistência, eco e recarga

Quem grava é **só o host** (decisão da fatia 2: uma única escrita, sem disputa entre DLL e janela).
A DLL nunca toca no arquivo; `rusty-config.exe` avulso continua gravando sozinho.

1. Cada mudança confirmada na TUI (Enter, toggle, passo de slider, escolha, tema, atalho) gera
   `ACTION_CHANGED` com o **texto inteiro** da configuração. A DLL só informa quando o texto de
   trabalho difere do que o host já conhece; o texto que o próprio host mandou (`ru_set_text`)
   não volta como eco.
2. O host **aplica** no próximo quadro (`TIMER_MODAL_APPLY`, 16 ms): um arrasto de slider manda
   uma mudança por passo, e só a mais nova é aplicada (coalescência por quadro). A aplicação usa
   `config::reload(&self.config, texto)`, o mesmo analisador do hot reload. Texto com erro não é
   aplicado: o host manda `ru_notice` (erro com a linha) e a configuração em vigor fica.
3. Aplicar é `apply_config`: **caminho rápido** quando só mudaram cores, paleta, cursor, atalhos,
   barra de rolagem, ícones, gráficos ou mods (`Renderer::set_palette_colors` e repintura de todos os
   painéis, sem refazer fontes nem layout); **caminho completo** quando mudam `font.*` ou
   `window.padding` (célula nova: relayout, redimensiona o PTY). Depois o fundo atrás do painel é
   pintado de novo (§4).
4. A gravação é atrasada: `TIMER_MODAL_SAVE`, 150 ms depois da última mudança, e no máximo 1 s
   depois da primeira mudança não gravada (uma rajada vira uma gravação). Atômica
   (`file::save_atomic`).
5. **Eco:** `config_text` (o texto que o watcher compara com o disco) só recebe o texto depois de
   a gravação dar certo. O watcher então vê o disco igual e `on_config_changed` não faz nada
   (`RTERM_MODAL_LOG=1` registra `rterm: modal echo ignored`). Uma gravação que falha deixa
   `config_text` como estava, e o aviso aparece no modal.
6. **Edição externa** com o modal aberto: o texto do disco é mostrado no modal (`ru_set_text`,
   mesmo que tenha erro: o modal avisa), a mudança pendente é descartada (vale o arquivo), e a
   janela recarrega como no hot reload. O cursor e a posição do modal ficam.
7. Fechar a janela com mudança pendente: `WM_CLOSE` aplica e grava antes.

## 8. Aplicação ao vivo por configuração

Fonte: `Apply` no esquema (`core/settings/schema.rs`). Hoje 19 configurações são `Live`
(aplicam já no hot reload); `[window] cols/rows` são `NewWindow`; `scrollback.lines` e as de
`[shell]` são `NewTab`.

| Configuração | Como aplica ao vivo | Observação |
| --- | --- | --- |
| `colors.theme`, `[colors]` (cores e paleta) | rápido: `set_palette_colors` + repintura, sem relayout | só troca de cores |
| `font.family`, `font.size`, `font.fallback`, `builtin_glyphs` | completo: `set_config` (fontes novas) + relayout + PTY | `apply_config`; a fonte é recriada a cada passo do slider, coalescido a 16 ms |
| `window.padding` | completo: relayout | |
| `cursor.style`, `cursor.blink` | envia o `DECSCUSR` para as abas (já existe em `apply_config`) | |
| `window.icon` | `apply_icons` (já existe) | |
| `window.settings_ui` | lido na hora de `Ctrl+,` | |
| `scrollback.lines` | `NewTab` na tabela, mas o `apply_config` já ajusta todas as abas | confirmar na prática |
| `window.cols`, `window.rows` | só janelas novas | chip "vale para janelas novas" |
| `shell.*` | só abas/painéis novos | chip "vale para abas novas" |
| `graphics.*`, `mods.enabled` | já tratados no `apply_config` (ligam/desligam) | `mods.enabled` pode carregar o host de mods |
| atalhos (`[keys]`) | `apply_config` troca o mapa de teclas | a captura de tecla usa o modal |

"Chip": quando a configuração tem `Apply` diferente de `Live`, a TUI mostra `· <Apply::label()>`
ao lado do nome ("on next launch", "in new tabs"). Não há "reinício do terminal" nessa lista:
nada precisa reiniciar o processo, e o que não é `Live` vale para janelas ou abas novas.

## 9. Erros

| Situação | Comportamento |
| --- | --- |
| `rusty_ui.dll` ausente (nem ao lado de `rterm.exe` nem em `%LOCALAPPDATA%\Rusty`) | `eprintln` com o motivo e abre o `rusty-config.exe` como antes (a mensagem de "não encontrado" do `spawn`, se faltar também) |
| ABI diferente (DLL de outra versão) | o mesmo fallback, com a versão encontrada na mensagem |
| `ru_open` devolve nulo | o mesmo fallback |
| `ru_take_actions` malformado | registrado no stderr, ignorado; o modal segue |
| sem tamanho de célula (janela ainda não medida) | o modal não abre (fallback) |
| panic na DLL | **`panic = "abort"`** derruba o terminal. O gancho de pânico de `platform::crash` grava `crash.log` antes. Mitigação: o código de `ui` não tem `unwrap` sobre entrada do usuário (a entrada passa pelo decodificador tolerante) |
| janela pequena demais | a TUI desenha a própria mensagem de tamanho mínimo |

## 10. Reuso para outras interfaces (mods, paleta, sobre)

O modal da janela já não sabe que é "configuração": `ModalState` guarda uma `Session` e um
`Terminal`. Para outra interface:

1. um novo `ru_open` com um `kind` (0 configuração, 1 gerenciador de mods, 2 paleta de comandos,
   3 sobre), ou um export por tipo, escolhido pela fatia que a adotar;
2. um `Host` por tipo, atrás do mesmo `ActionRecords` (`core::modal`);
3. o `ModalState` da janela reutilizado (o nome passa a ser "overlay"), com a mesma pintura,
   roteamento e fechamento.

Nada disso entra agora, mas o formato das ações e o `kind` foram pensados para isso.

## 11. Tamanhos (medidos em 2026-11-03, `x86_64-pc-windows-gnu`, release)

| Item | Bytes | Limite / meta |
| --- | --- | --- |
| `rterm.exe` antes (c283dd2) | 965 120 | limite duro 1 048 576 |
| `rterm.exe` com o modal (fatia 1) | **974 848** (+9 728) | orçamento do pedido: +25 000 ✔ |
| `rterm.exe` com a aplicação ao vivo (fatia 2, `824b66e` + merge de `origin/main`) | **983 552** (+8 704 sobre a fatia 1) | orçamento da fatia 2: +12 000 ✔; limite duro 1 048 576 |
| `rterm.exe` acima de 900 KiB (921 600) | aviso do `check-size` (já era assim antes) | não falha |
| `rusty_ui.dll` com ABI 2 (fatia 2) | **545 280** (+1 024 sobre a fatia 1) | |
| `rusty_ui.dll` (release, sem símbolos) | **544 256** | fora da meta de 1 MB; carregada só ao abrir |
| `rusty_ui.dll`: código (`.text`) / dados (`.rdata`) / unwind | 407 064 / 103 144 / ~21 000 | `.rdata` tem o logo PNG (12 013) e as tabelas de largura |
| `rusty_mods.dll` (referência) | 342 528 | |

Estimativas para o que vem depois (não medidas): aplicação ao vivo (fatia 2) +3 a 6 KB no
`rterm.exe` (chamada a `config::reload` já existe; falta o caminho rápido de cor e a gravação com
atraso); gerenciador de mods e paleta de comandos +5 a 10 KB cada no `rterm.exe` (só a ponte), e
+0 no `rterm.exe` para a interface em si (fica na DLL).

Se o orçamento apertar: `opt-level = "z"` no perfil só da DLL não vale (o LTO é do workspace; ver
`docs/ENVIRONMENT.md`, "Passe de tamanho D"). O caminho é cortar a DLL por módulo (o `core::width`
tem ~30 KB de tabelas que o modal não usa de fato), não o `rterm.exe`.

## 12. Riscos

* **`panic = "abort"` através de FFI**: um pânico na DLL encerra o terminal. Aceito porque a
  alternativa (`catch_unwind`) não funciona com `abort`, e a mesma escolha já está nos mods.
* **ABI**: a versão é conferida no carregamento; mudar a forma de um registro exige subir a versão.
* **DPI**: o painel é medido em células da fonte atual (`renderer.cell_size`, que já é sensível ao
  DPI) e sai de `core::modal::panel_in_client` (§ "Coordenadas e DPI"). Sob Wine, `tests/modal_dpi.rs`
  confere 96, 144 e 192 DPI. Não visto em monitor de DPI alto, nem com `WM_DPICHANGED` real (entre
  monitores), no Windows real: W-6.14.
* **Relato de 2026-11-03 (Windows real, alpha.2)**: "ao abrir o modal, o terminal atrás quebra e o
  painel fica deslocado". Sob Wine o painel cai onde `panel_layout` manda em 96/144/192 DPI, e o
  bug reproduzido foi a sombra que ficava no padding depois de fechar (corrigido). O deslocamento
  visto no Windows real não se reproduziu: ver BLOCKED.md.
* **Foco**: o modal só existe com a janela ativa para o teclado. Se a janela perde o foco, o modal
  fica aberto e não recebe nada; ao voltar, retoma (sem timers durante a espera).
* **Fundo congelado**: enquanto o modal está aberto, o fundo não reflete a saída do shell, mas
  reflete cada mudança aplicada (§4). Escolha deliberada (custo e ruído), revertida ao fechar.
* **Sombra empilhada** (corrigido na fatia 2): o fundo é apagado antes de ser escurecido de novo;
  sem isso, cada repintura escurecia mais. O teste `modal_live` confere a cor do fundo.
* **Edição externa durante uma mudança pendente**: a mudança pendente é descartada (vale o
  arquivo). Janela curta (16 a 150 ms); aceito.
* **Texto com erro** vindo do painel: não é aplicado nem gravado; o arquivo fica com o último texto
  bom até o erro ser corrigido. Quem tiver editado o arquivo à mão com erro vê o aviso do modal.
* **Gravação falha** (somente leitura, disco cheio): a janela segue com o que aplicou, o aviso
  aparece no modal, e o arquivo fica com o texto anterior; a próxima mudança tenta de novo.
* **Testes de cor**: o `modal_live` mede um pixel do fundo na tela (`GetPixel`). Sob Wine com Xvfb
  isso vale; num Windows real com DWM ainda não foi visto.
* **Desempenho**: cada evento faz uma passagem de `Presenter` (diferença pequena) e um
  `feed` no `Terminal` virtual. Não medido com mensagens em rajada; o `drain` da TUI já agrupa
  eventos em rajada no `rusty-config`, e o host repete isso ao processar várias entradas num
  só `ru_input` (a fazer se medir lento).
* **Texto do logo**: o modal usa o logo de texto (o host não envia imagens pelo VT do modal).
* **Não testado no Windows real**: tudo roda sob Wine (`tests/modal_dll.rs`, `tests/modal_window.rs`).
  A lista de validação vai para `docs/WINDOWS-CHECKLIST.md` junto com o restante.
