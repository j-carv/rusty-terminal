#!/usr/bin/env bash
# Runs rterm with keyecho.exe inside, drives the real window with keyinject.exe (SendInput) and
# leaves the bytes keyecho received per case in a result file (see keyinject.rs / keyecho.rs).
#
# Usage: scripts/demo/keyecho.sh <cases-file> <result-file> [screenshot.png]
#   env: EXE (rterm.exe), CHECK_DISPLAY (Xvfb display, default 97), RTERM_LATENCY_LOG=1 to get
#        the key-to-pixel log in target/demo/keyecho-rterm.err, RTERM_KEYECHO_EVENTS=<hex mode>
#        for keyecho's record mode (see keyecho.rs), KEYECHO_CASE_TIMEOUT (seconds a case may
#        wait for keyecho, default 10), KEYECHO_CHILD=<windows command line> to run another
#        program instead of keyecho (free mode: keys are pressed, nothing is checked).
# The screenshot is taken at the `@shot` line of the cases file.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
DEMO="$ROOT/scripts/demo"
OUTDIR="$ROOT/target/demo"
EXE="${EXE:-$ROOT/target/x86_64-pc-windows-gnu/release/rterm.exe}"
# shellcheck source=../lib.sh
. "$ROOT/scripts/lib.sh"
# The checkout's own Wine prefix (lib.sh, target/wineprefix): other Wine programs on this machine,
# rterm windows included, then cannot be found by the injector nor receive its keys.
# KEYECHO_WINEPREFIX replaces it.
if [ -n "${KEYECHO_WINEPREFIX:-}" ]; then export WINEPREFIX="$KEYECHO_WINEPREFIX"; fi
[ $# -ge 2 ] || { echo "uso: $0 <cases-file> <result-file> [screenshot.png]" >&2; exit 2; }
cases=$(realpath "$1"); result=$(realpath -m "$2"); shot=${3:-}
[ -f "$EXE" ] || { echo "keyecho: $EXE nao existe (rode o build release)" >&2; exit 1; }
mkdir -p "$OUTDIR" "$(dirname "$result")"

for tool in keyecho keyinject; do
  rustc --edition 2021 --target x86_64-pc-windows-gnu -C opt-level=z -C panic=abort \
    "$DEMO/$tool.rs" -o "$OUTDIR/$tool.exe"
done
win() { WINEDEBUG=-all winepath -w "$1" 2>/dev/null; }
report="$OUTDIR/keyecho-report.txt"
: >"$report"
: >"$result"
rm -f "$OUTDIR/keyecho-raw.png" "$result.done" "$result.go"

ensure_display
app_pid=""
inj_pid=""
cleanup() {
  [ -n "$inj_pid" ] && kill "$inj_pid" 2>/dev/null || true
  [ -n "$app_pid" ] && kill "$app_pid" 2>/dev/null || true
  [ -n "${XVFB_PID:-}" ] && kill "$XVFB_PID" 2>/dev/null || true
}
trap cleanup EXIT

# The pseudo-console child inherits the parent's std handles under Wine 9, so rterm gets a
# stdin that never closes (docs/ENVIRONMENT.md); keyecho opens CONIN$/CONOUT$ itself.
fifo=$(mktemp -u)
mkfifo "$fifo"
exec 3<>"$fifo"
rm -f "$fifo"
cfg="$OUTDIR/plain.conf"
printf '[cursor]\nblink = false\n' >"$cfg"
child="$(win "$OUTDIR/keyecho.exe") $(win "$report") 300"
inject_report=$(win "$report")
if [ -n "${KEYECHO_CHILD:-}" ]; then
  child=$KEYECHO_CHILD
  inject_report=-
fi
RTERM_INPUT_LOG=1 WINEDEBUG=-all wine "$EXE" --config "$(win "$cfg")" \
  --cmd "$child" \
  <&3 >/dev/null 2>"$OUTDIR/keyecho-rterm.err" &
app_pid=$!
WINEDEBUG=-all wine "$OUTDIR/keyinject.exe" "$(win "$cases")" "$inject_report" "$(win "$OUTDIR/keyecho-rterm.err")" "$(win "$result")" ${KEYECHO_CASE_TIMEOUT:-10} \
  2>"$OUTDIR/keyinject.err" &
inj_pid=$!

# At an `@shot` line of the cases file the injector writes <result>.done and waits for
# <result>.go: that is when the screenshot is taken. Without `@shot` there is no screenshot.
for _ in $(seq 1200); do
  [ -e "$result.done" ] && break
  kill -0 "$inj_pid" 2>/dev/null || break
  sleep 0.5
done
if [ -e "$result.done" ]; then
  if [ -n "$shot" ]; then
    sleep 1
    import -window root "$OUTDIR/keyecho-raw.png"
    mkdir -p "$(dirname "$shot")"
    # Crop to the window (the Xvfb background is pure black; the terminal's is not).
    convert "$OUTDIR/keyecho-raw.png" -fuzz 2% -trim +repage "$shot"
    echo "keyecho: screenshot $shot"
  fi
  : >"$result.go"
fi
# The injector ends after the last case (it types the three `q` that end keyecho).
for _ in $(seq 1200); do
  kill -0 "$inj_pid" 2>/dev/null || break
  sleep 0.5
done
inj_pid=""
if ! kill -0 "$app_pid" 2>/dev/null; then
  rc=0
  wait "$app_pid" || rc=$?
  echo "keyecho: rterm exited with status $rc"
  app_pid=""
fi
echo "keyecho: results in $result"
