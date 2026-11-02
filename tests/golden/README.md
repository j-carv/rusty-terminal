# Testes golden do grid

Cada caso é um par de arquivos com o mesmo nome base:

- `nome.in`: os bytes que o "programa" escreveria no terminal.
- `nome.out`: o snapshot esperado do grid depois de processar esses bytes.

O harness é `tests/golden.rs`: ele percorre este diretório, alimenta cada `.in` no
parser/handler de `rterm::core` (`Terminal`) e compara o snapshot do grid com o `.out`. Um bug
corrigido vira um caso novo aqui. Cada caso roda duas vezes, com a entrada inteira e um byte por
vez, e os dois resultados precisam ser idênticos (garante que o parser aguenta cortes em qualquer
ponto, inclusive no meio de UTF-8 e de sequências de escape). Depois de cada caso o harness também
chama `Grid::check_invariants`.

Para criar ou regenerar os `.out`: `UPDATE_GOLDEN=1 cargo test --test golden`. **Revise o diff à mão**:
o arquivo precisa descrever o comportamento correto (semântica do xterm), não só o que o código faz hoje.

## Notação dos arquivos `.in`

Texto literal, exceto pelas sequências de escape abaixo (para que os arquivos continuem
legíveis e editáveis à mão). Quebras de linha reais do arquivo **não** são bytes de entrada:
use `\n` e `\r` explicitamente. Uma linha do arquivo que começa com `#` é comentário e é ignorada.

| Escrita | Byte(s) |
| --- | --- |
| `\e` | ESC (0x1B) |
| `\xNN` | byte com valor hexadecimal `NN` (dois dígitos, ex.: `\x1b`, `\x9b`) |
| `\n` | LF (0x0A) |
| `\r` | CR (0x0D) |
| `\t` | HT (0x09) |
| `\\` | barra invertida literal |

Qualquer outro caractere vira seus bytes UTF-8. Uma barra invertida seguida de outra coisa
é erro (o harness falha o teste). Exemplo, "texto vermelho em linha nova":

```text
\e[31mred\e[0m\r\nnext
```

## Diretivas nos comentários do `.in`

Linhas `# chave valor` configuram o caso (qualquer outra linha `#` é só comentário):

| Diretiva | Efeito |
| --- | --- |
| `# size 80x24` | tamanho inicial (padrão 80x24) |
| `# scrollback N` | limite de linhas do scrollback (padrão 10000) |
| `# resize CxL` | redimensiona o terminal depois de processar toda a entrada; pode aparecer várias vezes (aplicado em ordem). Mudar as colunas faz reflow da tela principal e do scrollback |

Não há escape `\b`/`\a`: use `\x08` e `\x07`.

## Formato dos arquivos `.out`

Texto UTF-8 gerado por `Grid::snapshot()` (`src/core/snapshot.rs`). Linhas de cabeçalho, depois seções
iniciadas por `--- nome`:

```text
size 80x24
cursor 3,5 pending-wrap     linha,coluna base 0; o sufixo só aparece com wrap pendente
modes alt-screen origin ... só os modos fora do padrão (ver abaixo); linha omitida se nenhum
region 2-10                 margens de rolagem (base 0, inclusivas); omitida se for a tela inteira
title "texto"               só quando há título (OSC 0/2)
bell 2                      só quando houve BEL
cwd "C:\\Users\\x"           só quando o shell informou a pasta (OSC 7 / OSC 9;9); `cwd-host "PC"` quando a URL do OSC 7 traz máquina
--- text                    uma linha por linha da tela, sem espaços à direita
--- attrs                   runs de células com estilo não padrão: "r3 c0-4 fg=1 bold"
--- wrapped                 (opcional) linhas que continuam na seguinte (soft wrap)
--- scrollback              (opcional) linhas que saíram da tela, a mais antiga primeiro
--- responses               (opcional) bytes que o terminal enfileirou para o PTY (`\e`, `\xNN`)
--- clipboard               (opcional) pedidos OSC 52: "seleção dados"
--- marks                   (opcional) marcas OSC 133: "L<linha absoluta> A|B|C|D [código de saída]"
--- commands                (opcional) fila de eventos de comando: "start #seq L<linha>" (C) e "finish #seq|- exit=N|- L<linha>" (D)
```

- **text**: cada célula vira seu texto (caractere base mais marcas combinantes / sequência ZWJ). Um
  caractere largo ocupa duas colunas mas aparece uma vez; a segunda metade (spacer) não imprime nada.
  Células em branco são espaços, cortados no fim da linha.
- **attrs**: `r<linha> c<col>[-<col>] <descrição>`, colunas base 0 (um largo cobre as duas colunas).
  Descrição: `fg=` `bg=` `ulc=` (cor de sublinhado) como índice (`1`) ou `#rrggbb`, depois
  `bold dim italic blink inverse hidden strike overline`, depois `underline` ou
  `underline=double|curly|dotted|dashed`, e `link=URI` (+ `linkid=ID`) para OSC 8.
  Estilo padrão não aparece; cor de fundo de apagamento (BCE) aparece como `bg=`.
- **modes**: `alt-screen origin no-autowrap insert newline cursor-hidden cursor-steady app-cursor
  app-keypad bracketed-paste sync-output focus-events reverse-video alt-scroll cursor=underline|bar
  mouse=x10|normal|button|any mouse-enc=utf8|sgr|sgr-pixels|urxvt`.
- **marks**: números de linha **absolutos** (a mais antiga guardada, no scrollback, é `first_abs_line()`;
  com scrollback sem descarte a primeira linha da saída é a linha 0). Mais de uma marca na mesma linha
  aparecem na ordem de chegada. Não há seção quando não há marcas. Os `.out` dos casos `osc133_*`
  fixam: marcas ficam na linha do cursor; a mesma marca repetida na linha só atualiza; EL não apaga marcas,
  ED 0/1/2 apagam as das linhas inteiras limpas; ED 3 apaga as do scrollback; RIS as da tela; região de
  rolagem/IL/DL/RI movem as marcas com a linha; resize leva as marcas da linha lógica para a primeira linha
  dela; a tela alternativa não tem marcas.
- **cwd**: caminho nativo (`file:///C:/Users/x` vira `C:\Users\x`); `OSC 9;<texto>` e os demais
  `OSC 9;1..12` nunca mudam a pasta.
- A tela mostrada é a ativa (principal ou alternativa).

## Semântica registrada nos goldens (xterm)

Pontos onde há mais de um comportamento possível e o que os casos fixam: wrap pendente só é limpo
por movimento de cursor (CUB, CR, CUP...); CUU/CUD param nas margens quando o cursor começa dentro
(ou acima/abaixo, respectivamente) da região; IL/DL fora da região são ignorados; só rolagem da região
de tela inteira alimenta o scrollback; `?1049` salva o cursor e limpa a tela alternativa ao entrar,
`?47` só troca, `?1047` limpa ao sair; sobrescrever metade de um caractere largo apaga a outra metade;
caractere largo na última coluna quebra para a linha seguinte; RIS não apaga scrollback nem título.
