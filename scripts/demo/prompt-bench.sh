#!/usr/bin/env bash
# Latency of rusty-prompt on a fixture repository (native Linux build).
# Uso: scripts/demo/prompt-bench.sh <repo> [runs]    (cria o repo com prompt-fixture.py se nao existir)
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
BIN="${BIN:-$ROOT/target/release/rusty-prompt}"
REPO=${1:?uso: prompt-bench.sh <repo> [runs]}
RUNS=${2:-20}
[ -d "$REPO" ] || python3 -I "$ROOT/scripts/demo/prompt-fixture.py" "$REPO"

bench() { # label args...
  local label=$1; shift
  local start end
  start=$(date +%s%N)
  for _ in $(seq "$RUNS"); do "$BIN" "$@" >/dev/null; done
  end=$(date +%s%N)
  printf '%-34s %8.2f ms/run (process included)\n' "$label" "$(echo "($end - $start) / $RUNS / 1000000" | bc -l)"
}

cd "$REPO"
bench "status (full)" status "$REPO"
bench "status --no-untracked" status "$REPO" --no-untracked
bench "status --no-files" status "$REPO" --no-files
bench "status --threads 1" status "$REPO" --threads 1
if "$BIN" print --help >/dev/null 2>&1; then
  bench "print (default theme)" print --status 0
fi
