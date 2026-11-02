#!/usr/bin/env bash
# Generates the search screenshots in docs/screenshots/ (Xvfb + Wine; see docs/ENVIRONMENT.md).
#   ui-search.png        a release build log with twelve warnings; the box is open on "warning",
#                        the third match is the current one (accent), the others are tinted
#   ui-search-light.png  the same session in Rusty Light
#   ui-search-scroll.png a longer log scrolled back to a match: the scrollbar shows its ticks
# The session is a plain terminal file played by play.exe; no caption, tip or banner is drawn by
# Rusty. The keys come from poke.exe, which posts key and character messages to the real window
# (F2 is bound to `search` in the demo config, so no modifier state is needed).
# Usage: ui-search.sh [name ...]   (no argument makes every shot)
set -euo pipefail
ONLY="${*:-}"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
DEMO="$ROOT/scripts/demo"
OUT="$ROOT/docs/screenshots"
EXE="${EXE:-$ROOT/target/x86_64-pc-windows-gnu/release/rterm.exe}"
DISPLAY_NUM="${SCREENSHOT_DISPLAY:-116}"
WORK="$ROOT/target/demo"
# shellcheck source=../lib.sh
. "$ROOT/scripts/lib.sh"
mkdir -p "$OUT" "$WORK"
ensure_wineprefix
export WINEDEBUG=-all

for tool in play poke; do
  rustc --edition 2021 --target x86_64-pc-windows-gnu -C opt-level=z -C panic=abort \
    "$DEMO/$tool.rs" -o "$WORK/$tool.exe" 2>/dev/null
done
win() { winepath -w "$1" 2>/dev/null; }

E=$'\033'
PS="${E}[1;32mPS${E}[0m ${E}[36mC:\\Users\\dev\\rusty${E}[0m${E}[90m>${E}[0m "
title() { printf '%s]0;%s%s\\' "$E" "$1" "$E"; }

# A release build with `--message-format short`-style warnings: one line per warning.
build_log() { # lines of "Compiling" before the warnings
  title "cargo build"
  printf '%scargo build --release\r\n' "$PS"
  local crates=(proc-macro2 unicode-ident quote syn serde_derive serde itoa ryu serde_json \
    memchr regex-syntax aho-corasick regex clap_lex clap_builder clap termcolor anyhow tracing \
    crossbeam-utils smallvec parking_lot tokio rterm-core)
  local c n=0
  for c in "${crates[@]}"; do
    n=$((n + 1))
    [ "$n" -le "$1" ] || break
    printf '%s   Compiling%s %s v0.%d.%d\r\n' "${E}[1;32m" "${E}[0m" "$c" $((n % 7 + 1)) $((n * 3 % 11))
  done
  printf '%s   Compiling%s rterm v0.1.0 (C:\\Users\\dev\\rusty)\r\n' "${E}[1;32m" "${E}[0m"
  local w path msg
  for w in \
    'src\core\layout.rs:412:9|unused variable: `gap`|unused_variables' \
    'src\core\layout.rs:588:17|unused variable: `min`|unused_variables' \
    'src\core\grid.rs:1204:13|unused variable: `dirty`|unused_variables' \
    'src\core\vt\parser.rs:331:5|unused import: `std::fmt`|unused_imports' \
    'src\platform\window.rs:702:22|unused variable: `outer`|unused_variables' \
    'src\platform\window\tabs.rs:96:9|field `created` is never read|dead_code' \
    'src\platform\window\panes.rs:241:12|method `visible_ids` is never used|dead_code' \
    'src\platform\render.rs:520:8|function `snap_edge` is never used|dead_code' \
    'src\platform\keyboard.rs:88:5|unreachable pattern|unreachable_patterns' \
    'src\platform\shell.rs:640:19|unused `Result` that must be used|unused_must_use'; do
    IFS='|' read -r path msg _ <<<"$w"
    printf '%s%s: %swarning%s: %s\r\n' "${E}[1m" "$path" "${E}[1;33m" "${E}[0m" "$msg"
  done
  printf '%swarning%s: `rterm` (lib) generated 10 warnings\r\n' "${E}[1;33m" "${E}[0m"
  printf '%s    Finished%s `release` profile [optimized] target(s) in 41.18s\r\n' "${E}[1;32m" "${E}[0m"
  printf '%s' "$PS"
}

