# rusty-config: configurações interativas

TUI para mudar as configurações do Rusty sem editar o arquivo à mão. Segundo binário do pacote (`src/bin/rusty-config.rs`,
módulos em `src/bin/rusty_config/`), só `std` e bindings Win32 escritos à mão (`src/sys/console.rs`), nenhuma dependência.
A interface é em inglês (decisão do usuário: nada de dicas longas na tela, só `? help` num canto); esta documentação, não.

![tela principal](screenshots/config-tui-main.png)

## Como abrir

| Forma | Observação |
| --- | --- |
| `rusty-config` | em qualquer terminal (conhost, Windows Terminal, Rusty), pelo caminho completo ou por nome se a pasta de instalação estiver no PATH (`scripts\install.ps1 -AddToPath`) |
| `rusty config` | **não existe**: o `rterm.exe` não tem subcomando e recusa o argumento (`unknown argument`, `parse_args` em `src/main.rs`) |
| `Ctrl+,` no Rusty | **feito**: `ctrl+comma = open_settings` (padrão de `config.rs`) abre uma janela nova do Rusty, 100x30, com o `rusty-config.exe` da pasta do `rterm.exe` e o arquivo em uso. Sem o `.exe` ao lado, a janela mostra uma linha e espera uma tecla |
| `/config` no PowerShell | **feito** em `shell/rusty-init.ps1`, ver abaixo |
| `rusty-config --config <arquivo>` | edita outro arquivo; sem `--config`, vale `$RUSTY_CONFIG`; sem nenhum dos dois, o arquivo padrão |

Arquivo padrão (`rterm::core::settings::file::default_path`): `%APPDATA%\Rusty\rusty.conf`, ou
`$XDG_CONFIG_HOME/rusty/rusty.conf`, ou `~/.config/rusty/rusty.conf`. Arquivo inexistente vale como vazio e é criado ao salvar.

### `/config` no PowerShell

O PowerShell trata um nome com `/` como caminho antes de procurar funções, então `/config` como nome de função não é
resolvido. Por isso o `shell/rusty-init.ps1` (M7) faz duas coisas, quando carregado (pelo `$PROFILE`, por `install.ps1 -PromptProfile`
ou por `. "<pasta>\shell\rusty-init.ps1"`):

