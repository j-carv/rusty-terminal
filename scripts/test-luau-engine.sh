#!/usr/bin/env bash
# Engine test: builds target/mods/rusty-luau.dll (scripts/build-luau.sh, cached), compiles
# mods/engine/test_engine.cpp with mingw-w64 and runs it under Wine next to the DLL. The test loads
# the DLL the way rterm.exe will (LoadLibrary + GetProcAddress), so it checks the artifact itself.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
# shellcheck source=lib.sh
. "$ROOT/scripts/lib.sh"

OUT_DIR="$ROOT/target/mods"
CXX="${CXX:-x86_64-w64-mingw32-g++}"

"$ROOT/scripts/build-luau.sh"

mkdir -p "$OUT_DIR"
"$CXX" -O1 -std=c++17 -Wall -Wextra -Werror -static-libgcc -static-libstdc++ \
    -I "$ROOT/mods/engine" "$ROOT/mods/engine/test_engine.cpp" -o "$OUT_DIR/test_engine.exe"

# The DLL sits next to the test program, so LoadLibrary finds it by its bare name.
ensure_wineprefix
cd "$OUT_DIR"
rc=0
WINEDEBUG=-all timeout 120 wine test_engine.exe rusty-luau.dll 2>/dev/null || rc=$?
if [ "$rc" -ne 0 ]; then
    echo "test-luau-engine: FAILED (exit $rc)" >&2
    exit "$rc"
fi
echo "test-luau-engine: PASS"
