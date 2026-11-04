#!/usr/bin/env bash
# Sobe o terminal (janela real) sob Wine, espera, le o working set e a memoria privada e compara com os
# limites do milestone (scripts/ram-limits.txt). Mede e imprime WorkingSetSize e PrivateUsage
# (PagefileUsage); o gate usa o WorkingSetSize liquido (a metrica do PLAN.md). Ver docs/ENVIRONMENT.md,
# secao "RAM sob Wine".
#
# Sob Wine, qualquer processo com janela (user32/gdi32) ja parte de ~22 MB de working set, mais
# que o limite inteiro. Por isso o working set do gate e o do rterm MENOS o de um processo com uma
# janela vazia, medido na hora (scripts/ram-baseline/empty_window.rs). Veredito, igual ao de check-ram.ps1:
#   OK     liquido ate o alvo (10 MB);
#   AVISO  acima do alvo e ate a falha (20 MB): sai com 0 e o log mostra o aviso;
#   FALHA  acima da falha: sai com 1.
# A memoria privada liquida so e informativa aqui (o indicador de leveza e o privado no Windows real).
# Regressao > 10% contra a ultima linha do Wine em BENCHMARKS.md continua FALHA.
# Em Windows real, check-ram.ps1 compara os valores absolutos com os mesmos limites.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
# shellcheck source=lib.sh
. "$ROOT/scripts/lib.sh"

EXE="${EXE:-$ROOT/target/x86_64-pc-windows-gnu/release/rterm.exe}"
# Argumentos do rterm.exe; milestones com janela trocam isto (RAM_ARGS) sem tocar no resto.
RAM_ARGS="${RAM_ARGS:---measure-ram 2000}"
# Sob Wine o cmd.exe ocioso sai no EOF do stdin: desde STARTF_USESTDHANDLES (src/platform/pty.rs; BLOCKED.md [M1])
# o filho nao herda o stdin do Wine e a janela fecha antes da medicao. Por isso o cenario padrao mede um processo
# que espera sem ler o stdin (ping -n 61, ~o mesmo working set: cmd 30836 KB / privado 12028 KB; ping 30644 / 11996,
# medidos em 2026-11-04). Os limites e a regressao de 10% continuam os do cenario "--measure-ram 2000".
RAM_CHILD=""
if [ "$RAM_ARGS" = "--measure-ram 2000" ]; then RAM_CHILD="ping.exe -n 61 127.0.0.1"; fi

ms=$(current_milestone)
read -r ALVO_WS FALHA_WS _ _ <<<"$(ram_limit_fields "$ms")" || true
[ -n "${ALVO_WS:-}" ] || { echo "check-ram: sem limite para '$ms' em scripts/ram-limits.txt" >&2; exit 1; }
# Sem coluna de falha (M8-splits), a falha e o proprio alvo: acima dele, FALHA.
FALHA_WS=${FALHA_WS:-$ALVO_WS}
[ -f "$EXE" ] || { echo "check-ram: $EXE nao existe (rode o build release)" >&2; exit 1; }

ensure_display
trap '[ -n "${XVFB_PID:-}" ] && kill "$XVFB_PID" 2>/dev/null || true' EXIT

# parse "working_set_kb=N private_kb=M" de uma saida
field() { sed -n "s/.*$1=\([0-9]*\).*/\1/p" <<<"$2"; }

extra=()
[ -z "$RAM_CHILD" ] || extra=(--cmd "$RAM_CHILD")
# shellcheck disable=SC2086
out=$(wine_with_open_stdin "$EXE" $RAM_ARGS "${extra[@]}" | tr -d '\r' | grep working_set_kb= | tail -n1) \
  || { echo "check-ram: nao foi possivel obter a medicao" >&2; exit 1; }
ws=$(field working_set_kb "$out")
priv=$(field private_kb "$out")
[ -n "$ws" ] && [ -n "$priv" ] || { echo "check-ram: saida inesperada: '$out'" >&2; exit 1; }

# Baseline: janela vazia (so se o rterm abriu janela, isto e, nao em milestones antigos).
base_ws=0
base_priv=0
if [[ "$RAM_ARGS" == --measure-ram* ]] && [ "$ms" != M0 ] && [ "$ms" != M1 ] && [ "$ms" != M2 ]; then
  base_line=$(wine_window_baseline_line)
  base_ws=$(field working_set_kb "$base_line")
  base_priv=$(field private_kb "$base_line")
  [ -n "$base_ws" ] && [ -n "$base_priv" ] || { echo "check-ram: baseline sem medicao" >&2; exit 1; }
fi
net=$((ws - base_ws))
[ "$net" -ge 0 ] || net=0
net_priv=$((priv - base_priv))
[ "$net_priv" -ge 0 ] || net_priv=0

# Veredito do working set liquido: 0 OK, 1 AVISO, 2 FALHA.
level=0
if [ "$net" -gt "$FALHA_WS" ]; then level=2; elif [ "$net" -gt "$ALVO_WS" ]; then level=1; fi

# Regressao > 10% contra a ultima linha do Wine em BENCHMARKS.md (PLAN.md, "Testes e verificacao"):
# so no cenario padrao (1 aba ociosa) e so quando ha uma linha com a janela vazia registrada.
# Compara o private (PagefileUsage, varia ~0,05% entre execucoes) e o working set liquido
# (varia ~1,5%). Uma subida legitima vira uma nova linha (scripts/bench.sh), nunca um limite maior.
regressao=""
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
        regressao="REGRESSAO de RAM de mais de 10% contra a ultima linha do Wine em BENCHMARKS.md"
        level=2
      fi
    fi
  fi
fi

names=(OK AVISO FALHA)
echo "check-ram: milestone=$ms working_set=${net}KB private=${priv}KB (alvo ${ALVO_WS}KB, falha ${FALHA_WS}KB) -> ${names[$level]}"
echo "check-ram: working set liquido = ${ws}KB (rterm) - ${base_ws}KB (janela vazia do Wine); privado liquido ${net_priv}KB (so informativo)"
if [ -n "$regressao" ]; then echo "check-ram: $regressao" >&2; fi
[ "$level" -lt 2 ]
