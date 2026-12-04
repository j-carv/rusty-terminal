# Comandos Unix nativos no Rusty (`rusty-utils`)

`ls`, `grep`, `cat`, `find`... como **executáveis nativos do Windows** (nada de WSL, Git-Bash/MSYS nem binários de terceiros),
escritos em Rust puro, sem crates, dentro deste repositório (`utils/`, pacote `rusty-utils`). São implementações originais:
o objetivo é **compatibilidade de comportamento** com o GNU coreutils (conferida por testes diferenciais, ver o fim deste
arquivo), não cópia de código.

## Como funciona

Um único binário *multi-call*, `rusty-utils.exe` (~0,6 MB). Ele escolhe o comando pelo nome com que foi chamado:

- `ls.exe`, `grep.exe`... (hard links ou cópias de `rusty-utils.exe`, criados pelo `install.ps1`) rodam `ls`, `grep`...;
- `rusty-utils ls -l` faz o mesmo sem links; `rusty-utils --list` imprime os comandos; `--version`, `--help`.
- Todo comando aceita `--help` (uma linha de uso, na saída padrão, código 0) e `--version` (`ls (rusty-utils) <versão>`,
  código 0) quando é o **primeiro** argumento: `ls --help`, `ls --version`. Depois de outra opção eles valem como qualquer
  argumento: `ls -l --help` dá erro de opção, e `grep -e --help` procura o texto `--help`, como no GNU. `echo` só responde
  quando `--help` ou `--version` é o único argumento (ele imprime os operandos). A ajuda é curta; as opções estão neste documento.
- Dentro de `find -exec` e `xargs`, os comandos daqui são executados pelo próprio binário (não dependem dos links no PATH).

No Linux o mesmo código compila e roda (`cargo build -p rusty-utils`): foi assim que ele foi comparado com o GNU coreutils 9.4.

### Nas abas do Rusty (M7)

O terminal prepara cada aba nova (`src/platform/shell.rs`), com as chaves de `[shell]`:

