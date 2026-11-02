#!/usr/bin/env bash
# Generates the split-pane screenshots in docs/screenshots/ (Xvfb + Wine; see docs/ENVIRONMENT.md).
#   ui-splits.png        one tab, three panes: a source listing on the left, a test run on the top
#                        right and a git log below it (the log pane has the focus)
#   ui-splits-drag.png   the vertical divider being dragged to the right
#   ui-splits-light.png  the same tab in Rusty Light
# Every pane is its own session: `rterm --cmd` and `--split` start one `play.exe <file>` per pane,
# and each file is a plain terminal session. No caption, tip or banner is drawn by Rusty. The drag
# comes from poke.exe, which posts the mouse messages to the real window.
# Usage: ui-splits.sh [name ...]   (no argument makes every shot)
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

# A source listing, `bat` style, with a light touch of syntax colour.
pane_source() {
  title "layout.rs"
  printf '%sbat src/core/layout.rs -r 351:367\r\n' "$PS"
  local rule
  rule=$(printf '─%.0s' $(seq 50))
  printf '%s─────┬%s%s\r\n' "${E}[90m" "$rule" "${E}[0m"
  printf '%s     │%s File: %ssrc/core/layout.rs%s\r\n' "${E}[90m" "${E}[0m" "${E}[1m" "${E}[0m"
  printf '%s─────┼%s%s\r\n' "${E}[90m" "$rule" "${E}[0m"
  local n=350 line
  while IFS= read -r line; do
    n=$((n + 1))
    line=$(printf '%s' "$line" | sed \
      -e "s#\(//[/!]*.*\)#${E}[90m\1${E}[0m#" \
      -e "s#\b\(pub\|fn\|let\|match\|if\|return\|self\|mut\|else\)\b#${E}[35m\1${E}[0m#g" \
      -e "s#\b\(Option\|PaneId\|Dir\|None\|Some\|Rect\|bool\|u32\)\b#${E}[33m\1${E}[0m#g" \
      -e "s#\b\(focus_at\|active_mut\|placement\|contains\|find\|iter\)\b\(\s*(\)#${E}[34m\1${E}[0m\2#g" \
      -e "s#\b\(true\|false\)\b#${E}[33m\1${E}[0m#g")
    printf '%s%4d │%s %s\r\n' "${E}[90m" "$n" "${E}[0m" "$line"
  done <<'SRC'
/// Focuses the pane under the point (x, y).
pub fn focus_at(&mut self, x: u32, y: u32) -> bool {
    let Some(tab) = self.active_mut() else {
        return false;
    };
    let hit = tab
        .placement()
        .iter()
        .find(|(_, r)| r.contains(x, y));
    match hit {
        Some((id, _)) => {
            tab.focused = *id;
            true
        }
        None => false,
    }
}
SRC
  printf '%s─────┴%s%s\r\n' "${E}[90m" "$rule" "${E}[0m"
  printf '%s' "$PS"
}

pane_tests() {
  title "cargo test"
  printf '%scargo test layout\r\n' "$PS"
  printf '   %sCompiling%s rterm v0.1.0 (C:\\Users\\dev\\rusty)\r\n' "${E}[1;32m" "${E}[0m"
  printf '    %sFinished%s `test` profile in 3.27s\r\n' "${E}[1;32m" "${E}[0m"
  printf '     %sRunning%s unittests src\\lib.rs\r\n\r\n' "${E}[1;32m" "${E}[0m"
  printf 'running 44 tests\r\n'
  local t
  for t in closing_the_last_pane focus_by_id_only_reaches \
    keyboard_resize_keeps_minimum zoom_shows_focused_pane \
    layout_of_places_background drag_works_on_nested; do
    printf 'test core::layout::%s ... %sok%s\r\n' "$t" "${E}[32m" "${E}[0m"
  done
  printf '\r\ntest result: %sok%s. 44 passed; 0 failed\r\n\r\n' "${E}[32m" "${E}[0m"
  printf '%s' "$PS"
}

pane_log() {
  title "git log"
  printf '%sgit log --oneline --graph -n 8\r\n' "$PS"
  local g="${E}[31m*${E}[0m" h
  h() { printf '%s %s%s%s %s\r\n' "$g" "${E}[33m" "$1" "${E}[0m" "$2"; }
  printf '%s %s3f9a2c1%s %s(%sHEAD -> main%s%s)%s Zoom a pane to fill the tab\r\n' \
    "$g" "${E}[33m" "${E}[0m" "${E}[33m" "${E}[1;36m" "${E}[0m" "${E}[33m" "${E}[0m"
  h b81e7d0 "Drag dividers with the mouse"
  h 54c0e9a "Focus the pane under the pointer"
  h d27f3b6 "Keep every pane reading its PTY"
  h 9a6e150 "Resize panes from the keyboard"
  h 1c4d8f2 "Start a split in the same folder"
  h e03b7a9 "Give each pane its own selection"
  h 7f5a2d4 "Add the split tree"
  printf '%s' "$PS"
}

pane_source >"$WORK/pane-source.txt"
pane_tests >"$WORK/pane-tests.txt"
pane_log >"$WORK/pane-log.txt"

# DejaVu Sans Mono stands in for Cascadia, which this container does not have.
conf() { # theme
  printf '[font]\nfamily = "DejaVu Sans Mono"\nsize = 11\n[window]\ncols = 128\nrows = 30\n[colors]\ntheme = "%s"\n[cursor]\nblink = false\n' "$1" \
    >"$WORK/ui-splits-$1.conf"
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

# play <file>: one pane running play.exe on a file.
play() { printf '%s %s 40 60 vt' "$(win "$WORK/play.exe")" "$(win "$WORK/$1")"; }

shot() { # name theme [poke args...]
  local name=$1 theme=$2
  shift 2
  if [ -n "$ONLY" ] && [[ " $ONLY " != *" $name "* ]]; then return; fi
  local raw="$WORK/$name-raw.png"
  wine "$WORK/poke.exe" 0 park 1200 760 >/dev/null 2>&1
  local pokes=() command
  for command in "$@"; do
    # shellcheck disable=SC2086  # a poke command is a few words
    wine "$WORK/poke.exe" 9000 $command >/dev/null 2>&1 &
    pokes+=($!)
  done
  EXE="$EXE" SCREENSHOT_DISPLAY="$DISPLAY_NUM" "$ROOT/scripts/screenshot.sh" "$raw" 12 -- \
    --config "$(win "$WORK/ui-splits-$theme.conf")" --cmd "$(play pane-source.txt)" \
    --split "right=$(play pane-tests.txt)" --split "down=$(play pane-log.txt)" >/dev/null
  for poke in ${pokes[@]+"${pokes[@]}"}; do kill "$poke" 2>/dev/null || true; done
  # Crop to the window (the Xvfb background is pure black; the window never is).
  convert "$raw" -fuzz 1% -trim +repage "$OUT/$name.png"
  echo "ui-splits: $OUT/$name.png"
}

shot ui-splits rusty-dark
shot ui-splits-drag rusty-dark "splitdrag 500 300 54"
shot ui-splits-light rusty-light
