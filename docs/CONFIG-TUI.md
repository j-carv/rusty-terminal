# rusty-config: configurações interativas

TUI para mudar as configurações do Rusty sem editar o arquivo à mão. Segundo binário do pacote (`src/bin/rusty-config.rs`,
módulos em `src/bin/rusty_config/`), só `std` e bindings Win32 escritos à mão (`src/sys/console.rs`), nenhuma dependência.
A interface é em inglês (decisão do usuário: nada de dicas longas na tela, só `? help` num canto); esta documentação, não.

![tela principal](screenshots/config-tui-main.png)

## Como abrir

| Forma | Observação |
| --- | --- |
| `rusty-config` | em qualquer shell (conhost, Windows Terminal, Rusty) |
| `rusty config` | subcomando do `rterm.exe`: **a fazer na integração** (`src/main.rs`/`src/platform/*` não são deste trabalho) |
| `Ctrl+,` no Rusty | abre uma janela pequena do Rusty rodando `rusty-config`: **a fazer na integração** |
| `/config` no PowerShell | ver abaixo |
| `rusty-config --config <arquivo>` | edita outro arquivo (também `$RUSTY_CONFIG`) |

Arquivo padrão (`rterm::core::settings::file::default_path`): `%APPDATA%\Rusty\rusty.conf`, ou
`$XDG_CONFIG_HOME/rusty/rusty.conf`, ou `~/.config/rusty/rusty.conf`. Arquivo inexistente vale como vazio e é criado ao salvar.

### `/config` no PowerShell

O PowerShell trata um nome com `/` como caminho antes de procurar funções, então `/config` como nome de função pode não ser
resolvido. A forma mais segura é uma função `rconfig` e um atalho no PSReadLine que reescreve `/config` ao apertar Enter:

```powershell
function rconfig { rusty-config @args }
Set-Item -Path 'function:/config' -Value { rusty-config @args }   # tenta o nome literal
Set-PSReadLineKeyHandler -Key Enter -ScriptBlock {
    $line = $null; $cursor = $null
    [Microsoft.PowerShell.PSConsoleReadLine]::GetBufferState([ref]$line, [ref]$cursor)
    if ($line.Trim() -eq '/config') {
        [Microsoft.PowerShell.PSConsoleReadLine]::RevertLine()
        [Microsoft.PowerShell.PSConsoleReadLine]::Insert('rusty-config')
    }
    [Microsoft.PowerShell.PSConsoleReadLine]::AcceptLine()
}
```

Integrado no `shell/rusty-init.ps1` (M7): a função `rconfig` procura o `rusty-config.exe` no `PATH` e na pasta da instalação, e o
manipulador do Enter vale também com o prompt transiente ligado. `RUSTY_NO_CONFIG=1` desliga os dois.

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

## Telas e controles

Categorias (só aparecem as que têm chaves no `config.rs`): Theme & colors, ANSI palette, Font, Cursor, Window, Scrolling,
Mouse & selection, Clipboard, Shortcuts, Shell. Cada linha mostra o rótulo, o valor e `◆` quando difere do padrão; a categoria mostra quantas linhas mudaram.
A descrição (uma linha) aparece só para a configuração com foco.

| Controle | Onde | Teclas |
| --- | --- | --- |
| Interruptor `●━━` / `━━●` | Cursor › Blink | `←`/`→` desliga/liga, `Enter`/`Space` alterna |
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
- Goldens de renderização: `tests/golden_settings/<tela>_<LxA>.out` (100x30 e 60x18 para todas as telas; 80x27 e 60x24, os dois do letreiro de 3 linhas, para `main`, `light` e `file_error`): o quadro vira bytes VT, entra no
  `vt::Terminal` e o `snapshot()` é comparado. `UPDATE_GOLDEN=1 cargo test --bin rusty-config` reescreve; revise o diff à mão.
- Modos de depuração: `rusty-config --config x.conf --demo themes --script "" --dump` (tela como texto), `--dump-vt` (bytes), `--shown-path <texto>` (caminho mostrado no título, usado nas capturas).

## Capturas de tela

`scripts/demo/config-shots.sh` gera `docs/screenshots/config-tui-*.png` (com `LOGO_PREVIEW=arquivo.png` também uma ampliação só do letreiro) com o renderizador GDI do próprio Rusty
(`examples/config_shot.rs`: o quadro VT entra direto no núcleo do terminal). Rodar o `rusty-config` dentro da janela do Rusty no
Wine 9 **não** serve para captura: o conhost do Wine embaralha a saída de TUIs que passa pelo ConPTY (ver `BLOCKED.md`). A fonte
das capturas é DejaVu Sans Mono (tem as caixas arredondadas); com a fonte padrão do Wine os cantos `╭╮╰╯` e formas geométricas
saem como quadradinhos.

## Integração que falta no terminal

1. `Ctrl+,` (nova ação em `config.rs`, p. ex. `open_settings`): abrir uma janela pequena do Rusty (~100x30) rodando `rusty-config`.
2. `rusty config` como subcomando do `rterm.exe`; instalar `rusty-config.exe` ao lado do `rterm.exe` (e no PATH).
3. Recarga a quente do arquivo (o toast promete "aplica na hora"): observar o arquivo (a gravação é atômica, então o rename é o
   evento) e usar `config::reload`.
4. Dentro do `rusty-config` o terminal deve entregar todas as teclas à aplicação (a captura de atalhos precisa ver `Ctrl+Shift+T`
   etc.; atalhos do próprio Rusty não podem consumi-las enquanto o foco é dessa janela).
5. Glifos `╭╮╰╯` desenhados nativamente (hoje dependem da fonte), para a moldura arredondada não depender dela.

## Faltando no `config.rs` (não editado aqui)

- Chaves de ícone (`[window] icon`), opacidade e avançadas: o esquema só tem o que o `config.rs` aceita (hoje inclui `[mouse]`
  e `[clipboard]`). Veja "Como estender".
- API pública: `parse_chord`, nomes de ação (`Action` ↔ texto) e a tabela de temas embutidos. Hoje o `settings` reimplementa
  `parse_chord` (com teste de equivalência) e deriva o nome da ação do `Debug`.
- Temas embutidos `rusty-dark`/`rusty-light`: o seletor escreve a seção `[themes.<nome>]`, o que continua valendo quando existirem.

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