- `rconfig` roda o `rusty-config.exe`: primeiro procura no `PATH`; depois, uma pasta acima de `shell\` (a instalação) e uma pasta
  acima da pasta de `rusty-prompt.exe`. Sem o `.exe`, escreve um erro e não faz nada.
- `/config` digitado sozinho e confirmado com Enter vira `rconfig` (handler do PSReadLine). A função `/config` também é definida
  com o nome literal, para os shells que aceitam esse nome. A troca no Enter só existe com o PSReadLine ativo; `rconfig` não depende dele.

`RUSTY_NO_CONFIG=1` (definido antes de carregar o arquivo) desliga `rconfig`, a função `/config` e a troca no Enter. O script nunca
rodou num PowerShell real neste projeto (ver `validar` no README).

## O letreiro RUSTY

O cabeçalho desenha o nome em pixel art original (`src/bin/rusty_config/logo.rs`), letras de ferro forjado e enferrujado: cada
letra é um bitmap em sub-pixels (2x2 por célula) e um sombreador procedural pinta o degradê vertical (aço frio em cima, ferrugem
no meio, âmbar e uma borda quase branca de brasa embaixo), o chanfro iluminado de cima à esquerda (claro) e de baixo à direita
(escuro), um núcleo mais quente no meio das hastes, rebites, algumas manchas de oxidação e riscos determinísticos e um brilho dim de brasa na linha logo abaixo das letras. As letras têm serifas e pés forjados. Um codificador dobra cada bloco 2x2 numa célula com as duas
melhores cores: espaço com fundo, meio bloco `▀ ▌` ou quadrante `▘▝▖▗▚▞▛▜▙▟`. Só blocos Unicode comuns, sem sextantes: se o
terminal não os desenhar nativamente, a fonte desenha e só perde um pouco de nitidez. Há uma variante para o tema claro
(metal mais escuro sobre o fundo claro). Tamanhos: 39x7 células (janela com 28+ linhas e 80+ colunas, como os 100x30 do
`Ctrl+,`; a barra lateral perde a linha de folga em cima), 24x3 (24+ linhas ou janela estreita) e texto simples numa linha (abaixo de 24 linhas). Sem texto extra.

![letreiro compacto](screenshots/config-tui-compact.png)

### Letreiro em imagem (alta resolução)

Quando o terminal desenha imagens, o letreiro de 39x7 células vira uma imagem só, `res/rusty-logo.png` (624x224, PNG
indexado de 12 KB, embutido com `include_bytes!`), gerada por `scripts/icon/gen_logo.rs` (`rustc` puro, determinístico;
a mesma folha de ferro forjado, com chanfro, pátina e brasa). A imagem é enviada uma vez pelo protocolo gráfico do kitty
(`a=t,f=100`, em pedaços) e colocada sobre as mesmas células do texto (`a=p,c=39,r=7`): o cabeçalho não cresce. O
letreiro compacto (24x3) continua em texto.

Quem decide: o `--logo auto|image|text` da linha de comando, se foi dado; senão a chave `[graphics] logo` do arquivo
(padrão `auto`). A chave fica em `[graphics]`, e não em `[window]`, porque é da mesma família de `enabled` e `memory_mb`: o
letreiro é uma imagem e depende dos mesmos sinais. Na TUI ela aparece como **Header logo** (categoria Window, uma escolha
Auto / Image / Text, `Enter` cicla).

- `auto`: a variável `RUSTY_GRAPHICS` (o Rusty a define como `1` nas sessões que inicia, e `0` quando
  `[graphics] enabled = false`); se ela não existir, uma consulta kitty de 1 pixel, respondida antes do DA1, com espera de
  250 ms. A consulta é feita uma vez e só quando o cabeçalho precisa dela (nunca em `text` ou `image`).
- `image`: a imagem, sem consultar o terminal; com `RUSTY_GRAPHICS=0` (gráficos desligados no Rusty) vale o texto.
- `text`: o texto, sem consultar o terminal e sem nenhum comando gráfico.

Trocar o valor na TUI muda o cabeçalho na hora. A imagem sai com a remoção pelo id e volta com a colocação (os dados
já enviados não são reenviados), sem sobra no terminal. Com `--logo` na linha de comando, o valor do arquivo não muda o
cabeçalho (o flag vale mais, como manda a regra acima). Sem imagem, o texto. Com um diálogo aberto a imagem sai (o cabeçalho
fica em branco sob o escurecimento), porque o terminal não consegue escurecê-la.

## Telas e controles

Visual: nada de molduras de linha. A coluna de categorias fica solta sobre a página, o painel e os diálogos são
superfícies preenchidas (o diálogo tem uma barra de título) e o que está sob o ponteiro do mouse fica realçado
(linhas, categorias e botões); o host manda o movimento do mouse (modo 1003) para isso.

Categorias (só aparecem as que têm chaves no `config.rs`): Theme & colors, ANSI palette, Font, Cursor, Window, Scrolling,
Mouse & selection, Clipboard, Shortcuts, Shell. Cada linha mostra o rótulo, o valor e `◆` quando difere do padrão; a categoria mostra quantas linhas mudaram.
A descrição (uma linha) aparece só para a configuração com foco.

| Controle | Onde | Teclas |
| --- | --- | --- |
| Interruptor (pílula cinza com o botão à esquerda, laranja com o botão à direita) | Cursor › Blink | `←`/`→` desliga/liga, `Enter`/`Space` alterna |
| Slider `━━●────  12 pt` | Font › Size, Window, Scrolling › History | `←`/`→` um passo, `Shift+←/→` ou `PgUp/PgDn` passo grande, `Enter` digita o valor exato, clique/arrasto |
| Chips `Block Bar Underline` | Cursor › Shape | `←`/`→`/`Space` trocam, clique escolhe (se não couberem, `‹ Copy or paste ›`) |
| Cor `▐████▌ #e8743b` | Theme & colors, ANSI palette | `Enter` abre o editor (R, G, B com degradê, campo hex, amostra) |
| Tema | Theme & colors › Theme | `Enter` abre o seletor com **pré-visualização ao vivo** (prompt, `ls`, `git status`, seleção, cursor, 16 cores ANSI) |
| Fonte `Cascadia Mono ▾` | Font › Family/Fallback | `Enter` abre lista com filtro; texto livre vira "Use “…”" |
| Atalho (keycaps) | Shortcuts | `Enter`: "Press the shortcut…"; conflito pede confirmação; `Backspace` remove. Ação com dois atalhos padrão (copy, paste) mostra o primeiro e `+1` |
| Texto | Shell › Program | `Enter` edita no lugar, com cursor |

