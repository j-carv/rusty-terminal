#!/usr/bin/env bash
# Gera os arquivos de demonstracao (sequencias de escape cruas) usados nas capturas de tela do M3:
# `colors.txt` e `tui.txt`. Os arquivos gerados ficam versionados; rode este script apos editar.
#
# Limite do conhost do Wine 9 (ver docs/ENVIRONMENT.md): ele trata os bytes de escape como texto
# ao quebrar linhas e corta sequencias no meio quando uma linha passa da largura do pseudo
# console (120 colunas). Por isso nenhuma linha gerada tem mais de MAXLINE bytes; o final do
# script confere isso.
set -euo pipefail
export LC_ALL=C.UTF-8
cd "$(dirname "$0")"

E=$'\033'
MAXLINE=108
NL=$'\r\n'

# ---- colors.txt: linhas CRLF curtas ----
sgr_cells() { # imprime celulas com fundo: sgr_cells "<prefixo SGR sem ESC[ e m>" valores... (uma linha)
  local prefix=$1 v; shift
  for v in "$@"; do printf '%s[%s%sm   ' "$E" "$prefix" "$v"; done
  printf '%s[0m%s' "$E" "$NL"
}

colors() {
  printf '%s[1mrterm M3: cores e estilos%s[0m%s' "$E" "$E" "$NL"
  printf '16 cores, fg 30-37 / 90-97 e bg 40-47 / 100-107:%s' "$NL"
  for base in 30 90; do
    for i in 0 1 2 3 4 5 6 7; do printf '%s[%dm %02d ' "$E" $((base + i)) $((base + i)); done
    printf '%s[0m%s' "$E" "$NL"
  done
  for base in 40 100; do
    for i in 0 1 2 3 4 5 6 7; do printf '%s[%dm%4d ' "$E" $((base + i)) $((base + i)); done
    printf '%s[0m%s' "$E" "$NL"
  done

  printf '256 cores (cubo 6x6x6 e rampa de cinza), amostras:%s' "$NL"
  sgr_cells '48;5;' 16 52 88 124 160 196 202 208
  sgr_cells '48;5;' 22 28 34 40 46 82 118 154
  sgr_cells '48;5;' 17 18 19 20 21 27 33 39
  sgr_cells '48;5;' 232 236 240 244 248 250 253 255

  printf 'truecolor (gradiente 5x3 em RGB):%s' "$NL"
  for g in 40 140 240; do
    for r in 0 64 128 192 255; do printf '%s[48;2;%d;%d;%dm    ' "$E" "$r" "$g" $((255 - r)); done
    printf '%s[0m%s' "$E" "$NL"
  done

  printf '%s[1mnegrito%s[0m %s[2mfraco%s[0m %s[3mitalico%s[0m %s[1;3mnegrito+italico%s[0m %s[7minverso%s[0m%s' \
    "$E" "$E" "$E" "$E" "$E" "$E" "$E" "$E" "$E" "$E" "$NL"
  printf '%s[9mtachado%s[0m %s[8moculto%s[0m(oculto) %s[53msobrelinha%s[0m %s[1;33;44m amarelo sobre azul %s[0m%s' \
    "$E" "$E" "$E" "$E" "$E" "$E" "$E" "$E" "$NL"
  printf '%s[4msimples%s[0m %s[4:2mdupla%s[0m %s[4:3mondulada%s[0m %s[4:4mpontilhada%s[0m %s[4:5mtracejada%s[0m%s' \
    "$E" "$E" "$E" "$E" "$E" "$E" "$E" "$E" "$E" "$E" "$NL"
  printf '%s[4;58;2;255;80;80msublinhado vermelho%s[0m e %s[38;5;208;48;5;17m laranja sobre marinho %s[0m%s' \
    "$E" "$E" "$E" "$E" "$NL"

  printf 'CJK: 日本語のテキスト 中文字符 한국어   |日本|中文|한국| (2 colunas por ideograma)%s' "$NL"
  printf 'Emoji: 😀 🚀 🎉 ❤ 🇧🇷  Combinados: e\xcc\x81 n\xcc\x83 a\xcc\x88%s' "$NL"
  printf 'Caixa: ┌─┬─┐ │ │ │ ├─┼─┤ └─┴─┘   Blocos: ▀▄█▌▐░▒▓   Setas: ← ↑ → ↓ ⇒%s' "$NL"
}

