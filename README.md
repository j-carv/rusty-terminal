**Português** · [English](README.en.md)

<div align="center">

# Rusty

**Um terminal leve e nativo para Windows, escrito em Rust puro.**

Zero crates. Win32 e GDI escritos à mão. Sem GPU, sem COM, sem webview, sem runtime async.

[![Rust](https://img.shields.io/badge/Rust-edition%202021-b7410e?logo=rust&logoColor=white)](#arquitetura)
[![Windows](https://img.shields.io/badge/Windows-10%201809%2B%20%7C%2011-0078d4)](#instalação)
[![Dependências](https://img.shields.io/badge/depend%C3%AAncias-0%20crates-2ea043)](#por-que-rusty)
[![Binário](https://img.shields.io/badge/bin%C3%A1rio-%3C%201%20MB-8957e5)](#métricas)
[![Licença](https://img.shields.io/badge/licen%C3%A7a-MIT-blue)](#licença)

Identidade: ferro enferrujado e ferro forjado incandescente. Fundo grafite (`#16181D`) com acento
laranja-ferrugem (`#E8743B`), no tema padrão **Rusty Dark**.

[Instalação](#instalação) · [Galeria](#galeria) · [Recursos](#recursos) · [Métricas](#métricas) ·
[Arquitetura](#arquitetura) · [Configuração](#configuração) · [Mods](#mods-em-luau) · [Atalhos](#atalhos-principais) ·
[Status](#status-e-roadmap) · [English](README.en.md)

</div>

<p align="center">
  <img src="docs/screenshots/ui-chrome.png" width="820" alt="Janela do Rusty com o tema Rusty Dark: aba única, PowerShell com git status e ls">
</p>

> **Estado do projeto:** em desenvolvimento ativo. O terminal roda ponta a ponta sob Wine 9 no Linux,
> com testes automatizados e capturas de tela. A validação em Windows 10/11 real ainda está pendente:
> o roteiro está em [docs/WINDOWS-CHECKLIST.md](docs/WINDOWS-CHECKLIST.md). Ainda não há binário de
> release; compile a partir do código.

## Por que Rusty

Um terminal para Windows que cabe num arquivo pequeno e não puxa nada junto:

- **Pequeno de verdade.** `rterm.exe` tem cerca de 0,85 MB. Os três pacotes do repositório (`rterm`,
  `rusty-prompt` e `rusty-utils`) não têm dependências externas: `[dependencies]` e
  `[build-dependencies]` estão vazios, e um script confere isso no gate.
- **Win32 à mão.** Os bindings de `user32`, `gdi32`, `kernel32`, `imm32`, `dwmapi`, `shell32` e do
  console ficam em `src/sys/`. O projeto exige um comentário `// SAFETY:` em cada bloco `unsafe`.
- **Sem GPU, COM, DirectWrite, webview, runtime async ou framework de UI.** Isso é regra do projeto,
  não acidente. A renderização é GDI, com buffer de trás e redesenho só das linhas sujas.
- **Núcleo puro e testável.** `src/core/` (parser VT, grid, scrollback, layout, teclado, busca) não tem
  `unsafe` nem chamadas Win32, e o gate verifica isso. Quase tudo roda e é testado no Linux.
- **Feito para o dia a dia.** Abas, splits, busca, seleção, teclado completo para TUIs (vim, less, fzf,
  btop), integração com o PowerShell e uma TUI de configurações.

## Galeria

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/screenshots/ui-tabs.png" width="100%" alt="Barra de abas com cinco abas">
      <br><sub><b>Abas</b> desenhadas na barra de título do próprio Rusty. O ponto laranja indica atividade numa aba em segundo plano.</sub>
    </td>
    <td width="50%" valign="top">
      <img src="docs/screenshots/ui-splits.png" width="100%" alt="Dois painéis lado a lado, com o painel ativo marcado por um anel laranja">
      <br><sub><b>Splits</b> horizontais e verticais. O painel ativo tem um anel de 2 px na cor de acento; a divisória tem 1 px.</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/screenshots/ui-search.png" width="100%" alt="Caixa de busca flutuante com o contador 3/12 e ocorrências destacadas">
      <br><sub><b>Busca</b> (<code>Ctrl+Shift+F</code>): caixa flutuante, contador, destaques e marcas na barra de rolagem.</sub>
    </td>
    <td width="50%" valign="top">
      <img src="docs/screenshots/ui-light.png" width="100%" alt="Janela do Rusty com o tema claro Rusty Light">
      <br><sub><b>Rusty Light</b>: o mesmo layout no tema claro, com contrastes WCAG calculados (ver <a href="docs/DESIGN.md">DESIGN.md</a>).</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/screenshots/ui-glyphs.png" width="100%" alt="Caixas, blocos, Braille, sextantes e separadores Powerline desenhados pelo Rusty">
      <br><sub><b>Glifos nativos</b>: caixas, blocos, Braille, sextantes e Powerline são desenhados pelo Rusty, sem depender da fonte.</sub>
    </td>
    <td width="50%" valign="top">
      <img src="docs/screenshots/ui-fallback.png" width="100%" alt="Listagem com nomes de arquivos em japonês, chinês e coreano renderizados corretamente">
      <br><sub><b>Fallback de fontes</b>: japonês, chinês e coreano saem sem caixas vazias, com fontes do Windows pedidas sob demanda.</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/screenshots/m14-prompt-rusty.png" width="100%" alt="Prompt rusty: blocos com setas para caminho, git, duração e código de erro, e o cursor na linha de baixo">
      <br><sub><b>rusty-prompt</b> (tema padrão): blocos ligados por setas. Caminho e git sempre; duração e erro só quando importam.</sub>
    </td>
    <td width="50%" valign="top">
      <img src="docs/screenshots/config-tui-main.png" width="100%" alt="rusty-config com o letreiro RUSTY em pixel art e a categoria Font">
      <br><sub><b>rusty-config</b>: a TUI de configurações, com o letreiro RUSTY, dez categorias e busca.</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/screenshots/config-tui-theme-picker.png" width="100%" alt="Seletor de temas do rusty-config com prévia ao vivo">
      <br><sub><b>Temas</b> no rusty-config: dez temas embutidos, com prévia ao vivo antes de aplicar.</sub>
    </td>
    <td width="50%" valign="top"></td>
  </tr>
</table>

Todas as capturas estão em [`docs/screenshots/`](docs/screenshots/). Foram feitas sob Wine (com Xvfb
no Linux), a partir da janela do Rusty ou do renderizador GDI dele. Mostram o desenho do GDI, não o de
um Windows real.

## Recursos

Legenda do campo **Estado**: *pronto* = implementado e testado no ambiente de desenvolvimento;
*validar* = implementado, mas falta conferir no Windows real; *não neste branch* = existe em outra
branch de trabalho, mas não está aqui.

### Núcleo do terminal

| Recurso | Estado | Notas |
| --- | --- | --- |
| Parser VT (máquina de estados de Paul Williams) | pronto | CSI, OSC, ESC e C1. 153 casos golden em `tests/golden/`, fuzz com semente fixa |
| Cores 16, 256 e truecolor | pronto | SGR `38`, `48` e `58`, nas formas com `;` e com `:` |
| Alternate screen, bracketed paste, focus events | pronto | Modos 47, 1047, 1049, 2004 e 1004 |
| Synchronized output e estilos de cursor | pronto | Modo 2026 e DECSCUSR |
| Mouse: X10, 1000, 1002, 1003, SGR 1006, URXVT 1015, pixels 1016 | validar | Testado por script; o mouse real só no Windows |
| Unicode: largura CJK, combinantes e ZWJ | pronto | Tabela gerada por `build.rs` a partir dos dados Unicode 16.0.0 vendorizados em `data/`. Emoji saem sem cor |
| Scrollback compacto | pronto | 100 mil linhas de 80 colunas com estilos: ~3,5 MB medidos. Limite de 0 a 1 000 000 linhas |
| Reflow ao redimensionar | pronto | Linhas lógicas são preservadas; o reflow de histórico grande é feito em fatias |
| Busca incremental | pronto | Destaques, contador até 999+, busca que atravessa quebras de linha |
| Seleção | pronto | Arrastar, duplo e triplo clique, seleção em bloco com Alt; Shift força a seleção em apps com mouse |
| OSC 0/2 (título), 7 e 9;9 (diretório) | pronto | Nova aba herda a pasta da aba atual |
| OSC 8 (hiperlinks) | pronto | Links só abrem com `http`, `https`, `file` e `mailto` |
| OSC 52 (clipboard) | pronto | Escrita liberada por padrão; leitura desligada por padrão |
| OSC 133 (marcas de prompt) | pronto | Navegação entre prompts e cópia da saída do último comando |
| OSC 9 e OSC 777 (notificações) | pronto | Aviso quando um comando longo termina com a janela sem foco |
| Kitty keyboard protocol | pronto | Pilha de flags por tela, como no protocolo do kitty |
| Teclado: AltGr, IME, teclas de função, numpad | validar | IME via imm32, carregado dinamicamente. 134 casos de tecla ponta a ponta sob Wine (`scripts/demo/check-keys.sh`) |
| win32-input-mode (`?9001`) | validar | Teclas combinadas e o PSReadLine recebem o evento de tecla inteiro |
| Imagens: protocolo gráfico do kitty e sixel | validar | `[graphics] enabled` (padrão ligado) e `memory_mb` (padrão 32) |

### Janela e interface

| Recurso | Estado | Notas |
| --- | --- | --- |
| Moldura própria com abas na barra de título | validar | Botões de legenda desenhados; Snap Layouts pelo botão de maximizar |
| Abas | pronto | Arrastar para reordenar, setas de overflow, perfis `[profile.<nome>]`, `Ctrl+Alt+1..9` seleciona |
| Splits H/V | pronto | Foco por clique e `Alt+setas`, redimensionar por teclado e mouse, zoom (`Alt+Shift+Z`) |
| Temas | pronto | Rusty Dark (padrão), Rusty Light, Campbell e temas próprios em `[themes.<nome>]` |
| Fallback de fontes | validar | Nerd Fonts, Segoe, CJK e símbolos, pedidos sob demanda e ajustados à célula |
| Glifos nativos | pronto | 587 caracteres: caixas, blocos, sombras, Powerline (U+E0B0 a U+E0BF), Braille e sextantes |
| Scrollbar overlay | pronto | 4 px em repouso, 8 px com o mouse por cima; some 1,2 s depois da última rolagem |
| Links clicáveis | pronto | `Ctrl+clique` em URLs e em `caminho:linha:col`, com editor configurável |
| Ícones de janela | pronto | `[window] icon = "rusted"` (padrão) ou `"forged"` |
| Hot reload da configuração | pronto | Monitoramento do diretório (`FindFirstChangeNotification`), sem polling. Config inválida mantém a anterior |
| Paleta de comandos | pronto | `Ctrl+Shift+P`: abas, perfis, shells encontrados, WSL, hosts do SSH e todas as ações |
| Modo Quake | validar | Tecla global (`toggle_quake`, sem tecla por padrão) com altura, largura e tela configuráveis |
| Sugestões de comando | validar | Com o prompt do Rusty: o resto do comando em cinza e até 10 comandos já usados |
| Arrastar e soltar, opacidade da janela | não implementado | Arrastar e soltar está aprovado (`IDropTarget`), mas ainda não está no código |

### Shell e ferramentas

| Recurso | Estado | Notas |
| --- | --- | --- |
| `rusty-config` | pronto | TUI com dez categorias, captura de atalhos, busca e edição do INI sem perder comentários. A interação real não foi testada sob Wine |
| `rusty-prompt` | pronto | Git lido direto do `.git`, sem processo `git`. Temas `rusty`, `quiet`, `powerline`, `full` e `minimal` |
| `rusty-utils` | pronto | 42 comandos Unix nativos (`ls`, `grep`, `sed`, `find`, `diff`, `less`...), sem WSL, MSYS ou binários de terceiros |
| Integração com o PowerShell | validar | `shell/rusty-init.ps1`: OSC 133 e 7, PSReadLine com predição, `z` por frecência. Ainda não foi executado no Windows |
| Instalador por usuário | validar | Sem administrador e sem COM. Atalho no Menu Iniciar, "Open in Rusty" no Explorer, PATH opcional |
| Terminal padrão do Windows 11 | não suportado | Exige a interface COM de handoff, que o projeto não usa. Veja [docs/INSTALL.md](docs/INSTALL.md) |

### Robustez

| Recurso | Estado | Notas |
| --- | --- | --- |
| Log de falhas | validar | Hook de pânico grava `%LOCALAPPDATA%\Rusty\crash.log` e mostra uma caixa com o caminho |
| Contrapressão na saída do ConPTY | pronto | Fila limitada a 1 MiB; a UI continua respondendo durante uma enxurrada de saída |
| Colar sem travar | pronto | A escrita no processo filho e a leitura do clipboard rodam em threads separadas |
| Colagem segura | pronto | Várias linhas: mostra o texto e pergunta (`Enter` cola, `Esc` desiste). Uma linha: espera o seu `Enter`. `[clipboard] safe_paste` |
| Testes de estresse | pronto | 28 testes de núcleo e 14 de janela, com sementes fixas (`scripts/stress.sh` roda os tamanhos cheios) |
| Sem timers com a janela ociosa e sem foco | pronto | Medido sob Wine: nenhum `WM_TIMER` em 10 s ociosa |

## Métricas

Os números vêm de [BENCHMARKS.md](BENCHMARKS.md), [PROGRESS.md](PROGRESS.md) e
[docs/HANDOFF.md](docs/HANDOFF.md). **Quase todas as medidas de janela foram feitas sob Wine 9 (com
Xvfb no Linux).** O Wine inclui as próprias DLLs e o console dele, então os valores não são os de um
Windows real. As metas são as de [PLAN.md](PLAN.md).

| Métrica | Meta | Medido | Ambiente | Situação |
| --- | --- | --- | --- | --- |
| RAM ociosa, 1 aba (working set líquido) | < 10 MB | 7 312 KB líquidos (≈ 7,3 MB); private bruto 11 784 KB | Wine, M11B | dentro da meta sob Wine |
| RAM, 4 abas × 2 painéis | < 25 MB | ~20,6 MB líquidos | Wine, medido no M8 | dentro; não remedido depois |
| Startup até o primeiro frame | < 50 ms | mediana 68 ms, p95 74 ms | Wine, do `main` ao 1º `WM_PAINT` | acima da meta sob Wine (~43 ms são do próprio Wine) |
| Latência tecla até pixel | < 10 ms | mediana 1,8 ms, p95 2,1 ms | Wine + Xvfb, 94 amostras | dentro da meta sob Wine |
| Ping da UI durante a digitação com 30 MB de saída | UI sem travar | p99 0,84 ms, máx 1,0 ms | Wine, M11B | dentro |
| `type` de 100 MB, ponta a ponta | sem congelar | ~4,5 s (~22 MB/s) | Wine; limitado pelo conhost do Wine | não representa o Windows real |
| Vazão do núcleo (sem janela) | — | 100 MB em ~0,42 s; ASCII ~252 MB/s | Linux nativo, M11A | medida do núcleo |
| Enxurrada de 30 s (release) | — | ~84 MiB/s; ping p95 4,2 ms; memória privada estável | Wine, `scripts/stress.sh` | estresse |
| CPU ociosa sem foco | ~0% | nenhum `WM_TIMER`; 60 ms de CPU em 10 s, contando a subida | Wine | dentro |
| `rterm.exe` (release) | < 1 MB | 858 624 bytes | build de release cruzado, 2026-12-04 (std recompilada sem backtrace) | dentro (limite duro 1 048 576) |
| `rusty-prompt print` | — | ~2,7 ms (repo normal); ~12 ms (30 mil arquivos) | Linux | ver [docs/PROMPT.md](docs/PROMPT.md) |

Testes: cerca de 1 270 atributos `#[test]` no workspace (contagem estática), 153 casos golden e 42
testes de estresse. Os testes do gate rodam nativos e sob Wine.

**O que só o Windows real pode provar:** o ConPTY e o `ResizePseudoConsole` de verdade (sob Wine o
`ResizePseudoConsole` não faz nada), RAM e startup absolutos, IME, AltGr, DPI misto, Snap Layouts, a
sombra do DWM e os scripts PowerShell (`install.ps1`, `bench.ps1`, `verify.ps1`), que ainda não foram
executados num Windows real. O roteiro completo está em [docs/WINDOWS-CHECKLIST.md](docs/WINDOWS-CHECKLIST.md).

## Arquitetura

A regra central: tudo que é lógica (parser, grid, layout, teclado, configuração) fica em `src/core/`,
puro e sem `unsafe`. A camada Win32 só move bytes e pixels.

```mermaid
flowchart LR
    shell["shell filho: cmd, pwsh, powershell"]
    subgraph platform["src/platform e src/sys: Win32, GDI, ConPTY"]
        pty["pty.rs: ConPTY e thread de leitura"]
        win["window.rs: mensagens, DPI, abas, splits"]
        render["render.rs: GDI, buffer de trás, linhas sujas"]
    end
    subgraph core["src/core: puro, sem unsafe, sem Win32"]
        vt["vt: parser e handler"]
        grid["grid.rs: células de 8 bytes"]
        sb["scrollback.rs: histórico compactado"]
        input["input.rs: teclas e mouse em bytes"]
        layout["layout.rs e chrome.rs: abas, splits, geometria"]
    end
    shell <-->|ConPTY| pty
    pty -->|bytes de saída| vt
    vt --> grid
    grid --> sb
    grid -->|snapshot| render
    render -->|BitBlt| tela["janela"]
    layout --> win
    win -->|teclas e mouse| input
    input -->|bytes| pty
```

Cada painel de split é uma sessão própria (ConPTY, parser e grid). O layout decide o foco e onde cada
grid é desenhado.

```text
src/
  main.rs            argumentos e modos: janela, --headless, --screenshot, --measure-ram
  lib.rs             o crate rterm (núcleo + plataforma)
  core/              puro: sem unsafe, sem Win32 (o gate verifica)
    vt/              parser (Paul Williams), handler, OSC, kitty, cwd
    grid.rs          células de 8 bytes, cursor, modos; grid/ com marks e reflow
    scrollback.rs    linhas antigas compactadas
    input.rs         teclado e mouse em sequências
    selection.rs, search.rs, layout.rs, chrome.rs
    config.rs        chave = valor, seções, atalhos padrão
    settings/        esquema da TUI rusty-config
    width.rs, glyphs.rs, fallback.rs
  platform/          Win32: janela, render, pty, teclado, mouse, fontes, shell, watch, crash
    window/          abas, painéis, links, busca, scrollbar, integração com o shell
  sys/               bindings extern "system" escritos à mão (user32, gdi32, kernel32, imm32...)
  bin/rusty-config.rs + bin/rusty_config/   TUI de configurações
prompt/              rusty-prompt (pacote próprio, zero crates)
utils/               rusty-utils (comandos Unix multi-call, zero crates)
shell/               rusty-init.ps1 (integração com o PowerShell)
build.rs + data/     tabela de largura Unicode gerada sem dependências
tests/               testes de integração, fuzz e estresse; tests/golden/ com *.in e *.out
scripts/             gate, benchmarks, instalador, capturas de tela
docs/                design, instalação, teclas, configuração, roteiro do Windows
```

Documentos de referência: [PLAN.md](PLAN.md) (plano e metas), [docs/DESIGN.md](docs/DESIGN.md)
(interface), [docs/ENVIRONMENT.md](docs/ENVIRONMENT.md) (ambiente de desenvolvimento e decisões de build).

## Instalação

Há um pré-release para teste em [Releases](#releases). Para instalar, use o `.msi` do release (duplo clique). Para
compilar e instalar a partir do código:

Pré-requisitos: Windows 10 1809 ou mais novo (ou Windows 11) e a toolchain Rust estável (rustup).

```powershell
cargo build --release
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\install.ps1 -AddToPath
```

Os pacotes publicados saem ~17% menores que esse build comum: os scripts de release recompilam a biblioteca
padrão sem o código de backtrace (`cargo_release` em `scripts/lib.sh`, `Invoke-CargoRelease` em `scripts\lib.ps1`;
ver [docs/ENVIRONMENT.md](docs/ENVIRONMENT.md), "Passe de tamanho E").

O instalador é por usuário: não pede administrador, não usa COM, e tudo fica em `%LOCALAPPDATA%` e em
`HKCU`. Ele cria o atalho no Menu Iniciar e o item "Open in Rusty" no Explorer. As opções (`-Desktop`,
`-Icon rusted|forged`, `-PromptProfile`, `-NoUtils`...) e o desinstalador `scripts\uninstall.ps1` estão
em [docs/INSTALL.md](docs/INSTALL.md).

No Linux, o `rterm` só mostra uma mensagem dizendo que o terminal roda no Windows. O desenvolvimento usa
cross-compilação para `x86_64-pc-windows-gnu` com Wine (veja [Build e testes](#build-e-testes)).

## Releases

Os binários ficam na página de [Releases](https://github.com/j-carv/rusty-terminal/releases). Cada release traz:

- `rusty-<versão>-windows-x64.msi`: **o instalador recomendado.** Duplo clique (ou `msiexec /i ... /qn` para silencioso).
  É por usuário, sem administrador, aparece em "Aplicativos" para desinstalar, e atualiza por cima da versão anterior.
  Instala na mesma pasta do `install.ps1` (`%LOCALAPPDATA%\Programs\Rusty`). Detalhes em [docs/INSTALL.md](docs/INSTALL.md).
- `rusty-<versão>-windows-x64.zip`: a pasta do programa, com `rterm.exe`, `rusty-config.exe`, `rusty-prompt.exe`,
  `rusty-utils.exe`, o `scripts\install.ps1` (para quem prefere PowerShell), a documentação e `VERSION.txt`.
- `rterm.exe`: só o terminal, para quem não quer o pacote completo.
- `SHA256SUMS.txt`: as somas de verificação dos arquivos acima.

Link direto de um arquivo, no padrão `…/releases/download/v<versão>/<arquivo>`, por exemplo:
`https://github.com/j-carv/rusty-terminal/releases/download/v0.1.0-alpha.1/rusty-0.1.0-alpha.1-windows-x64.zip`.

Para conferir o download, compare a soma com `SHA256SUMS.txt`: `sha256sum -c SHA256SUMS.txt` (Linux ou Git Bash), ou
`Get-FileHash -Algorithm SHA256 <arquivo>` no PowerShell.

**Pré-release:** a versão `0.1.0-alpha.1` está marcada como pré-release. O build foi validado sob Wine 9; a validação em
Windows real ainda está pendente (veja o [roteiro](docs/WINDOWS-CHECKLIST.md)). A licença é a MIT (veja
[Licença](#licença)). Tags com `-alpha`, `-beta` ou `-rc` saem como pré-release. O histórico de mudanças está em
[CHANGELOG.md](CHANGELOG.md) e o processo de publicação em [docs/RELEASING.md](docs/RELEASING.md).

## Configuração

O arquivo padrão é `%APPDATA%\Rusty\rusty.conf`. `--config <arquivo>` usa outro caminho.

1. Copie [`config.example.ini`](config.example.ini) para `%APPDATA%\Rusty\rusty.conf`. Ele lista todas as
   opções com os valores padrão e explica a sintaxe.
2. Edite à mão, ou abra a TUI com `Ctrl+,` no Rusty ou com `rusty-config` em qualquer terminal (no PATH só com
   `install.ps1 -AddToPath`; sem isso, pelo caminho completo do `rusty-config.exe` na pasta de instalação). A TUI
   grava o arquivo preservando os comentários (guia em [docs/CONFIG-TUI.md](docs/CONFIG-TUI.md)).
3. Salve: o Rusty recarrega o arquivo sozinho. Um erro em qualquer linha rejeita o arquivo inteiro, a
   configuração anterior continua valendo e o erro vai para o log.

```ini
[font]
family = "Cascadia Mono"
size = 12
antialias = "grayscale"  # grayscale, cleartype ou none

[window]
icon = "rusted"          # ou "forged"

[colors]
theme = "rusty-dark"     # rusty-dark, rusty-light, campbell ou [themes.<nome>]

[scrollback]
lines = 10000

[shell]
program = "auto"         # pwsh.exe, depois powershell.exe, depois cmd.exe

[keys]
ctrl+shift+n = new_tab   # chord = ação; "none" remove um atalho padrão
```

Seções: `font`, `window`, `scrollback`, `cursor`, `colors`, `mouse`, `clipboard`, `keys`, `shell` e
`shell_integration`, além de `[themes.<nome>]` e `[profile.<nome>]`.

## Mods em Luau

O Rusty roda mods escritos em Luau: uma pasta com `mod.ini` e `init.luau`, sandbox, limites de memória e de tempo, e
permissões declaradas no manifesto. O motor só é carregado quando há um mod habilitado.

- **[Guia de início](docs/MODDING.md)**: o primeiro mod em 5 minutos, a referência do `mod.ini`, eventos, API, segurança e receitas.
- **[Modelos](docs/mods-template/)**: o mod `hello`, o mesmo do guia.
- **[Especificação](docs/MODS.md)**: o contrato técnico, com as decisões e as pendências.

> Estado: o motor, o host e a API já estão no código e são testados. A ligação com a janela (`[mods] enabled`, eventos e
> pedidos) chega na próxima integração.

## Atalhos principais

Padrões de `src/core/config.rs`. Todos podem ser trocados na seção `[keys]`.

| Atalho | Ação |
| --- | --- |
| `Ctrl+Shift+T` / `Ctrl+Shift+W` | nova aba / fechar painel |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | próxima / aba anterior |
| `Ctrl+Alt+1` a `9` | selecionar aba |
| `Ctrl+Shift+1` a `9` | nova aba com o perfil correspondente |
| `Alt+Shift+Plus` / `Alt+Shift+Minus` | dividir na vertical / na horizontal |
| `Alt+setas` | mudar o foco entre painéis |
| `Alt+Shift+setas` | redimensionar o painel |
| `Alt+Shift+Z` | zoom no painel (ocupa a aba) |
| `Ctrl+Shift+C` / `Ctrl+Shift+V` | copiar / colar (`Ctrl+Insert` e `Shift+Insert` também) |
| `Ctrl+C` | copia se houver seleção; senão envia `^C` (`smart_ctrl_c`) |
| `Ctrl+Shift+F` | buscar no painel |
| `Ctrl+Plus` / `Ctrl+Minus` / `Ctrl+0` | aumentar / diminuir / restaurar a fonte |
| `Ctrl+,` | abrir `rusty-config` |
| `Ctrl+Shift+P` | paleta de comandos: todo comando, aba e perfil por nome, com o atalho ao lado; também abre shells detectados, WSL e hosts do `~/.ssh/config` |
| `Shift+PageUp` / `Shift+PageDown` | rolar uma página |
| `Ctrl+Shift+Home` / `Ctrl+Shift+End` | início / fim do histórico |
| `Ctrl+Shift+Up` / `Ctrl+Shift+Down` | prompt anterior / seguinte (OSC 133) |
| `Ctrl+Shift+O` | copiar a saída do último comando |
| `Ctrl+clique` | abrir o link ou caminho sob o ponteiro |

O clique direito abre o menu de contexto, desenhado com o tema (copiar, colar, buscar, dividir o painel, abas,
configurações; sobre um link, abrir e copiar o link); o clique direito numa aba abre o menu da aba (mover, fechar,
fechar as outras);
a tecla Menu do teclado abre o mesmo menu no cursor do texto. `[mouse] right_click` troca o menu por
copiar/colar direto (`copy_or_paste`), só colar (`paste`) ou nada (`none`). Num programa que usa o mouse
(vim, tmux), `Shift` devolve o mouse ao terminal.

## Comandos Unix e prompt

**`rusty-utils`** é um binário multi-call com 42 comandos: `ls`, `cat`, `grep`, `sed`, `find`, `xargs`,
`diff`, `less`, `tree` e outros. Ele é instalado com hard links (`ls.exe`, `grep.exe`...), e as abas do
Rusty colocam a pasta `bin\` na frente do PATH. A lista completa e as diferenças em relação ao GNU estão
em [docs/UNIX.md](docs/UNIX.md). O `grep` usa um motor de regex próprio, sem backtracking catastrófico.
Os testes diferenciais contra o GNU coreutils 9.4 rodam no Linux.

**`rusty-prompt`** é o prompt do Rusty. O tema padrão são blocos ligados por setas: caminho, git com
contadores, duração só acima de 2 s e código de erro só quando é diferente de zero, com o `❯` na linha de
baixo. Os temas `quiet` (uma linha, sem fundos), `powerline`, `full` e `minimal` estão em [docs/PROMPT.md](docs/PROMPT.md). A integração com o PowerShell
(`shell/rusty-init.ps1`) ainda não foi testada no Windows real.

## Build e testes

**Gate no Linux (cross-compile + Wine), `scripts/verify.sh`:** build de release para Windows, testes
nativos e sob Wine, clippy com `-D warnings`, `fmt`, verificação de dependências, de RAM, de tamanho do
`.exe`, de paridade com os scripts PowerShell e de pureza do núcleo.

```sh
rustup target add x86_64-pc-windows-gnu   # e instale mingw-w64 e wine (Wine 9 no desenvolvimento)
cargo test                                # núcleo e golden, nativo
scripts/verify.sh                         # o gate completo
```

Detalhes do ambiente, do prefixo do Wine e dos displays em [docs/ENVIRONMENT.md](docs/ENVIRONMENT.md).

**Gate no Windows nativo, `verify.ps1`:** faz os mesmos passos (escrito para Windows PowerShell 5.1 e
PowerShell 7; ainda não foi executado num Windows real).

```powershell
.\verify.ps1          # build, testes, clippy, fmt, dependências, RAM e tamanho
.\scripts\bench.ps1   # acrescenta uma linha ao BENCHMARKS.md
```

Outros scripts: `scripts/bench.sh` e `bench-*.sh` (medições), `scripts/stress.sh` (estresse),
`scripts/check-ram.sh` (limite de RAM, em `scripts/ram-limits.txt`), `scripts/screenshot.sh` (captura de
tela sob Wine) e `scripts/demo/` (demonstrações e testes de teclado ponta a ponta).

Opções de linha de comando do `rterm.exe`:

| Opção | Efeito |
| --- | --- |
| `--cwd <pasta>` | pasta inicial do shell |
| `--cmd <linha>` | comando da aba (em vez do shell configurado) |
| `--size COLSxROWS` | tamanho inicial da janela, em células |
| `--tab <linha>`, `--split right=<cmd>` / `down=<cmd>` | abas e splits extras na inicialização |
| `--config <arquivo>` | outro arquivo de configuração |
| `--headless` | roda ConPTY e parser sem janela e imprime o grid (`--timeout-ms` limita a espera) |
| `--screenshot <bmp>` | renderiza o grid fora da tela e salva um BMP |
| `--measure-ram <ms>` | imprime o working set depois de N ms ociosa (usado por `check-ram`) |

## Status e roadmap

Milestone atual: **M10** (polimento de TUI). O plano completo está em [PLAN.md](PLAN.md); o diário de
cada milestone, em [PROGRESS.md](PROGRESS.md); as travas conhecidas, em [BLOCKED.md](BLOCKED.md).

| Milestone | Conteúdo | Estado |
| --- | --- | --- |
| M0 | esqueleto e gate | concluído |
| M1 | ConPTY headless | concluído; `ResizePseudoConsole` não funciona sob Wine, a validar no Windows |
| M2 | parser VT e grid | concluído (núcleo puro) |
| M3 | janela e render GDI | concluído |
| M4 | teclado completo | concluído; validar IME, AltGr, vim, less e fzf |
| M5 | mouse, seleção e clipboard | concluído; validar mouse, DPI e clipboard |
| M6 | scrollback e busca | concluído |
| M7 | abas | concluído |
| M8 | splits | concluído; validar o `ResizePseudoConsole` de cada painel |
| M9 | configuração, temas, atalhos e hot reload | concluído |
| M10 | polimento de TUI | em andamento: OSC 8 clicável e fallback de fontes prontos; validar nvim, btop, lazygit e helix |
| M11 | desempenho | concluído (partes A e B), medido sob Wine; startup acima da meta |
| M12 | instalação e robustez | parcial |
| M13 | comandos Unix (`rusty-utils`) | concluído; os scripts PowerShell de instalação não foram executados |
| M14 | prompt e integração | prompt pronto; integração com o PowerShell não executada |

**Mods em Luau:** a fase 1 está no código (motor, eventos, `rusty.action`, `rusty.pane.send_text`, `rusty.notify`,
`rusty.store`). A fase 2b (paleta, barra de status, timers, regex e as configurações `[setting.*]` dos mods) ainda não
existe; os exemplos de `docs/mods-examples/` foram escritos para ela e, fora o `hello`, não rodam hoje
(veja [docs/MODDING.md](docs/MODDING.md), seção 9.1).

O trabalho acontece na branch `develop`; a `main` só recebe o que está pronto.

**Próximo passo principal:** rodar o [roteiro de validação no Windows real](docs/WINDOWS-CHECKLIST.md)
(itens `W-x.y`), que cobre `verify.ps1`, `bench.ps1`, o instalador, teclado, IME, DPI e as ferramentas
vim, less, fzf, nvim, btop, lazygit e helix.

## Como o projeto é desenvolvido

O Rusty é desenvolvido de forma autônoma por agentes de IA (Claude), em sessões curtas, com o estado
guardado no próprio repositório:

- **[PLAN.md](PLAN.md)** define as metas medidas por script e os milestones, em ordem.
- **[CLAUDE.md](CLAUDE.md)** são as regras do projeto: sem dependências fora de [DEPS.md](DEPS.md), sem
  GPU, COM ou async, `unsafe` só em `src/sys/` e `src/platform/` com `// SAFETY:`, núcleo sem Win32,
  nenhum teste enfraquecido para o gate passar, e um commit por tarefa, só com o gate verde.
- **[PROGRESS.md](PROGRESS.md)** é o diário por milestone; **[BLOCKED.md](BLOCKED.md)** registra o que
  travou e por quê; **[BENCHMARKS.md](BENCHMARKS.md)** guarda o histórico de medições.
- **[docs/HANDOFF.md](docs/HANDOFF.md)** é o registro de orquestração entre sessões.

O que um agente não consegue provar sozinho (uma janela real no Windows, a sensação de latência, a
interação com o IME) fica marcado como pendente, em vez de dado como pronto.

## Contribuir

Antes de qualquer alteração:

1. Leia [CLAUDE.md](CLAUDE.md) e [PLAN.md](PLAN.md).
2. Não adicione dependências. Uma proposta vai para [BLOCKED.md](BLOCKED.md) e precisa de aprovação em
   [DEPS.md](DEPS.md).
3. Mantenha `src/core/` sem `unsafe` e sem Win32. Todo `unsafe` fora dele leva um comentário `// SAFETY:`.
4. Rode o gate do seu ambiente (`scripts/verify.sh` ou `.\verify.ps1`) e deixe-o verde.
5. Relatos de validação no Windows citam o identificador do roteiro, no formato `[windows] W-x.y`
   (veja [docs/WINDOWS-CHECKLIST.md](docs/WINDOWS-CHECKLIST.md)).

Não afrouxe limites de RAM, não apague testes e não suba o limite de `scripts/ram-limits.txt`.

## Licença

[MIT](LICENSE). O Luau vendorizado em `vendor/luau/` tem a licença dele (MIT, `vendor/luau/LICENSE.txt` e
`lua_LICENSE.txt`), e os dados Unicode em `data/` seguem a licença do Unicode.

## Agradecimentos

- **Paul Williams**, pela máquina de estados do parser VT ([vt100.net](https://vt100.net/emu/dec_ansi_parser)),
  que serve de base para `src/core/vt/parser.rs`.
- **Kovid Goyal** e o projeto **kitty**, pela especificação do protocolo de teclado, implementada em
  `src/core/vt/kitty.rs`.
- **The Unicode Consortium**, pelos dados vendorizados em `data/` (Unicode 16.0.0, © Unicode, Inc.), que
  geram a tabela de largura.
- **GNU coreutils**, usado apenas como referência nos testes diferenciais de `rusty-utils`.
- **The Wine project**, que permite testar a versão Windows no Linux.
