#!/usr/bin/env bash
# Gera docs/screenshots/ui-fallback.png: uma sessao em ingles (prompt com `❯ ⇡ ⇣ ✓ ✗`, `ls -l` com
# nomes em CJK, alguns simbolos) numa fonte primaria que nao tem esses glifos. Todos saem de fontes
# de fallback pedidas sob demanda (Xvfb + Wine; ver docs/ENVIRONMENT.md).
# Fonte primaria: Liberation Mono (nao tem CJK nem os simbolos); lista [font] fallback: DejaVu Sans
# Mono (simbolos), IPAGothic (kana e kanji) e WenQuanYi Zen Hei Mono (hangul). No Windows real a
# cadeia embutida (Segoe UI Symbol, Yu Gothic UI...) faz o mesmo sem configuracao.
# Uso: fallback-shots.sh   (SCREENSHOT_DISPLAY escolhe o display do Xvfb; padrao 117)
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
DEMO="$ROOT/scripts/demo"
OUT="$ROOT/docs/screenshots"
EXE="${EXE:-$ROOT/target/x86_64-pc-windows-gnu/release/rterm.exe}"
DISPLAY_NUM="${SCREENSHOT_DISPLAY:-117}"
WORK="$ROOT/target/demo"
# shellcheck source=../lib.sh
. "$ROOT/scripts/lib.sh"
mkdir -p "$OUT" "$WORK"
ensure_wineprefix
export WINEDEBUG=-all

rustc --edition 2021 --target x86_64-pc-windows-gnu -C opt-level=z -C panic=abort \
  "$DEMO/play.rs" -o "$WORK/play.exe" 2>/dev/null
win() { winepath -w "$1" 2>/dev/null; }

E=$'\033'
G="${E}[32m" R="${E}[31m" Y="${E}[33m" B="${E}[1;34m" C="${E}[36m" D="${E}[90m" Z="${E}[0m"
# Two-line prompt in the style of the popular shell prompts: path, branch with ahead/behind and
# status marks, then the arrow.
prompt() { # status-mark-colour
  printf '%s~/projects/rusty%s on %smain%s %s⇡2 ⇣1%s %s!3 ?1%s\r\n%s❯%s ' "$C" "$Z" "$B" "$Z" "$G" "$Z" "$Y" "$Z" "$1" "$Z"
}

session() {
  printf "${E}]0;rusty${E}\\\\"
  prompt "$G"; printf 'ls -l\r\n'
  printf 'total 44\r\n'
  printf 'drwxr-xr-x 2 dev dev 4096 Nov  2 09:14 %sdocs%s\r\n' "$B" "$Z"
  printf 'drwxr-xr-x 2 dev dev 4096 Nov  2 09:14 %s文档%s\r\n' "$B" "$Z"
  printf 'drwxr-xr-x 2 dev dev 4096 Nov  1 18:41 %sダウンロード%s\r\n' "$B" "$Z"
  printf 'drwxr-xr-x 4 dev dev 4096 Oct 30 14:08 %ssrc%s\r\n' "$B" "$Z"
  printf -- '-rw-r--r-- 1 dev dev 1322 Nov  2 09:14 Cargo.toml\r\n'
  printf -- '-rw-r--r-- 1 dev dev  612 Oct 30 14:08 README.md\r\n'
  printf -- '-rw-r--r-- 1 dev dev 8841 Oct 29 11:20 日本語のメモ.txt\r\n'
  printf -- '-rw-r--r-- 1 dev dev 3120 Oct 27 08:31 项目计划.md\r\n'
  printf -- '-rw-r--r-- 1 dev dev  955 Oct 26 16:02 사진목록.md\r\n'
  prompt "$G"; printf 'cargo test\r\n'
  printf '   %sCompiling%s rterm v0.1.0 (~/projects/rusty)\r\n' "${E}[1;32m" "$Z"
  printf '    %sFinished%s `test` profile [unoptimized + debuginfo] target(s) in 4.21s\r\n' "${E}[1;32m" "$Z"
  printf '%s✓%s render::draws_text_and_cursor_into_a_dib\r\n' "$G" "$Z"
  printf '%s✓%s render::scrolled_back_view_draws_the_scrollback\r\n' "$G" "$Z"
  printf '%s✗%s render::wide_cells_keep_their_width\r\n' "$R" "$Z"
  printf '%s★%s 2 passed   %s≡%s 3 total   %s●%s 1 failed   %s→%s rerun\r\n' "$Y" "$Z" "$D" "$Z" "$R" "$Z" "$D" "$Z"
  prompt "$R"
}

session >"$WORK/fallback-session.txt"
cat >"$WORK/fallback.conf" <<'EOF'
[font]
family = "Liberation Mono"
fallback = "DejaVu Sans Mono, IPAGothic, WenQuanYi Zen Hei Mono"
size = 12
[window]
cols = 86
rows = 25
[colors]
theme = "rusty-dark"
[cursor]
blink = false
EOF

xvfb_pid=""
trap '[ -n "$xvfb_pid" ] && kill "$xvfb_pid" 2>/dev/null || true' EXIT
if [ ! -e "/tmp/.X11-unix/X$DISPLAY_NUM" ]; then
  Xvfb ":$DISPLAY_NUM" -screen 0 1280x800x24 >/dev/null 2>&1 &
  xvfb_pid=$!
  for _ in $(seq 50); do [ -e "/tmp/.X11-unix/X$DISPLAY_NUM" ] && break; sleep 0.1; done
fi
export DISPLAY=":$DISPLAY_NUM"
wineserver -p300 2>/dev/null || true

raw="$WORK/ui-fallback-raw.png"
EXE="$EXE" SCREENSHOT_DISPLAY="$DISPLAY_NUM" "$ROOT/scripts/screenshot.sh" "$raw" 8 -- \
  --config "$(win "$WORK/fallback.conf")" \
  --cmd "$(win "$WORK/play.exe") $(win "$WORK/fallback-session.txt") 40 60" >/dev/null
# Crop to the window (the Xvfb background is pure black; the window never is).
convert "$raw" -fuzz 1% -trim +repage "$OUT/ui-fallback.png"
echo "fallback-shots: $OUT/ui-fallback.png"
