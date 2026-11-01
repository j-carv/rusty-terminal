#!/usr/bin/env bash
# Falha se o .exe de release tiver 1 MB (1048576 bytes) ou mais.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
EXE="${EXE:-$ROOT/target/x86_64-pc-windows-gnu/release/rterm.exe}"
LIMIT=1048576

[ -f "$EXE" ] || { echo "check-size: $EXE nao existe (rode o build release)" >&2; exit 1; }
size=$(stat -c %s "$EXE")
echo "check-size: $size bytes (limite < $LIMIT)"
[ "$size" -lt "$LIMIT" ]
