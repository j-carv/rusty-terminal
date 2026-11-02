#!/usr/bin/env bash
# Uso: scripts/screenshot.sh <out.png> <segundos> -- <args do rterm.exe>
# Sobe Xvfb (se preciso), roda o .exe sob Wine, espera N s, captura a tela e encerra o app.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
# shellcheck source=lib.sh
. "$ROOT/scripts/lib.sh"
EXE="${EXE:-$ROOT/target/x86_64-pc-windows-gnu/release/rterm.exe}"
DISPLAY_NUM="${SCREENSHOT_DISPLAY:-99}"

usage() { echo "uso: $0 <out.png> <segundos> -- <args do rterm.exe>" >&2; exit 2; }
[ $# -ge 3 ] || usage
out=$1; secs=$2; shift 2
[ "$1" = "--" ] || usage
shift

[ -f "$EXE" ] || { echo "screenshot: $EXE nao existe (rode o build release)" >&2; exit 1; }
mkdir -p "$(dirname "$out")"

xvfb_pid=""
app_pid=""
cleanup() {
  [ -n "$app_pid" ] && kill "$app_pid" 2>/dev/null || true
  [ -n "$xvfb_pid" ] && kill "$xvfb_pid" 2>/dev/null || true
}
trap cleanup EXIT

if [ ! -e "/tmp/.X11-unix/X$DISPLAY_NUM" ]; then
  Xvfb ":$DISPLAY_NUM" -screen 0 1280x800x24 >/dev/null 2>&1 &
  xvfb_pid=$!
  for _ in $(seq 50); do [ -e "/tmp/.X11-unix/X$DISPLAY_NUM" ] && break; sleep 0.1; done
fi
export DISPLAY=":$DISPLAY_NUM"
# Prefixo Wine deste checkout (lib.sh): a captura nao pega janelas de outro checkout.
ensure_wineprefix

# Wine 9 gives the child of a pseudo console the parent's std handles (BLOCKED.md): without a
# live stdin the shell would read EOF and exit at once, so hand it a pipe that never closes.
fifo=$(mktemp -u)
mkfifo "$fifo"
exec 3<>"$fifo"
rm -f "$fifo"
WINEDEBUG=-all wine "$EXE" "$@" <&3 >/dev/null 2>&1 &
app_pid=$!
sleep "$secs"
import -window root "$out"
echo "screenshot: $out"
