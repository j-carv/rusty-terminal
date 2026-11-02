#!/usr/bin/env bash
# Paridade estatica entre os gates .sh (Linux + Wine) e .ps1 (Windows nativo, que nao roda aqui):
# mesmos passos, limiares, variaveis de ambiente e argumentos, mais um lint grosseiro de sintaxe do
# PowerShell 5.1/7. O verificador e scripts/check-ps1-parity.rs (so std), compilado com rustc em
# target/check-ps1-parity/. Ver PROGRESS.md, "Paridade Windows".
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$ROOT/target/check-ps1-parity"
mkdir -p "$OUT"
rustc --edition 2021 -C opt-level=1 "$ROOT/scripts/check-ps1-parity.rs" -o "$OUT/check-ps1-parity"
"$OUT/check-ps1-parity" --self-test
exec "$OUT/check-ps1-parity" "$ROOT"
