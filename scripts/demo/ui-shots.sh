#!/usr/bin/env bash
# Generates the UI screenshots in docs/screenshots/ui-*.png (Xvfb + Wine; see docs/ENVIRONMENT.md).
#   ui-chrome.png       the whole window: title strip (tab, "+", caption buttons) over a realistic session
#   ui-hover-close.png  the close button under the pointer
#   ui-scrollbar.png    scrolled back, with the overlay scrollbar
#   ui-scrollbar-hover.png  the same with the pointer over the right edge (wider, stronger thumb)
#   ui-light.png        the Rusty Light theme
#   ui-forged-icon.png  the forged icon (`[window] icon = forged`)
# The terminal content is a plain session (prompt, git, listing, build log) written by play.exe line
# by line (the Wine 9 console host mangles a whole file written at once; see enviroment notes in
# docs/ENVIRONMENT.md). Pointer states come from poke.exe: it moves the real pointer over the window
# and posts the matching messages, so nothing depends on a human.
# Usage: ui-shots.sh [name ...]   (no argument makes every shot)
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

# A short, clean session: git status, a directory listing and a build.
session() {
  printf "${E}]0;PowerShell${E}\\\\"
  printf '%sgit status\r\n' "$PS"
  printf 'On branch main\r\n'
  printf "Your branch is ahead of 'origin/main' by 2 commits.\r\n"
  printf '\r\n'
  printf 'Changes not staged for commit:\r\n'
  printf '        %smodified:   src/platform/render.rs%s\r\n' "${E}[31m" "${E}[0m"
  printf '        %smodified:   src/platform/window.rs%s\r\n' "${E}[31m" "${E}[0m"
  printf '\r\n'
  printf 'Untracked files:\r\n'
  printf '        %ssrc/platform/spawn.rs%s\r\n' "${E}[31m" "${E}[0m"
  printf '\r\n'
  printf '%sls\r\n' "$PS"
  printf '\r\n'
  printf '    Directory: C:\\Users\\dev\\rusty\r\n'
  printf '\r\n'
  printf 'Mode                 LastWriteTime         Length Name\r\n'
  printf -- '----                 -------------         ------ ----\r\n'
  for d in docs scripts src tests; do
    printf 'd-----         11/02/2026   9:14 AM                %s%s%s\r\n' "${E}[1;34m" "$d" "${E}[0m"
  done
  printf -- '-a----         11/02/2026   9:14 AM           1322 Cargo.toml\r\n'
  printf -- '-a----         11/01/2026   6:41 PM          18304 Cargo.lock\r\n'
  printf -- '-a----         10/30/2026   2:08 PM            612 README.md\r\n'
  printf '\r\n'
  printf '%scargo build --release\r\n' "$PS"
  printf '   %sCompiling%s rterm v0.1.0 (C:\\Users\\dev\\rusty)\r\n' "${E}[1;32m" "${E}[0m"
  printf '    %sFinished%s `release` profile [optimized] target(s) in 14.82s\r\n' "${E}[1;32m" "${E}[0m"
  printf '%s' "$PS"
}

# A long git log followed by a build, so there is scrollback to scroll through.
long_session() {
  printf "${E}]0;PowerShell${E}\\\\"
  printf '%sgit log --oneline -n 24\r\n' "$PS"
  local n=0 msg
  for msg in \
    "Add overlay scrollbar with hover and drag" "Draw caption buttons with Segoe Fluent glyphs" \
    "Center the grid inside the padded body" "Track hover with TrackMouseEvent, no timers" \
    "Load dwmapi.dll dynamically and ignore failures" "Register Rusty Dark and Rusty Light themes" \
    "Keep the strip colours in sync with the theme" "Fix selection highlight on wide characters" \
    "Reflow scrollback lazily after a resize" "Handle OSC 52 clipboard writes" \
    "Report SGR mouse events to the program" "Accumulate high resolution wheel deltas" \
    "Add smart Ctrl+C and Ctrl+V" "Translate AltGr and dead keys through the layout" \
    "Implement the kitty keyboard protocol stack" "Resize the pseudo console with the window" \
    "Close pipe ends on the PTY side after CreateProcess" "Drain ConPTY output on a dedicated thread" \
    "Parse CSI, OSC and DCS sequences" "Store scrollback in a compact ring" \
    "Render dirty rows into the back buffer" "Open a window and pump messages" \
    "Spawn the shell on a pseudo console" "Initial commit"; do
    n=$((n + 1))
    printf '%s%07x%s %s\r\n' "${E}[33m" $((0x2d2831b - n * 104729)) "${E}[0m" "$msg"
  done
  printf '%s' "$PS"; printf 'cargo build --release\r\n'
  for c in core platform sys vt grid input layout config chrome palette render window pty; do
    printf '   %sCompiling%s rterm-%s v0.1.0\r\n' "${E}[1;32m" "${E}[0m" "$c"
  done
  printf '    %sFinished%s `release` profile [optimized] target(s) in 14.82s\r\n' "${E}[1;32m" "${E}[0m"
  printf '%s' "$PS"
}

