#!/usr/bin/env bash
# Generates the shell-integration screenshots in docs/screenshots/ (Xvfb + Wine; see
# docs/ENVIRONMENT.md).
#   ui-marks.png       the scrollbar after several commands: a muted tick for each command that
#                      worked, a red one for each that failed; the view sits on a prompt that
#                      the "previous prompt" key (F2 in the demo config) jumped to
#   ui-link-hover.png  Ctrl held over a URL in compiler output: underline and hand cursor
# The session is plain output with OSC 133 marks, the way the Rusty prompt prints it. The marks
# reach the window through `poke.exe feed` (WM_COPYDATA, enabled by RTERM_FEED=1), because the
# console host of Wine drops and moves OSC sequences, so a real child cannot print them there.
# No caption, tip or banner is drawn by Rusty. The keys and the pointer come from poke.exe.
# Usage: ui-marks.sh [name ...]   (no argument makes every shot)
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
export WINEDEBUG=-all RTERM_FEED=1

rustc --edition 2021 --target x86_64-pc-windows-gnu -C opt-level=z -C panic=abort \
  "$DEMO/poke.rs" -o "$WORK/poke.exe" 2>/dev/null
win() { winepath -w "$1" 2>/dev/null; }

E=$'\033'
BEL=$'\007'
ORANGE="${E}[38;5;208m"
GREY="${E}[90m"
GREEN="${E}[32m"
RED="${E}[31m"
BOLD="${E}[1m"
RESET="${E}[0m"
LAST=0

# One prompt line as the Rusty prompt draws it: folder, branch, the status of the last command
# (only when it failed) and the arrow, green or red. The OSC 133 marks A and B wrap the prompt.
prompt() { # branch
  local arrow="${GREEN}❯${RESET}" status=""
  if [ "$LAST" != 0 ]; then
    arrow="${RED}❯${RESET}"
    status="${RED}✗ $LAST${RESET} "
  fi
  printf '%s]133;A%s%s~/src/rusty%s %s%s%s %s%s ' "$E" "$BEL" "$ORANGE" "$RESET" "$GREY" "$1" "$RESET" "$status" "$arrow"
  printf '%s]133;B%s' "$E" "$BEL"
}

# A finished command: the prompt, the command line, `C`, the output on stdin and `D;code`.
run() { # command exit [branch]
  prompt "${3:-main*}"
  printf '%s%s%s\r\n%s]133;C%s' "$GREEN" "$1" "$RESET" "$E" "$BEL"
  sed 's/$/\r/'
  printf '%s]133;D;%s%s' "$E" "$2" "$BEL"
  LAST=$2
}

