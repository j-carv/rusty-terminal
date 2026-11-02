#!/usr/bin/env bash
# Builds target/mods/rusty-luau.dll: the Luau 0.745 VM and compiler (vendor/luau, unmodified) plus
# the C ABI shim (mods/engine/shim.cpp), cross-compiled with mingw-w64. Not part of the cargo build:
# rterm.exe loads the DLL only when a mod is enabled. The ABI is mods/engine/rusty_luau.h.
#
# Cached: the DLL is rebuilt only when vendor/luau, mods/engine or this script change (a sha256 of
# their contents is kept in target/mods/rusty-luau.stamp). --force rebuilds anyway.
#
# Usage: scripts/build-luau.sh [--force]
#        scripts/build-luau.sh --compile-one <source.cpp>   (internal: one object, run by xargs)
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SELF="$ROOT/scripts/build-luau.sh"
OUT_DIR="$ROOT/target/mods"
OBJ_DIR="$OUT_DIR/obj"
DLL="$OUT_DIR/rusty-luau.dll"
STAMP="$OUT_DIR/rusty-luau.stamp"

CXX="${CXX:-x86_64-w64-mingw32-g++}"
# -O2 for speed (a mod's loops run here); -Os and the link-time strip are measured in PROGRESS.md.
CXXFLAGS=(-O2 -std=c++17 -DNDEBUG -fno-rtti -ffunction-sections -fdata-sections)
INCLUDES=(
    -I "$ROOT/vendor/luau/VM/include"
    -I "$ROOT/vendor/luau/Common/include"
    -I "$ROOT/vendor/luau/Ast/include"
    -I "$ROOT/vendor/luau/Bytecode/include"
    -I "$ROOT/vendor/luau/Compiler/include"
)

compile_one() {
    local src=$1 rel obj warn=(-Wall -Wextra -Werror)
    rel=${src#"$ROOT"/}
    obj="$OBJ_DIR/${rel//\//__}.o"
    case $rel in
        vendor/*) warn=(-w) ;; # upstream code: its own warnings are not ours to fix
    esac
    "$CXX" "${CXXFLAGS[@]}" "${warn[@]}" "${INCLUDES[@]}" -c "$src" -o "$obj"
}

if [ "${1:-}" = "--compile-one" ]; then
    compile_one "$2"
    exit 0
fi

FORCE=0
[ "${1:-}" = "--force" ] && FORCE=1

# Everything that can change the DLL: the Luau sources, the shim and its header, this script, the
# compiler. The engine test (mods/engine/test_engine.cpp) is not an input of the DLL.
new_stamp() {
    {
        find "$ROOT/vendor/luau" -type f -print0 | LC_ALL=C sort -z | xargs -0 sha256sum
        sha256sum "$ROOT/mods/engine/shim.cpp" "$ROOT/mods/engine/rusty_luau.h" "$SELF"
        echo "$CXX ${CXXFLAGS[*]} $("$CXX" --version | head -n 1)"
    } | sha256sum | cut -d' ' -f1
}

mkdir -p "$OUT_DIR"
STAMP_NOW="$(new_stamp)"
if [ "$FORCE" -eq 0 ] && [ -f "$DLL" ] && [ -f "$STAMP" ] && [ "$(cat "$STAMP")" = "$STAMP_NOW" ]; then
    echo "build-luau: up to date ($(stat -c %s "$DLL") bytes)"
    exit 0
fi

rm -rf "$OBJ_DIR" "$DLL" "$STAMP"
mkdir -p "$OBJ_DIR"

# The VM, the compiler and what they need (Ast, Bytecode, Common) plus the shim. Everything is
# compiled; --gc-sections drops what the shim never reaches.
shopt -s nullglob
SOURCES=("$ROOT"/vendor/luau/{Ast,Bytecode,Common,Compiler,VM}/src/*.cpp "$ROOT/mods/engine/shim.cpp")
printf '%s\0' "${SOURCES[@]}" | xargs -0 -n 1 -P "$(nproc)" "$SELF" --compile-one

OBJS=("$OBJ_DIR"/*.o)
"$CXX" -shared -o "$DLL.tmp" "${OBJS[@]}" -static-libgcc -static-libstdc++ -Wl,--gc-sections -s
mv -f "$DLL.tmp" "$DLL"

# The DLL may import only system libraries: nothing from libstdc++ or libgcc may come with it.
OBJDUMP="${CXX%g++}objdump"
IMPORTS="$("$OBJDUMP" -p "$DLL" | sed -n 's/^[[:space:]]*DLL Name: //p')"
BAD="$(printf '%s\n' "$IMPORTS" | grep -viE '^(KERNEL32|msvcrt|api-ms-win-.*)\.dll$' || true)"
if [ -n "$BAD" ]; then
    echo "build-luau: unexpected DLL imports: $BAD" >&2
    exit 1
fi

printf '%s\n' "$STAMP_NOW" > "$STAMP"
echo "build-luau: $DLL ($(stat -c %s "$DLL") bytes; imports: $(echo $IMPORTS))"
