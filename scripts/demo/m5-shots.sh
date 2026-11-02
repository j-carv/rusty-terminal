#!/usr/bin/env bash
# Gera as capturas de tela do M5 em docs/screenshots/m5-*.png (Xvfb + Wine; ver docs/ENVIRONMENT.md).
#   m5-selection.png  seleção arrastada com o mouse sobre texto colorido (linhas inteiras e parciais)
#   m5-word.png       duplo clique: a palavra sob o ponteiro fica selecionada
# O texto sai de play.exe (como no M3) e as mensagens de mouse são postadas na janela por poke.exe,
# então nada depende de ponteiro real. As coordenadas usam a célula medida sob o Wine com a fonte
# de reserva (10 x 18 px) e a margem de 4 px: pixel = 4 + coluna * 10 + 5, 4 + linha * 18 + 9.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
DEMO="$ROOT/scripts/demo"
OUT="$ROOT/docs/screenshots"
EXE="${EXE:-$ROOT/target/x86_64-pc-windows-gnu/release/rterm.exe}"
DISPLAY_NUM="${SCREENSHOT_DISPLAY:-116}"
mkdir -p "$OUT" "$ROOT/target/demo"
export WINEDEBUG=-all

rustc --edition 2021 --target x86_64-pc-windows-gnu -C opt-level=z -C panic=abort \
  "$DEMO/play.rs" -o "$ROOT/target/demo/play.exe" 2>/dev/null
rustc --edition 2021 --target x86_64-pc-windows-gnu -C opt-level=z -C panic=abort \
  "$DEMO/poke.rs" -o "$ROOT/target/demo/poke.exe" 2>/dev/null
win() { winepath -w "$1" 2>/dev/null; }

# Texto da demonstração (linhas curtas, CRLF; ver o limite do conhost do Wine em gen.sh).
E=$'\033'
{
  printf '%s[1mrterm M5: mouse, selecao e clipboard%s[0m\r\n' "$E" "$E"
  printf '\r\n'
  printf '%s[32m$%s[0m git status\r\n' "$E" "$E"
  printf 'On branch main\r\n'
  printf 'Changes not staged for commit:\r\n'
  printf '        %s[31mmodified:   src/platform/window.rs%s[0m\r\n' "$E" "$E"
  printf '        %s[31mmodified:   src/platform/render.rs%s[0m\r\n' "$E" "$E"
  printf 'Untracked files:\r\n'
  printf '        %s[31msrc/platform/mouse.rs%s[0m\r\n' "$E" "$E"
  printf '        %s[31msrc/platform/clipboard.rs%s[0m\r\n' "$E" "$E"
  printf '\r\n'
  printf 'Arraste para selecionar, duplo clique escolhe a palavra,\r\n'
  printf 'triplo clique a linha e Alt+arrastar um bloco.\r\n'
} >"$ROOT/target/demo/m5.txt"
printf '[cursor]\nblink = false\n' >"$ROOT/target/demo/plain.conf"

xvfb_pid=""
trap '[ -n "$xvfb_pid" ] && kill "$xvfb_pid" 2>/dev/null || true' EXIT
if [ ! -e "/tmp/.X11-unix/X$DISPLAY_NUM" ]; then
  Xvfb ":$DISPLAY_NUM" -screen 0 1280x800x24 >/dev/null 2>&1 &
  xvfb_pid=$!
  for _ in $(seq 50); do [ -e "/tmp/.X11-unix/X$DISPLAY_NUM" ] && break; sleep 0.1; done
fi
export DISPLAY=":$DISPLAY_NUM"
# O primeiro processo Wine demora a subir o wineserver; um persistente evita perder a janela.
wineserver -p300 2>/dev/null || true

shot() { # nome -- argumentos do poke (depois da espera)
  local name=$1; shift
  local raw="$ROOT/target/demo/$name-raw.png"
  # O poke espera a janela, deixa o texto terminar (4 s) e posta o mouse; a captura vem depois.
  wine "$ROOT/target/demo/poke.exe" 4000 "$@" >/dev/null 2>&1 &
  local poke=$!
  EXE="$EXE" SCREENSHOT_DISPLAY="$DISPLAY_NUM" "$ROOT/scripts/screenshot.sh" "$raw" 8 -- \
    --config "$(win "$ROOT/target/demo/plain.conf")" \
    --cmd "$(win "$ROOT/target/demo/play.exe") $(win "$ROOT/target/demo/m5.txt") 40 60" >/dev/null
  kill "$poke" 2>/dev/null || true
  convert "$raw" -fuzz 2% -trim +repage "$OUT/$name.png"
  echo "m5-shots: $OUT/$name.png"
}

px() { echo $((4 + $1 * 10 + 5)); }  # coluna -> x
py() { echo $((4 + $1 * 18 + 9)); }  # linha -> y

# Da linha 4 (coluna 14) ate a linha 8 (coluna 20): trechos parciais e linhas inteiras.
shot m5-selection drag "$(px 14)" "$(py 4)" "$(px 20)" "$(py 8)"
# Duplo clique sobre "window.rs" (linha 5, coluna 35).
shot m5-word click "$(px 37)" "$(py 5)" 2
