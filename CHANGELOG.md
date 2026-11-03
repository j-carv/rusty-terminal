# Changelog

Todas as mudanças relevantes do Rusty. O formato segue o [Keep a Changelog](https://keepachangelog.com/pt-BR/1.1.0/)
e a numeração segue o [SemVer](https://semver.org/lang/pt-BR/). A tag de um release leva o sufixo de pré-release
(`v0.1.0-alpha.1`); o `version` do Cargo não leva (`0.1.0`). Como o release é montado a partir da seção da versão,
cada entrada fica na seção do release que a publica.

## [Não lançado]

### Adicionado

- `scripts/install.ps1 -Mods`: cria `%APPDATA%\Rusty\mods\`. Copia o exemplo `hello`, desabilitado, quando ele existir em
  `docs/mods-template/hello`.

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
