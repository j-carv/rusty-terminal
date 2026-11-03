#!/usr/bin/env bash
# Gate de todo commit (Linux + Wine). Roda todos os passos e sai com codigo != 0 se algum falhar.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

# shellcheck source=lib.sh
. "$ROOT/scripts/lib.sh"

WIN=x86_64-pc-windows-gnu
LOGDIR="$ROOT/target/verify-logs"
mkdir -p "$LOGDIR"

# Mesmas flags em todos os passos para reaproveitar o cache do target/.
export RUSTFLAGS="-D warnings"
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUNNER=wine
export WINEDEBUG=-all

# Os testes com janela (tests/window.rs) rodam sob Wine e precisam de um display.
ensure_display
trap '[ -n "${XVFB_PID:-}" ] && kill "$XVFB_PID" 2>/dev/null || true' EXIT

failed=()
step() {
  local name=$1; shift
  local log="$LOGDIR/$name.log"
  if "$@" >"$log" 2>&1; then
    echo "PASS  $name"
    # Linhas de resumo dos scripts de checagem sao uteis mesmo no sucesso.
    case $name in check-*) sed 's/^/        /' "$log" ;; esac
  else
    echo "FAIL  $name  (log: $log)"
    tail -n 25 "$log" | sed 's/^/        /'
    failed+=("$name")
  fi
}

core_purity() {
  # src/core nao pode ter `unsafe` nem referencias a Win32/Windows.
  if grep -rnwiE 'unsafe|windows|win32' src/core; then
    echo "src/core contem unsafe ou referencia a Windows/Win32" >&2
    return 1
  fi
  grep -q '^#!\[forbid(unsafe_code)\]' src/core/mod.rs
}

# (a) build sem warnings (workspace: o terminal e os comandos Unix em utils/)
step build-windows-release cargo build --release --workspace --target "$WIN"
step build-native cargo build --workspace
# (b0) motor de mods: target/mods/rusty-luau.dll, carregada pelos testes de mods (tests/mods_host.rs).
step build-luau scripts/build-luau.sh
# (b0') host dos mods: rusty_mods.dll (mods-dll/), na pasta do perfil de teste (debug) para os testes.
step build-mods cargo build -p rusty-mods --target "$WIN"
# (b0'') modal de configuracao: rusty_ui.dll (ui-dll/), na pasta do perfil de teste (debug) para tests/modal_*.rs.
step build-ui cargo build -p rusty-ui --target "$WIN"
# (b) testes: nucleo + golden nativos, e no alvo Windows via Wine. Em utils/ os testes
# diferenciais contra o GNU coreutils rodam so no Linux; os de Windows rodam sob Wine.
step test-native cargo test --workspace --no-fail-fast
step test-windows cargo test --workspace --no-fail-fast --target "$WIN"
# (c) clippy
step clippy-native cargo clippy --workspace --all-targets -- -D warnings
step clippy-windows cargo clippy --workspace --all-targets --target "$WIN" -- -D warnings
step fmt cargo fmt --all --check
# (d) a (f) politicas do projeto
step check-deps scripts/check-deps.sh
# (d2) paridade com os gates PowerShell (verify.ps1 etc.: estatica, ja que nao rodam aqui)
step check-ps1-parity scripts/check-ps1-parity.sh
step check-ram scripts/check-ram.sh
step check-size scripts/check-size.sh
# (f2) instaladores (PowerShell nao roda aqui: conferencia estatica e leitura dos .lnk/.reg)
step install-check python3 -I scripts/install-check.py
# (f2') instalador MSI (installer/rusty.wxs): estatico sempre; com wixl (msitools), monta e confere o .msi.
# Sem wixl a parte dinamica sai como SKIP com aviso, e o gate segue.
step msi-check python3 -I scripts/msi-check.py
# (f3) motor de mods em Luau (vendor/luau + mods/engine): rusty-luau.dll em cache (so recompila
# se o vendor, o shim ou o script mudarem) e o teste dela carregada sob Wine, como o rterm.exe faria.
step luau-engine scripts/test-luau-engine.sh
# (g) pureza do nucleo
step check-core-purity core_purity

# AVISO de RAM (check-ram sai com 0 quando so ha aviso): repetido no fim, sem mudar o veredito.
grep -h ' -> AVISO$' "$LOGDIR/check-ram.log" 2>/dev/null | sed 's/^/AVISO| /' || true

echo
if [ ${#failed[@]} -eq 0 ]; then
  echo "VERIFY: PASS"
else
  echo "VERIFY: FAIL (${failed[*]})"
  exit 1
fi
