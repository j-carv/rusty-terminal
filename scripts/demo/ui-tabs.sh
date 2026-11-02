#!/usr/bin/env bash
# Generates the tab screenshots in docs/screenshots/ (Xvfb + Wine; see docs/ENVIRONMENT.md).
#   ui-tabs.png           five tabs: PowerShell (active), cmd, a repo, a build streaming in the
#                         background (activity dot) and a very long title (ellipsized)
#   ui-tabs-hover.png     the pointer over a background tab (hover colour, "x" shown)
#   ui-tabs-drag.png      the third tab being dragged between its neighbours
#   ui-tabs-overflow.png  nine tabs: the strip scrolls and shows its arrows
# Every tab is its own session: `rterm --tab` starts one `play.exe <file>` per tab, and each file
# is a plain terminal session (prompt, git, a listing, a build) that sets its tab title with OSC 0.
# No caption, tip or banner is drawn by Rusty. Pointer states come from poke.exe (it moves the
# real pointer over the window and posts the matching messages).
# Usage: ui-tabs.sh [name ...]   (no argument makes every shot)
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
ok() { printf '%s%s%s' "${E}[1;32m" "$1" "${E}[0m"; }

tab_powershell() {
  title "PowerShell"
  printf '%sgit status\r\n' "$PS"
  printf 'On branch main\r\n'
  printf "Your branch is ahead of 'origin/main' by 2 commits.\r\n\r\n"
  printf 'Changes not staged for commit:\r\n'
  printf '        %smodified:   src/platform/window.rs%s\r\n' "${E}[31m" "${E}[0m"
  printf '        %smodified:   src/platform/window/frame.rs%s\r\n' "${E}[31m" "${E}[0m"
  printf '\r\nUntracked files:\r\n'
  printf '        %ssrc/platform/window/tabs.rs%s\r\n\r\n' "${E}[31m" "${E}[0m"
  printf '%sls\r\n\r\n' "$PS"
  printf '    Directory: C:\\Users\\dev\\rusty\r\n\r\n'
  printf 'Mode                 LastWriteTime         Length Name\r\n'
  printf -- '----                 -------------         ------ ----\r\n'
  for d in docs scripts src tests; do
    printf 'd-----         11/02/2026   9:14 AM                %s%s%s\r\n' "${E}[1;34m" "$d" "${E}[0m"
  done
  printf -- '-a----         11/02/2026   9:14 AM           1322 Cargo.toml\r\n'
  printf -- '-a----         11/01/2026   6:41 PM          18304 Cargo.lock\r\n'
  printf -- '-a----         10/30/2026   2:08 PM            612 README.md\r\n\r\n'
  printf '%s' "$PS"
}

tab_cmd() {
  title "Command Prompt"
  printf 'Microsoft Windows [Version 10.0.26100.2314]\r\n(c) Microsoft Corporation. All rights reserved.\r\n\r\n'
  printf 'C:\\Users\\dev>dir /b\r\n'
  printf 'Desktop\r\nDocuments\r\nDownloads\r\nMusic\r\nPictures\r\nprojects\r\nrusty\r\n\r\n'
  printf 'C:\\Users\\dev>ver\r\n\r\nMicrosoft Windows [Version 10.0.26100.2314]\r\n\r\n'
  printf 'C:\\Users\\dev>'
}

tab_repo() {
  title "rusty (main)"
  printf '%sgit log --oneline -n 8\r\n' "$PS"
  local n=0 msg
  for msg in "Add tab strip with drag to reorder" "Keep background tabs reading their PTY" \
    "Start new tabs in the folder of the active one" "Detect pwsh, then powershell, then cmd" \
    "Add the overlay scrollbar" "Draw caption buttons with Segoe Fluent glyphs" \
    "Register Rusty Dark and Rusty Light" "Handle OSC 52 clipboard writes"; do
    n=$((n + 1))
    printf '%s%07x%s %s\r\n' "${E}[33m" $((0x6b3c1f2 - n * 104729)) "${E}[0m" "$msg"
  done
  printf '%s' "$PS"
}

tab_build() {
  title "cargo build"
  printf '%scargo build --release\r\n' "$PS"
  for c in core sys vt grid input layout config chrome palette render window pty shell tabs session theme watch spawn; do
    printf '   %sCompiling%s rterm-%s v0.1.0 (C:\\Users\\dev\\rusty)\r\n' "${E}[1;32m" "${E}[0m" "$c"
  done
  printf '    %sFinished%s `release` profile [optimized] target(s) in 14.82s\r\n' "${E}[1;32m" "${E}[0m"
  printf '%s' "$PS"
}

