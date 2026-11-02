#!/usr/bin/env bash
# Testes de estresse do M12 em tamanho cheio (fora do gate: o gate roda a versao pequena dos
# mesmos testes). Uso:  CHECK_DISPLAY=108 scripts/stress.sh [nucleo|janela|bugs|release|tudo]
#
#   nucleo   tests/stress_core.rs em release (o gate roda em debug): linhas de 1 MiB, 1e6 linhas,
#            OSC de 10 MiB, tempestades de resize, vazamentos, sem Wine
#   janela   tests/stress_window.rs sob o Wine com RTERM_STRESS_FULL=1: 50 abas, splits ate caber,
#            inundacoes de 200 MiB, 5000 mensagens de foco / Ctrl+C, 120 reescritas de config, o
#            "macaco" com 100 mil mensagens aleatorias
#   bugs     os testes #[ignore = "BUG: ..."] (cada um DEVE falhar enquanto o bug existe; o script
#            so mostra o resultado, nao falha por causa deles)
#   release  a inundacao de COPYDATA contra o rterm.exe de release, para os numeros de
#            latencia que o usuario sente (o de debug e varias vezes mais lento)
#   tudo     os quatro, nessa ordem (padrao)
#
# Os numeros medidos saem no stderr dos testes (eprintln!), aqui com --nocapture; o resumo vai
# para PROGRESS.md ("M12 -- robustez (estresse)").
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

# shellcheck source=lib.sh
. "$ROOT/scripts/lib.sh"

WIN=x86_64-pc-windows-gnu
LOGDIR="$ROOT/target/stress-logs"
mkdir -p "$LOGDIR"
what="${1:-tudo}"

export RUSTFLAGS="-D warnings"
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUNNER=wine
export WINEDEBUG=-all
export RUST_BACKTRACE=0

ensure_display
trap '[ -n "${XVFB_PID:-}" ] && kill "$XVFB_PID" 2>/dev/null || true' EXIT

failed=()
run() {
  local name=$1; shift
  local log="$LOGDIR/$name.log"
  echo "== $name"
  local rc=0
  "$@" >"$log" 2>&1 || rc=$?
  # Os numeros medidos (eprintln! dos testes) e o resultado de cada teste.
  grep -E "^(test |.*(MiB|KiB|pings|resizes|monkey|paste|round|sessions|flood|storm|WM_DPICHANGED|reloads|search during|baseline|terminal heap|history).*)" "$log" | sed 's/^/        /' || true
  if [ "$rc" -ne 0 ]; then
    echo "FAIL  $name  (log: $log)"
    tail -n 15 "$log" | sed 's/^/        /'
    failed+=("$name")
  else
    echo "PASS  $name"
  fi
}

core() {
  run stress-core cargo test --release --test stress_core -- --nocapture --test-threads=4
}

window() {
  export RTERM_STRESS_FULL=1
  run stress-window cargo test --target "$WIN" --test stress_window -- --nocapture --test-threads=1
}

bugs() {
  # Cada um falha enquanto o bug existe; o resultado e informativo.
  echo "== bugs conhecidos (devem falhar enquanto existirem)"
  local log="$LOGDIR/stress-bugs.log"
  cargo test --target "$WIN" --test stress_window -- --ignored --nocapture --test-threads=1 >"$log" 2>&1 || true
  grep -E "^test .*(ok|FAILED)$|test result" "$log" | sed 's/^/        /' || true
}

release() {
  # Os testes de inundacao contra o executavel de release (precisa de `cargo build --release`).
  local exe="$ROOT/target/$WIN/release/rterm.exe"
  if [ ! -f "$exe" ]; then
    cargo build --release --target "$WIN"
  fi
  export RTERM_STRESS_FULL=1
  export RTERM_STRESS_EXE="$exe"
  run stress-window-release \
    cargo test --target "$WIN" --test stress_window -- --nocapture --test-threads=1 a_copydata_flood
  unset RTERM_STRESS_EXE
}

case "$what" in
  nucleo) core ;;
  janela) window ;;
  bugs) bugs ;;
  release) release ;;
  tudo) core; window; bugs; release ;;
  *) echo "uso: $0 [nucleo|janela|bugs|release|tudo]" >&2; exit 2 ;;
esac

echo
if [ ${#failed[@]} -eq 0 ]; then
  echo "STRESS: PASS"
else
  echo "STRESS: FAIL (${failed[*]})"
  exit 1
fi
