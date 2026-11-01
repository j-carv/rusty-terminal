#!/usr/bin/env bash
# Sobe o terminal sob Wine, espera, le o working set e compara com o limite do milestone.
# Mede e imprime WorkingSetSize e PrivateUsage (PagefileUsage); o gate usa WorkingSetSize
# (a metrica do PLAN.md). Ver docs/ENVIRONMENT.md, secao "RAM sob Wine".
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
# shellcheck source=lib.sh
. "$ROOT/scripts/lib.sh"

EXE="${EXE:-$ROOT/target/x86_64-pc-windows-gnu/release/rterm.exe}"
# Argumentos do rterm.exe; milestones com janela trocam isto (RAM_ARGS) sem tocar no resto.
RAM_ARGS="${RAM_ARGS:---measure-ram 2000}"

ms=$(current_milestone)
RAM_LIMIT_KB=$(ram_limit_kb "$ms")
[ -n "$RAM_LIMIT_KB" ] || { echo "check-ram: sem limite para '$ms' em scripts/ram-limits.txt" >&2; exit 1; }
[ -f "$EXE" ] || { echo "check-ram: $EXE nao existe (rode o build release)" >&2; exit 1; }

# shellcheck disable=SC2086
out=$(WINEDEBUG=-all timeout 60 wine "$EXE" $RAM_ARGS 2>/dev/null | tr -d '\r' | grep working_set_kb= | tail -n1) \
  || { echo "check-ram: nao foi possivel obter a medicao" >&2; exit 1; }

ws=$(sed -n 's/.*working_set_kb=\([0-9]*\).*/\1/p' <<<"$out")
priv=$(sed -n 's/.*private_kb=\([0-9]*\).*/\1/p' <<<"$out")
[ -n "$ws" ] && [ -n "$priv" ] || { echo "check-ram: saida inesperada: '$out'" >&2; exit 1; }

echo "check-ram: milestone=$ms working_set=${ws}KB private=${priv}KB limite=${RAM_LIMIT_KB}KB (gate: working_set)"
[ "$ws" -lt "$RAM_LIMIT_KB" ]
