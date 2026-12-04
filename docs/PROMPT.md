# Prompt e integração com o shell (`rusty-prompt`)

`rusty-prompt` é o prompt do Rusty: um executável próprio (sem crates, sem processo `git`) que desenha um prompt
discreto e legível em poucos milissegundos, mais um script de integração para PowerShell (`shell/rusty-init.ps1`).
Nada aqui usa ou copia o Oh My Posh, o Starship ou o gitstatus: é uma implementação original, com as mesmas ideias de uso.

![prompt rusty](screenshots/m14-prompt.png)

## O que o prompt mostra por padrão

O tema padrão (`rusty`) são **blocos ligados por setas** na primeira linha e o `❯` na segunda:

| Bloco | O que mostra |
| --- | --- |
| Caminho (laranja-ferrugem) | a pasta, encurtada |
| Git (cinza escuro) | a branch, `✓` quando limpa, e os contadores: `⇡2` à frente, `⇣1` atrás, `+3` no stage, `~2` alterados, `-1` apagados, `?4` novos, `≡2` no stash; o bloco fica vinho durante merge/rebase com conflito |
| Duração (âmbar) | só quando o comando passou de 2 s (`14s`) |
| Código de saída (vermelho) | só quando o último comando falhou (`✗ 101`); o `❯` também fica vermelho |
| `usuário@máquina` | só numa sessão SSH |
| `★` (âmbar) | só num processo elevado (admin) |

Sem hora e sem ícones Nerd Font: a única coisa fora do Unicode padrão é a seta U+E0B0, que o Rusty desenha sozinho,
com qualquer fonte. Uma linha em branco separa os prompts (`blank_line = false` a remove). Quem prefere o visual
antigo, uma linha só e sem fundos, escolhe o tema `quiet` em `prompt.ini` (`theme = "quiet"`); quem quer tudo (hora,
venv/node/rust, jobs) escolhe o `full`.

## Segmentos disponíveis

Qualquer tema pode usar os segmentos abaixo, na ordem de `left` e, alinhado à direita (temas de duas linhas), em `right`.
Num tema de duas linhas o `❯` fica na segunda linha, na cor de destaque quando o último comando deu certo e em vermelho
quando falhou.

| Segmento | Mostra |
| --- | --- |
| `path` | Diretório atual: home vira `~`, no Windows mostra o drive (`C:/...`), segmentos do meio são encurtados (`~/s/r/rusty-terminal`) só até caber em `max_length`, e o caminho encolhe sozinho em janelas estreitas. |
| `git` | Branch (ou `@sha` destacado), `⇡` à frente / `⇣` atrás do upstream (`⇅` quando longe demais para contar), operação em andamento (`merging`, `rebasing 2/5`, `cherry-picking`, `reverting`, `bisecting`), contagens de staged `+N`, modificados `~N`, apagados `-N`, não rastreados `?N`, conflitos `!N`, stash `≡N`, e `✓` quando está limpo. `…` quando o orçamento de tempo estourou. Com `detail = false` (tema `rusty`) vira a versão silenciosa: branch, um `*` colado a ela quando há qualquer alteração e setas sem número. |
| `status` | `✗ código` quando o último comando falhou (códigos do Windows grandes aparecem em hexadecimal). |
| `duration` | Duração do último comando quando passa do limite do tema (`threshold_ms`: 5 s no `quiet`, 2 s nos outros): `850ms`, `2.5s`, `14s`, `2m 05s`, `1h 02m`. |
| `time` | Hora local (`HH:MM`). |
| `user` | `usuário@máquina`, só em sessões SSH. |
| `admin` | `★ admin` quando o processo está elevado (Windows); no `rusty` só a `★`. |
| `venv` | Ambiente Python (venv ou conda). |
| `node`, `rust` | Marcadores de projeto, lidos só de arquivos: `package.json` (`.nvmrc`, `.node-version` ou `engines.node` dão a versão) e `Cargo.toml` (`rust-toolchain(.toml)` ou `rust-version`). |
| `jobs` | Número de jobs em segundo plano do shell. |

