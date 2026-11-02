#!/usr/bin/env bash
# Acrescenta uma linha datada ao BENCHMARKS.md: tamanho do exe, RAM, startup, latencia tecla-pixel,
# `type` de 100 MB de ponta a ponta e CPU ociosa (tudo sob Wine; scripts/bench.ps1 e o do Windows).
# A coluna Throughput resume a enxurrada; a vazao do nucleo puro (sem janela nem ConPTY) so entra
# com BENCH_THROUGHPUT=1 (cargo test --release --test throughput, Linux).
#
# Uso: scripts/bench.sh      env: EXE, RAM_ARGS, BENCH_LABEL (rotulo do milestone; padrao o do
#   PROGRESS.md), BENCH_QUICK=1 (so tamanho e RAM, como antes do M11), BENCH_THROUGHPUT=1,
#   FLOOD_MB (100), STARTUP_RUNS (15), CHECK_DISPLAY
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
# shellcheck source=lib.sh
. "$ROOT/scripts/lib.sh"

EXE="${EXE:-$ROOT/target/x86_64-pc-windows-gnu/release/rterm.exe}"
BENCH="$ROOT/BENCHMARKS.md"
RAM_ARGS="${RAM_ARGS:---measure-ram 2000}"
LABEL="${BENCH_LABEL:-$(current_milestone)}"
OUT="$ROOT/target/bench"
mkdir -p "$OUT"

[ -f "$EXE" ] || { echo "bench: $EXE nao existe (rode o build release)" >&2; exit 1; }
size=$(stat -c %s "$EXE")
ensure_display
trap '[ -n "${XVFB_PID:-}" ] && kill "$XVFB_PID" 2>/dev/null || true' EXIT
# shellcheck disable=SC2086
out=$(wine_with_open_stdin "$EXE" $RAM_ARGS | tr -d '\r' | grep working_set_kb= | tail -n1)
ws=$(sed -n 's/.*working_set_kb=\([0-9]*\).*/\1/p' <<<"$out")
priv=$(sed -n 's/.*private_kb=\([0-9]*\).*/\1/p' <<<"$out")
base=""
if [[ "$RAM_ARGS" == --measure-ram* ]] && [ "$LABEL" != M0 ] && [ "$LABEL" != M1 ] && [ "$LABEL" != M2 ]; then
  base=$(wine_window_baseline_kb || true)
fi
env_name="wine"
[ -n "$base" ] && env_name="wine (janela vazia: ${base} KB)"
commit=$(git -C "$ROOT" rev-parse --short HEAD 2>/dev/null || echo "-")

startup="n/a"
latency="n/a"
throughput="n/a"
if [ "${BENCH_QUICK:-0}" != 1 ]; then
  # Startup: do main ao primeiro WM_PAINT (scripts/bench-startup.sh).
  line=$(BENCH_QUIET=1 "$ROOT/scripts/bench-startup.sh" "${STARTUP_RUNS:-15}" | grep '^startup:')
  med=$(sed -n 's/.*first_frame median=\([0-9]*\)us.*/\1/p' <<<"$line")
  p95=$(sed -n 's/.*first_frame median=[0-9]*us p95=\([0-9]*\)us.*/\1/p' <<<"$line")
  startup="mediana $((med / 1000)) ms / p95 $((p95 / 1000)) ms (main ao 1o WM_PAINT)"

  # Latencia tecla-pixel: keyecho com o exe copiado para fora de target/ (ver docs/ENVIRONMENT.md,
  # "Desempenho": ao lado do rusty-utils.exe o filho do keyecho se comporta diferente no Wine).
  mkdir -p "$OUT/exe"
  cp "$EXE" "$OUT/exe/rterm.exe"
  RTERM_LATENCY_LOG=1 RTERM_KEYECHO_EVENTS=0 KEYECHO_CASE_TIMEOUT=5 EXE="$OUT/exe/rterm.exe" \
    "$ROOT/scripts/demo/keyecho.sh" "$ROOT/scripts/demo/keys.txt" "$OUT/lat.result" >/dev/null 2>&1 || true
  latency=$(grep -h -o 'latency key-to-pixel [0-9]* us' "$ROOT/target/demo/keyecho-rterm.err" | awk '{print $3}' | sort -n | awk '
    { v[NR] = $1 }
    END {
      if (NR == 0) { print "n/a"; exit }
      printf "mediana %.1f ms / p95 %.1f ms tecla-pixel (%d amostras)", v[int((NR + 1) / 2)] / 1000, v[int(NR * 0.95 + 0.5)] / 1000, NR
    }')

  # `type` de 100 MB (scripts/bench-flood.sh) sem digitar, para as pinturas e o tempo; uma segunda
  # passada de 30 MB com teclas via SendInput para a resposta da janela; CPU ociosa
  # (scripts/bench-idle.sh).
  mb="${FLOOD_MB:-100}"
  flood=$(FLOOD_KEYS= FLOOD_MB="$mb" "$ROOT/scripts/bench-flood.sh" 2>&1 || true)
  fld() { sed -n "s/.*$1=\([0-9.]*\).*/\1/p" <<<"$2" | head -n1; }
  typed=$(FLOOD_MB=30 "$ROOT/scripts/bench-flood.sh" 2>&1 || true)
  ping=$(grep 'flood: uiping' <<<"$typed" | sed -n 's/.*p99_us=\([0-9]*\) max_us=\([0-9]*\).*/p99 \1 us, max \2 us/p')
  peak=$(sed -n 's/.*peak_working_set_kb=\([0-9]*\).*/\1/p' <<<"$flood" | head -n1)
  idle=$(BENCH_QUIET=1 "$ROOT/scripts/bench-idle.sh" 2>&1 | grep 'run_ms' | sed 's/idle: //' | cut -d' ' -f1-4 || true)
  throughput="${mb} MB de ponta a ponta: $(fld feed_ms "$flood") ms no terminal ($(fld mb_per_s "$flood") MB/s, limite do conhost do Wine), $(fld paints "$flood") pinturas, pico ${peak} KB; digitando durante 30 MB: ping da UI ${ping}, espera maxima de tecla $(fld input_wait_max_ms "$typed") ms; ocioso sem foco: ${idle:-n/a}"
  if [ "${BENCH_THROUGHPUT:-0}" = 1 ]; then
    core=$(cd "$ROOT" && cargo test --release --test throughput -- --ignored --nocapture --test-threads=1 2>&1 | grep -E 'MB/s' | tr '\n' ';' | cut -c1-300)
    throughput="$throughput; nucleo: ${core:-n/a}"
  fi
fi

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
echo "| $(date +%F) | $LABEL | $commit | $env_name | $size | ${ws:-n/a} | ${priv:-n/a} | $startup | $latency | $throughput |" >>"$BENCH"
tail -n1 "$BENCH"
