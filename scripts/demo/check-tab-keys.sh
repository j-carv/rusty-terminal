#!/usr/bin/env bash
# End-to-end check of the tab key bindings under Wine: presses real keys (SendInput, see
# keyinject.rs) in the real window of a DEBUG build, which logs every tab event to stderr
# ("rterm: tab opened: count=3 active=2"), and compares that log with the expected sequence.
#
# Not part of scripts/verify.sh (it needs focus on a window under Xvfb and about half a minute).
# Usage: scripts/demo/check-tab-keys.sh        env: EXE (debug rterm.exe), CHECK_DISPLAY
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
DEMO="$ROOT/scripts/demo"
OUTDIR="$ROOT/target/demo"
EXE="${EXE:-$ROOT/target/x86_64-pc-windows-gnu/debug/rterm.exe}"
# shellcheck source=../lib.sh
. "$ROOT/scripts/lib.sh"
[ -f "$EXE" ] || { echo "check-tab-keys: $EXE does not exist (cargo build --target x86_64-pc-windows-gnu)" >&2; exit 1; }
mkdir -p "$OUTDIR"
rustc --edition 2021 --target x86_64-pc-windows-gnu -C opt-level=z -C panic=abort \
  "$DEMO/keyinject.rs" -o "$OUTDIR/keyinject.exe"
win() { WINEDEBUG=-all winepath -w "$1" 2>/dev/null; }

cases="$OUTDIR/tab-keys.txt"
cat >"$cases" <<'EOF'
new_tab        | ctrl+shift+t
next_tab       | ctrl+tab
prev_tab       | ctrl+shift+tab
select_tab_1   | ctrl+alt+1
select_tab_2   | ctrl+alt+2
select_tab_9   | ctrl+alt+9
select_tab_8   | ctrl+alt+8
move_tab_left  | ctrl+shift+pgup
move_tab_right | ctrl+shift+pgdn
profile_1      | ctrl+shift+1
close_pane     | ctrl+shift+w
EOF
# What the log must show, in order (the first two tabs are started by the command line).
expected="$OUTDIR/tab-keys.expected"
cat >"$expected" <<'EOF'
tab opened: count=2 active=0
tab active: count=3 active=2
tab opened: count=3 active=2
tab active: count=3 active=0
tab active: count=3 active=2
tab active: count=3 active=0
tab active: count=3 active=1
tab active: count=3 active=2
tab moved: count=3 active=1
tab moved: count=3 active=2
tab active: count=4 active=3
tab opened: count=4 active=3
tab active: count=4 active=2
tab closed: count=3 active=2
EOF

ensure_display
app_pid=""
inj_pid=""
cleanup() {
  [ -n "$inj_pid" ] && kill "$inj_pid" 2>/dev/null || true
  [ -n "$app_pid" ] && kill "$app_pid" 2>/dev/null || true
  [ -n "${XVFB_PID:-}" ] && kill "$XVFB_PID" 2>/dev/null || true
}
trap cleanup EXIT
# Wine 9 gives the child of a pseudo console the parent's std handles: keep a stdin open.
fifo=$(mktemp -u)
mkfifo "$fifo"
exec 3<>"$fifo"
rm -f "$fifo"
log="$OUTDIR/tab-keys.err"
printf '[cursor]\nblink = false\n[shell]\nprogram = "ping.exe -n 120 127.0.0.1"\n[profile.Waiter]\ncommand = "ping.exe -n 120 127.0.0.1"\n' >"$OUTDIR/plain.conf"
WINEDEBUG=-all wine "$EXE" --config "$(win "$OUTDIR/plain.conf")" \
  --cmd "ping.exe -n 120 127.0.0.1" --tab "ping.exe -n 120 127.0.0.1" \
  <&3 >/dev/null 2>"$log" &
app_pid=$!
WINEDEBUG=-all wine "$OUTDIR/keyinject.exe" "$(win "$cases")" - "$(win "$log")" "$(win "$OUTDIR/tab-keys.result")" 5 \
  2>"$OUTDIR/tab-keys-inject.err" &
inj_pid=$!
wait "$inj_pid" || true
inj_pid=""
sleep 1
grep -hE "^rterm: tab (opened|active|moved|closed)" "$log" | sed 's/^rterm: //' >"$OUTDIR/tab-keys.actual"
if diff <(sed 's/[[:space:]]*$//' "$expected") <(sed 's/[[:space:]]*$//' "$OUTDIR/tab-keys.actual") >"$OUTDIR/tab-keys.diff"; then
  echo "PASS  tab keys ($(wc -l <"$expected") events)"
else
  echo "FAIL  tab keys"
  sed 's/^/        /' "$OUTDIR/tab-keys.diff"
  exit 1
fi
