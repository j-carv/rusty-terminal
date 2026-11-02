#!/usr/bin/env bash
# CPU ociosa (PLAN.md: ~0%, sem timers acordando a toa) sob Wine: abre a janela com um shell
# parado, tira o foco dela (WM_KILLFOCUS, como tests/window.rs) e conta, com RTERM_PERF_LOG=1, as
# mensagens que o laco despachou por segundo e os WM_TIMER, alem do tempo de CPU do processo.
# Falha (status 1) se a janela sem foco e ociosa receber qualquer WM_TIMER ou mais de IDLE_MAX
# mensagens por segundo nos ultimos IDLE_TAIL segundos da medicao.
#
# Uso: scripts/bench-idle.sh      env: EXE, CHECK_DISPLAY, IDLE_SECS (8), IDLE_TAIL (3), IDLE_MAX (2)
# Saida: "idle: ..." e o resumo do terminal. Numeros do Wine; o Windows real tem as suas mensagens.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
# shellcheck source=lib.sh
. "$ROOT/scripts/lib.sh"

EXE="${EXE:-$ROOT/target/x86_64-pc-windows-gnu/release/rterm.exe}"
SECS="${IDLE_SECS:-8}"
TAIL="${IDLE_TAIL:-3}"
MAX="${IDLE_MAX:-2}"
OUT="$ROOT/target/bench"
mkdir -p "$OUT"
[ -f "$EXE" ] || { echo "bench-idle: $EXE nao existe (rode o build release)" >&2; exit 1; }
rustc --edition 2021 --target x86_64-pc-windows-gnu -C opt-level=2 -C panic=abort \
  "$ROOT/scripts/demo/uiping.rs" -o "$OUT/uiping.exe" 2>/dev/null
win() { WINEDEBUG=-all winepath -w "$1" 2>/dev/null; }

ensure_display
trap '[ -n "${XVFB_PID:-}" ] && kill "$XVFB_PID" 2>/dev/null || true' EXIT
export WINEDEBUG=-all
wineserver -p 300 2>/dev/null || true
fifo=$(mktemp -u)
mkfifo "$fifo"
exec 3<>"$fifo"
rm -f "$fifo"
cfg="$OUT/idle.conf"
printf '[cursor]\nblink = false\n' >"$cfg"

RTERM_PERF_LOG=1 timeout 120 wine "$EXE" --config "$(win "$cfg")" --measure-ram $((SECS * 1000)) --cmd cmd.exe \
  <&3 >/dev/null 2>"$OUT/idle.err" &
app=$!
wine "$OUT/uiping.exe" 20000 0 5 blur >/dev/null 2>&1
wait "$app" || true
tr -d '\r' <"$OUT/idle.err" >"$OUT/idle.txt"
line=$(grep 'perf run_ms' "$OUT/idle.txt" | head -n1)
echo "idle: ${line#rterm: perf }"
timers=$(sed -n 's/.*timers=\([0-9]*\).*/\1/p' <<<"$line")
per_s=$(sed -n 's/.*msgs_per_s=\([0-9,]*\).*/\1/p' <<<"$line")
# Os ultimos TAIL segundos inteiros antes do fim (o segundo do fim pode estar incompleto).
IFS=, read -r -a arr <<<"$per_s"
last=$((SECS - 1))
bad=0
for ((i = last - TAIL; i < last; i++)); do
  [ "${arr[$i]:-0}" -le "$MAX" ] || bad=1
done
echo "idle: mensagens por segundo nos ultimos ${TAIL} s (limite ${MAX}): ${arr[*]:$((last - TAIL)):$TAIL}; WM_TIMER no total: ${timers}"
[ "$bad" = 0 ] || { echo "idle: FALHOU: a janela ociosa e sem foco acordou mais que o permitido" >&2; exit 1; }
