# Changelog

Todas as mudanças relevantes do Rusty. O formato segue o [Keep a Changelog](https://keepachangelog.com/pt-BR/1.1.0/)
e a numeração segue o [SemVer](https://semver.org/lang/pt-BR/). A tag de um release leva o sufixo de pré-release
(`v0.1.0-alpha.1`); o `version` do Cargo não leva (`0.1.0`). Como o release é montado a partir da seção da versão,
cada entrada fica na seção do release que a publica.

## [Não lançado]

### Adicionado

- **Colagem segura.** Colar um texto com várias linhas num prompt rodava cada linha na hora. Agora o Rusty mostra
  quantas linhas são e as primeiras delas, junto do cursor, e só cola com `Enter` (`Esc` desiste). Uma linha copiada
  com a quebra no fim é colada sem a quebra: ela espera o seu `Enter` em vez de rodar sozinha. Texto com caracteres
  de controle pergunta sempre. Programas que pedem "bracketed paste" (editores, shells que distinguem o que foi
  colado) recebem o texto como antes. Desliga em Configurações → Clipboard → "Safe paste" (`[clipboard] safe_paste`).
- **Mods: abas, painéis, texto e configurações.** Um mod em Luau agora abre, fecha, foca e renomeia abas
  (`rusty.tab.*`), divide, fecha e foca painéis (`rusty.pane.*`), lê a tela, a última saída e a seleção de um painel
  (com a permissão `pane_text`), usa a área de transferência (permissão `clipboard`), abre a busca e, a partir de uma
  tecla, abre um link. A resposta vem na hora: `rusty.tab.open()` devolve o número da aba nova. Também chegaram
  `rusty.time.*`, `rusty.os.*`, `rusty.env`, `rusty.path.*`, `rusty.str.*` e `rusty.api.has`.
- **Mods: timers, teclas e paleta.** `rusty.timer.after` e `rusty.timer.every` rodam uma função depois de um tempo
  ou a cada intervalo (param com a janela sem foco, a menos que o mod peça `background`); `rusty.keys.bind` liga uma
  tecla a uma função do mod, sem nunca tomar uma tecla do seu `[keys]`; `rusty.ui.palette.add` põe um item do mod
  na paleta de comandos (`Ctrl+Shift+P`). Sem mod com timer, nenhum timer existe.
- **Mods: barra de status.** `rusty.ui.status.segment` e `rusty.ui.status.remove` põem texto colorido numa faixa
  fina sob os painéis, à esquerda ou à direita, com um clique opcional que roda uma função do mod. A faixa só existe
  enquanto algum mod tem segmento; sem mods, a janela não muda.
- **Mods: decoração de abas.** `rusty.ui.tab.decorate` põe uma faixa colorida, um ícone curto e um emblema curto
  numa aba (por exemplo, o número de erros); `rusty.ui.tab.clear` tira. As marcas somem com a aba.
- **Mods: aviso na tela.** `rusty.notify` agora mostra um toast de uma linha no canto do painel por alguns segundos,
  além de piscar a barra de tarefas com a janela em segundo plano.
- **Mods: leitura de arquivos.** Com a permissão `fs_read`, `rusty.fs.read`, `rusty.fs.kind` e `rusty.fs.find_up`
  leem arquivos da pasta do mod e da pasta de projeto de cada painel aberto (a pasta do painel e as de cima até a que
  tem `.git`); fora de um projeto, só os arquivos direto na pasta do painel, sem subpastas. Nada fora disso. Só leitura. O exemplo `git-branch` (branch do git na barra de status) passa a
  funcionar.
- **Mods com configurações.** O `mod.ini` declara as opções do mod em seções `[setting.<chave>]` (tipo, padrão,
  faixa) e o mod lê com `rusty.settings.get`. O valor é escrito em `[mods.<nome>]` no `rusty.conf` e chega ao mod
  quando o arquivo é salvo, sem reiniciar.
- **Licença MIT** (`LICENSE`). O `.zip` e o instalador passam a levar o arquivo, junto com as licenças do Luau e do
  Lua (`docs\LICENSE-luau.txt`, `docs\LICENSE-lua.txt`), que acompanham o `rusty-luau.dll`.

### Alterado

- **Tudo ficou menor.** Os binários de release são compilados com a biblioteca padrão do Rust recompilada sem o código
  de backtrace, que o Rusty não usa (ele tem o próprio registro de falhas). `rterm.exe`: 1 035 776 → 858 624 bytes
  (−17%); `rusty-utils.exe`, `rusty_ui.dll` e `rusty_mods.dll` encolheram de 150 a 210 KB cada. Nenhuma função saiu.
- **O modo Quake voltou a ter esse nome nas Configurações:** o atalho é "Quake: show or hide" (era "Show or hide from
  anywhere") e as opções da janela são "Quake height", "Quake width" e "Quake screen" (eram "Drop-down ..."). As
  chaves do arquivo não mudam.

### Corrigido

- Documentação: a tabela de recursos dos READMEs dizia que a paleta de comandos, o modo Quake, as imagens e o
  `?9001` não existiam; o `docs/INSTALL.md` punha a configuração em `%LOCALAPPDATA%\Rusty` (ela fica em
  `%APPDATA%\Rusty\rusty.conf`).

## [0.1.0-alpha.6] - 2026-12-04

O maior release até aqui: instalador com janela, paleta de comandos, sugestões de comando, modo Quake e tela de
perfis, com o `rterm.exe` ainda abaixo de 1 MB.

**Como instalar:** baixe `rusty-0.1.0-alpha.6-windows-x64-setup.exe` e abra. É por usuário, sem administrador, e
desinstala pelo próprio Windows. O instalador ainda não é assinado: se o SmartScreen avisar, clique em
"Mais informações" e "Executar assim mesmo". Dá para instalar por cima de uma alpha anterior. Windows 10 (1809 ou
mais novo) ou Windows 11, x64.

### Destaques

- **Instalador com janela**, em português ou inglês: atalhos, "Open in Rusty" no Explorer e PATH numa tela só.
- **Paleta de comandos** (`Ctrl+Shift+P`): busca sobre abas, perfis, shells, WSL, hosts do SSH e todas as ações.
- **Sugestões de comando** enquanto você digita, tiradas do seu histórico. Precisa do prompt do Rusty ligado
  (`Ctrl+,` → Shell → Rusty prompt, e uma aba nova).
- **Modo Quake:** uma tecla global desce o terminal do topo da tela em qualquer programa.
- **Tela de perfis** nas Configurações, e perfis com tema próprio.
- **Menu no botão direito**, desenhado com o tema e sensível ao contexto.
- **Prompt novo**, com blocos ligados por setas, sem Nerd Font.

Parte do que é novo (sugestões de comando, modo Quake em vários monitores, atualização por cima de outra alpha) ainda
não foi conferida num Windows real. Os detalhes de cada mudança vêm a seguir.

### Adicionado

- **Sugestões de comando enquanto você digita.** Com o prompt do Rusty ligado, o terminal mostra em cinza, depois do
  cursor, o resto do comando mais recente que começa com o que foi digitado e, logo abaixo da linha, até 10 comandos
  que você já usou e que se parecem com o texto (primeiro os que começam com ele, depois os que o contêm). `↓`/`↑`
  escolhem, `Tab` aceita o escolhido, `→` ou `End` aceitam o texto em cinza, `Enter` roda o escolhido e `Esc` fecha a
  lista. Quem desenha é o terminal, então funciona com o PSReadLine 2.0 do Windows PowerShell 5.1, sem instalar nada:
  os comandos vêm do histórico do PowerShell e do que roda na janela. Desliga em `Ctrl+,` → Shell → Command
  suggestions (`[shell] suggestions = false`).
- **Tela de perfis nas Configurações** (`Ctrl+,` → Profiles; também "Edit profiles..." no menu do botão "+" e na
  paleta de comandos): lista os perfis e cria, edita, renomeia e exclui sem abrir o arquivo. O formulário tem nome,
  comando, pasta, título da aba, ícone e tema; Enter salva, Esc cancela, Delete na lista exclui. As seções
  `[profile.<nome>]` são reescritas no lugar: comentários e o resto do arquivo ficam como estavam.

- **Instalador com janela** (`rusty-<versão>-windows-x64-setup.exe`): um único `.exe` com o visual do site, que leva o
  MSI dentro e o executa em silêncio com as escolhas da tela (atalhos, "Open in Rusty", PATH). Por usuário, sem
  administrador, em português ou inglês conforme o Windows; `/quiet` instala sem janela. Ver docs/INSTALL.md.

- **Modo Quake** (`[keys] ctrl+alt+space = toggle_quake`, ou Configurações → Keys → "Quake: show or hide"; sem tecla
  por padrão): uma tecla global que funciona em qualquer programa. Com a janela escondida ela desce do topo da tela (largura
  toda da área de trabalho, metade da altura) já com o foco; com a janela na frente, esconde, e os shells seguem
  rodando. É um `RegisterHotKey`: sem timer e sem nada rodando em segundo plano; se outra tecla já for de outro
  programa, o Rusty avisa no stderr e segue sem ela.

- **Perfis com tema próprio e perfis automáticos na paleta.** `[profile.<nome>] theme = "<tema>"` (embutido ou um
  `[themes.<nome>]` do arquivo): a janela inteira (texto, faixa, moldura) veste o tema enquanto a aba daquele perfil
  está na frente e volta ao tema do config nas outras; serve para marcar um servidor de produção. A paleta de comandos
  (`Ctrl+Shift+P`) lista todos os perfis e, além deles, os shells encontrados que os perfis escondem do "+", o WSL
  (se instalado) e um `ssh <host>` para cada `Host` do `~/.ssh/config`.

- **Paleta de comandos** (`Ctrl+Shift+P`, ação `command_palette`; também no menu do botão direito): um campo de busca
  sobre a lista de tudo o que dá para executar, sem decorar nada. Mostra as outras abas (`tab`), os perfis (`open`) e
  as ações, cada linha com o atalho configurado à direita; digitar filtra por aproximação, `↑↓` escolhe, Enter executa,
  Esc (ou o próprio atalho) fecha, e o rodapé lembra essas teclas. É desenhada pela `rusty_ui.dll` (ABI 3:
  `FLAG_COMMANDS`, `ACTION_PICK`) no painel do modal, então o `rterm.exe` quase não cresce.

- `--help` e `--version` em todos os comandos do `rusty-utils` (`ls --help`, `ls --version`): respondidos pelo despachante
  antes das opções de cada comando, só quando são o primeiro argumento (`utils/src/help.rs`). `--help` imprime a linha
  de uso; `--version` imprime `<comando> (rusty-utils) <versão>`. Os dois saem com código 0.

- Menu de contexto no botão direito (`[mouse] right_click = menu`, o novo padrão): Copy (cinza sem seleção), Paste,
  Find, Split right/down, Zoom pane e Close pane (só numa aba dividida), New tab, Close tab e Settings, cada um com o
  atalho configurado ao lado. A tecla Menu abre o mesmo menu sob o cursor do texto; num programa que usa o mouse,
  `Shift`+botão direito. O comportamento anterior é `right_click = copy_or_paste`.
- Os menus são **desenhados pelo Rusty com o tema** (cor da faixa ao fundo, realce do hover, texto e atalho alinhado à
  direita na fonte da faixa; itens `MF_OWNERDRAW` num popup do sistema, sem timer e sem COM) e **sensíveis ao contexto**:
  sobre um link ou caminho o menu do painel ganha **Open link** e **Copy link**; o clique direito numa **aba** abre o
  menu da aba (New tab, Move left/right, Close tab, Close other tabs) e a torna a ativa; o menu de perfis do "+" usa o
  mesmo desenho e mostra o atalho de cada perfil. Dos atalhos de uma ação aparece o de letra (`Ctrl+Shift+C`, não
  `Ctrl+Ins`).
- `[font] antialias = grayscale | cleartype | none` (Configurações > Font > Smoothing), aplicado na hora.

### Alterado

- **Prompt do Rusty com a cara do site.** O tema padrão (`rusty`) agora são blocos ligados por setas: caminho em
  laranja, git com contadores e, só quando importam, a duração e o código de saída; o `❯` fica na linha de baixo.
  As setas são desenhadas pelo próprio terminal, sem Nerd Font. O visual antigo, de uma linha sem fundos, continua
  disponível como tema `quiet` (`theme = "quiet"` no `prompt.ini`).
- **Abas sem serrilhado.** Os cantos arredondados (abas, botões da faixa, barra de rolagem) agora suavizam todos os
  pixels por onde o arco passa, e a linha laranja da aba ativa virou uma barra própria na parte reta do topo, em vez
  de ser cortada em degraus pelos cantos.
- **Prompt do Rusty: histórico nas setas.** Com o prompt ligado, `↑`/`↓` percorrem só os comandos que começam com o
  que já foi digitado (com a linha vazia, o histórico todo). O comando `rhistory` explica as sugestões de comando (ver "Adicionado"); fora do Rusty, onde a lista é a do
  PSReadLine 2.2 ou mais novo, ele oferece instalar essa versão para o usuário.

- **Tecla global (modo Quake) configurável.** Em Configurações → Window: "Drop-down height" (20 a 100% da área de
  trabalho, padrão 50), "Drop-down width" (30 a 100%, centralizada, padrão 100) e "Drop-down screen" (a tela principal
  ou a tela em que o mouse está). No arquivo: `[window] quake_height`, `quake_width`, `quake_monitor`. O atalho passou
  a se chamar "Show or hide from anywhere" na tela de atalhos.

- **Visual das Configurações** (`Ctrl+,`): saem as molduras de linha. O painel e os diálogos viram superfícies
  preenchidas (diálogos com barra de título), a lista de categorias fica solta e com respiro entre os itens, o
  interruptor liga/desliga virou uma pílula, os avisos ganharam uma faixa colorida e a linha, a categoria ou o botão
  sob o mouse fica realçado.

- O texto passa a ser suavizado em tons de cinza (`antialias = grayscale`) em vez de ClearType. O ClearType do GDI só
  suaviza na horizontal, e as letras saíam com degraus nas curvas e diagonais (relato do usuário: "bem serrilhado").
  Uma fonte que recusa cinza no tamanho pedido (tabela `gasp`: Courier New, Lucida Console) continua em ClearType.
  Só o Windows real mostra o resultado (o Wine rasteriza com FreeType): conferir o item W-6.8 do checklist.

### Corrigido

- **Sugestões de comando que não apareciam no Windows real** (relato do usuário, com o prompt do Rusty ligado): o
  console do Windows pode entregar as marcas do prompt (OSC 133) antes de pintar o texto dele, e o Rusty tomava o
  começo do prompt como o começo do comando. Quando as marcas `A` e `B` chegam no mesmo ponto, o comando passa a
  começar onde o cursor está na primeira tecla. Causa deduzida, ainda não confirmada num Windows real.

- **Prompt do Rusty repetindo sozinho sem parar** (relato do usuário, Windows real): o `rusty-init.ps1` passava o
  status do último comando como terceiro argumento do `ReadLine` do PSReadLine. Em versões do PSReadLine sem essa
  assinatura, o PowerShell convertia o booleano num `CancellationToken` já cancelado, a leitura voltava na hora com
  uma linha vazia e o prompt era impresso de novo, para sempre. Agora a assinatura com o status é procurada pelos
  tipos e, se não existir, a leitura usa a de dois argumentos.

- Abrir e fechar as configurações (`Ctrl+,`) deixava o texto do terminal desenhado fora do lugar, deslocado para baixo e
  para a direita (relato do usuário, Windows real). O modal apontava o renderizador para o seu painel e, numa janela de
  um painel só, nada o devolvia ao painel do shell. É o "deslocado" que não tinha sido reproduzido na alpha.2: o teste
  antigo não tinha texto na tela (`tests/modal_dpi.rs` agora tem, e falha sem a correção).
- Modal de configurações (`Ctrl+,`): ao fechar, o fundo escurecido ficava para sempre no padding da janela e nas
  sobras da grade (o resto do corpo voltava ao normal). O fechamento agora apaga o fundo antes de repintar.
  O painel e o fundo passam a sair da mesma função pura (`core::modal::panel_in_client`, com as métricas e a
  célula no DPI da janela), testada em 100, 125, 150 e 200 %; redimensionar com o modal aberto refaz o fundo
  mesmo quando o painel não muda de célula. Relato do usuário (alpha.2, Windows real): "o modal quebra a tela
  atrás e fica deslocado". Sob Wine o painel caiu onde deve em 96, 144 e 192 DPI (`tests/modal_dpi.rs`,
  `scripts/modal-dpi.sh`); o deslocamento visto no Windows real não se reproduziu (`BLOCKED.md`, W-6.14).
- Conferência `HKCU\Software\Rusty: InstallDir` do `scripts/msi-smoke.ps1`: falhava com o valor certo, porque o MSI grava
  a pasta com a barra final (`[INSTALLDIR]`) e a checagem comparava sem ela. Agora compara sem a barra final e sem
  diferença de caixa; valor ausente ou de outra pasta continua falhando. `scripts/install.ps1` passa a gravar o mesmo
  valor (com a barra final, em `docs/INSTALL.md`) e `scripts/uninstall.ps1` o remove.

## [0.1.0-alpha.2] - 2026-11-03

### Adicionado

- **Configurações ao vivo no modal (`Ctrl+,`)**: cada mudança aparece na janela na hora (tema, cores, cursor, fontes,
  preenchimento, ícone, atalhos, mods) e é gravada no `rusty.conf` 150 ms depois, preservando comentários. Esc fecha
  sem perguntar (as mudanças já estão salvas); `F5` volta ao texto com que o modal abriu; `Ctrl+S` grava na hora. Um
  texto com erro não é aplicado (aviso no modal). Configurações que só valem em abas ou janelas novas mostram a dica
  ao lado do nome. Edição externa do arquivo com o modal aberto atualiza o modal. `rusty_ui.dll` com ABI 2
  (`docs/MODAL-UI.md`). Mudanças só de cor repintam sem refazer o layout.
- **Instalador MSI** `rusty-<versão>-windows-x64.msi`, por usuário (sem administrador, sem UAC), em
  `%LOCALAPPDATA%\Programs\Rusty`, a mesma pasta do `install.ps1`. Feito com WiX Toolset v3 (`installer/rusty.wxs`,
  `scripts/build-msi.ps1` no Windows, `scripts/build-msi.sh` com `wixl` no Linux). Features: `Main`, `SettingsTool`,
  `Prompt`, `Utils`, `PathEnv` (`ADDTOPATH=0` tira do PATH), `ContextMenu` ("Open in Rusty"), `StartMenu` e
  `DesktopShortcut` (desligada por padrão). Atualiza por `MajorUpgrade` e recusa versão mais antiga. A versão do MSI
  segue a tabela de `docs/INSTALL.md` (`0.1.0-alpha.k` vira `0.1.0.k`, `beta.k` vira `0.1.0.(100+k)`, `rc.k` vira
  `0.1.0.(200+k)`, final vira `0.1.0.300`). Ainda não validado num Windows real: ver `docs/WINDOWS-CHECKLIST.md`, seção 12.
- `scripts/msi-check.py` (e `.ps1`, sem wixl): conferência do `.wxs` (GUIDs, UpgradeCode, fontes no pacote, destinos
  iguais aos do `install.ps1`, versões) e, com wixl, montagem duas vezes e leitura das tabelas do `.msi`. Roda no gate.
- `scripts/msi-smoke.ps1` e o job `msi-smoke` do CI: instala o MSI por usuário num Windows, confere arquivos, registro,
  atalho, PATH e os executáveis, e desinstala. Não bloqueante.
- O release traz o `.msi` (além do `.zip`, do `rterm.exe` e do `SHA256SUMS.txt`), e o `.zip` passa a ter
  `docs/MODDING.md`, `docs/MODDING.en.md` e `docs/mods-template/`.
- **Modal de configuração dentro do terminal** (`Ctrl+,`): a TUI de configuração abre como painel sobre a janela, com
  fundo escurecido, mouse e teclado, sem janela nem processo novos. A lógica fica em `rusty_ui.dll` (`ui-dll/`, sem
  dependências), carregada só quando o modal abre; o `rterm.exe` cresce só com a ponte (ver `docs/MODAL-UI.md`). O
  instalador MSI e o `install.ps1` (`Install-UiHost`) a copiam para a pasta do `rterm.exe`, e o `uninstall.ps1` a remove.
  A aplicação ao vivo a cada mudança está descrita no primeiro item desta seção.
- `scripts/install.ps1 -Mods`: cria `%APPDATA%\Rusty\mods\`. Copia o exemplo `hello`, desabilitado, quando ele existir em
  `docs/mods-template/hello`.

### Alterado

- `rusty-config.exe` deixa de ser o caminho principal da configuração. O `Ctrl+,` abre o modal (`rusty_ui.dll`); o
  `rusty-config.exe` fica como alternativa e como fallback quando a DLL não está ao lado do `rterm.exe`. No MSI a
  feature `SettingsTool` continua instalada por padrão (`REMOVE=SettingsTool` tira). Não foi removido ainda.
- A feature `Main` do MSI passa a incluir `rusty_ui.dll`. `scripts/msi-check.py` (e `.ps1`) confere que as três DLLs
  (`rusty-luau.dll`, `rusty_mods.dll`, `rusty_ui.dll`) estão na `Main`, e `scripts/msi-smoke.ps1` confere a instalação e a
  remoção da `rusty_ui.dll`.
- `scripts/check-size.sh` e `.ps1` informam o tamanho de `rusty_mods.dll` e `rusty_ui.dll` (sem limite; só informativo).

### Corrigido

- `scripts/install.ps1` copia `rusty-luau.dll` para a pasta do `rterm.exe`, e `scripts/uninstall.ps1` a remove. Sem a DLL
  o instalador avisa e os mods ficam desligados.

## [0.1.0-alpha.1] - 2026-11-02

Primeiro pré-release público. O código foi compilado com `x86_64-pc-windows-gnu` e testado sob Wine 9 (gate
`scripts/verify.sh`). Ainda não foi validado num Windows de verdade: ver "Limitações conhecidas".

### Adicionado

- **Núcleo do terminal** (`src/core/`, sem Win32 e sem `unsafe`): parser VT/ANSI com máquina de estados, grade com
  células de 8 bytes, goldens e fuzzing do parser.
- **Janela e renderização**: janela Win32 escrita à mão e renderização por GDI, sem GPU. Abas e splits desenhados
  pelo próprio Rusty, com busca (com destaque), seleção e área de transferência.
- **Scrollback compacto com reflow** ao redimensionar a janela; 100 mil linhas ocupam cerca de 3,5 MB.
- **Entrada**: teclado completo, incluindo o protocolo de teclado do kitty e o modo `win32-input-mode` (`?9001`)
  para PSReadLine; mouse; colagem com bracketed paste.
- **Imagens no terminal**: protocolo gráfico do kitty e sixel, desenhados sob e sobre o texto.
- **Log de falhas** em `%LOCALAPPDATA%\Rusty\crash.log`.
- **rusty-config**: interface de texto para configurar temas, atalhos e opções, com recarga a quente.
- **rusty-prompt**: prompt rápido que lê o git direto do `.git`, com temas e integração com o PowerShell.
- **rusty-utils**: comandos Unix nativos num único executável multi-call (testes diferenciais contra o GNU
  coreutils no Linux).
- **Instalador por usuário** (`scripts/install.ps1` e `scripts/uninstall.ps1`): sem administrador e sem COM, tudo em
  `%LOCALAPPDATA%` e `HKCU`; atalho no Menu Iniciar, item "Open in Rusty" no Explorer e, opcionalmente, o prompt no
  perfil do PowerShell.
- **Motor de mods em Luau**: `rusty-luau.dll` com a VM oficial do Luau 0.745 e o host de mods. Carregado só quando há
  um mod habilitado. A ligação do host à janela está em andamento.
- **Executável**: ícones (dois conjuntos), manifesto (DPI por monitor v2, página de código UTF-8) e a versão do
  Cargo no recurso de versão do `rterm.exe`.
- **Empacotamento e CI**: `scripts/package-release.sh` e `.ps1`, workflows de CI e de release (ver `docs/RELEASING.md`).

### Limitações conhecidas

- **Validação só sob Wine 9.** Entrada de teclado, IME, AltGr, DPI, mouse, área de transferência, o
  `ResizePseudoConsole` (que o Wine 9 não implementa) e o desempenho medido em máquina real estão por validar. O roteiro
  está em [docs/WINDOWS-CHECKLIST.md](docs/WINDOWS-CHECKLIST.md) (itens `W-x.y`).
- **Ferramentas de TUI por validar** no Windows real: vim, less, fzf, nvim, btop, lazygit e helix.
- **Sem licença.** O repositório ainda não tem um arquivo `LICENSE`; nenhuma permissão de uso, cópia ou
  redistribuição é concedida.
- **Mods**: o motor e o host existem, mas a interface de mods ainda não está ligada à janela.
- **Build MSVC não validado.** Os binários do release são MinGW (`x86_64-pc-windows-gnu`), o mesmo alvo validado sob
  Wine. O alvo `x86_64-pc-windows-msvc` está previsto no roteiro (`W-3.9`).
- **Versão do `.exe`**: o recurso de versão mostra `0.1.0` (a versão do Cargo). O sufixo `-alpha.1` aparece no nome do
  release, no `VERSION.txt` do pacote e no nome do arquivo.
