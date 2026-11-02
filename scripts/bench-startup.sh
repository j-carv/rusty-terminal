#!/usr/bin/env bash
# Mede o startup do rterm sob Wine: do inicio do `main` ate o primeiro WM_PAINT que da BitBlt na
# janela, N execucoes, mediana e p95 (PLAN.md: meta < 50 ms). O terminal escreve as marcas em
# stderr quando RTERM_STARTUP_LOG=1 (src/platform/perf.rs). Numeros do Wine nao sao os do Windows.
#
# Uso: scripts/bench-startup.sh [N]          (N = 15 por padrao)
#   env: EXE (rterm.exe), CHECK_DISPLAY (Xvfb), BENCH_STARTUP_ARGS (argumentos extras do rterm),
#        BENCH_QUIET=1 (so a linha final, usada por scripts/bench.sh)
# Saida: uma linha "startup: first_frame median=... p95=..." (us) e a mediana de cada fase.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
# shellcheck source=lib.sh
. "$ROOT/scripts/lib.sh"

EXE="${EXE:-$ROOT/target/x86_64-pc-windows-gnu/release/rterm.exe}"
N="${1:-15}"
[ -f "$EXE" ] || { echo "bench-startup: $EXE nao existe (rode o build release)" >&2; exit 1; }
OUT="$ROOT/target/bench"
mkdir -p "$OUT"
ensure_display
trap '[ -n "${XVFB_PID:-}" ] && kill "$XVFB_PID" 2>/dev/null || true' EXIT
export WINEDEBUG=-all
# Um wineserver frio faz as janelas aparecerem tarde e suja a medicao: este fica vivo 5 minutos.
wineserver -p 300 2>/dev/null || true

# Mantem o stdin do rterm aberto (o filho do pseudo console herda os handles do pai no Wine 9).
fifo=$(mktemp -u)
mkfifo "$fifo"
exec 3<>"$fifo"
rm -f "$fifo"

cfg="$OUT/startup.conf"
printf '[cursor]\nblink = false\n' >"$cfg"
winpath() { winepath -w "$1" 2>/dev/null; }

one_run() {
  # shellcheck disable=SC2086
  RTERM_STARTUP_LOG=1 timeout 60 wine "$EXE" --config "$(winpath "$cfg")" --measure-ram 1200 \
    ${BENCH_STARTUP_ARGS:-} <&3 2>"$OUT/startup.err" >/dev/null || true
  tr -d '\r' <"$OUT/startup.err"
}

one_run >/dev/null # aquecimento (cache de arquivos, wineserver)
: >"$OUT/startup-all.txt"
for _ in $(seq "$N"); do
  one_run >>"$OUT/startup-all.txt"
done

# stats <padrao> <campo>: "mediana p95 n" do campo numerico das linhas que casam com o padrao.
stats() {
  grep -E "$1" "$OUT/startup-all.txt" | awk -v f="$2" '{print $f}' | sort -n | awk '
    { v[NR] = $1 }
    END {
      if (NR == 0) { print "n/a n/a 0 n/a"; exit }
      m = (NR % 2) ? v[(NR + 1) / 2] : (v[NR / 2] + v[NR / 2 + 1]) / 2
      i = int(0.95 * NR + 0.999999); if (i < 1) i = 1; if (i > NR) i = NR
      printf "%d %d %d %d\n", m, v[i], NR, v[1]
    }'
}

read -r med p95 n min <<<"$(stats '^rterm: startup first-frame' 4)"
read -r amed ap95 _ <<<"$(stats '^rterm: startup first-frame' 7)"
read -r omed op95 _ <<<"$(stats '^rterm: startup first-output-frame' 4)"
echo "startup: first_frame median=${med}us p95=${p95}us min=${min}us (n=${n}, do main ao 1o WM_PAINT); desde a criacao do processo median=${amed}us p95=${ap95}us; 1o paint com saida do shell median=${omed}us p95=${op95}us"
if [ "${BENCH_QUIET:-0}" != 1 ]; then
  echo "fases (mediana, us desde o main; entre parenteses o custo da fase):"
  for ph in config dpi class window renderer setpos dwm spawn pre_state state_built on_size icons state paint_begin paint_rendered; do
    read -r m _ _ <<<"$(stats "^rterm: startup mark $ph " 5)"
    d=$(grep -E "^rterm: startup mark $ph " "$OUT/startup-all.txt" | sed 's/.*(+\([0-9]*\))/\1/' | sort -n |
      awk '{v[NR]=$1} END{if(NR) printf "%d", (NR%2)?v[(NR+1)/2]:(v[NR/2]+v[NR/2+1])/2}')
    printf '  %-9s %7s (+%s)\n' "$ph" "$m" "${d:-n/a}"
  done
fi