# A long log (about 140 lines) so most matches live in the scrollback.
long_log() {
  title "cargo test"
  printf '%scargo test --message-format short\r\n' "$PS"
  local i
  for i in $(seq 1 12); do
    printf '%s   Compiling%s crate-%02d v0.%d.1\r\n' "${E}[1;32m" "${E}[0m" "$i" $((i % 5 + 1))
  done
  for i in $(seq 1 110); do
    case $((i % 9)) in
      4) printf '%ssrc\\core\\module_%02d.rs:%d:%d: %swarning%s: unused variable: `tmp%d` [unused_variables]\r\n' \
        "${E}[1m" $((i % 17)) $((i * 7 % 400 + 10)) $((i % 20 + 4)) "${E}[1;33m" "${E}[0m" "$i" ;;
      *) printf 'test core::module_%02d::case_%03d ... %sok%s\r\n' $((i % 17)) "$i" "${E}[32m" "${E}[0m" ;;
    esac
  done
  printf '\r\ntest result: %sok%s. 110 passed; 0 failed\r\n\r\n' "${E}[32m" "${E}[0m"
  printf '%s' "$PS"
}

build_log 9 >"$WORK/search-build.txt"
long_log >"$WORK/search-long.txt"

# DejaVu Sans Mono stands in for Cascadia, which this container does not have.
conf() { # theme
  printf '[font]\nfamily = "DejaVu Sans Mono"\nsize = 11\n[window]\ncols = 104\nrows = 28\n[colors]\ntheme = "%s"\n[cursor]\nblink = false\n[keys]\nf2 = search\n' "$1" \
    >"$WORK/ui-search-$1.conf"
}
conf rusty-dark
conf rusty-light

xvfb_pid=""
trap '[ -n "$xvfb_pid" ] && kill "$xvfb_pid" 2>/dev/null || true' EXIT
if [ ! -e "/tmp/.X11-unix/X$DISPLAY_NUM" ]; then
  Xvfb ":$DISPLAY_NUM" -screen 0 1280x800x24 >/dev/null 2>&1 &
  xvfb_pid=$!
  for _ in $(seq 50); do [ -e "/tmp/.X11-unix/X$DISPLAY_NUM" ] && break; sleep 0.1; done
fi
export DISPLAY=":$DISPLAY_NUM"
wineserver -p300 2>/dev/null || true

shot() { # name theme file keys
  local name=$1 theme=$2 file=$3 keys=$4
  if [ -n "$ONLY" ] && [[ " $ONLY " != *" $name "* ]]; then return; fi
  local raw="$WORK/$name-raw.png"
  wine "$WORK/poke.exe" 0 park 1200 760 >/dev/null 2>&1
  wine "$WORK/poke.exe" 8000 seq "$keys" >/dev/null 2>&1 &
  local poke=$!
  EXE="$EXE" SCREENSHOT_DISPLAY="$DISPLAY_NUM" "$ROOT/scripts/screenshot.sh" "$raw" 12 -- \
    --config "$(win "$WORK/ui-search-$theme.conf")" \
    --cmd "$(printf '%s %s 40 60 vt' "$(win "$WORK/play.exe")" "$(win "$WORK/$file")")" >/dev/null
  kill "$poke" 2>/dev/null || true
  # Crop to the window (the Xvfb background is pure black; the window never is).
  convert "$raw" -fuzz 1% -trim +repage "$OUT/$name.png"
  echo "ui-search: $OUT/$name.png"
}

# F2 opens the box, the text is typed, Enter walks to the third match (the first Enter wraps).
KEYS="key 113;wait 300;type warning;wait 300;key 13;key 13;key 13"
shot ui-search rusty-dark search-build.txt "$KEYS"
shot ui-search-light rusty-light search-build.txt "$KEYS"
shot ui-search-scroll rusty-dark search-long.txt "key 113;wait 300;type warning;wait 300;key 13;key 13;key 13;key 13;key 13"