- `unix_tools = true` (padrão): a pasta `bin\` da instalação (a que tem o `rusty-utils.exe`: `bin\` ao lado do `rterm.exe`, senão
  `%LOCALAPPDATA%\Programs\Rusty\bin`) vai na frente do `PATH` do filho, e só dele (o ambiente do Rusty não muda);
- `unix_aliases = true` (padrão): `pwsh.exe` e `powershell.exe` começam com
  `-NoLogo -NoExit -Command ". '<instalação>\rusty-unix.ps1'"`, que tira os aliases (`ls`, `cat`, `cp`...) que escondem os comandos.
  Argumentos do usuário são respeitados (`-NoProfile`, `-NoLogo` e `-NoExit` não se repetem) e uma linha que já tem `-Command`,
  `-File` ou `-EncodedCommand` não é mexida;
- `suggestions = true` (padrão): com o prompt do Rusty, lista os comandos já usados parecidos com o que está sendo
  digitado (veja [PROMPT.md](PROMPT.md)).
- `rusty_prompt = false` (padrão): com `true`, também carrega o `shell\rusty-init.ps1` (prompt, OSC 133/7, PSReadLine, `z`, `rconfig`).

`cmd.exe` só precisa do `PATH`. Uma peça que não está instalada é simplesmente pulada.

## Comandos e opções suportadas

Opções curtas agrupam (`-la`), valores podem vir junto (`-n5`) ou separados, opções longas aceitam prefixo único
(`--col` = `--color`), `--` termina as opções e opções e operandos podem ser misturados (como no GNU).

### Grupo 1: o conjunto básico

| Comando | Opções |
| --- | --- |
| `ls` | `-l -a -A -h --si -R -1 -C -x -m -t -S -X -v -U -r -d -F -p --file-type -i -s -n -g -o -G -L -H -B -I PAT --hide=PAT -f -q -b -Q -N -k -w COLS -T COLS`, `-u -c --time=WORD`, `--time-style=long-iso\|full-iso\|iso\|+FMT`, `--full-time`, `--group-directories-first`, `--color[=WHEN]`, `--quoting-style=literal\|shell\|shell-always\|shell-escape\|shell-escape-always\|c\|escape`, `--sort=WORD`, `--format=WORD` |
| `cat` | `-n -b -s -E -T -v -A -e -t -u` |
| `head` | `-n [-]N`, `-c [-]N`, `-NUM`, `-q -v`, sufixos `b kB K MB M GB G` |
| `tail` | `-n [+]N`, `-c [+]N`, `-NUM`, `-q -v`, `-f -F --follow[=name] -s SEG` |
| `wc` | `-l -w -m -c -L` |
| `pwd` | `-L -P` |
| `echo` | `-n -e -E` (escapes `\a \b \c \e \f \n \r \t \v \\ \0NNN \xHH \uHHHH \UHHHHHHHH`) |
| `touch` | `-a -m -c -d STR -t STAMP -r FILE` (funciona também em diretórios) |
| `mkdir` | `-p -v -m MODO` (octal) |
| `rm` | `-r -R -f -i -I -v -d`, `--no-preserve-root` (recusa `/` e `X:\` por padrão) |
| `cp` | `-r -R -a -f -i -n -v -p -u --update[=none\|older] -T -t DIR -L -P -H -d --preserve` |
| `mv` | `-f -i -n -v -u --update -T -t DIR` (entre volumes: copia e apaga) |
| `which` | `-a -s`; procura em `PATH` com `PATHEXT` |
| `clear` | `-x` (não limpa o scrollback); emite `ESC[H ESC[2J ESC[3J` |
| `true`, `false` | |
| `basename` | `-a -s SUF -z` e `basename NOME [SUFIXO]` |
| `dirname` | `-z` |
| `realpath` | `-e -m -s -q -z -L -P --relative-to=DIR` |
| `env` | `-i -0 -u NOME -C DIR`, `NOME=VALOR...`, `env CMD ARGS` |
| `sleep` | `NUM[smhd]...` (decimais) |
| `yes` | |
| `seq` | `-s SEP -w -f FORMATO` (inteiros e decimais exatos, passos negativos) |

### Grupo 2: texto

| Comando | Opções |
| --- | --- |
| `grep` | `-E -G -F` (BRE padrão), `-e PAT -f ARQ`, `-i -y --no-ignore-case -v -w -x`, `-c -l -L -q -s -o -m N`, `-n -b -H -h --label -Z`, `-A -B -C N` e `-NUM`, `-r -R -d ACAO`, `--include --exclude --exclude-dir --exclude-from`, `-a -I --binary-files=`, `--color[=WHEN]` (`GREP_COLORS`: `ms mc mt fn ln bn se ne`), `--line-buffered` |
| `sort` | `-n -g -h -M -V -d -f -i -b -r -u -s -c -C -z -m`, `-k F[.C][opts][,F[.C][opts]]`, `-t SEP`, `-o ARQ` |
| `uniq` | `-c -d -D --all-repeated[=separate\|prepend] -u -i -f N -s N -w N -z`, `uniq ENTRADA [SAIDA]` |
| `cut` | `-b -c -f LISTA`, `-d DELIM`, `-s`, `--complement`, `--output-delimiter=STR`, `-z` (`-c` conta caracteres UTF-8) |
| `tr` | conjuntos com `a-z`, `\n \t \NNN`, `[:classe:]`, `[=c=]`, `[c*n]`; `-c -d -s -t` e as combinações (`-ds`, `-cs`...) |
| `tee` | `-a -i -p` |
| `nl` | `-b a\|t\|n\|pREGEX -n ln\|rn\|rz -w -s -v -i -l -p` |
| `rev` | |

### Grupo 3: arquivos

| Comando | Opções |
| --- | --- |
| `find` | caminhos e expressão com `( ) ! -not -a -and -o -or`; testes `-name -iname -path -ipath -wholename -regex -iregex -type f,d,l,p,s,b,c -size [+-]N[bcwkMG] -mtime -atime -ctime -mmin -amin -cmin -newer -empty -perm [-/]MODO -links -true -false`; ações `-print -print0 -printf -ls -delete -exec CMD {} ; -exec CMD {} + -execdir -ok -prune -quit`; opções `-maxdepth -mindepth -depth -xdev -L -H -P`. Sem ação, `-print`. |
| `xargs` | `-0 -d DELIM -n N -L N -I STR -i[STR] -r -t -s N -E STR -a ARQ -P N` (`-P` roda em sequência); comando padrão `echo`; status 123/124/125/126/127 como no GNU; os filhos recebem stdin vazio |
| `du` | `-a -s -h -k -m -b -c -d N --max-depth -L -x -0 -S -B TAM --apparent-size --si`; cada arquivo com hard link conta uma vez |
| `df` | `-h -H -k -P -T -a -B TAM --total` e operandos; Linux lê `/proc/self/mounts`, Windows lista as unidades (`C:`) |
| `ln` | `-s -f -n -v -T -t DIR -r`; sem `-s` cria hard link; sem privilégio de link simbólico no Windows o erro explica |
| `stat` | formato padrão do GNU, `-c FORMATO` (`%a %A %b %B %d %D %f %F %g %G %h %i %n %N %o %s %t %T %u %U %w %W %x %X %y %Y %z %Z`), `--printf`, `-t`, `-L` |
| `date` | `+FORMATO` (flags `- _ 0 ^ #`, larguras, `%N`), `-u -d TEXTO -r ARQ -I[FMT] -R --rfc-3339=FMT` (TEXTO: `@N`, `AAAA-MM-DD[ HH:MM[:SS]]`, ISO 8601 com fuso, `MM/DD/AAAA`, `now today yesterday tomorrow noon midnight`, `N dias/semanas/meses/anos [ago]`, `next/last UNIDADE`) |
| `tree` | `-a -d -L N -I PAD -P PAD -f -F -C -n -A --dirsfirst --noreport --charset=ascii` (não é POSIX; sem `-s`/`-h`) |

### Grupo 4: edição e leitura

| Comando | Opções |
| --- | --- |
| `diff` | formato normal (padrão) e unificado (`-u`, `-U N`, `--unified[=N]`), `-q -s -i -w -b -B -r -N -a --label --strip-trailing-cr -x PAD`; diretórios (`Only in`, `Common subdirectories`, cabeçalho `diff ...` por arquivo); status 0/1/2. Algoritmo de Myers (menor script de edição). |
| `sed` | `-n -e -f -E -r -i[SUFIXO] -s -z --posix`; comandos `s y d D p P n N g G h H x q Q a i c = b t T : { }`; endereços `N $ /re/ \cREc first~step a,b a,+N a,~N 0,/re/ !`; `s` com flags `g p I N` e `& \1..\9 \U \L \E \u \l \n \t` |
| `less` | `-N -S -i -I -F -R -X -e -E -s`; setas, PgUp/PgDn, espaço, `b d u j k g G`, Enter, Home/End, `/` e `?` com `n`/`N`, `q`; tela alternativa; as teclas vêm de `CONIN$` (Windows) ou `/dev/tty`, então o texto pode vir por pipe; sem terminal na saída ele é um `cat` |

Notas de implementação: o `diff` ignora uma diferença só no `\n` final com `-w`/`-b`; quando há mais de um script de edição mínimo
(`abcabba` x `cbabac`) o GNU e o Myers daqui podem escolher scripts diferentes e igualmente curtos. No `sed`, `\1`..`\9` usam o
*backtracking* do motor de regex só para recuperar os grupos do trecho já encontrado (semântica *leftmost-longest* para o trecho,
primeiro caminho guloso para os grupos); `w`, `r`, `l`, `e` e os flags `M` não existem. O `less` foi validado por testes da lógica
de paginação (teclas -> tela) e pela passagem direta sem terminal; a parte interativa (modo bruto do console, VT) precisa de um
teste manual no Windows real.

`find` e `du` percorrem os diretórios na ordem crua do sistema de arquivos, como o GNU (`cp -r` segue a ordem dos inodes; `rm -r` e `grep -r`
a ordem crua). Arquivos de mesmo hard link só são contados uma vez pelo `du`. No Windows o `find` considera `-name` sem distinção de
maiúsculas.

O `grep` usa um **motor de regex próprio** (`utils/src/regex/`): BRE/ERE POSIX com as extensões do GNU (`\+ \? \|` no BRE,
`\w \W \s \S \b \B \< \>`, classes `[[:alpha:]]`, `{m,n}`), compilado para um NFA de Thompson e simulado como uma Pike VM
com semântica *leftmost-longest* (a do POSIX): tempo proporcional a `texto x programa`, sem *backtracking* catastrófico
(`(a*)*c` num texto de 5000 `a` é instantâneo). Só padrões com **referência retroativa** (`\(a\)\1`) usam um *backtracking*
com limite de passos (5 milhões; estourado, a linha conta como sem casamento). O programa compilado é limitado
(`a{1000}{1000}` dá `Regular expression too big`). O texto é lido como UTF-8 tolerante (byte inválido vira um "caractere" que só
casa consigo mesmo).

## Diferenças em relação ao GNU

- **Texto de erro**: `No such file or directory`, `Permission denied`, `File exists`, `Is a directory`, `Not a directory`,
  `Directory not empty` valem em todos os sistemas (no Windows também), para os scripts não dependerem do idioma do Windows.
- **Ordem dos nomes** (`ls`, glob): `LC_ALL`/`LC_COLLATE`/`LANG` = `C`/`POSIX` dá ordem por bytes. Sem locale, o Linux usa
  bytes (como o GNU) e o Windows usa ordem sem distinção de maiúsculas (`a`, `A`, `b`), como o Explorer.
- **Windows**: `ls` esconde arquivos com atributo oculto/sistema (como `$Recycle.Bin`) sem `-a`/`-A`; permissões vêm do
  atributo somente-leitura (`r--r--r--`) e da extensão (`.exe .com .bat .cmd .ps1 .msi` ganham `x`); o dono é o usuário
  (`USERNAME`) e o grupo `None`; contagem de links e inode vêm de `GetFileInformationByHandle`; `rm` apaga arquivos
  somente-leitura (o Windows se recusaria); `mv` e `cp` trocam `\` e `/` livremente; `realpath` e `pwd` não mostram o prefixo
  `\\?\`; `ln -s` precisa do privilégio de link simbólico (ou modo desenvolvedor), senão dá um erro claro.
- Nomes de arquivo e argumentos são tratados como UTF-8 (`String`): nomes com bytes inválidos (Linux) ou *surrogates*
  soltos (Windows) são convertidos com perda.
- `--help` mostra só a linha de uso de cada comando, não o manual do GNU (`rusty-utils --list` e este documento são a
  referência), e não há tradução de mensagens.
- `ls` não implementa `-D`, `-Z`, `--dired`, `--hyperlink`; `cp`/`mv` não têm `--backup`, `--reflink`, `-l`/`-s`.
- `date`: o nome do fuso fora de UTC aparece como deslocamento (`-03`), não como a sigla (`BRT`); `%Z` com `TZ=GMT` mostra `UTC`.
- `grep`: `\d` e `\D` valem como dígito (o GNU os trata como `d`); sem `-P`, `-T`, `-z`, `-U` efetivo nem as cores `sl`/`cx`/`rv`;
  `--color` sozinho é `auto` (no `ls` é `always`); a mensagem de arquivo binário vai para stderr, como no grep 3.5+.
  Em arquivos CRLF (só no Windows) o `\r` antes do `\n` não conta para `$`, mas é impresso de volta.
- Letras não ASCII: `-i`, `\w`, `[[:alpha:]]`, `tr`, `cut -c`, `rev` trabalham com caracteres UTF-8 (o GNU em locale `C` trabalha com bytes).
- `sort` sem locale usa ordem por bytes no Linux e a ordem sem distinção de maiúsculas no Windows (como o `ls`); `-V` segue o
  `filevercmp` do GNU (sem o tratamento de extensões de arquivo).

## Wildcards (globbing)

O cmd e o PowerShell **não expandem** `*.txt`; aqui o programa expande. Para saber o que foi digitado entre aspas, o
programa lê a linha de comando crua (`GetCommandLineW`) com as regras do MSVCRT/UCRT:

- `*`, `?` e `[...]` (com `!`/`^` para negar, intervalos e classes `[:alpha:]`) só valem **fora de aspas**; dentro de
  aspas são caracteres comuns: `ls "*.txt"` procura um arquivo chamado `*.txt`. Misturar funciona: `"a"*` expande `a*`.
- `\` separa caminhos, então **não** serve de escape; use aspas.
- `**` como componente inteiro percorre diretórios recursivamente (`ls **\*.rs`).
- Arquivos que começam com `.` só casam com um componente que também começa com `.`.
- Resultado ordenado, com os separadores como foram digitados (`src\*.rs` dá `src\a.rs`, `src/*.rs` dá `src/a.rs`).
- Sem correspondência o argumento fica como foi digitado (como o bash).
- `RUSTY_NOGLOB=1` no ambiente desliga a expansão (os programas que o `find -exec` e o `xargs` iniciam já recebem isso).
- Argumentos que são padrões ou expressões não são expandidos: o padrão do `grep` e o script do `sed`, tudo que está depois
  do primeiro predicado do `find` (`-name *.rs`), os conjuntos do `tr`, os argumentos de `xargs` e `env`.
- **PowerShell** tira as aspas simples antes de chamar o programa (`'*.txt'` chega como `*.txt`, sem aspas). Para passar um
  curinga literal use `'"*.txt"'` ou defina `RUSTY_NOGLOB`. No cmd as aspas chegam como foram digitadas.

## Cores

`--color=auto` (padrão do `ls` quando stdout é um terminal) só colore se stdout é um console (no Windows,
`GetConsoleMode` funciona e `ENABLE_VIRTUAL_TERMINAL_PROCESSING` é ligado; no Linux, `isatty`), `NO_COLOR` não está definido
e `TERM` não é `dumb`. `--color=always` e `--color=never` valem sempre. Paleta: `LS_COLORS` refina a paleta padrão do GNU
(`di=01;34`, `ln=01;36`, `ex=01;32`...); no Windows, executáveis (`.exe .bat .cmd .com .ps1 .msi`) contam como `ex` e há
cores padrão extras para arquivos compactados e mídia. No Linux, sem `LS_COLORS` e sem `TERM` útil o GNU não usa paleta e
nós também não.

## Saída e sinais

- A saída é UTF-8 (o manifesto embutido liga a página de código UTF-8; o Rust escreve UTF-16 no console e bytes crus em pipes).
- **Pipe fechado** (`ls | head`): o programa sai em silêncio (141 no Linux, 1 no Windows).
- **Ctrl+C**: comportamento padrão do sistema, sem mensagem.
- **Códigos de saída** como no GNU (`ls` 2 para erro grave, 1 para pequeno; `cp`/`mv` 1 em falha ou recusa em `-i`;
  `rm -f` ignora o que não existe; `env` 125/126/127; `xargs` 123-125/127...).

## Testes

- **Diferenciais** (`utils/tests/gnu_*.rs`, só no Linux): o mesmo comando roda com o GNU coreutils 9.4 e com o `rusty-utils`
  em fixtures idênticas; compara-se stdout byte a byte, stderr e código de saída (e, para `cp`/`mv`/`rm`/`touch`/`mkdir`,
  a árvore final de arquivos).
- **Unitários** em `utils/src/**` (glob, parser de linha de comando, formatação de datas, regex...) rodam nativo e sob Wine.
- **Windows** (`utils/tests/windows.rs`, sob Wine): expansão de curingas e aspas, separadores, UTF-8, `PATHEXT`, cores, códigos
  de saída, hard link como `ls.exe`.
- `utils/tests/basic.rs`: ponto de entrada multi-call, `clear`, `tail -f`.
