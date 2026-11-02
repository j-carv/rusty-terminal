#!/usr/bin/env bash
# Regenerates the final set of screenshots, docs/screenshots/final-*.png, from the release build
# (Xvfb + Wine + ImageMagick; see docs/ENVIRONMENT.md). Build first:
#   cargo build --release --workspace --target x86_64-pc-windows-gnu
#   final-overview.png          Rusty Dark: three tabs, the first one split in a 2x2 grid, a git
#                               prompt, colored `ls` and `git status`, a test run, a git log, a build
#   final-light.png             the same content in Rusty Light
#   final-images.png            a kitty PNG with alpha next to text, and a sixel image in the same window
#   final-colors.png            16 / 256 / truecolor ramps, bold/italic/underline, CJK, box, powerline
#   final-config.png            the rusty-config main screen (rendered by Rusty's GDI, as config-tui-*)
#   final-selection-search.png  a selection highlight and the search box with its matches and marks
# No caption, tip or banner is drawn by Rusty: each session is a plain file played by play.exe, or
# fed into a pane with poke.exe (RTERM_FEED=1). Keys, pointer and splits come from poke.exe and from
# the demo key bindings in the configs below. Usage: final-shots.sh [name ...] (no argument: all).
set -euo pipefail
ONLY="${*:-}"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
DEMO="$ROOT/scripts/demo"
OUT="$ROOT/docs/screenshots"
EXE="${EXE:-$ROOT/target/x86_64-pc-windows-gnu/release/rterm.exe}"
WORK="$ROOT/target/final-shots"
WIN=x86_64-pc-windows-gnu
# shellcheck source=../lib.sh
. "$ROOT/scripts/lib.sh"
mkdir -p "$OUT" "$WORK"
[ -f "$EXE" ] || { echo "final-shots: $EXE nao existe (rode o build release)" >&2; exit 1; }
# CHECK_DISPLAY=81 (a bare number): ensure_display sobe o Xvfb ali, ou o proximo livre.
export CHECK_DISPLAY="${CHECK_DISPLAY:-81}"
ensure_display
trap '[ -n "${XVFB_PID:-}" ] && kill "$XVFB_PID" 2>/dev/null || true' EXIT
# screenshot.sh takes the display number, not DISPLAY.
export SCREENSHOT_DISPLAY="${DISPLAY#:}"
export WINEDEBUG=-all RTERM_FEED=1

want() { [ -z "$ONLY" ] || [[ " $ONLY " == *" $1 "* ]]; }
win() { winepath -w "$1" 2>/dev/null; }
# A Windows path inside a TOML basic string: each backslash doubled.
win_toml() { win "$1" | sed 's/\\/\\\\/g'; }

# ---- demo programs (throwaway, not part of rterm) ----
for tool in play poke; do
  rustc --edition 2021 --target $WIN -C opt-level=z -C panic=abort \
    "$DEMO/$tool.rs" -o "$WORK/$tool.exe" 2>/dev/null
done
# holder: a pane program that prints nothing and stays alive. The panes made from keys start it
# as their shell ([shell] program in the overview config); the screenshot feeds their text.
cat >"$WORK/holder.rs" <<'RS'
// Demo helper: prints nothing and stays alive as the program of a pane.
fn main() {
    std::thread::sleep(std::time::Duration::from_secs(3600));
}
RS
rustc --edition 2021 --target $WIN -C opt-level=z -C panic=abort "$WORK/holder.rs" \
  -o "$WORK/holder.exe" 2>/dev/null
HOLDER_TOML=$(win_toml "$WORK/holder.exe")
HOLDER=$(win "$WORK/holder.exe")

# ---- text helpers (SGR colours as the shell would print them) ----
E=$'\033'
RST=$'\033[0m'
BOLD=$'\033[1m'
DIM=$'\033[90m'
RED=$'\033[31m'
GRN=$'\033[32m'
YEL=$'\033[33m'
BLU=$'\033[1;34m'
CYN=$'\033[36m'
ORG=$'\033[38;5;208m'

# The window title (OSC 0), as a shell sets it.
title() { printf '%s]0;%s%s\\' "$E" "$1" "$E"; }
line() { printf '%s\r\n' "$1"; }
# The Rusty prompt: folder, branch with a changes mark and the arrow, then the typed command.
prompt() { # command
  printf '%s~\\src\\rusty%s %smain*%s %s❯%s %s\r\n' "$ORG" "$RST" "$DIM" "$RST" "$GRN" "$RST" "$1"
}
prompt_end() { # the last prompt; the cursor waits on it
  printf '%s~\\src\\rusty%s %smain*%s %s❯%s ' "$ORG" "$RST" "$DIM" "$RST" "$GRN" "$RST"
}

