#!/usr/bin/env bash
# Roda tests/modal_dpi.rs sob Wine com o LogPixels do prefixo em 96, 144 e 192 (100 %, 150 % e
# 200 %). O Wine so le o LogPixels ao subir o wineserver, entao cada DPI reinicia o wineserver
# deste checkout (um `reg add` sozinho nao muda nada num processo que ja esta rodando). Ao fim
# o prefixo volta a 96. Precisa de um display (Xvfb, como scripts/verify.sh).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

# shellcheck source=lib.sh
. "$ROOT/scripts/lib.sh"

export RUSTFLAGS="-D warnings"
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUNNER=wine
export WINEDEBUG=-all

ensure_display
trap '[ -n "${XVFB_PID:-}" ] && kill "$XVFB_PID" 2>/dev/null || true' EXIT

# O rterm.exe do teste precisa da DLL do modal ao lado dele (como em verify.sh).
cargo build --target x86_64-pc-windows-gnu -p rterm -p rusty-ui -p rusty-mods >/dev/null
cargo test --no-run --test modal_dpi --target x86_64-pc-windows-gnu >/dev/null

set_log_pixels() {
  wineserver -k 2>/dev/null || true
  sleep 1
  wine reg add 'HKCU\Control Panel\Desktop' /v LogPixels /t REG_DWORD /d "$1" /f >/dev/null 2>&1
  wineserver -w 2>/dev/null || true
}

status=0
for dpi in 96 144 192; do
  set_log_pixels "$dpi"
  echo "== LogPixels $dpi"
  cargo test --test modal_dpi --target x86_64-pc-windows-gnu -- --nocapture || status=1
done
set_log_pixels 96
exit "$status"
