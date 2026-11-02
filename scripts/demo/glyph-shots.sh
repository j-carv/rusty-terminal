#!/usr/bin/env bash
# Gera docs/screenshots/ui-glyphs.png: a grade de glifos nativos (caixas, blocos, Braille,
# sextantes, Powerline) pintada pelo renderizador GDI em 96 e 192 DPI (teste glyph_grid_renders_at_two_dpis
# de tests/glyphs_render.rs, sob Wine). Nao precisa de display.
# Uso: scripts/demo/glyph-shots.sh
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
OUT="$ROOT/docs/screenshots"
WORK="$ROOT/target/demo/glyphs"
WIN=x86_64-pc-windows-gnu
# shellcheck source=../lib.sh
. "$ROOT/scripts/lib.sh"
mkdir -p "$OUT" "$WORK"
cd "$ROOT"
ensure_wineprefix
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUNNER=wine WINEDEBUG=-all
GLYPH_GRID_OUT="$(winepath -w "$WORK" 2>/dev/null)"
export GLYPH_GRID_OUT
cargo test --quiet --target "$WIN" --test glyphs_render glyph_grid_renders_at_two_dpis >/dev/null
for dpi in 96 192; do
  convert "$WORK/glyphs-$dpi.bmp" "$WORK/glyphs-$dpi.png"
done
# Same background colour on both, 96 DPI on top of 192 DPI, no captions.
convert "$WORK/glyphs-96.png" "$WORK/glyphs-192.png" -background '#16181D' -gravity west -append "$OUT/ui-glyphs.png"
echo "glyph-shots: $OUT/ui-glyphs.png"