# ---- the overview: a tab with four panes, and two more tabs ----
pane_a() { # top left: git status and a listing (a pane holds about 14 lines)
  title "rusty"
  prompt "git status"
  line "On branch main"
  line "Your branch is ahead of 'origin/main' by 2 commits."
  line ""
  line "Changes not staged for commit:"
  line "        ${RED}modified:   src/platform/render.rs${RST}"
  line "        ${RED}modified:   src/platform/window.rs${RST}"
  line ""
  line "Untracked files:"
  line "        ${RED}src/platform/spawn.rs${RST}"
  prompt "ls"
  line "${BLU}docs${RST}  ${BLU}scripts${RST}  ${BLU}src${RST}  ${BLU}tests${RST}  ${BLU}utils${RST}  Cargo.toml  README.md"
  prompt_end
}
pane_b() { # top right: a test run
  title "cargo test"
  prompt "cargo test layout"
  line "    ${GRN}Finished${RST} \`test\` profile in 3.27s"
  line ""
  line "running 44 tests"
  local t
  for t in closing_the_last_pane focus_by_id_only_reaches keyboard_resize_keeps_minimum \
    zoom_shows_focused_pane drag_works_on_nested; do
    line "test core::layout::$t ... ${GRN}ok${RST}"
  done
  line ""
  line "test result: ${GRN}ok${RST}. 44 passed; 0 failed; 0 ignored"
  line ""
  prompt_end
}
pane_c() { # bottom right: a git log with the graph
  title "git log"
  prompt "git log --oneline --graph -n 8"
  line "${RED}*${RST} ${YEL}3f9a2c1${RST} ${YEL}(${CYN}HEAD -> ${GRN}main${YEL})${RST} Zoom a pane to fill the tab"
  line "${RED}*${RST} ${YEL}b81e7d0${RST} Drag dividers with the mouse"
  line "${RED}*${RST} ${YEL}54c0e9a${RST} Focus the pane under the pointer"
  line "${RED}*${RST} ${YEL}d27f3b6${RST} Keep every pane reading its PTY"
  line "${RED}*${RST} ${YEL}9a6e150${RST} Resize panes from the keyboard"
  line "${RED}*${RST} ${YEL}1c4d8f2${RST} Start a split in the same folder"
  line "${RED}*${RST} ${YEL}e03b7a9${RST} Give each pane its own selection"
  line "${RED}*${RST} ${YEL}7f5a2d4${RST} Add the split tree"
  prompt_end
}
pane_d() { # bottom left: a release build; this pane is fed after the split
  printf '%s[2J%s[H' "$E" "$E" # the new pane starts clear, with the cursor at home
  title "rusty"
  prompt "cargo build --release"
  local c
  for c in core vt grid input layout config chrome palette render window pty; do
    line "   ${GRN}Compiling${RST} rterm-$c v0.1.0"
  done
  line "    ${GRN}Finished${RST} \`release\` profile [optimized] target(s) in 14.82s"
  prompt_end
}
tab_two() { # second tab: a build log
  title "cargo build"
  prompt "cargo build --release --workspace"
  local c
  for c in proc-macro2 quote syn serde itoa ryu memchr regex-syntax aho-corasick regex \
    clap_lex clap_builder clap termcolor tracing rterm-core rterm; do
    line "   ${GRN}Compiling${RST} $c"
  done
  line "    ${GRN}Finished${RST} \`release\` profile [optimized] target(s) in 41.18s"
  prompt_end
}
tab_three() { # third tab: a directory listing
  title "PowerShell"
  prompt "Get-ChildItem"
  line ""
  line "    Directory: C:\\Users\\dev\\rusty"
  line ""
  line "Mode                 LastWriteTime         Length Name"
  line "----                 -------------         ------ ----"
  local d
  for d in docs scripts src tests utils; do
    line "d-----         11/02/2026   9:14 AM                ${BLU}${d}${RST}"
  done
  line "-a----         11/02/2026   9:14 AM           1322 Cargo.toml"
  line "-a----         11/01/2026   6:41 PM          18304 Cargo.lock"
  line "-a----         10/30/2026   2:08 PM            612 README.md"
  line ""
  prompt_end
}

