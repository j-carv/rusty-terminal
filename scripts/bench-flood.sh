#!/usr/bin/env bash
# `type` de um arquivo grande (100 MB por padrao) de ponta a ponta sob Wine: filho -> ConPTY ->
# thread de leitura -> canal -> UI -> parser -> pintura. Mede (a) o tempo total e (b) se a janela
# continua viva durante a enxurrada: um ping de mensagem a cada 5 ms e uma tecla (SendInput) a
# cada rodada, com o maior atraso, e os contadores do proprio terminal (RTERM_PERF_LOG=1:
# maior fatia de WM_PTY, pinturas, maior intervalo entre pinturas, pico de working set).
#
# Uso: scripts/bench-flood.sh            (FLOOD_MB=100, FLOOD_BLOCK=65536)
#   env: EXE, CHECK_DISPLAY, FLOOD_KEYS (vazio = sem digitar durante a enxurrada; padrao: digita),
#        FLOOD_MB, FLOOD_BLOCK (bytes por WriteFile do filho), FLOOD_HOLD (s que
#        o filho espera no fim, 3), FLOOD_CAP (s, teto da execucao, 600), BENCH_QUIET=1
# Saida: linhas "flood: ..." e, no fim, um resumo. Os numeros do Wine nao sao os do Windows: o
# conhost do Wine e quem limita a vazao de ponta a ponta (ver docs/ENVIRONMENT.md, "Desempenho").
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
# shellcheck source=lib.sh
. "$ROOT/scripts/lib.sh"

EXE="${EXE:-$ROOT/target/x86_64-pc-windows-gnu/release/rterm.exe}"
MB="${FLOOD_MB:-100}"
BLOCK="${FLOOD_BLOCK:-65536}"
HOLD="${FLOOD_HOLD:-3}"
FLOOD_KEYS="${FLOOD_KEYS-yes}"
CAP="${FLOOD_CAP:-600}"
DEMO="$ROOT/scripts/demo"
OUT="$ROOT/target/bench"
mkdir -p "$OUT"
[ -f "$EXE" ] || { echo "bench-flood: $EXE nao existe (rode o build release)" >&2; exit 1; }

# O arquivo: linhas ASCII de ~100 colunas com CRLF, o que `type` de um log imprime.
file="$OUT/flood-$MB.txt"
want=$((MB * 1024 * 1024))
if [ "$(stat -c %s "$file" 2>/dev/null || echo 0)" != "$want" ]; then
  awk 'BEGIN { for (i = 0; i < 10000; i++) printf "line %07d lorem ipsum dolor sit amet consectetur adipiscing elit sed do eiusmod tempor 0123456789\r\n", i }' >"$OUT/flood-block.txt"
  : >"$file"
  while [ "$(stat -c %s "$file")" -lt "$want" ]; do cat "$OUT/flood-block.txt" >>"$file"; done
  truncate -s "$want" "$file"
fi

for tool in flood uiping; do
  rustc --edition 2021 --target x86_64-pc-windows-gnu -C opt-level=2 -C panic=abort \
    "$DEMO/$tool.rs" -o "$OUT/$tool.exe" 2>/dev/null
done
win() { WINEDEBUG=-all winepath -w "$1" 2>/dev/null; }

ensure_display
app_pid=""
ping_pid=""
cleanup() {
  [ -n "$ping_pid" ] && kill "$ping_pid" 2>/dev/null || true
  [ -n "$app_pid" ] && kill "$app_pid" 2>/dev/null || true
  [ -n "${XVFB_PID:-}" ] && kill "$XVFB_PID" 2>/dev/null || true
}
trap cleanup EXIT
export WINEDEBUG=-all
wineserver -p 300 2>/dev/null || true

fifo=$(mktemp -u)
mkfifo "$fifo"
exec 3<>"$fifo"
rm -f "$fifo"
cfg="$OUT/flood.conf"
printf '[cursor]\nblink = false\n' >"$cfg"
marker="$OUT/flood.done"
rm -f "$marker" "$OUT/flood.err" "$OUT/uiping.out"

child="$(win "$OUT/flood.exe") $(win "$file") $BLOCK $HOLD $(win "$marker")"
started=$(date +%s.%N)
RTERM_PERF_LOG=1 RTERM_INPUT_LOG=1 timeout "$CAP" wine "$EXE" --config "$(win "$cfg")" --cmd "$child" \
  <&3 >/dev/null 2>"$OUT/flood.err" &
app_pid=$!
wine "$OUT/uiping.exe" 20000 "$CAP" 5 ${FLOOD_KEYS:+keys} >"$OUT/uiping.out" 2>/dev/null &
ping_pid=$!
wait "$app_pid" || true
app_pid=""
ended=$(date +%s.%N)
wait "$ping_pid" || true
ping_pid=""

err="$OUT/flood.err"
tr -d '\r' <"$err" >"$err.txt"
field() { sed -n "s/.*$1=\([0-9.]*\).*/\1/p" "$err.txt" | head -n1; }
child_ms=$(tr -d '\r\n' <"$marker" 2>/dev/null || echo n/a)
keys_sent=$(grep -c 'rterm: input 78' "$err.txt" || true)
total=$(awk -v a="$started" -v b="$ended" 'BEGIN { printf "%.1f", b - a }')
echo "flood: ${MB} MB, total ${total} s wall (inclui ${HOLD} s de espera do filho e a subida do Wine); filho escreveu em ${child_ms} ms; terminal: feed_ms=$(field feed_ms) mb_per_s=$(field mb_per_s) bytes=$(field bytes)"
echo "flood: UI: pty_max_us=$(field pty_max_us) pty_msgs=$(field pty_msgs) paints=$(field paints) paint_max_us=$(field paint_max_us) gap_max_us=$(field gap_max_us) input_wait_max_ms=$(field input_wait_max_ms) keys_handled=${keys_sent}"
echo "flood: $(cat "$OUT/uiping.out" | tr -d '\r')"
echo "flood: memoria: $(grep 'perf working_set_kb' "$err.txt" | head -n1 | sed 's/rterm: perf //')"
echo "flood: cpu: $(grep 'perf run_ms' "$err.txt" | head -n1 | sed 's/rterm: perf //' | cut -d' ' -f1-3)"