Globais: `/` busca difusa em todas as configurações (sem acento, por rótulo, categoria, chave e descrição), `Tab`/`Shift+Tab` ou
`←`/`→` alternam barra lateral e lista, `↑↓`/`jk` movem, `1`–`9` e `0` pulam de categoria, `Backspace`/`Delete` restauram o padrão da
linha, `Ctrl+S` salva, `Esc`/`q`/`Ctrl+C` saem (com "Unsaved changes" se houver mudança), `?` mostra todas as teclas. Mouse:
clique em categorias, linhas, chips e botões, arrasto de sliders, roda. Toast "Saved ✓" depois de salvar.

| Tema | Seletor | Atalhos |
| --- | --- | --- |
| ![seletor de tema](screenshots/config-tui-theme-picker.png) | ![captura de atalho](screenshots/config-tui-key-capture.png) | ![busca](screenshots/config-tui-search.png) |

Outras capturas: `config-tui-colour.png`, `config-tui-font-picker.png`, `config-tui-key-conflict.png`,
`config-tui-unsaved.png`, `config-tui-shortcuts.png`, `config-tui-theme-colors.png`, `config-tui-light.png` (UI clara quando o tema
configurado é claro), `config-tui-narrow*.png` (60x18: a barra lateral vira um seletor de uma linha).

## O que ele escreve no arquivo

A edição é **no lugar** (`core::settings::ini::IniDoc`): comentários, linhas em branco, ordem, chaves desconhecidas, BOM e CRLF
ficam como estavam; só o valor da linha alterada muda (um comentário depois do valor é mantido). Chave nova entra depois da
última chave da seção; seção nova vai para o fim. Gravação atômica (arquivo temporário na mesma pasta + rename); arquivo somente
leitura dá erro claro. Valores inválidos nunca são gravados. Se o arquivo já tem erro (o terminal rejeita o arquivo inteiro), a
tela mostra a linha e o erro, e depois de salvar avisa se o erro continua.

- **Tema**: um tema embutido do seletor que o arquivo ainda não define é gravado como `[themes.<nome>]` (as 20 cores) e escolhido
  em `[colors] theme`; as cores diretas de `[colors]` são removidas, pois teriam prioridade sobre o tema.
- **Atalhos**: trocar o atalho de uma ação grava `novo = ação` e, se o antigo era padrão, `antigo = none`; "restaurar" tira essas
  linhas. Um atalho que já pertence a outra ação pede confirmação e tira dela.

### No modal do Rusty (`Ctrl+,`): ao vivo e gravado sozinho

Dentro do terminal, a mesma TUI roda na `rusty_ui.dll` (ABI 2, `docs/MODAL-UI.md`) e **não grava o arquivo**: cada mudança
confirmada vira o texto inteiro, o Rusty aplica na janela na hora e grava o arquivo 150 ms depois, sem diálogo:

- **Esc** e `q`/`Ctrl+C` fecham direto (as mudanças já estão salvas); o diálogo "Unsaved changes" não aparece nesse modo.
- **Ctrl+S** pede a gravação na hora (não muda nada: a gravação já é automática).
- **F5** (ou clicar em "F5 revert session" no canto de status) **reverte a sessão**: o arquivo volta ao texto com que o modal
  abriu, e a janela também.