# ---- the other sessions ----
search_long() { # a test run with warnings; most matches end up in the scrollback
  title "cargo test"
  prompt "cargo test --message-format short"
  local i
  for i in $(seq 1 12); do
    line "   ${GRN}Compiling${RST} crate-$(printf %02d "$i") v0.$((i % 5 + 1)).1"
  done
  for i in $(seq 1 110); do
    case $((i % 9)) in
      4) line "${BOLD}src\\core\\module_$(printf %02d $((i % 17))).rs:$((i * 7 % 400 + 10)):$((i % 20 + 4)): ${YEL}warning${RST}: unused variable: \`tmp$i\` [unused_variables]" ;;
      *) line "test core::module_$(printf %02d $((i % 17)))::case_$(printf %03d "$i") ... ${GRN}ok${RST}" ;;
    esac
  done
  line ""
  line "test result: ${GRN}ok${RST}. 110 passed; 0 failed"
  line ""
  prompt_end
}
# The colour ramps, styles, CJK, box drawing and powerline glyphs. The layout is the one of
# scripts/demo/colors.txt (the M3 demo), with the labels in English and no emoji (the screenshot
# font has none).
sgr_cells() { # sgr_cells <prefix> <values...>: one row of coloured cells
  local prefix=$1 v
  shift
  for v in "$@"; do printf '%s[%s%sm   ' "$E" "$prefix" "$v"; done
  line "$RST"
}
colors_text() {
  title "rusty"
  line "${BOLD}Colors and styles${RST}"
  line "16 colors, foreground 30-37 and 90-97, background 40-47 and 100-107:"
  local base i
  for base in 30 90; do
    for i in 0 1 2 3 4 5 6 7; do printf '%s[%dm %02d ' "$E" $((base + i)) $((base + i)); done
    line "$RST"
  done
  for base in 40 100; do
    for i in 0 1 2 3 4 5 6 7; do printf '%s[%dm%4d ' "$E" $((base + i)) $((base + i)); done
    line "$RST"
  done
  line "256 colors (6x6x6 cube and grey ramp), samples:"
  sgr_cells '48;5;' 16 52 88 124 160 196 202 208
  sgr_cells '48;5;' 22 28 34 40 46 82 118 154
  sgr_cells '48;5;' 17 18 19 20 21 27 33 39
  sgr_cells '48;5;' 232 236 240 244 248 250 253 255
  line "truecolor (5x3 RGB gradient):"
  local g r
  for g in 40 140 240; do
    for r in 0 64 128 192 255; do printf '%s[48;2;%d;%d;%dm   ' "$E" "$r" "$g" $((255 - r)); done
    line "$RST"
  done
  line "${E}[1mbold${RST} ${E}[2mfaint${RST} ${E}[3mitalic${RST} ${E}[1;3mbold italic${RST} ${E}[7minverse${RST}"
  line "${E}[9mstrikethrough${RST} ${E}[8mhidden${RST} (hidden) ${E}[53moverline${RST} ${E}[1;33;44m yellow on blue ${RST}"
  line "${E}[4msingle${RST} ${E}[4:2mdouble${RST} ${E}[4:3mcurly${RST} ${E}[4:4mdotted${RST} ${E}[4:5mdashed${RST}"
  line "${E}[4;58;2;255;80;80mred underline${RST} and ${E}[38;5;208;48;5;17m orange on navy ${RST}"
  line "CJK: 日本語のテキスト 中文字符 한국어   |日本|中文|한국| (2 columns per ideograph)"
  line "Box: ┌─┬─┐ │ │ │ ├─┼─┤ └─┴─┘   Blocks: ▀▄█▌▐░▒▓   Arrows: ← ↑ → ↓ ⇒"
  printf 'Powerline: \356\202\260 \356\202\261 \356\202\262 \356\202\260 \356\202\261 \356\202\262   Braille: \342\243\277\342\241\207 \342\240\213\r\n'
}