Larguras são calculadas em células do terminal (CJK e emoji ocupam duas, combinantes nenhuma), com as mesmas tabelas Unicode
do terminal (`data/`).

## Ativar no PowerShell

Em `$PROFILE` (funciona no PowerShell 7 e no Windows PowerShell 5.1):

```powershell
Invoke-Expression (& rusty-prompt init pwsh | Out-String)
```

ou, com o arquivo do repositório/instalação:

```powershell
. "$env:LOCALAPPDATA\Programs\Rusty\shell\rusty-init.ps1"
```

O script não imprime nada ao carregar e leva poucos milissegundos. `rusty-prompt init pwsh --unix` também carrega
`rusty-unix.ps1` (comandos Unix nativos do Rusty) se o arquivo existir.

O que ele faz:

- função `prompt` chamando `rusty-prompt print` com o status (`$?`/`$LASTEXITCODE`), a duração (`Get-History`), os jobs,
  a largura da janela e o diretório; se o executável falhar, volta para um prompt simples em vez de quebrar o shell;
- marcas de integração (tabela abaixo) para o terminal;
- sugestões de comando desenhadas pelo Rusty (`[shell] suggestions`, ligado por padrão): o resto do comando mais
  recente em cinza depois do cursor e, abaixo da linha, até 10 comandos já usados parecidos com o texto. `↓`/`↑`
  escolhem, `Tab` aceita, `→`/`End` aceitam o texto em cinza, `Enter` roda o escolhido, `Esc` fecha. Não depende da
  versão do PSReadLine;
- PSReadLine ajustado (só se o módulo existir): cores do Rusty Dark, predição por histórico só fora do Rusty ou com
  as sugestões dele desligadas (`HistoryAndPlugin` com `ListView` onde houver suporte, senão `History`), `Tab` = `MenuComplete`, `Ctrl+R`/`Ctrl+S` busca no histórico, histórico
  sem duplicatas, `Ctrl+Backspace`/`Ctrl+Delete` apagam palavras, `Ctrl+D` sai com a linha vazia;
- `z <fragmento>...` salta para o diretório mais frecente que casa com todos os fragmentos (o `prompt` registra cada
  diretório visitado; banco em `%LOCALAPPDATA%\Rusty\z.txt`); `z` sem argumentos lista; um caminho existente vale como `cd`;
- `..`, `...`, `ll`, `la`, `mkcd` (não sobrescreve aliases ou funções que já existam);
- o console passa a usar UTF-8 (sem isso os glifos do prompt saem como lixo).

Desligar partes (defina a variável antes de carregar o script):

| Variável | Efeito |
| --- | --- |
| `RUSTY_PROMPT_DISABLE=1` | Não faz nada. |
| `RUSTY_NO_PROMPT=1` | Mantém o seu `prompt`. |
| `RUSTY_NO_MARKS=1` | Sem as sequências OSC. |
| `RUSTY_NO_PSREADLINE=1` | Não mexe no PSReadLine. |
| `RUSTY_NO_Z=1` | Sem `z` e sem registrar diretórios. |
| `RUSTY_NO_ALIASES=1` | Sem `..`, `...`, `ll`, `la`, `mkcd`. |
| `RUSTY_NO_UTF8=1` | Não troca a codificação do console. |
| `RUSTY_PROMPT_TRANSIENT=1` | Liga o prompt transiente: ao dar Enter o prompt antigo vira só `❯` (precisa do PSReadLine 2.2+). |
| `RUSTY_UNIX=1`, `RUSTY_UNIX_SCRIPT=<caminho>` | Carrega `rusty-unix.ps1` (procura ao lado do executável e em `..\shell`, `..\utils\shell`). |
| `RUSTY_PROMPT_DEBUG=1` | Mostra o stderr do `rusty-prompt` (avisos de tema inválido). |

## Integração com o terminal

O script escreve estas sequências (todas terminam em BEL, 0x07). Terminais que não as conhecem as ignoram.

