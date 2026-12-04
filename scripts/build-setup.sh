#!/usr/bin/env bash
# Monta o instalador com janela (rusty-setup.exe, crate setup/) com o MSI dentro (ver docs/INSTALL.md,
# "Instalador com janela").
#
# Uso: scripts/build-setup.sh <versao> [<arquivo.msi>] [<saida.exe>]
#      padrao: msi   = dist/rusty-<versao>-windows-x64.msi (o que package-release.sh ou build-msi.sh monta)
#              saida = dist/rusty-<versao>-windows-x64-setup.exe
#
# O build.rs do crate le o MSI apontado por RUSTY_SETUP_MSI e o embute; sem a variavel (um cargo build comum, ou o
# verify) o instalador sai vazio e so avisa que nao tem o que instalar. Se dist/SHA256SUMS.txt existe, a linha do
# instalador entra nele (ou e trocada).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
# shellcheck source=lib.sh
. "$ROOT/scripts/lib.sh"

WIN=x86_64-pc-windows-gnu
[ $# -ge 1 ] && [ $# -le 3 ] || { echo "uso: scripts/build-setup.sh <versao> [<arquivo.msi>] [<saida.exe>]" >&2; exit 2; }
VERSION=$1
NAME="rusty-$VERSION-windows-x64"
MSI=${2:-$ROOT/dist/$NAME.msi}
OUT=${3:-$ROOT/dist/$NAME-setup.exe}
[ -s "$MSI" ] || { echo "build-setup: falta o MSI: $MSI (rode scripts/package-release.sh antes)" >&2; exit 1; }
MSI="$(cd "$(dirname "$MSI")" && pwd)/$(basename "$MSI")"

RUSTY_SETUP_MSI="$MSI" RUSTY_SETUP_VERSION="$VERSION" cargo_release -p rusty-setup --target "$WIN"
mkdir -p "$(dirname "$OUT")"
cp "$ROOT/target/$WIN/release/rusty-setup.exe" "$OUT"

SUMS="$(dirname "$OUT")/SHA256SUMS.txt"
if [ -f "$SUMS" ]; then
  base="$(basename "$OUT")"
  grep -v "  $base\$" "$SUMS" > "$SUMS.tmp" || true
  (cd "$(dirname "$OUT")" && sha256sum "$base") >> "$SUMS.tmp"
  mv "$SUMS.tmp" "$SUMS"
fi
echo "build-setup: $OUT ($(stat -c %s "$OUT") bytes)"