# A PNG with alpha (an orange disc on transparent pixels, with a soft edge) and a sixel image: a disc
# with a ring, 96 x 60 pixels.
make_images() {
  convert -size 200x200 xc:none -fill 'rgba(255,138,61,0.55)' -draw 'circle 100,100 100,6' \
    -fill 'rgba(255,150,70,0.95)' -draw 'circle 100,100 100,38' \
    -fill 'rgba(255,214,120,1)' -draw 'circle 100,100 100,22' -blur 0x2 \
    png32:"$WORK/alpha.png"
  python3 -I - "$WORK/sixel.bin" <<'PY'
import sys
W, H = 96, 60
cx, cy = 48, 30


def colour(x, y):
    d = ((x - cx) ** 2 + (y - cy) ** 2) ** 0.5
    if d <= 20:
        return 2
    if d <= 29:
        return 1
    return 0


# P2 = 1: the pixels that the sixel does not paint are transparent (the terminal background shows).
out = ["\x1bP0;1;0q", "#1;2;100;36;12", "#2;2;100;78;30"]
for band in range(0, H, 6):
    for c in (1, 2):
        runs = []
        for x in range(W):
            bits = 0
            for r in range(6):
                if band + r < H and colour(x, band + r) == c:
                    bits |= 1 << r
            runs.append(chr(63 + bits))
        data, i = "", 0
        while i < len(runs):
            j = i
            while j < len(runs) and runs[j] == runs[i]:
                j += 1
            n = j - i
            data += ("!%d%s" % (n, runs[i])) if n > 3 else runs[i] * n
            i = j
        out.append("#%d%s$" % (c, data))
    out.append("-")
out.append("\x1b\\")
with open(sys.argv[1], "w") as fh:
    fh.write("".join(out))
PY
}
# The kitty graphics command for alpha.png, 16 x 8 cells, base64 in chunks of 4096 bytes.
kitty_png() {
  local rest first=1 chunk m
  rest=$(base64 -w0 "$WORK/alpha.png")
  while [ -n "$rest" ]; do
    chunk=${rest:0:4096}
    rest=${rest:4096}
    m=1
    [ -z "$rest" ] && m=0
    if [ $first = 1 ]; then
      printf '%s_Ga=T,f=100,c=16,r=8,m=%s;%s%s\\' "$E" "$m" "$chunk" "$E"
      first=0
    else
      printf '%s_Gm=%s;%s%s\\' "$E" "$m" "$chunk" "$E"
    fi
  done
}
images_session() {
  title "rusty"
  printf '%s[2;3H' "$E"
  kitty_png
  printf '%s[2;26H%s%skitty graphics, PNG with alpha%s' "$E" "$BOLD" "$ORG" "$RST"
  printf '%s[4;26H%sthe disc is see-through where the PNG is' "$E" "$DIM"
  printf '%s[5;26H%stransparent: the background shows through%s' "$E" "$DIM" "$RST"
  printf '%s[14;3H' "$E"
  cat "$WORK/sixel.bin"
  printf '%s[14;26H%s%ssixel, 96 x 60 pixels%s' "$E" "$BOLD" "$ORG" "$RST"
  printf '%s[15;26H%sdrawn in the same window, on the same cell grid%s' "$E" "$DIM" "$RST"
  printf '%s[22;1H' "$E"
  prompt_end
}

# ---- rterm configuration files ----
# conf <name> <theme> <cols> <rows> <font> [extra lines...]
conf() {
  local name=$1 theme=$2 cols=$3 rows=$4 font=$5 l
  shift 5
  printf '[font]\nfamily = "%s"\nsize = 11\n[window]\ncols = %s\nrows = %s\n[colors]\ntheme = "%s"\n[cursor]\nblink = false\n' \
    "$font" "$cols" "$rows" "$theme" >"$WORK/$name.conf"
  for l in "$@"; do printf '%s\n' "$l" >>"$WORK/$name.conf"; done
}
# The overview keys: F5 moves focus left, F6 splits the focused pane down (the new pane runs the
# holder), F2 opens the search box.
OVERVIEW_KEYS=("[shell]" "program = \"$HOLDER_TOML\"" "[keys]" "f2 = search" "f5 = focus_left" "f6 = split_horizontal")
conf overview rusty-dark 128 30 "DejaVu Sans Mono" "${OVERVIEW_KEYS[@]}"
conf overview-light rusty-light 128 30 "DejaVu Sans Mono" "${OVERVIEW_KEYS[@]}"
conf images rusty-dark 100 30 "DejaVu Sans Mono"
conf colors rusty-dark 120 26 "WenQuanYi Zen Hei Mono"
conf search rusty-dark 104 28 "DejaVu Sans Mono" "[keys]" "f2 = search"

play() { printf '%s %s 40 60 vt' "$(win "$WORK/play.exe")" "$(win "$WORK/$1")"; }

# Pokes run beside the window: each one waits for the window, then does its steps.
POKES=()
park() { wine "$WORK/poke.exe" 0 park 1200 760 >/dev/null 2>&1 || true; }
stop_pokes() {
  local p
  for p in ${POKES[@]+"${POKES[@]}"}; do kill "$p" 2>/dev/null || true; done
  POKES=()
}

