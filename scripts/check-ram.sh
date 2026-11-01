#!/usr/bin/env bash
# Sobe o terminal (janela real) sob Wine, espera, le o working set e compara com o limite do
# milestone. Mede e imprime WorkingSetSize e PrivateUsage (PagefileUsage); o gate usa
# WorkingSetSize (a metrica do PLAN.md). Ver docs/ENVIRONMENT.md, secao "RAM sob Wine".
#
# Sob Wine, qualquer processo com janela (user32/gdi32) ja parte de ~22 MB de working set, mais
# que o limite inteiro. Por isso o gate e o working set do rterm MENOS o de um processo com uma
# janela vazia, medido na hora (scripts/ram-baseline/empty_window.rs). O limite em
# ram-limits.txt nao muda; em Windows real, check-ram.ps1 compara o valor absoluto.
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

ensure_display
trap '[ -n "${XVFB_PID:-}" ] && kill "$XVFB_PID" 2>/dev/null || true' EXIT

# parse "working_set_kb=N private_kb=M" de uma saida
field() { sed -n "s/.*$1=\([0-9]*\).*/\1/p" <<<"$2"; }

# shellcheck disable=SC2086
out=$(wine_with_open_stdin "$EXE" $RAM_ARGS | tr -d '\r' | grep working_set_kb= | tail -n1) \
  || { echo "check-ram: nao foi possivel obter a medicao" >&2; exit 1; }
ws=$(field working_set_kb "$out")
priv=$(field private_kb "$out")
[ -n "$ws" ] && [ -n "$priv" ] || { echo "check-ram: saida inesperada: '$out'" >&2; exit 1; }

# Baseline: janela vazia (so se o rterm abriu janela, isto e, nao em milestones antigos).
base_ws=0
if [[ "$RAM_ARGS" == --measure-ram* ]] && [ "$ms" != M0 ] && [ "$ms" != M1 ] && [ "$ms" != M2 ]; then
  mkdir -p "$ROOT/target/ram-baseline"
  rustc --edition 2021 --target x86_64-pc-windows-gnu -C opt-level=z -C panic=abort \
    "$ROOT/scripts/ram-baseline/empty_window.rs" -o "$ROOT/target/ram-baseline/empty_window.exe"
  base_out=$(WINEDEBUG=-all timeout 60 wine "$ROOT/target/ram-baseline/empty_window.exe" 2>/dev/null | tr -d '\r' | grep working_set_kb= | tail -n1)
  base_ws=$(field working_set_kb "$base_out")
  [ -n "$base_ws" ] || { echo "check-ram: baseline sem medicao: '$base_out'" >&2; exit 1; }
fi
net=$((ws - base_ws))
[ "$net" -ge 0 ] || net=0

echo "check-ram: milestone=$ms working_set=${ws}KB private=${priv}KB wine_window_baseline=${base_ws}KB net=${net}KB limite=${RAM_LIMIT_KB}KB (gate: working_set - baseline)"
[ "$net" -lt "$RAM_LIMIT_KB" ]
