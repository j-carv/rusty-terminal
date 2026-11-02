#!/usr/bin/env bash
# Gera as capturas de tela do M3 em docs/screenshots/m3-*.png (Xvfb + Wine; ver docs/ENVIRONMENT.md).
#   m3-dir.png     cmd.exe com `dir` + `echo` e o prompt (dir.cmd)
#   m3-colors.png  cores, estilos, CJK e emoji (colors.txt via play.exe)
#   m3-tui.png     TUI em tela alternativa com posicionamento de cursor (tui.txt via play.exe)
#   m3-offscreen.png  o mesmo da TUI pelo modo `--screenshot` (BMP -> PNG com ImageMagick)
#   m4-keyecho.png       keyecho (scripts/demo/keyecho.rs) mostrando as teclas injetadas na janela com SendInput
#   m4-cmd-history.png   cmd.exe com comandos digitados e historico recuperado com a seta para cima
# As capturas do M4 usam scripts/demo/keyecho.sh (prefixo Wine proprio, display SCREENSHOT_DISPLAY).
# O filho de um pseudo console no Wine 9 herda os handles do pai (BLOCKED.md); por isso as demos
# usam `<CON >CON 2>CON` (dir.cmd) ou escrevem em CONOUT$ (play.exe). Nada disso existe no codigo
# do terminal.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
DEMO="$ROOT/scripts/demo"
OUT="$ROOT/docs/screenshots"
EXE="${EXE:-$ROOT/target/x86_64-pc-windows-gnu/release/rterm.exe}"
# shellcheck source=../lib.sh
. "$ROOT/scripts/lib.sh"
mkdir -p "$OUT" "$ROOT/target/demo"
# Prefixo Wine do checkout (lib.sh), o mesmo de screenshot.sh e keyecho.sh.
ensure_wineprefix

win() { WINEDEBUG=-all winepath -w "$1" 2>/dev/null; }

# Uso: shots.sh [m3|m4]  (sem argumento gera tudo)
only=${1:-all}

m3_shots() {
  # Ajudante de reproducao.
  rustc --edition 2021 --target x86_64-pc-windows-gnu -C opt-level=z -C panic=abort \
    "$DEMO/play.rs" -o "$ROOT/target/demo/play.exe" 2>/dev/null
  PLAY=$(WINEDEBUG=-all winepath -w "$ROOT/target/demo/play.exe" 2>/dev/null)

  shot() { # nome segundos config(ou "") -- args do rterm
    local name=$1 secs=$2 cfg=$3; shift 3
    local raw="$ROOT/target/demo/$name-raw.png"
    local extra=()
    [ -n "$cfg" ] && extra=(--config "$(win "$cfg")")
    EXE="$EXE" "$ROOT/scripts/screenshot.sh" "$raw" "$secs" -- "${extra[@]}" "$@" >/dev/null
    # Recorta a area da janela (o fundo do Xvfb e preto puro; o do terminal nao).
    convert "$raw" -fuzz 2% -trim +repage "$OUT/$name.png"
    echo "shots: $OUT/$name.png"
  }

  # Fonte com CJK para as capturas com ideogramas: no Wine so ha fontes assim se o sistema as tem.
  # O cursor fica sem piscar para a captura nao cair na fase apagada.
  CFG="$ROOT/target/demo/demo.conf"
  printf '[font]\nfamily = "WenQuanYi Zen Hei Mono"\nsize = 11\n[cursor]\nblink = false\n' >"$CFG"
  CFG_PLAIN="$ROOT/target/demo/plain.conf"
  printf '[cursor]\nblink = false\n' >"$CFG_PLAIN"

  shot m3-dir 5 "$CFG_PLAIN" --cmd "cmd.exe /c $(win "$DEMO/dir.cmd")"
  shot m3-colors 7 "$CFG" --cmd "$PLAY $(win "$DEMO/colors.txt") 40 60"
  shot m3-tui 7 "$CFG" --cmd "$PLAY $(win "$DEMO/tui.txt") 40 60"

  # Modo --screenshot (offscreen, sem janela) com a mesma TUI.
  WINEDEBUG=-all wine "$EXE" --config "$(win "$CFG")" --screenshot "$(win "$ROOT/target/demo/offscreen.bmp")" \
    --timeout-ms 20000 --cmd "$PLAY $(win "$DEMO/tui.txt") 40 0" >/dev/null 2>&1
  convert "$ROOT/target/demo/offscreen.bmp" "$OUT/m3-offscreen.png"
  echo "shots: $OUT/m3-offscreen.png"
}

m4_shots() {
  # M4: teclas injetadas com SendInput na janela real (ver keyecho.sh, keyinject.rs).
  export CHECK_DISPLAY="${SCREENSHOT_DISPLAY:-99}"
  RTERM_KEYECHO_EVENTS=0 EXE="$EXE" "$DEMO/keyecho.sh" "$DEMO/keys-shot.txt" "$ROOT/target/demo/keys-shot.result" \
    "$OUT/m4-keyecho.png" >/dev/null
  echo "shots: $OUT/m4-keyecho.png"
  KEYECHO_CHILD="cmd.exe /c $(win "$DEMO/history.cmd")" EXE="$EXE" "$DEMO/keyecho.sh" "$DEMO/keys-history.txt" \
    "$ROOT/target/demo/keys-history.result" "$OUT/m4-cmd-history.png" >/dev/null
  echo "shots: $OUT/m4-cmd-history.png"
}

[ "$only" = m4 ] || m3_shots
[ "$only" = m3 ] || m4_shots