# grab <name> <seconds> <rterm args...>: the window, cropped (the Xvfb background is pure black).
grab() {
  local name=$1 secs=$2
  shift 2
  local raw="$WORK/$name-raw.png"
  EXE="$EXE" "$ROOT/scripts/screenshot.sh" "$raw" "$secs" -- "$@" >/dev/null
  convert "$raw" -fuzz 1% -trim +repage "$OUT/$name.png"
  echo "final-shots: $OUT/$name.png"
}

# ---- the shots ----
overview_shot() { # name conf
  want "$1" || return 0
  park
  # The newest pane is the bottom right one. F5 moves focus to the left column, F6 splits that pane
  # down: the new bottom-left pane is empty, so its text is fed to it.
  wine "$WORK/poke.exe" 3000 seq "key 116;wait 800;key 117;wait 1500;feed 0 $(win "$WORK/ov-d.txt")" \
    >/dev/null 2>&1 &
  POKES=($!)
  grab "$1" 12 --config "$(win "$WORK/$2.conf")" \
    --cmd "$(play ov-a.txt)" \
    --split "right=$(play ov-b.txt)" \
    --split "down=$(play ov-c.txt)" \
    --tab "$(play ov-t2.txt)" \
    --tab "$(play ov-t3.txt)"
  stop_pokes
}

images_shot() {
  want final-images || return 0
  park
  images_session >"$WORK/images.vt"
  wine "$WORK/poke.exe" 2000 seq "feed 0 $(win "$WORK/images.vt")" >/dev/null 2>&1 &
  POKES=($!)
  grab final-images 10 --config "$(win "$WORK/images.conf")" --cmd "$HOLDER"
  stop_pokes
}

colors_shot() {
  want final-colors || return 0
  colors_text >"$WORK/colors-final.txt"
  grab final-colors 9 --config "$(win "$WORK/colors.conf")" \
    --cmd "$(win "$WORK/play.exe") $(win "$WORK/colors-final.txt") 40 60"
}

selection_search_shot() {
  want final-selection-search || return 0
  search_long >"$WORK/search-long.txt"
  park
  # A drag selects three lines in the middle of the view; then F2 opens the box, "warning" is typed
  # and Enter walks to a match in the scrollback.
  wine "$WORK/poke.exe" 3000 drag 8 150 430 215 >/dev/null 2>&1 &
  POKES=($!)
  wine "$WORK/poke.exe" 6000 seq "key 113;wait 300;type warning;wait 300;key 13;key 13;key 13;key 13;key 13" \
    >/dev/null 2>&1 &
  POKES+=($!)
  grab final-selection-search 12 --config "$(win "$WORK/search.conf")" --cmd "$(play search-long.txt)"
  stop_pokes
}

config_shot() {
  want final-config || return 0
  local config_exe="$ROOT/target/$WIN/release/examples/config_shot.exe"
  local bin="$ROOT/target/debug/rusty-config"
  cargo build --quiet --bin rusty-config
  cargo build --quiet --release --target $WIN --example config_shot
  # The same render as config-tui-main.png (config-shots.sh): the VT frame of the TUI goes straight
  # into the terminal core, so the picture is what Rusty draws for those bytes.
  printf '[window]\ncols = 100\nrows = 30\n[font]\nfamily = "DejaVu Sans Mono"\nsize = 11\n[cursor]\nblink = false\n' \
    >"$WORK/config-rterm.conf"
  printf '[font]\nsize = 13.5\n\n[cursor]\nblink = false\n\n[keys]\nctrl+t = new_tab\nctrl+shift+t = none\n' \
    >"$WORK/config-user.conf"
  "$bin" --config "$WORK/config-user.conf" --demo main --script "" --size 100x30 \
    --shown-path 'C:\Users\dev\AppData\Roaming\Rusty\rusty.conf' --dump-vt >"$WORK/final-config.vt"
  WINEDEBUG=-all wine "$config_exe" "$(win "$WORK/config-rterm.conf")" "$(win "$WORK/final-config.vt")" \
    "$(win "$WORK/final-config.bmp")" 100 30
  convert "$WORK/final-config.bmp" "$OUT/final-config.png"
  echo "final-shots: $OUT/final-config.png"
}

# The pane texts of the overview, written once.
pane_a >"$WORK/ov-a.txt"
pane_b >"$WORK/ov-b.txt"
pane_c >"$WORK/ov-c.txt"
pane_d >"$WORK/ov-d.txt"
tab_two >"$WORK/ov-t2.txt"
tab_three >"$WORK/ov-t3.txt"
make_images

overview_shot final-overview overview
overview_shot final-light overview-light
images_shot
colors_shot
selection_search_shot
config_shot
