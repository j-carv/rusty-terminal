#!/usr/bin/env bash
# Falha se o rterm.exe de release tiver 1 MB (1048576 bytes) ou mais, ou se o rusty-utils.exe
# (comandos Unix, utils/) tiver 1,5 MB (1572864 bytes) ou mais. O rterm.exe tambem avisa (sem
# falhar) acima de 900 KiB: os ~120 KiB de folga sao o que sobra para as proximas
# funcionalidades, entao passar disso e hora de uma passada de tamanho (PROGRESS.md, "Passe de
# tamanho do binario").
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
REL="$ROOT/target/x86_64-pc-windows-gnu/release"
EXE="${EXE:-$REL/rterm.exe}"
UTILS_EXE="${UTILS_EXE:-$REL/rusty-utils.exe}"
LIMIT=1048576
WARN=921600 # 900 KiB; so o rterm.exe
UTILS_LIMIT=1572864

status=0
check() { # nome arquivo limite [aviso]
  [ -f "$2" ] || { echo "check-size: $2 nao existe (rode o build release)" >&2; status=1; return; }
  local size
  size=$(stat -c %s "$2")
  echo "check-size: $1 $size bytes (limite < $3)"
  [ "$size" -lt "$3" ] || status=1
  if [ -n "${4:-}" ] && [ "$size" -gt "$4" ]; then
    echo "check-size: AVISO: $1 passou de $4 bytes (900 KiB); o limite duro continua $3"
  fi
}
check rterm.exe "$EXE" "$LIMIT" "$WARN"
check rusty-utils.exe "$UTILS_EXE" "$UTILS_LIMIT"
# DLLs carregadas ao lado do rterm.exe (docs/MODS.md, docs/MODAL-UI.md): so informam, sem limite.
DLL_DIR=$(dirname "$EXE")
for dll in rusty_mods.dll rusty_ui.dll; do
  if [ -f "$DLL_DIR/$dll" ]; then
    echo "check-size: $dll $(stat -c %s "$DLL_DIR/$dll") bytes (informativo, sem limite)"
  else
    echo "check-size: $dll nao existe (informativo; rode cargo build --release --workspace)"
  fi
done
exit "$status"
