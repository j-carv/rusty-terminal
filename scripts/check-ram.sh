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
  base_ws=$(wine_window_baseline_kb)
  [ -n "$base_ws" ] || { echo "check-ram: baseline sem medicao" >&2; exit 1; }
fi
net=$((ws - base_ws))
[ "$net" -ge 0 ] || net=0

echo "check-ram: milestone=$ms working_set=${ws}KB private=${priv}KB wine_window_baseline=${base_ws}KB net=${net}KB limite=${RAM_LIMIT_KB}KB (gate: working_set - baseline)"
status=0
[ "$net" -lt "$RAM_LIMIT_KB" ] || status=1

# Regressao > 10% contra a ultima linha do Wine em BENCHMARKS.md (PLAN.md, "Testes e verificacao"):
# so no cenario padrao (1 aba ociosa) e so quando ha uma linha com a janela vazia registrada.
# Compara o private (PagefileUsage, varia ~0,05% entre execucoes) e o working set liquido
# (varia ~1,5%). Uma subida legitima vira uma nova linha (scripts/bench.sh), nunca um limite maior.
if [ "$RAM_ARGS" = "--measure-ram 2000" ] && [ -f "$ROOT/BENCHMARKS.md" ]; then
  row=$(grep -E '^\| [0-9-]+ \| [^|]+ \| [^|]+ \| wine \(janela vazia: [0-9]+ KB\) \|' "$ROOT/BENCHMARKS.md" | tail -n1 || true)
  if [ -n "$row" ]; then
    IFS='|' read -r _ _ label _ envcol _ b_ws b_priv _ <<<"$row"
    b_empty=$(sed -n 's/.*janela vazia: \([0-9]*\) KB.*/\1/p' <<<"$envcol")
    b_ws=${b_ws//[!0-9]/}
    b_priv=${b_priv//[!0-9]/}
    if [ -n "$b_ws" ] && [ -n "$b_priv" ] && [ -n "$b_empty" ]; then
      b_net=$((b_ws - b_empty))
      echo "check-ram: contra a linha$label do BENCHMARKS.md: private ${priv}KB (era ${b_priv}KB), net ${net}KB (era ${b_net}KB); falha acima de +10%"
      if [ "$priv" -gt $((b_priv * 110 / 100)) ] || [ "$net" -gt $((b_net * 110 / 100)) ]; then
        echo "check-ram: REGRESSAO de RAM de mais de 10% contra a ultima linha do Wine em BENCHMARKS.md" >&2
        status=1
      fi
    fi
  fi
fi
[ "$status" -eq 0 ]