| Sequência | Quando | Uso previsto no Rusty |
| --- | --- | --- |
| `OSC 133;A` | início do prompt | navegação entre prompts |
| `OSC 133;B` | fim do prompt, começo da digitação | separar prompt e comando |
| `OSC 133;C` | Enter pressionado, começo da saída | marcar o início da saída do comando |
| `OSC 133;D;<código de saída>` | comando terminou | marca de sucesso/falha, aviso de comando longo |
| `OSC 9;9;"<caminho>"` | a cada prompt | "nova aba na mesma pasta" |
| `OSC 7;file://<máquina>/<caminho>` | a cada prompt | o mesmo, em forma de URL (percent-encoding em UTF-8) |

O lado do terminal (desenhar glifos Powerline/caixa nativamente, navegar por prompts, marcas na barra de rolagem, nova aba
na mesma pasta e avisos de comando longo em aba de fundo) está na lista de pendências do `PROGRESS.md` (seção M14).

## Temas

```powershell
rusty-prompt themes                      # lista (o atual leva *)
rusty-prompt preview --theme minimal     # uma sessão de exemplo no tema
rusty-prompt preview --all               # todos os temas, um depois do outro
rusty-prompt print --theme powerline --status 1 --duration-ms 14200 --shell pwsh
```

| Tema | Visual |
| --- | --- |
| `rusty` (padrão) | Blocos ligados por setas na primeira linha (caminho em laranja-ferrugem, git com contadores e, só quando importam, duração acima de 2 s e código de saída) e `❯` na segunda. Sem ícones Nerd Font: a única coisa fora do Unicode padrão é a seta U+E0B0, que o Rusty desenha sozinho. Em outro terminal ela precisa de uma fonte com Powerline (a Cascadia Code tem). |
| `quiet` | O padrão antigo: uma linha silenciosa, sem fundos: caminho, git (`*` e setas) e `❯`; duração (> 5 s) e código de saída só quando existem. Só Unicode padrão. |
| `full` | O visual completo: blocos planos laranja-ferrugem com borda de meia célula, contadores do git, venv/node/rust, jobs, duração (> 2 s), código de saída e hora à direita. Só Unicode padrão, fica bom sem Nerd Font. |
| `powerline` | Setas U+E0B0–E0B3 e ícones Nerd Font. Em outros terminais precisa de uma Nerd Font instalada; o Rusty vai desenhar as setas nativamente. |
| `minimal` | Uma linha, sem fundos, só Unicode padrão, com os contadores do git. |

![quiet](screenshots/m14-prompt-quiet.png)

![full](screenshots/m14-prompt-full.png)

![powerline](screenshots/m14-prompt-powerline.png)
(as caixas vazias são glifos Nerd Font que a fonte da captura não tem)

![minimal](screenshots/m14-prompt-minimal.png)

