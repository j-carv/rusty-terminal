#!/usr/bin/env bash
# RAM de 4 abas x 2 splits (PLAN.md, M8: < 25 MB). Abre a janela real com oito sessoes ociosas
# (`--tab` abre as abas, `--split` divide cada uma) e compara o working set, menos o de uma janela
# vazia do Wine (como check-ram.sh), com o limite da chave M8-splits de scripts/ram-limits.txt.
# Fora do gate (verify.sh mede so 1 aba): rode a mao, ou `RAM_ARGS=... MILESTONE=M8-splits
# scripts/check-ram.sh` para outros cenarios.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
export MILESTONE=M8-splits
export RAM_ARGS="--measure-ram 5000 --cmd cmd.exe --split right=cmd.exe"
for _ in 1 2 3; do
  RAM_ARGS="$RAM_ARGS --tab cmd.exe --split right=cmd.exe"
done
exec "$ROOT/scripts/check-ram.sh"