session() {
  printf '%s]0;rusty%s' "$E" "$BEL"
  run 'git status -sb' 0 <<EOF
## main...origin/main
 M src/platform/window.rs
 M src/platform/window/scrollbar.rs
?? src/platform/window/shellint.rs
?? tests/shell_ui.rs
EOF
  run 'cargo build --release' 0 <<EOF
${GREEN}${BOLD}   Compiling${RESET} rterm v0.1.0 (~/src/rusty)
${GREEN}${BOLD}    Finished${RESET} \`release\` profile [optimized] target(s) in 38.42s
EOF
  run 'cargo test --lib shellui' 101 <<EOF
${GREEN}${BOLD}   Compiling${RESET} rterm v0.1.0 (~/src/rusty)
${GREEN}${BOLD}    Finished${RESET} \`test\` profile [unoptimized + debuginfo] target(s) in 4.81s
${GREEN}${BOLD}     Running${RESET} unittests src/lib.rs (target/debug/deps/rterm-3f9a1c)

running 11 tests
test core::shellui::tests::www_gets_https ... ${GREEN}ok${RESET}
test core::shellui::tests::only_four_schemes_open ... ${GREEN}ok${RESET}
test core::shellui::tests::path_with_line_and_column ... ${RED}FAILED${RESET}
test core::shellui::tests::ticks_sit_at_the_prompt_of_commands_that_ran ... ${GREEN}ok${RESET}

failures:

---- core::shellui::tests::path_with_line_and_column stdout ----
thread 'core::shellui::tests::path_with_line_and_column' panicked at src/core/shellui/tests.rs:121:9:
assertion \`left == right\` failed: "v1.2:3"

test result: ${RED}FAILED${RESET}. 10 passed; 1 failed; 0 ignored; 0 measured
${RED}${BOLD}error${RESET}: test failed, to rerun pass \`--lib\`
EOF
  run 'cargo test --lib shellui' 0 <<EOF
${GREEN}${BOLD}   Compiling${RESET} rterm v0.1.0 (~/src/rusty)
${GREEN}${BOLD}    Finished${RESET} \`test\` profile [unoptimized + debuginfo] target(s) in 3.17s
${GREEN}${BOLD}     Running${RESET} unittests src/lib.rs (target/debug/deps/rterm-3f9a1c)

running 11 tests
test core::shellui::tests::www_gets_https ... ${GREEN}ok${RESET}
test core::shellui::tests::path_with_line_and_column ... ${GREEN}ok${RESET}
test core::shellui::tests::ticks_follow_the_marks_of_a_grid ... ${GREEN}ok${RESET}

test result: ${GREEN}ok${RESET}. 11 passed; 0 failed; 0 ignored; 0 measured
EOF
  run 'git diff --stat' 0 <<EOF
 src/core/shellui.rs                    | 312 ++++++++++++++++++++
 src/platform/window/scrollbar.rs       |  21 +-
 src/platform/window/shellint.rs        | 168 ++++++++++
 tests/shell_ui.rs                      | 244 +++++++++++++++
 4 files changed, 745 insertions(+), 4 deletions(-)
EOF
  run 'rg -n "TODO" src' 0 <<EOF
${ORANGE}src/platform/window/links.rs${RESET}
${GREEN}41${RESET}:    // TODO: cache the existence check per hovered cell
${ORANGE}src/core/shellui.rs${RESET}
${GREEN}118${RESET}:/// TODO: \`(line,col)\` as printed by tsc
EOF
  run 'cargo clippy --all-targets -- -D warnings' 101 <<EOF
${GREEN}${BOLD}    Checking${RESET} rterm v0.1.0 (~/src/rusty)
${RED}${BOLD}error${RESET}${BOLD}: this \`if\` has identical blocks${RESET}
   ${BOLD}${E}[34m-->${RESET} src/platform/window/shellint.rs:61:9
    ${E}[34m|${RESET}
${E}[34m61 |${RESET} ${E}[34m/${RESET}         if forward {
${E}[34m62 |${RESET} ${E}[34m|${RESET}             grid.scroll_to_bottom()
${E}[34m63 |${RESET} ${E}[34m|${RESET}         } else {
${E}[34m64 |${RESET} ${E}[34m|${RESET}             grid.scroll_to_bottom()
${E}[34m65 |${RESET} ${E}[34m|_________^${RESET}
    ${E}[34m|${RESET}
${RED}${BOLD}error${RESET}: could not compile \`rterm\` (lib) due to 1 previous error
EOF
  run 'cargo clippy --all-targets -- -D warnings' 0 <<EOF
${GREEN}${BOLD}    Checking${RESET} rterm v0.1.0 (~/src/rusty)
${GREEN}${BOLD}    Finished${RESET} \`dev\` profile [unoptimized + debuginfo] target(s) in 6.30s
EOF
  run 'git commit -am "Add prompt navigation and command marks"' 0 <<EOF
[main 4c1e7a2] Add prompt navigation and command marks
 6 files changed, 612 insertions(+), 9 deletions(-)
 create mode 100644 src/platform/window/shellint.rs
EOF
  prompt 'main'
}

# Compiler output with a URL for the hover shot.
links() {
  printf '%s]0;rusty%s' "$E" "$BEL"
  run 'cargo doc --no-deps' 0 <<EOF
${GREEN}${BOLD}   Documenting${RESET} rterm v0.1.0 (~/src/rusty)
${GREEN}${BOLD}    Finished${RESET} \`dev\` profile [unoptimized + debuginfo] target(s) in 5.92s
${GREEN}${BOLD}   Generated${RESET} ~/src/rusty/target/doc/rterm/index.html
EOF
  run 'cargo build' 0 <<EOF
${GREEN}${BOLD}   Compiling${RESET} rterm v0.1.0 (~/src/rusty)
${E}[1;33mwarning${RESET}${BOLD}: unused variable: \`gap\`${RESET}
  ${E}[1;34m-->${RESET} src/core/layout.rs:412:9
   ${E}[1;34m|${RESET}
${E}[1;34m412 |${RESET}     let gap = metrics.gap;
   ${E}[1;34m|${RESET}         ${E}[1;33m^^^${RESET} help: if this is intentional, prefix it with an underscore: \`_gap\`
   ${E}[1;34m|${RESET}
   ${E}[1;34m= ${RESET}${BOLD}note${RESET}: \`#[warn(unused_variables)]\` on by default
   ${E}[1;34m= ${RESET}${BOLD}note${RESET}: for more information, see https://doc.rust-lang.org/rustc/lints/listing/warn-by-default.html

${GREEN}${BOLD}    Finished${RESET} \`dev\` profile [unoptimized + debuginfo] target(s) in 1.40s
EOF
  prompt 'main'
}

conf() {
  printf '[font]\nfamily = "DejaVu Sans Mono"\nsize = 11\n[window]\ncols = 104\nrows = 28\n[cursor]\nblink = false\n[keys]\nf2 = scroll_to_prev_prompt\nf3 = scroll_to_next_prompt\n' \
    >"$WORK/ui-marks.conf"
}
conf
session >"$WORK/marks-session.txt"
links >"$WORK/marks-links.txt"

xvfb_pid=""
trap '[ -n "$xvfb_pid" ] && kill "$xvfb_pid" 2>/dev/null || true' EXIT
if [ ! -e "/tmp/.X11-unix/X$DISPLAY_NUM" ]; then
  Xvfb ":$DISPLAY_NUM" -screen 0 1280x800x24 >/dev/null 2>&1 &
  xvfb_pid=$!
  for _ in $(seq 50); do [ -e "/tmp/.X11-unix/X$DISPLAY_NUM" ] && break; sleep 0.1; done
fi
export DISPLAY=":$DISPLAY_NUM"
wineserver -p300 2>/dev/null || true

shot() { # name session-file keys
  local name=$1 file=$2 keys=$3
  if [ -n "$ONLY" ] && [[ " $ONLY " != *" $name "* ]]; then return; fi
  local raw="$WORK/$name-raw.png"
  wine "$WORK/poke.exe" 0 park 1200 760 >/dev/null 2>&1
  wine "$WORK/poke.exe" 3000 seq "feed 0 $(win "$WORK/$file");wait 800;$keys" >/dev/null 2>&1 &
  local poke=$!
  EXE="$EXE" SCREENSHOT_DISPLAY="$DISPLAY_NUM" "$ROOT/scripts/screenshot.sh" "$raw" 9 -- \
    --config "$(win "$WORK/ui-marks.conf")" \
    --cmd "cmd.exe /c ping.exe -n 60 127.0.0.1 >nul" >/dev/null
  kill "$poke" 2>/dev/null || true
  # Crop to the window (the Xvfb background is pure black; the window never is).
  convert "$raw" -fuzz 1% -trim +repage "$OUT/$name.png"
  echo "ui-marks: $OUT/$name.png"
}

# F2 twice: the view lands on the prompt of the failed clippy run.
shot ui-marks marks-session.txt "key 113;wait 300;key 113;wait 300;key 113"
# Ctrl over the URL of the second `note:` line (the row and column depend on the font; the demo
# config pins both).
shot ui-link-hover marks-links.txt "wait 200;cmove 300 -40"
