# Testes golden do grid

Cada caso é um par de arquivos com o mesmo nome base:

- `nome.in`: os bytes que o "programa" escreveria no terminal.
- `nome.out`: o snapshot esperado do grid depois de processar esses bytes.

O harness é `tests/golden.rs`: ele percorre este diretório, alimenta cada `.in` no
parser/handler de `rterm::core` e compara o grid com o `.out`. Um bug corrigido vira um
caso novo aqui. Sem casos, o teste passa trivialmente (estado do M0; o M2 completa o harness).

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

## Formato dos arquivos `.out` (definição provisória, o M2 fecha)

Texto UTF-8, uma linha de cabeçalho seguida do conteúdo do grid:

```text
size COLSxROWS
cursor ROW,COL            (0-based; sufixo " pending-wrap" quando o wrap está pendente)
modes ...                 (opcional: alt-screen, origin, ... só os que diferem do padrão)
--- text
<ROWS linhas de texto, sem espaços à direita>
--- attrs
<apenas as células com atributo não padrão, ex.: "r0 c0..2 fg=1 bold">
```

O M2 define o conjunto exato de campos ao implementar o snapshot. Enquanto o formato não
estiver implementado, o harness só exige que cada `.in` tenha um `.out` correspondente.
Para os tamanhos padrão, o `.in` pode começar com uma linha de comentário `# size 80x24`.