tab_long() {
  title "~/projects/game-engine/crates/renderer/src/shaders/pbr_lighting.wgsl - NVIM"
  printf '%sgit status -sb\r\n' "$PS"
  printf '## main...origin/main\r\n M crates/renderer/src/shaders/pbr_lighting.wgsl\r\n'
  printf '%s' "$PS"
}

tab_other() { # n
  title "projects/service-$1"
  printf '%sdotnet test\r\n' "$PS"
  printf '  Passed!  - Failed: 0, Passed: %s, Skipped: 0, Total: %s\r\n' $((40 + $1)) $((40 + $1))
  printf '%s' "$PS"
}

tab_powershell >"$WORK/tab-powershell.txt"
tab_cmd >"$WORK/tab-cmd.txt"
tab_repo >"$WORK/tab-repo.txt"
tab_build >"$WORK/tab-build.txt"
tab_long >"$WORK/tab-long.txt"
for n in 1 2 3 4; do tab_other "$n" >"$WORK/tab-other$n.txt"; done

# DejaVu Sans Mono stands in for Cascadia, which this container does not have.
printf '[font]\nfamily = "DejaVu Sans Mono"\nsize = 11\n[window]\ncols = 120\nrows = 29\n[colors]\ntheme = "rusty-dark"\n[cursor]\nblink = false\n' \
  >"$WORK/ui-tabs.conf"

xvfb_pid=""
trap '[ -n "$xvfb_pid" ] && kill "$xvfb_pid" 2>/dev/null || true' EXIT
if [ ! -e "/tmp/.X11-unix/X$DISPLAY_NUM" ]; then
  Xvfb ":$DISPLAY_NUM" -screen 0 1280x800x24 >/dev/null 2>&1 &
  xvfb_pid=$!
  for _ in $(seq 50); do [ -e "/tmp/.X11-unix/X$DISPLAY_NUM" ] && break; sleep 0.1; done
fi
export DISPLAY=":$DISPLAY_NUM"
wineserver -p300 2>/dev/null || true

# play <file> <pause-ms>: one tab running play.exe on a file.
play() { printf '%s %s %s 60' "$(win "$WORK/play.exe")" "$(win "$WORK/$1")" "$2"; }

shot() { # name nine? [poke args...]  (the tabs come from $TABS)
  local name=$1; shift
  if [ -n "$ONLY" ] && [[ " $ONLY " != *" $name "* ]]; then return; fi
  local raw="$WORK/$name-raw.png"
  wine "$WORK/poke.exe" 0 park 1200 760 >/dev/null 2>&1
  local pokes=()
  for command in "$@"; do
    # shellcheck disable=SC2086  # a poke command is a few words
    wine "$WORK/poke.exe" 5500 $command >/dev/null 2>&1 &
    pokes+=($!)
  done
  local args=(--config "$(win "$WORK/ui-tabs.conf")" --cmd "$(play tab-powershell.txt 40)")
  local t
  for t in "${TABS[@]}"; do args+=(--tab "$(play "${t%% *}" "${t##* }")"); done
  EXE="$EXE" SCREENSHOT_DISPLAY="$DISPLAY_NUM" "$ROOT/scripts/screenshot.sh" "$raw" 9 -- "${args[@]}" >/dev/null
  for poke in ${pokes[@]+"${pokes[@]}"}; do kill "$poke" 2>/dev/null || true; done
  # Crop to the window (the Xvfb background is pure black; the window never is).
  convert "$raw" -fuzz 1% -trim +repage "$OUT/$name.png"
  echo "ui-tabs: $OUT/$name.png"
}

# The build tab prints a line every 0.7 s: past the start-up grace it lights the activity dot.
TABS=("tab-cmd.txt 40" "tab-repo.txt 40" "tab-build.txt 700" "tab-long.txt 40")
shot ui-tabs
shot ui-tabs-hover "tabmove 2 5"
shot ui-tabs-drag "tabdrag 2 5 190"
TABS=("tab-cmd.txt 40" "tab-repo.txt 40" "tab-build.txt 700" "tab-long.txt 40" "tab-other1.txt 40"
  "tab-other2.txt 40" "tab-other3.txt 40" "tab-other4.txt 40")
shot ui-tabs-overflow