Temas do usuário ficam em `%LOCALAPPDATA%\Rusty\themes\<nome>.theme` e valem pelo nome (`--theme nome`) ou por caminho de
arquivo. A pasta pode ser trocada com `RUSTY_HOME` (modo portátil: `prompt.ini`, `themes\` e `z.txt` ficam nela).

### Formato de um tema

Mesmo estilo do `config.ini` do Rusty: `#`/`;` comentários, `[seção]`, `chave = valor`, textos entre aspas com escapes
(`\n \t \e \" \\ \u{E0B0}`), cores `#rrggbb` ou nomes definidos em `[colors]`, `none` para "sem cor".

```ini
[theme]
description = "texto mostrado por `themes`"
style = blocks            # plain | blocks | pill | powerline
cap_left = "\u{2590}"     # glifos nas pontas dos blocos (pill usa U+E0B6/E0B4 por padrão)
cap_right = "\u{258c}"
separator = ""            # seta entre blocos (powerline: U+E0B0); separator_right: lado direito (U+E0B2)
gap = " "                 # texto entre segmentos
padding = 1               # espaços dentro de cada bloco
blank_line = true         # linha em branco antes de cada prompt (menos o primeiro)
newline = true            # `❯` na segunda linha (false: tudo numa linha e `right` continua o lado esquerdo)
left = "admin user path git venv node rust"
right = "status duration jobs time"

[colors]                  # paleta nomeada, usada pelas demais seções
accent = #E8743B

[char]                    # o caractere do prompt
symbol = "❯"
fg_ok = accent
fg_error = red
bold = true
transient = "{char} "      # texto do prompt transiente

[path]                    # uma seção por segmento: fg, bg, bold, icon, enabled + chaves próprias
fg = dark
bg = accent
style = short             # short | full | folder
max_length = 36
separator = "/"           # use "\\" para barras invertidas
```

Chaves próprias dos segmentos: `git` (`ahead behind diverged staged modified deleted untracked conflicted stash clean unknown
detached dirty` para os glifos; `fg_*` para as cores de cada parte (`fg_dirty` é a do `*`); `bg_dirty` e `bg_alert` para o
fundo quando sujo ou em operação/conflito; `show_clean`; `detail = false` para a versão silenciosa: só branch, `*` e setas
sem número), `status` (`show_ok show_code ok_icon fail_icon fg_ok bg_ok`), `duration` (`threshold_ms`),
`time` (`seconds`), `user` (`always`), `admin` (`text`), `venv` (`max_length`), `node`/`rust` (`label`), `jobs` (`symbol`).
Os quatro temas embutidos (`prompt/themes/*.theme`) são exemplos completos.

## Configuração (`prompt.ini`)

`%LOCALAPPDATA%\Rusty\prompt.ini` (ou `RUSTY_PROMPT_CONFIG=<arquivo>`). A seção `[prompt]` escolhe o comportamento; as
demais seções sobrepõem chaves do tema escolhido (por exemplo `[path]` com `max_length = 24`).

```ini
[prompt]
theme = "rusty"           # nome ou caminho: rusty (padrão), quiet, full, powerline, minimal
color = truecolor         # truecolor | 256 | none
git = true                # false: nunca lê o git
git_budget_ms = 150       # tempo máximo para contar arquivos; depois disso aparece "…"
git_untracked = true      # false: não procura arquivos não rastreados (mais rápido em repositórios enormes)

[path]
max_length = 24
```

Para voltar ao visual completo de antes, ou pedir só um pouco mais do tema silencioso:

```ini
[prompt]
theme = "full"            # tudo: contadores, hora, venv/node/rust...

# ou, mantendo o tema rusty:
# [git]
# detail = true           # contadores no lugar do `*`
# [theme]
# blank_line = false      # sem a linha em branco entre prompts
# right = "duration status time"
```

Ordem de precedência: linha de comando, variáveis de ambiente (`RUSTY_PROMPT_THEME`, `RUSTY_PROMPT_COLOR`,
`RUSTY_PROMPT_NO_GIT`, `RUSTY_PROMPT_NO_UNTRACKED`, `RUSTY_PROMPT_GIT_BUDGET_MS`, `NO_COLOR`), `prompt.ini`, padrões.
Um tema ou config inválido nunca quebra o prompt: cai no tema padrão e avisa no stderr.

## Git nativo: como funciona e limites

Tudo é lido do `.git` (inclusive worktrees ligados): HEAD, refs soltas e `packed-refs`, objetos soltos e packfiles (inflate
próprio, índice v2, deltas OFS/REF), índice v2/v3/v4 com a extensão cache-tree (sem ler a árvore do HEAD quando o cache prova
que nada mudou), `.gitignore` (negação, `**`, classes, arquivos aninhados, `info/exclude`, excludes globais) e a config
(`branch.*`, `remote.*.fetch`, `core.autocrlf`, `core.filemode`, `core.ignorecase`).

- **Staged** = índice contra a árvore do HEAD. **Modificados/apagados** = índice contra a pasta de trabalho: primeiro
  `stat` (tamanho e mtime em segundos, como o git), só calcula o SHA-1 do arquivo quando o `stat` discorda ou o timestamp é
  "racy"; com `core.autocrlf` compara também sem os CR. **Não rastreados** = varredura da pasta respeitando o `.gitignore`;
  uma pasta não rastreada conta uma vez, como no `git status`.
- Orçamento: `git_budget_ms` (150 ms). Se estourar, a fase que não terminou mostra `…` em vez de bloquear. Trabalha em
  várias threads quando o índice tem 256 entradas ou mais.
- Ahead/behind: varredura de commits por data com teto de 2000 commits (`⇅` se passar) e folga para relógios tortos.
- Limites: sem reftable, sem índice esparso ou dividido (mostra só branch/ahead/behind/estado/stash); submódulos não são
  inspecionados (só não aparecem como "não rastreados"); renomeações aparecem como adição + remoção; filtros e
  `.gitattributes` são ignorados (só `core.autocrlf`); `core.fsmonitor` e o untracked cache não são usados.
- Testes: `prompt/tests/git_status.rs` compara as contagens, branch, upstream e ahead/behind com
  `git status --porcelain=v2 --branch` em repositórios criados com o `git` real (limpo, misto, conflitos, rebase/cherry-pick/
  bisect, HEAD solto e não nascido, stash, worktree ligado, submódulo, packs com deltas, índice v2/v4, flags especiais,
  autocrlf, histórico com merges e um cenário aleatório). Sem `git` no PATH (por exemplo sob Wine) esses testes avisam e
  pulam; `RUSTY_PROMPT_REQUIRE_GIT=1` transforma o aviso em falha.

## Desempenho

Medido no Linux (4 núcleos, cache quente, processo incluído; `scripts/demo/prompt-bench.sh`):

| Repositório | `rusty-prompt print` |
| --- | --- |
| normal (este, ~24 arquivos rastreados) | ~2,7 ms |
| grande: 30 000 arquivos em 3 000 pastas, limpo | ~12 ms (~25 ms com 1 thread) |
| o mesmo com 3 arquivos alterados e 1 novo | ~12 ms |
| sem git (`--no-git`) | ~1,5 ms |

No Windows o custo de `stat` e de abrir pastas é maior; o orçamento garante que o prompt nunca trava (medir lá é pendência).

## Uso avulso

```text
rusty-prompt print [--theme NOME|ARQUIVO] [--status N] [--duration-ms N] [--jobs N] [--shell pwsh|powershell|bash|zsh|plain]
                   [--cwd DIR] [--width N] [--time HH:MM[:SS]] [--first] [--transient] [--no-git] [--color truecolor|256|none] [--zadd]
rusty-prompt themes
rusty-prompt preview [--theme NOME|ARQUIVO | --all] [--width N] [--color ...]
rusty-prompt init pwsh|powershell [--unix]
rusty-prompt z add DIR | query FRAGMENTO... | list | remove DIR
rusty-prompt status [DIR] [--no-files] [--no-untracked] [--threads N]
```

Com `--shell bash` ou `--shell zsh` os escapes saem entre `\[ \]` / `%{ %}` e os caracteres especiais são protegidos, então a saída serve
direto para `PS1`/`PROMPT`. No PowerShell os escapes não precisam de proteção.

## Verificação

```text
cargo test -p rusty-prompt
cargo clippy -p rusty-prompt --all-targets -- -D warnings
cargo build -p rusty-prompt --release --target x86_64-pc-windows-gnu
CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUNNER=wine cargo test -p rusty-prompt --target x86_64-pc-windows-gnu
python3 -I scripts/prompt-check.py            # checagens estáticas do rusty-init.ps1 (não há PowerShell no container)
scripts/demo/prompt-shots.sh                  # capturas em docs/screenshots/m14-prompt-*.png (Wine)
```

O `rusty-init.ps1` ainda **não foi executado** num PowerShell real (só checado estaticamente): validar no Windows com
PowerShell 7 e 5.1 (prompt, marcas OSC, PSReadLine, `z`, prompt transiente).
