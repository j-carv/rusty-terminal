#!/usr/bin/env bash
# Acrescenta uma linha datada ao BENCHMARKS.md (tamanho do exe + RAM). Os demais campos
# (startup, latencia, throughput) sao "n/a" ate os milestones que os implementam.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
# shellcheck source=lib.sh
. "$ROOT/scripts/lib.sh"

EXE="${EXE:-$ROOT/target/x86_64-pc-windows-gnu/release/rterm.exe}"
BENCH="$ROOT/BENCHMARKS.md"
RAM_ARGS="${RAM_ARGS:---measure-ram 2000}"

[ -f "$EXE" ] || { echo "bench: $EXE nao existe (rode o build release)" >&2; exit 1; }
size=$(stat -c %s "$EXE")
ensure_display
trap '[ -n "${XVFB_PID:-}" ] && kill "$XVFB_PID" 2>/dev/null || true' EXIT
# shellcheck disable=SC2086
out=$(wine_with_open_stdin "$EXE" $RAM_ARGS | tr -d '\r' | grep working_set_kb= | tail -n1)
ws=$(sed -n 's/.*working_set_kb=\([0-9]*\).*/\1/p' <<<"$out")
priv=$(sed -n 's/.*private_kb=\([0-9]*\).*/\1/p' <<<"$out")
base=""
if [[ "$RAM_ARGS" == --measure-ram* ]] && [ "$(current_milestone)" != M0 ] && [ "$(current_milestone)" != M1 ] && [ "$(current_milestone)" != M2 ]; then
  base=$(wine_window_baseline_kb || true)
fi
env_name="wine"
[ -n "$base" ] && env_name="wine (janela vazia: ${base} KB)"
commit=$(git -C "$ROOT" rev-parse --short HEAD 2>/dev/null || echo "-")

if [ ! -f "$BENCH" ]; then
  cat >"$BENCH" <<'HDR'
# Benchmarks

Historico gerado por `scripts/bench.sh` (Wine) e `scripts/bench.ps1` (Windows nativo).
Numeros sob Wine incluem DLLs do Wine e nao sao iguais aos do Windows real; compare apenas
linhas do mesmo ambiente.

| Data | Milestone | Commit | Ambiente | .exe (bytes) | Working set (KB) | Private (KB) | Startup | Latencia | Throughput |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
HDR
fi
echo "| $(date +%F) | $(current_milestone) | $commit | $env_name | $size | ${ws:-n/a} | ${priv:-n/a} | n/a | n/a | n/a |" >>"$BENCH"
tail -n1 "$BENCH"