- Um valor que o Rusty não aceita (erro de linha) não é aplicado: o modal mostra o aviso e a janela mantém o que tinha.
- Um rótulo com `· on next launch` ou `· in new tabs` ao lado do nome diz quando a mudança vale: o que não é ao vivo vale
  só em janelas ou abas novas (`Apply` no esquema).
- Editar o arquivo com outro programa, com o modal aberto, atualiza o modal (o texto do disco aparece nele).

O `rusty-config.exe` avulso continua como antes: grava ao salvar, pede confirmação ao sair com mudanças.

## Arquitetura

- `src/core/settings/` (puro, sem unsafe): `schema.rs` (toda chave: tipo, padrão, rótulo, descrição, categoria, quando aplica),
  `ini.rs` (edição), `store.rs` (cópia de trabalho: lê pelo `config::parse_report`, então mostra exatamente o que o terminal
  usará), `presets.rs`, `chords.rs`, `search.rs`, `file.rs` (carga e gravação atômica).
- `src/sys/console.rs`: `CONIN$`/`CONOUT$`, modo bruto, `ReadConsoleInputW`, tamanho, saída UTF-8, restauração (também no pânico e
  em Ctrl+Break).
- `src/bin/rusty_config/`: `event`/`decode` (bytes VT → eventos, mouse SGR), `keymap_win` (registros do console → eventos),
  `screen` (buffer de células + apresentador que escreve só o que mudou, truecolor, saída sincronizada `?2026`), `layout`, `app`
  (estado e fluxos), `view`/`dialogs` (desenho), `widgets`, `term` (sessão), `script` (`--script`/`--demo`).
- Entrada no Windows por **registros de console** (robusta no conhost, Windows Terminal, ConPTY do Rusty e no Wine 9); no Linux
  (desenvolvimento e testes) bytes VT do tty. Ocioso = bloqueado esperando entrada; só há um despertar único para recolher um toast.

## Testes

- `cargo test --lib settings`, `tests/settings_sync.rs` (esquema × `config.rs` × `config.example.ini`: padrões, faixas, opções,
  atalhos, temas), `src/bin/rusty_config/tests.rs` (fluxos de teclado e mouse, salvar/sair, goldens), `tests/settings_cli.rs`
  (o binário de verdade em `--script`; no alvo Windows roda sob o Wine no gate).
- Goldens de renderização: `tests/golden_settings/<tela>_<LxA>.out` (100x30 e 60x18 para todas as telas; 80x27 e 60x24, os dois do letreiro de 3 linhas, para `main`, `light` e `file_error`; `logo_text`, `logo_image` e `logo_auto` a 100x30, a tela Window com cada modo do `[graphics] logo`): o quadro vira bytes VT, entra no
  `vt::Terminal` e o `snapshot()` é comparado. `UPDATE_GOLDEN=1 cargo test --bin rusty-config` reescreve; revise o diff à mão.
- Modos de depuração: `rusty-config --config x.conf --demo themes --script "" --dump` (tela como texto), `--dump-vt` (bytes), `--shown-path <texto>` (caminho mostrado no título, usado nas capturas).

## Capturas de tela

`scripts/demo/config-shots.sh` gera `docs/screenshots/config-tui-*.png` (com `LOGO_PREVIEW=arquivo.png` também uma ampliação só do letreiro) com o renderizador GDI do próprio Rusty
(`examples/config_shot.rs`: o quadro VT entra direto no núcleo do terminal). Rodar o `rusty-config` dentro da janela do Rusty no
Wine 9 **não** serve para captura: o conhost do Wine embaralha a saída de TUIs que passa pelo ConPTY (ver `BLOCKED.md`). A fonte
das capturas é DejaVu Sans Mono (tem as caixas arredondadas). Antes do desenho nativo dos glifos, os cantos `╭╮╰╯` e formas
geométricas saíam como quadradinhos com a fonte padrão do Wine; com `[font] builtin_glyphs` (padrão `true`) isso não foi reverificado.

## Integração: feito e pendente

1. **Feito**: `Ctrl+,` (`Action::OpenSettings` em `src/platform/window.rs`, `open_settings` em `src/platform/window/frame.rs`,
   argumentos em `src/platform/spawn.rs`).