# ---- tui.txt: operacoes de desenho absolutas, agrupadas em linhas CRLF. O arquivo tem menos linhas
# que a tela (30), senao o conhost do Wine rola o proprio buffer e reemite o conteudo. Cada operacao
# comeca com posicionamento absoluto, ja que o CRLF entre operacoes tambem move o cursor do terminal;
# o arquivo nao termina em CRLF para o cursor ficar onde o desenho o deixou. ----
cur=0
op() { # acumula operacoes numa linha ate MAXLINE bytes
  local s=$1
  if [ $((cur + ${#s})) -gt "$MAXLINE" ] && [ "$cur" -gt 0 ]; then printf '%s' "$NL"; cur=0; fi
  printf '%s' "$s"
  cur=$((cur + ${#s}))
}
flush() { if [ "$cur" -gt 0 ]; then printf '%s' "$NL"; cur=0; fi; }
repeat() { local n=$1 ch=$2 out=""; while [ "$n" -gt 0 ]; do out+=$ch; n=$((n - 1)); done; printf '%s' "$out"; }
at() { printf '%s[%d;%dH' "$E" "$1" "$2"; }

tui() {
  op "$E[?1049h$E[?25l$E[2J$E[H"
  op "$(at 1 1)$E[7m  rterm demo TUI                                  tela alternativa (?1049)        $E[0m"
  op "$(at 24 1)$E[48;5;24;38;5;231m q: sair   j/k: mover   Tab: painel   F1: ajuda                       $E[0m"
  box() { # top left height width title
    local t=$1 l=$2 hh=$3 ww=$4 title=$5 i
    op "$(at "$t" "$l")┌$(repeat $((ww - 2)) ─)┐$(at "$t" $((l + 2))) $title "
    for i in $(seq 1 $((hh - 2))); do op "$(at $((t + i)) "$l")│$E[$((l + ww - 1))G│"; done
    op "$(at $((t + hh - 1)) "$l")└$(repeat $((ww - 2)) ─)┘"
    }
  local top=3 left=3 h=12 w=44
  box $top $left $h $w Arquivos
  box $top 50 $h 48 Processos
  local names=(src/ tests/ scripts/ docs/ Cargo.toml PROGRESS.md README.md target/) i
  for i in "${!names[@]}"; do
    if [ "$i" -eq 2 ]; then
      op "$(at $((top + 1 + i)) $((left + 1)))$E[1;30;46m $(printf '%-41s' "${names[$i]}")$E[0m"
    elif [[ "${names[$i]}" == */ ]]; then
      op "$(at $((top + 1 + i)) $((left + 1)))$E[1;34m $(printf '%-41s' "${names[$i]}")$E[0m"
    else
      op "$(at $((top + 1 + i)) $((left + 1))) ${names[$i]}"
    fi
  done
  op "$(at $((top + 1)) 52)$E[1;4mPID    NOME          CPU$E[0m"
  local procs=("1042 rterm.exe" "2231 cmd.exe" "3310 conhost.exe" "4180 git.exe" "5522 cargo.exe")
  local load=(3 1 7 22 41) pid name l bar color
  for i in "${!procs[@]}"; do
    pid=${procs[$i]%% *} name=${procs[$i]#* } l=${load[$i]}
    bar=$(repeat $((l / 4 + 1)) █)
    color=32; [ "$l" -gt 20 ] && color=33; [ "$l" -gt 35 ] && color=31
    op "$(at $((top + 2 + i)) 52)$(printf '%-6s %-13s' "$pid" "$name")$E[${color}m$bar$E[0m"
    op "$(at $((top + 2 + i)) 90)$(printf '%2d%%' "$l")"
  done
  op "$(at $((top + h + 1)) 4)$E[1mUso de memoria$E[0m"
  local n
  for n in $(seq 0 5); do op "$(at $((top + h + 2)) $((4 + n * 10)))$E[48;2;$((20 + n * 40));$((200 - n * 30));60m          $E[0m"; done
  op "$(at $((top + h + 4)) 4)$E[2mfraco$E[0m $E[3mitalico$E[0m $E[9mtachado$E[0m $E[4:3mondulado$E[0m  CJK: 日本語  emoji: 🚀"
  op "$(at $((top + h + 6)) 4)> buscar: rterm$E[?25h$E[6 q"
}

colors >colors.txt
tui >tui.txt

# Confere o limite de linha (em caracteres) e que o tui.txt cabe na tela.
for f in colors.txt tui.txt; do
  longest=0
  while IFS= read -r line; do [ "${#line}" -gt "$longest" ] && longest=${#line}; done < <(tr '\r' '\n' <"$f")
  echo "gen: $f: $(wc -c <"$f") bytes, linha mais longa $longest caracteres"
  [ "$longest" -le 118 ] || { echo "gen: linha longa demais em $f" >&2; exit 1; }
done
lines=$(wc -l <tui.txt)
echo "gen: tui.txt tem $lines linhas"
[ "$lines" -le 27 ] || { echo "gen: tui.txt tem linhas demais" >&2; exit 1; }
