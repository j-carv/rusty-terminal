# Instalação do Rusty (Windows)

Instalação por usuário: não precisa de administrador e não usa COM. Tudo que o instalador cria fica em `HKCU`, em
`%LOCALAPPDATA%` e nas pastas do próprio usuário, e o desinstalador remove tudo.

Há dois instaladores, e ambos colocam o programa no mesmo lugar (`%LOCALAPPDATA%\Programs\Rusty`):

- **`rusty-<versão>-windows-x64.msi`**: o recomendado. Duplo clique, ou `msiexec`. Aparece em "Aplicativos" do Windows
  para desinstalar.
- **`scripts\install.ps1`** (dentro do `.zip`, ou no repositório): o caminho sem Windows Installer, para quem prefere
  PowerShell ou está desenvolvendo a partir do código.

## Instalador com janela (`rusty-setup.exe`)

`rusty-<versão>-windows-x64-setup.exe` é o caminho mais simples: um único arquivo, com a cara do Rusty, que leva o
MSI dentro. A tela tem quatro escolhas (atalho no Menu Iniciar, atalho na Área de Trabalho, "Open in Rusty" no
Explorer, adicionar ao PATH) e um botão. Ao instalar, ele grava o MSI numa pasta temporária, roda
`msiexec /i <msi> /qn /norestart` com as features escolhidas e apaga o arquivo. Tudo o que vale para o MSI vale aqui:
instalação por usuário em `%LOCALAPPDATA%\Programs\Rusty`, sem administrador, atualização por cima da versão
anterior e desinstalação em Configurações → Aplicativos.

- Teclado: `Tab`/`Shift+Tab` andam pelos controles, `Espaço` marca, `Enter` instala, `Esc` fecha. A janela se arrasta
  por qualquer ponto vazio.
- Idioma: português quando o Windows está em português, inglês nos outros.
- `rusty-setup.exe /quiet` instala com as escolhas padrão e sem janela; o código de saída é o do `msiexec`.
- Não é assinado: o SmartScreen pode avisar, como com o MSI.

É um programa Win32/GDI escrito à mão como o terminal (crate `setup/`, janela em `src/platform/setup/`), sem
dependências. Para montar: `scripts/build-setup.sh <versão>` (ou `scripts\build-setup.ps1 -Version <versão>`) depois
do `package-release`; o MSI entra pelo `build.rs` (variável `RUSTY_SETUP_MSI`). Um `cargo build` comum gera o
instalador vazio, que só avisa que não tem pacote. O MSI montado no Linux com o `wixl` não tem a feature do PATH (ver
abaixo); o instalador oficial sai do CI, com o MSI do WiX 3.

## Instalador MSI (recomendado)

O MSI é gerado a partir de `installer/rusty.wxs` (WiX Toolset v3) pelo `scripts/build-msi.ps1` no Windows e pelo
`scripts/build-msi.sh` no Linux (`wixl`, do msitools, para conferência local). Ele sai em `dist/` junto com o `.zip` e
entra no `SHA256SUMS.txt`.

### Instalar e atualizar

- **Duplo clique** no `.msi`, e avance. Não há tela de licença nem pergunta de administrador: o instalador roda como o
  usuário atual.
- **Silencioso**: `msiexec /i rusty-0.1.0-alpha.1-windows-x64.msi /qn`. Para ver o andamento num log:
  `msiexec /i rusty-...msi /qn /l*v msi.log`.