session >"$WORK/ui-session.txt"
long_session >"$WORK/ui-long.txt"
# DejaVu Sans Mono stands in for Cascadia, which this container does not have.
conf() { # name extra-window-keys theme
  printf '[font]\nfamily = "DejaVu Sans Mono"\nsize = 11\n[window]\ncols = 100\nrows = 29\n%s\n[colors]\ntheme = "%s"\n[cursor]\nblink = false\n' \
    "$2" "$3" >"$WORK/$1.conf"
}
conf ui-dark "" rusty-dark
conf ui-light "" rusty-light
conf ui-forged 'icon = "forged"' rusty-dark

xvfb_pid=""
trap '[ -n "$xvfb_pid" ] && kill "$xvfb_pid" 2>/dev/null || true' EXIT
if [ ! -e "/tmp/.X11-unix/X$DISPLAY_NUM" ]; then
  Xvfb ":$DISPLAY_NUM" -screen 0 1280x800x24 >/dev/null 2>&1 &
  xvfb_pid=$!
  for _ in $(seq 50); do [ -e "/tmp/.X11-unix/X$DISPLAY_NUM" ] && break; sleep 0.1; done
fi
export DISPLAY=":$DISPLAY_NUM"
# The first Wine process takes a while to start the wineserver; a persistent one avoids missing the window.
wineserver -p300 2>/dev/null || true

shot() { # name config session pause-ms [poke args...]
  local name=$1 config=$2 text=$3 pause=$4; shift 4
  if [ -n "$ONLY" ] && [[ " $ONLY " != *" $name "* ]]; then return; fi
  local raw="$WORK/$name-raw.png"
  # The real pointer stays where the last shot left it: park it away from the new window.
  wine "$WORK/poke.exe" 0 park 1200 760 >/dev/null 2>&1
  # Every poke command waits for the window and then the same time, so they run side by side.
  local pokes=()
  for command in "$@"; do
    # shellcheck disable=SC2086  # a poke command is a few words
    wine "$WORK/poke.exe" 5500 $command >/dev/null 2>&1 &
    pokes+=($!)
  done
  EXE="$EXE" SCREENSHOT_DISPLAY="$DISPLAY_NUM" "$ROOT/scripts/screenshot.sh" "$raw" 8 -- \
    --config "$(win "$WORK/$config.conf")" \
    --cmd "$(win "$WORK/play.exe") $(win "$WORK/$text") $pause 60" >/dev/null
  for poke in ${pokes[@]+"${pokes[@]}"}; do kill "$poke" 2>/dev/null || true; done
  # Crop to the window (the Xvfb background is pure black; the window never is).
  convert "$raw" -fuzz 1% -trim +repage "$OUT/$name.png"
  echo "ui-shots: $OUT/$name.png"
}

shot ui-chrome ui-dark ui-session.txt 40
shot ui-hover-close ui-dark ui-session.txt 40 "move -23 16"
shot ui-scrollbar ui-dark ui-long.txt 25 "wheel 200 300 6"
shot ui-scrollbar-hover ui-dark ui-long.txt 25 "wheel 200 300 6" "move -6 300"
shot ui-light ui-light ui-session.txt 40
shot ui-forged-icon ui-forged ui-session.txt 40
