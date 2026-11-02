#!/usr/bin/env bash
# Falha se o rterm.exe de release tiver 1 MB (1048576 bytes) ou mais, ou se o rusty-utils.exe
# (comandos Unix, utils/) tiver 1,5 MB (1572864 bytes) ou mais.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
REL="$ROOT/target/x86_64-pc-windows-gnu/release"
EXE="${EXE:-$REL/rterm.exe}"
UTILS_EXE="${UTILS_EXE:-$REL/rusty-utils.exe}"
LIMIT=1048576
UTILS_LIMIT=1572864

status=0
check() { # nome arquivo limite
  [ -f "$2" ] || { echo "check-size: $2 nao existe (rode o build release)" >&2; status=1; return; }
  local size
  size=$(stat -c %s "$2")
  echo "check-size: $1 $size bytes (limite < $3)"
  [ "$size" -lt "$3" ] || status=1
}
check rterm.exe "$EXE" "$LIMIT"
check rusty-utils.exe "$UTILS_EXE" "$UTILS_LIMIT"
exit "$status"