- **Pasta diferente**: `msiexec /i rusty-...msi INSTALLDIR="D:\Apps\Rusty\" /qn` (o caminho termina com `\`).
  Sem isso a pasta é `%LOCALAPPDATA%\Programs\Rusty`, a mesma do `install.ps1`.
- **Atualizar**: instale a versão nova por cima (duplo clique ou `msiexec`). O MSI troca a versão antiga pela nova,
  sem perguntar. Não é possível instalar uma versão **mais antiga** sobre uma mais nova: o instalador recusa com a
  mensagem de "versão mais nova instalada" (é o `MajorUpgrade` com `DowngradeErrorMessage`). Para voltar, desinstale antes.

### Desinstalar

- "Aplicativos" > Rusty > Desinstalar; ou `msiexec /x rusty-...msi /qn` (com o próprio arquivo `.msi`, sem precisar de
  código de produto).
- Remove os arquivos, o item "Open in Rusty", o atalho do Menu Iniciar, a entrada do PATH e a chave `HKCU\Software\Rusty`.
  A pasta `%LOCALAPPDATA%\Programs\Rusty` some se ficar vazia.
- **Não remove** os dados do usuário: `%APPDATA%\Rusty` (a configuração, `rusty.conf`, e os mods, em `mods\`) e
  `%LOCALAPPDATA%\Rusty` (`z.txt`, `prompt.ini`, temas do prompt, dados e log dos mods). É igual ao `uninstall.ps1`.

### Escolher o que instalar (features)

Por padrão, tudo sai instalado, exceto o atalho da Área de Trabalho. Os nomes das features são estes:

| Feature | Padrão | O que é |
| --- | --- | --- |
| `Main` | obrigatória | `rterm.exe`, `rusty_ui.dll` (modal de configuração, `Ctrl+,`), `rusty_mods.dll`, `rusty-luau.dll`, documentação, `config.example.ini`, `docs\mods-template\hello` (desabilitado) |
| `SettingsTool` | sim | `rusty-config.exe`, a configuração em janela própria. **Não é o caminho principal**: o `Ctrl+,` abre o modal dentro do terminal; o `rusty-config.exe` fica como alternativa e como fallback se o modal não abrir (`REMOVE=SettingsTool` para não instalar) |
| `Prompt` | sim | `bin\rusty-prompt.exe` e `shell\rusty-init.ps1` (ver `docs/PROMPT.md`) |
| `Utils` | sim | `bin\rusty-utils.exe`, um `.exe` por comando (`ls.exe`, `grep.exe`...) e `rusty-unix.ps1` (ver `docs/UNIX.md`) |
| `PathEnv` | sim | `[pasta de instalação]` e `bin\` no PATH do usuário |
| `ContextMenu` | sim | "Open in Rusty" em pastas, no fundo de pastas e em discos |
| `StartMenu` | sim | `Rusty.lnk` no Menu Iniciar do usuário |
| `DesktopShortcut` | **não** | `Rusty.lnk` na Área de Trabalho do usuário |

- Tirar uma feature: `msiexec /i rusty-...msi REMOVE=PathEnv /qn` (ou `REMOVE=SettingsTool` para não instalar o `rusty-config.exe`).
- Incluir a Área de Trabalho: `msiexec /i rusty-...msi ADDLOCAL=ALL /qn` (todas as features), ou
  `ADDLOCAL=Main,Utils,DesktopShortcut` (só as listadas, mais a obrigatória).
- Não colocar no PATH: `msiexec /i rusty-...msi ADDTOPATH=0 /qn` (é a única forma que o `ADDTOPATH` aceita).

Outras opções úteis: `/l*v arquivo.log` grava o log do Windows Installer; `/qn` é silencioso, `/qb` mostra só uma barra.

### Convivência com `scripts/install.ps1`

- **Mesma pasta, mesmas chaves.** O MSI grava nos mesmos caminhos do `install.ps1`: `%LOCALAPPDATA%\Programs\Rusty`,
  `HKCU\Software\Classes\{Directory,Directory\Background,Drive}\shell\Rusty` (com os mesmos valores), `Rusty.lnk` na pasta
  Programas do Menu Iniciar e a mesma linha do `--cmd`. Por isso, **instalar o MSI por cima de uma instalação feita pelo
  `install.ps1` substitui os arquivos e as chaves**, e a instalação passa a ser do MSI (aparece em "Aplicativos").
- **Ao contrário, não.** O `install.ps1` não conhece o MSI: se você rodar o `install.ps1` depois do MSI, ele sobrescreve os
  arquivos (e o `rusty-unix.ps1`, os links dos comandos e o bloco do perfil) mas não registra nada no Windows Installer. Para
  manter uma instalação só, use um instalador de cada vez.
- **Desinstalar.** Desinstale com o mesmo instalador que instalou. `uninstall.ps1` depois de um MSI funciona para o que ele
  apaga, mas deixa o registro do MSI sem os arquivos (um `msiexec /x` depois ainda conclui; só não encontra o que já sumiu).
- **O `uninstall.ps1` que o MSI deixou para trás.** Quando o MSI instala por cima de um `install.ps1`, ele remove o
  `uninstall.ps1` antigo da pasta (é a ação `RemoveFile`), para o desinstalador que sobrou não apagar arquivos que o MSI
  agora controla. Num MSI feito pelo `wixl` essa ação não existe (o wixl não a compila); a conferência local não cobre isso.
- **Diferenças de propósito.** O `install.ps1` escolhe o shell do menu de contexto (`-Shell auto`: `pwsh`, depois
  `powershell`). O MSI usa sempre `powershell.exe` (Windows PowerShell 5.1, que está em todo Windows 10/11). O `install.ps1`
  tem `-Icon forged`, `-PromptProfile`, `-Mods` e `-AddToPath` (opt-in); no MSI o PATH já vem ligado (use `ADDTOPATH=0`
  para não colocar) e o bloco de perfil do `-PromptProfile` não é feito pelo MSI (pode ser adicionado com o `install.ps1
  -PromptProfile` depois, e o `uninstall.ps1` o remove). Os hard links de `install.ps1` viram cópias no MSI, porque o
  Windows Installer não cria links: são 43 arquivos `rusty-utils.exe` (o programa e um por comando), cada um com o
  tamanho do programa no disco. O `install.ps1` ocupa um só.
- **Menu de contexto.** Ambos usam `--cmd` com o `Set-Location`, como o `install.ps1` atual. O `rterm` já tem `--cwd`,
  mas o `install.ps1` ainda não usa; quando passar a usar, os dois mudam juntos (`scripts/msi-check.py` confere a linha).

### Versão do MSI e UpgradeCode

O Windows Installer só entende `a.b.c.d` com números inteiros. A versão do MSI sai da versão semver da tag:

| Versão (tag) | `ProductVersion` do MSI |
| --- | --- |
| `X.Y.Z-alpha.k` | `X.Y.Z.k` (k de 1 a 99) |
| `X.Y.Z-beta.k` | `X.Y.Z.(100+k)` (k de 1 a 99) |
| `X.Y.Z-rc.k` | `X.Y.Z.(200+k)` (k de 1 a 99) |
| `X.Y.Z` (final) | `X.Y.Z.300` |

Assim alpha < beta < rc < final, e o `MajorUpgrade` troca cada uma pela seguinte. Exemplos: `0.1.0-alpha.1` → `0.1.0.1`,
`0.1.0-alpha.2` → `0.1.0.2`, `0.1.0-beta.1` → `0.1.0.101`, `0.1.0-rc.1` → `0.1.0.201`, `0.1.0` → `0.1.0.300`. A tabela está
em `scripts/build-msi.sh` e `scripts/build-msi.ps1`, e `scripts/msi-check.py` confere os vetores.

- **UpgradeCode** (fixo, nunca muda; é o que faz a atualização reconhecer a instalação anterior):
  `{32F39993-D368-44AF-B64E-59BD2C8FC9F7}`.
- **Component GUIDs** (fixos, um por componente) ficam em `installer/rusty.wxs`. Um componente novo ganha um GUID novo
  (uma vez, com `uuidgen`) e entra no `.wxs`; nunca se gera GUID no build. Trocar o GUID de um componente quebra a
  atualização, porque o Windows Installer passa a achar que é outro arquivo.
- **ProductCode**: o `Product Id="*"` gera um novo a cada build, e isso é o normal.

### Montar o MSI

- **Windows** (o que vai para o release): `scripts\package-release.ps1` já chama o `build-msi.ps1`. Sozinho, o
  `scripts\build-msi.ps1 -Version 0.1.0-alpha.1 -StageDir <pacote>` serve para montar o MSI de uma pasta de pacote que já
  existe. Usa `candle` e `light` do **WiX Toolset v3**; se não
  estiverem no PATH nem em `C:\Program Files (x86)\WiX Toolset v3.*\bin`, instala o WiX 3 com o Chocolatey. O runner
  `windows-latest` tem o Chocolatey.
- **Linux** (conferência local): `apt-get install wixl` (msitools) e `scripts/build-msi.sh 0.1.0-alpha.1`. Só valida o que o
  `wixl` aceita: ver a seção "O que foi validado" em `docs/WINDOWS-CHECKLIST.md`.
- O `wixl` não compila `Environment` (o PATH), `RemoveFile` (o `uninstall.ps1` antigo), nem a condição de feature
  `ADDTOPATH`. Por isso o `installer/rusty.wxs` tem `<?if $(var.WixlBuild) = 0 ?>` em volta deles: o `wixl` recebe
  `WixlBuild=1`, e o `candle`, `WixlBuild=0`. O PATH e o `RemoveFile` só existem no MSI do Windows.
- **Versão mínima do Windows**: o MSI do Windows só instala no Windows 10 1809 ou mais novo (ConPTY). A condição
  (`LaunchCondition`) usa `WINBUILD`, uma `RegistrySearch` do `CurrentBuildNumber` em `HKLM\SOFTWARE\Microsoft\Windows
  NT\CurrentVersion`, e não o `WindowsBuild` do Windows Installer: o `msiexec` sem manifesto de compatibilidade relata
  versões antigas (`VersionNT` 603), e a condição antiga barrava o Windows 10 e 11 no runner. A condição do candle é
  `Installed OR NOT WINBUILD OR WINBUILD >= 17763`: se a busca não achar o valor, a instalação segue e o `rterm` mostra
  o erro do ConPTY numa caixa de mensagem. O `wixl` não compila a `RegistrySearch`; a condição dele é `VersionNT >= 603`.
- **Logs**: `scripts\build-msi.ps1` cria `target\msi-smoke\` antes de chamar o WiX e grava a saída inteira do `candle`
  e do `light` em `candle.log` e `light.log` (e mostra no console). `-v` liga a saída verbosa do WiX; `-LogDir` troca a
  pasta. O CI envia `target\msi-smoke` como artefato quando o MSI falha.
- **Regras do pacote por usuário** (o `light` as cobra como ICE; `scripts/msi-check.py` confere todas):
  - ICE38: cada `Component` tem como KeyPath um valor do registro em `HKCU\Software\Rusty\Components` (um valor por
    componente), e não um arquivo. Os arquivos ficam como filhos do componente.
  - ICE64: cada pasta criada dentro de `%LOCALAPPDATA%` tem um `RemoveFolder` no componente que a usa, para a pasta sumir
    na desinstalação quando estiver vazia.
  - ICE69: o atalho aponta para `[INSTALLDIR]rterm.exe`, e não para `[#F_Rterm]`, porque o arquivo está numa feature
    diferente (`Main`) da do atalho.
  - ICE03: textos de feature e atalho com até 255 caracteres.
  - ICE91 (aviso): os arquivos de `%LOCALAPPDATA%` não variam com `ALLUSERS`. É o esperado num pacote por usuário, e o
    `light` só avisa; não é suprimido.
  - Nenhum ICE é suprimido com `-sice`. Se um dia for preciso, a supressão vai para o `build-msi.ps1` com o motivo.

## Instalar (`install.ps1`)

1. Compile (ou use `rterm.exe`, `rusty-config.exe`, `rusty-prompt.exe` e `rusty-utils.exe` já prontos): `cargo build --release --workspace`. O ícone, o manifesto e a versão já vão dentro do `.exe`
   (ver `docs/ENVIRONMENT.md`). Para os mods, o motor `target\mods\rusty-luau.dll` sai de `scripts\build-luau.ps1` (no pacote
   ele já vem junto). Sem a DLL o instalador segue e avisa; os mods ficam desligados.
2. Na raiz do repositório, num PowerShell:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\install.ps1
```

   O `-ExecutionPolicy Bypass` vale só para esse comando (scripts baixados da internet podem pedir `Unblock-File`).

Opções do `install.ps1`:

| Opção | Efeito |
| --- | --- |
| `-Source <caminho>` | `rterm.exe` a instalar. Padrão: ao lado do script, depois `target\release`, `target\x86_64-pc-windows-msvc\release`, `target\x86_64-pc-windows-gnu\release`. |
| `-InstallDir <pasta>` | Destino. Padrão: `%LOCALAPPDATA%\Programs\Rusty`. |
| `-Shell auto\|pwsh\|powershell\|cmd` | Shell aberto pelo menu de contexto. `auto` escolhe `pwsh`, depois `powershell`, depois `cmd`. |
| `-Desktop` | Cria também o atalho na Área de Trabalho. |
| `-AddToPath` | Acrescenta a pasta de instalação e `bin\` ao PATH do usuário (para digitar `rterm`, `ls`, `grep`... em qualquer terminal ou no Win+R). |
| `-UtilsSource <caminho>` | `rusty-utils.exe` a instalar. Padrão: ao lado do script, depois as pastas `target\...\release`. |
| `-NoUtils` | Não instala os comandos Unix. |
| `-Icon rusted\|forged` | Ícone do atalho do Menu Iniciar (e da Área de Trabalho) e do menu de contexto: `rterm.exe,0` (`rusted`, padrão) ou `rterm.exe,1` (`forged`). |
| `-ConfigSource <caminho>` | `rusty-config.exe` a instalar (ao lado do `rterm.exe`). Mesma busca do `-Source`; se não achar, avisa e segue. |
| `-PromptSource <caminho>` | `rusty-prompt.exe` a instalar. Mesma busca do `-Source`. |
| `-NoPrompt` | Não instala `rusty-prompt.exe` nem `shell\rusty-init.ps1`. |
| `-PromptProfile` | Acrescenta ao perfil `$PROFILE.CurrentUserCurrentHost` do `pwsh` e do `powershell` (cada um é consultado) o bloco que carrega o prompt (abaixo). Rodar de novo atualiza o bloco, nunca duplica. |
| `-NoContextMenu`, `-NoStartMenu` | Pulam o menu de contexto / o atalho do Menu Iniciar. |
| `-Mods` | Cria `%APPDATA%\Rusty\mods\`. Se existir `docs\mods-template\hello` no pacote ou na árvore, copia-o para lá desabilitado (ver "Mods" abaixo). |

O script é idempotente: rodar de novo sobrescreve o que a execução anterior criou (use para atualizar o `.exe`; se o Rusty
estiver aberto o script avisa para fechá-lo).

## O que é criado e onde

| Item | Local |
| --- | --- |
| Programa | `%LOCALAPPDATA%\Programs\Rusty\rterm.exe` e `uninstall.ps1` (cópia, para desinstalar sem o repositório) |
| Menu "Open in Rusty" | `HKCU\Software\Classes\Directory\shell\Rusty` (clique numa pasta), `...\Directory\Background\shell\Rusty` (clique no fundo de uma pasta) e `...\Drive\shell\Rusty` (clique num disco). Cada chave tem `Icon` (o `.exe`, ícone 0) e a subchave `command`. |
| Modal de configuração (`Ctrl+,`) | `%LOCALAPPDATA%\Programs\Rusty\rusty_ui.dll`, ao lado do `rterm.exe`. Carregada só quando o modal abre. Sem ela, o `Ctrl+,` abre o `rusty-config.exe` como antes |
| Configuração em janela própria (fallback) | `%LOCALAPPDATA%\Programs\Rusty\rusty-config.exe`, ao lado do `rterm.exe` |
| Motor de mods | `%LOCALAPPDATA%\Programs\Rusty\rusty-luau.dll`, ao lado do `rterm.exe` (o `rterm.exe` procura primeiro ali, depois em `%LOCALAPPDATA%\Rusty`). Se a DLL não for encontrada, o instalador avisa e segue: os mods ficam desligados |
| Host dos mods | `%LOCALAPPDATA%\Programs\Rusty\rusty_mods.dll`, ao lado do `rterm.exe` (mesma busca do motor). Carregado só com mod habilitado; sem ela os mods ficam desligados |
| Mods (só com `-Mods`) | `%APPDATA%\Rusty\mods\`, vazia, ou com `hello` se `docs\mods-template\hello` existir |
| Prompt | `%LOCALAPPDATA%\Programs\Rusty\bin\rusty-prompt.exe` e `%LOCALAPPDATA%\Programs\Rusty\shell\rusty-init.ps1` (ver `docs/PROMPT.md`) |
| Bloco no perfil (só com `-PromptProfile`) | Entre as linhas `# >>> rusty-prompt >>>` e `# <<< rusty-prompt <<<` do perfil de cada PowerShell instalado |
| Comandos Unix | `%LOCALAPPDATA%\Programs\Rusty\bin\rusty-utils.exe` e um **hard link** por comando (`ls.exe`, `grep.exe`...; se o volume não aceitar, cópias), mais `%LOCALAPPDATA%\Programs\Rusty\rusty-unix.ps1` (ver `docs/UNIX.md`) |
| Atalho do Menu Iniciar | `%APPDATA%\Microsoft\Windows\Start Menu\Programs\Rusty.lnk` |
| Atalho da Área de Trabalho (`-Desktop`) | `Rusty.lnk` na pasta Desktop do usuário (respeita OneDrive) |
| PATH (`-AddToPath`) | valor `Path` em `HKCU\Environment` (mantido como `REG_EXPAND_SZ`): a pasta de instalação e `bin\` |
| Pasta de instalação (registro) | valor `InstallDir` em `HKCU\Software\Rusty`. Convenção comum ao MSI e ao `install.ps1`: a pasta **com a barra final** (`C:\Users\...\Programs\Rusty\`), como o Windows Installer grava `[INSTALLDIR]`. O `install.ps1` grava o mesmo valor; o `uninstall.ps1` apaga o valor se ele aponta para a pasta que ele remove (e a chave, se ficar vazia). `scripts\msi-smoke.ps1` compara sem a barra final e sem diferença de caixa; `scripts\install-check.py` confere a forma do valor |

Os atalhos `.lnk` são escritos byte a byte seguindo o MS-SHLLINK (cabeçalho + `LinkInfo` com `LocalBasePath` + nome, pasta de
trabalho e ícone em UTF-16), sem `WScript.Shell`. Não há `LinkTargetIDList`; o Shell a reconstrói a partir do `LinkInfo`.
O layout é conferido no Linux por `python3 -I scripts/install-check.py`, mas ainda não foi aberto num Windows real (ver abaixo).

No Windows 11 o menu clássico fica em "Mostrar mais opções" (Shift+F10). Não dá para entrar no menu novo sem COM.

### Como o diretório chega ao Rusty

O `rterm` ainda **não tem** `--cwd`/`--dir`. Por isso o comando do menu passa o diretório dentro do `--cmd`:

```text
"...\rterm.exe" --cmd "pwsh.exe -NoLogo -NoExit -Command Set-Location -LiteralPath '%V'"
"...\rterm.exe" --cmd "cmd.exe /k cd /d \"%V.\""            (com -Shell cmd)
```

O bloco que o `-PromptProfile` escreve (para a pasta padrão; com `-InstallDir` o caminho literal vai no lugar de
`$env:LOCALAPPDATA\Programs\Rusty`):

```powershell
# >>> rusty-prompt >>>
if (Test-Path "$env:LOCALAPPDATA\Programs\Rusty\bin\rusty-prompt.exe") {
    $global:RustyPromptExe = "$env:LOCALAPPDATA\Programs\Rusty\bin\rusty-prompt.exe"
    . "$env:LOCALAPPDATA\Programs\Rusty\shell\rusty-init.ps1"
}
# <<< rusty-prompt <<<
```

O instalador lê o perfil byte a byte (Latin-1 de ida e volta), então nada fora do bloco é alterado, e o `if` faz o perfil
continuar funcionando depois de uma desinstalação parcial.

`%V` é a pasta clicada. Limitações disso: um caminho com apóstrofo (`'`) quebra a forma do PowerShell; e `--cmd` troca o
shell configurado em `[shell]` por essa linha. Quando existir `--cwd <pasta>` (pedido ao dono de `src/main.rs`), o comando
passa a ser `rterm.exe --cwd "%V."` e usa o shell do `[shell]`, sem essas limitações.

## Mods

O motor (`rusty-luau.dll`) e o host dos mods (`rusty_mods.dll`) são copiados pelo `install.ps1` junto do `rterm.exe`, mas o `rterm.exe` só os abre quando há um mod
habilitado. Para instalar um mod: copie a pasta dele (por exemplo `docs\mods-examples\clock`) para
`%APPDATA%\Rusty\mods\<nome>\` e adicione o nome em `[mods] enabled` do `rusty.conf`. Uma pasta fora da lista fica lá sem
rodar. Detalhes e exemplos em `docs/MODS.md`. A ligação do host de mods à janela ainda está em andamento (ver
`CHANGELOG.md`, "Limitações conhecidas"): o instalador já deixa o motor e a pasta no lugar, mas um mod ainda não roda no `rterm`.

## Desinstalar

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\uninstall.ps1
```

(ou `uninstall.ps1` dentro da pasta de instalação). Remove as três chaves do menu de contexto, o valor `HKCU\Software\Rusty\InstallDir` (e a chave, se ficar vazia), os atalhos `Rusty.lnk` do
Menu Iniciar e da Área de Trabalho, as entradas do PATH, o bloco `rusty-prompt` dos perfis do PowerShell (expressão regular
`(?s)\r?\n?# >>> rusty-prompt >>>.*?# <<< rusty-prompt <<<\r?\n?`; o resto do perfil fica intacto), os comandos Unix
(`bin\`, `rusty-unix.ps1`), `bin\rusty-prompt.exe`, `shell\`, `rterm.exe`, `rusty-config.exe`, `rusty-luau.dll`, `rusty_mods.dll`, `rusty_ui.dll` e `uninstall.ps1`
da pasta de instalação (a pasta só se ficar vazia). Roda sem erro se nada estiver instalado. `-InstallDir` precisa ser repetido
se foi usado na instalação (exceto ao rodar a cópia instalada). Os dados do usuário em `%LOCALAPPDATA%\Rusty` (`z.txt`,
`prompt.ini`, `themes`, dados dos mods) e em `%APPDATA%\Rusty` (a configuração, `rusty.conf`, e os mods, em `mods\`) nunca são tocados.

## Alternativa com arquivos `.reg`

Para quem prefere não rodar PowerShell: dê duplo clique em `scripts\rusty-context-menu.reg` (cria o menu) e em
`scripts\rusty-context-menu-remove.reg` (remove). Eles assumem o `.exe` em `%LOCALAPPDATA%\Programs\Rusty\rterm.exe`
(copie-o para lá antes) e abrem o Windows PowerShell 5.1 (`powershell.exe`).

- Os caminhos usam `%LOCALAPPDATA%`, que só é expandido em valores `REG_EXPAND_SZ`; por isso `Icon` e `command` estão como
  `hex(2):` (UTF-16 em hexadecimal). Não edite à mão: rode `python3 -I scripts/install-check.py --write` para regenerar
  (ele também confere que o conteúdo bate com o `install.ps1`).
- Os `.reg` não criam atalhos, não copiam o `.exe`, não instalam os comandos Unix e não mexem no PATH; para isso use o `install.ps1`.
- Para outro shell edite o texto de `command` ou use `install.ps1 -Shell`.

## Terminal padrão do Windows 11 (não suportado)

Em Configurações > Sistema > Para desenvolvedores > Terminal, o Windows 11 deixa escolher o "aplicativo de terminal padrão".
Isso só funciona com programas que implementam a interface COM de handoff do console (`ITerminalHandoff3`, `DelegationConsole`
registrado em `HKCU\Console\%%Startup`). O projeto proíbe COM, então o Rusty **não** consegue ser o terminal padrão: abrir
`powershell.exe` ou `cmd.exe` por um atalho, pelo Win+R ou por um programa continua usando a janela do conhost / Windows
Terminal. Pelo mesmo motivo o Rusty não substitui o atalho do Win+X (esses itens executam o `wt.exe`/`powershell.exe` do
sistema) nem aparece como "perfil" do Windows Terminal.

Alternativas que funcionam sem COM:

- **Menu Iniciar / pesquisa**: digite "Rusty" e abra; clique com o botão direito e "Fixar na barra de tarefas" (ou "Fixar em
  Iniciar") para ter o ícone sempre à mão e abrir com Win+<número>.
- **"Open in Rusty"** no Explorer (pastas, fundo de pasta e discos), que cobre o uso mais comum do terminal padrão.
- **`-AddToPath`**: `rterm` no Win+R, no `cmd` ou em qualquer shell (use `start rterm` para abrir uma janela e voltar ao prompt).
- **Atalho de teclado**: nas propriedades do `Rusty.lnk` do Menu Iniciar, o campo "Tecla de atalho" (ex.: Ctrl+Alt+T).
- Terminais embutidos de editores (VS Code etc.) continuam usando o próprio painel.

## Checagens feitas e o que falta validar num Windows real

Feito aqui (Linux + Wine): `tests/resources.rs` (objeto COFF e recursos do `.exe` carregados pelo Windows loader do Wine:
manifesto, ícones 16 a 256 px, versão) e `scripts/install-check.py` (layout do `.lnk` lido de volta campo a campo, constantes
e `.reg` conferidos contra o `install.ps1`, bloco do perfil igual ao documentado e ida e volta de instalar, atualizar e
remover (porte em Python do `Set-PromptBlock` e da regex do desinstalador), `-Icon` e o índice dos ícones, scripts só ASCII,
modo estrito, sem COM), e o motor de mods (`rusty-luau.dll` copiada junto do `rterm.exe`, removida pelo desinstalador, encontrada
na raiz do zip que `package-release.sh` monta e em `target\mods`; ausente = pulada; `-Mods` só cria a pasta e copia o exemplo se
ele existir).

Falta, num Windows 10/11 real (o container não tem PowerShell nem MSVC):

1. Rodar `install.ps1` e `uninstall.ps1` duas vezes cada, em Windows PowerShell 5.1 e em PowerShell 7.
2. Abrir o `Rusty.lnk` do Menu Iniciar (confere se o Shell aceita o `.lnk` sem `LinkTargetIDList`), fixar na barra de tarefas,
   conferir ícone e destino nas propriedades. Se o Shell reclamar do `.lnk`, a correção é acrescentar o `LinkTargetIDList`.
3. Testar o menu de contexto numa pasta, no fundo de uma pasta, num disco (`C:\`), com espaços no caminho e com `%` ou acentos.
4. Compilar com `x86_64-pc-windows-msvc` (`link.exe`) e conferir o ícone no Explorer, o manifesto (DPI per-monitor v2, página de
   código UTF-8) e a versão em Propriedades > Detalhes.
5. `-AddToPath`: nova sessão enxerga `rterm`; o desinstalador remove só a entrada do Rusty.
6. `-PromptProfile` em `pwsh` e em Windows PowerShell 5.1 (perfil inexistente, vazio, com acentos, com o bloco já presente), e
   `uninstall.ps1` deixando o perfil como estava. `-Icon forged`: ícone do atalho e do menu de contexto.
7. Mods: com a ligação do host à janela pronta, um mod habilitado (por exemplo `clock`) deve rodar com o `rterm.exe` instalado,
   que carrega `rusty-luau.dll` da pasta de instalação. Hoje isso ainda não é possível (ver `CHANGELOG.md`); o que dá para
   conferir já é que a DLL está ao lado do `rterm.exe` e que o desinstalador a remove.
8. Modal de configuração: `Ctrl+,` abre o painel dentro do terminal com `rusty_ui.dll` instalada (sem ela, abre o
   `rusty-config.exe`). Conferir teclado, mouse, Esc, Ctrl+S e que a mudança de tema ou fonte aparece na hora. Também é o
   teste do MSI (`scripts\msi-smoke.ps1`): a DLL instalada e removida pelo `msiexec /x`.