2. **Feito**: o instalador copia `rusty-config.exe` para a pasta de instalação (`scripts/install.ps1`; `-ConfigSource` diz de
   onde). A pasta só entra no PATH com `-AddToPath`. `-PromptProfile` grava no perfil o bloco que carrega o `rusty-init.ps1`
   (exige o `rusty-prompt.exe` instalado, ou seja, sem `-NoPrompt`).
3. **Não feito**: subcomando `rusty config` no `rterm.exe`.
4. **Feito**: recarga a quente. A janela observa a pasta do arquivo (`src/platform/watch.rs` posta `WM_CONFIG`;
   `src/platform/window/reload.rs` relê o arquivo e chama `config::reload`). Arquivo com erro mantém a configuração anterior e
   registra o erro no stderr. O TUI mostra só "Saved ✓" ao gravar.
5. **Pendente**: teclas dentro do `rusty-config`. Em `route_key` (`src/platform/window.rs`) as ligações do Rusty são testadas
   primeiro e, quando a ação roda, a tecla é consumida. Não há exceção para a janela do `rusty-config`: em `src/platform/`
   o nome só aparece para abrir a janela (`window.rs`, `frame.rs`, `spawn.rs`). Por isso `Ctrl+Shift+T` abre uma aba em vez de chegar ao TUI, e a captura de atalhos não recebe
   essas teclas.
6. **Feito (padrão)**: glifos desenhados pelo próprio Rusty. Com `[font] builtin_glyphs = true` (padrão), U+2500–U+257F são
   desenhados pelo terminal, cantos arredondados `╭╮╰╯` inclusive (`src/core/glyphs.rs`, `src/platform/glyphs_gdi.rs`). Fora do
   Rusty (conhost, Windows Terminal) o TUI ainda depende da fonte. Não conferido visualmente nesta revisão.

## Faltando no `config.rs` (não editado aqui)

- Opacidade da janela: o `config.rs` não tem a chave, então ela não está no esquema. O esquema só tem o que o `config.rs` aceita
  (hoje inclui `[window] icon` = `rusted`/`forged`, `[mouse]` e `[clipboard]`). Veja "Como estender".
- API pública: `parse_chord` e `parse_action` são funções privadas de `config.rs`, e a tabela de temas embutidos (`builtin_theme`)
  também. Por isso o `settings` reimplementa `parse_chord` (`src/core/settings/chords.rs`, com teste de equivalência) e deriva o
  nome da ação do `Debug` (`action_name`).
- Temas: `rusty-dark`, `rusty-light` e `campbell` estão no `config.rs`. Os outros temas do seletor são gravados como
  `[themes.<nome>]` quando escolhidos.

## Como estender o esquema (chave nova no `config.rs`)

1. Em `src/core/settings/schema.rs`, acrescente uma linha em `SETTINGS` (na ordem em que deve aparecer): seção, chave, tipo
   (`Kind::Bool`, `Int`, `Float`, `Choice(&[(valor, rótulo)])`, `Color`, `Font`, `Text`...), padrão em texto, rótulo, uma linha de
   descrição, categoria e quando aplica. Categoria nova: variante em `Category` (com `ALL`, `label`, `glyph`); a categoria só
   aparece na barra lateral quando tem linhas.
2. Atalho com dois padrões: `default` guarda os atalhos separados por espaço (`"ctrl+shift+c ctrl+insert"`).
3. Acrescente a chave também ao `config.example.ini`. `tests/settings_sync.rs` falha enquanto o esquema, o exemplo e o
   `config.rs` não concordarem: ele percorre a forma `Debug` de `Config::default()` (toda seção e chave nova do `config.rs`
   precisa estar no esquema), compara padrões, faixas, opções e atalhos padrão, e confere o exemplo nos dois sentidos.
4. Rode `UPDATE_GOLDEN=1 cargo test --bin rusty-config`, revise o diff dos goldens e refaça as capturas com
   `scripts/demo/config-shots.sh`.
Temas embutidos novos entram em `presets.rs` (e, se o `config.rs` os embutir, o seletor continua gravando a seção
`[themes.<nome>]`, que vale do mesmo jeito).
