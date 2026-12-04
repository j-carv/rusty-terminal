#!/usr/bin/env bash
# Screenshots of `rusty-prompt preview` inside the real Rusty window under Wine.
# Uso: scripts/demo/prompt-shots.sh [tema...]      (sem argumentos: todos os temas embutidos)
# Gera docs/screenshots/m14-prompt-<tema>.png (m14-prompt.png = o tema rusty).
# Precisa de rterm.exe e rusty-prompt.exe de release em target/x86_64-pc-windows-gnu/release.
# SCREENSHOT_DISPLAY escolhe o Xvfb (padrao 121); veja docs/ENVIRONMENT.md.
#
# Por que a janela e tao larga: o conhost do Wine 9 conta os bytes das sequencias de escape ao quebrar
# linhas (docs/ENVIRONMENT.md), e uma linha do preview tem ate ~650 bytes. A janela tem COLS colunas e a
# captura e recortada para as VIEW_COLS primeiras. Nada disso existe no codigo do terminal.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
OUT="$ROOT/docs/screenshots"
TARGET="$ROOT/target/x86_64-pc-windows-gnu/release"
EXE="${EXE:-$TARGET/rterm.exe}"
DEMO_DIR="$ROOT/target/demo"
COLS=700
VIEW_COLS=104
ROWS=${PROMPT_SHOT_ROWS:-32}
TAB_STRIP_PX=${TAB_STRIP_PX:-32}    # height of the tab strip drawn by the window
export SCREENSHOT_DISPLAY="${SCREENSHOT_DISPLAY:-121}"
export WINEDEBUG=-all
mkdir -p "$OUT" "$DEMO_DIR"

win() { winepath -w "$1" 2>/dev/null; }

themes=("$@")
[ ${#themes[@]} -gt 0 ] || themes=(rusty quiet full powerline minimal)

cargo build -p rusty-prompt --release --target x86_64-pc-windows-gnu >/dev/null 2>&1
rustc --edition 2021 --target x86_64-pc-windows-gnu -C opt-level=z -C panic=abort \
  "$ROOT/scripts/demo/prompt-play.rs" -o "$DEMO_DIR/prompt-play.exe"
[ -f "$EXE" ] || { echo "prompt-shots: $EXE nao existe (rode o build release do rterm)" >&2; exit 1; }

# A screen wide enough for the wide window (screenshot.sh reuses a running server on this display).
xvfb_pid=""
if [ ! -e "/tmp/.X11-unix/X$SCREENSHOT_DISPLAY" ]; then
  Xvfb ":$SCREENSHOT_DISPLAY" -screen 0 8400x900x24 >/dev/null 2>&1 &
  xvfb_pid=$!
  for _ in $(seq 50); do [ -e "/tmp/.X11-unix/X$SCREENSHOT_DISPLAY" ] && break; sleep 0.1; done
fi
trap '[ -n "$xvfb_pid" ] && kill "$xvfb_pid" 2>/dev/null || true' EXIT

# Roomy font; the cursor does not blink so the capture never lands on the blank phase.
FONT="${PROMPT_SHOT_FONT:-DejaVu Sans Mono}"
CFG="$DEMO_DIR/prompt-shot.conf"
printf '[font]\nfamily = "%s"\nsize = 12\n[window]\ncols = %s\nrows = %s\n[cursor]\nblink = false\n' "$FONT" "$COLS" "$ROWS" >"$CFG"

shots=()
for theme in "${themes[@]}"; do
  bat="$DEMO_DIR/prompt-$theme.cmd"
  # The inner cmd gets the console handles (<CON >CON 2>CON): under Wine 9 the child of a pseudo
  # console would otherwise keep the parent's std handles (BLOCKED.md). Harmless on real Windows.
  printf '@echo off\r\ncmd.exe /k "prompt $G & cd /d %s & %s 600 %s\\rusty-prompt.exe preview --theme %s --width 100" <CON >CON 2>CON\r\n' \
    "$(win "$TARGET")" "$(win "$DEMO_DIR/prompt-play.exe")" "$(win "$TARGET")" "$theme" >"$bat"
  raw="$DEMO_DIR/prompt-$theme-raw.png"
  EXE="$EXE" "$ROOT/scripts/screenshot.sh" "$raw" "${PROMPT_SHOT_SECS:-12}" -- --config "$(win "$CFG")" --cmd "cmd.exe /c $(win "$bat")" >/dev/null
  # The Xvfb background is pure black; the terminal's is not. Then keep the first VIEW_COLS columns.
  convert "$raw" -fuzz 2% -trim +repage "$DEMO_DIR/prompt-$theme-wide.png"
  width=$(identify -format '%w' "$DEMO_DIR/prompt-$theme-wide.png")
  # Drop the tab strip, keep the first VIEW_COLS columns, trim the empty rows and the unused width
  # (the trim colour is the terminal background in the top-left corner) and give it an even margin.
  convert "$DEMO_DIR/prompt-$theme-wide.png" -chop "0x$TAB_STRIP_PX" +repage \
    -crop "$((width * VIEW_COLS / COLS))x+0+0" +repage -fuzz 1% -trim +repage \
    -bordercolor "$(convert "$DEMO_DIR/prompt-$theme-wide.png" -format '%[pixel:p{4,60}]' info:)" -border 16x14 \
    "$OUT/m14-prompt-$theme.png"
  echo "prompt-shots: $OUT/m14-prompt-$theme.png"
  shots+=("$OUT/m14-prompt-$theme.png")
done

# The default theme is the headline image. The powerline theme needs Nerd Font glyphs, which the
# screenshot font lacks (boxes), so it is not merged into the headline.
[ -f "$OUT/m14-prompt-rusty.png" ] && cp "$OUT/m14-prompt-rusty.png" "$OUT/m14-prompt.png"
