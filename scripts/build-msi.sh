#!/usr/bin/env bash
# Monta o instalador MSI do Rusty a partir da pasta do pacote (ver docs/INSTALL.md, "Instalador MSI").
#
# Uso:
#   scripts/build-msi.sh <versao> [<pasta-do-pacote>] [<saida.msi>]
#       padrao: pacote = target/release-stage/rusty-<versao>-windows-x64 (o que package-release.sh monta),
#               saida  = dist/rusty-<versao>-windows-x64.msi
#   scripts/build-msi.sh --product-version <versao>
#       so imprime a versao do MSI (a.b.c.d) e sai; usado pelo msi-check.py.
#
# Ferramenta:
#   padrao          wixl (msitools) com -v. Uso local no Linux; so compila o subconjunto do WiX v3 que o msitools
#                   suporta (installer/rusty.wxs usa WixlBuild=1 para deixar de fora RemoveFile, Environment e a
#                   condicao de feature do PATH, que o wixl nao aceita).
#   MSI_TOOL=wix3   candle + light (WiX Toolset v3), para Windows ou Git Bash. E o que vai para o release.
#
# Versao do MSI (o Windows Installer so entende a.b.c.d, com numeros inteiros):
#   X.Y.Z           -> X.Y.Z.300
#   X.Y.Z-alpha.k   -> X.Y.Z.k          (k de 1 a 99)
#   X.Y.Z-beta.k    -> X.Y.Z.(100+k)    (k de 1 a 99)
#   X.Y.Z-rc.k      -> X.Y.Z.(200+k)    (k de 1 a 99)
# Assim alpha < beta < rc < final, e o MajorUpgrade troca uma versao pela seguinte. A mesma tabela esta em
# scripts/build-msi.ps1 e e conferida por scripts/msi-check.py (vetores de teste).
#
# O UpgradeCode e os GUIDs dos componentes ficam fixos em installer/rusty.wxs: este script nunca gera GUID.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

WXS="$ROOT/installer/rusty.wxs"
die() { echo "build-msi: $*" >&2; exit 1; }

# a.b.c.d do MSI a partir da versao semver (ver o cabecalho). Sai com erro para formatos fora da tabela.
product_version() {
  local v=$1 base k
  if [[ "$v" =~ ^([0-9]+\.[0-9]+\.[0-9]+)$ ]]; then
    echo "${BASH_REMATCH[1]}.300"
    return 0
  fi
  if [[ "$v" =~ ^([0-9]+\.[0-9]+\.[0-9]+)-(alpha|beta|rc)\.([0-9]+)$ ]]; then
    base=${BASH_REMATCH[1]}
    k=$((10#${BASH_REMATCH[3]}))
    if [ "$k" -lt 1 ] || [ "$k" -gt 99 ]; then
      die "numero de pre-release fora de 1..99 em $v (tabela de versoes do MSI, ver o cabecalho)"
    fi
    case ${BASH_REMATCH[2]} in
      alpha) echo "$base.$k" ;;
      beta) echo "$base.$((100 + k))" ;;
      rc) echo "$base.$((200 + k))" ;;
    esac
    return 0
  fi
  die "versao invalida: $v (formato X.Y.Z ou X.Y.Z-alpha.N / -beta.N / -rc.N)"
}

if [ "${1:-}" = "--product-version" ]; then
  [ $# -eq 2 ] || die "uso: scripts/build-msi.sh --product-version <versao>"
  product_version "$2"
  exit 0
fi

[ $# -ge 1 ] && [ $# -le 3 ] || { echo "uso: scripts/build-msi.sh <versao> [<pasta-do-pacote>] [<saida.msi>]" >&2; exit 2; }
VERSION=$1
NAME="rusty-$VERSION-windows-x64"
PKG=${2:-$ROOT/target/release-stage/$NAME}
OUT=${3:-$ROOT/dist/$NAME.msi}
PV=$(product_version "$VERSION")
TOOL=${MSI_TOOL:-wixl}

[ -d "$PKG" ] || die "falta a pasta do pacote: $PKG (rode scripts/package-release.sh antes)"
[ -f "$WXS" ] || die "falta $WXS"
case "$PKG" in /*) ;; *) PKG="$ROOT/$PKG" ;; esac
case "$OUT" in /*) ;; *) OUT="$ROOT/$OUT" ;; esac

# Os arquivos que o .wxs referencia tem de estar no pacote (o WiX so falharia com uma mensagem ruim).
while IFS= read -r rel; do
  [ -f "$PKG/$rel" ] || die "falta no pacote: $rel (ver a lista de arquivos em scripts/package-release.sh)"
done < <(grep -o 'StageDir)/[^"]*' "$WXS" | sed 's#^StageDir)/##' | sort -u)

mkdir -p "$(dirname "$OUT")" "$ROOT/target/msi"
LOG="$ROOT/target/msi/build-$TOOL.log"
echo "build-msi: $NAME -> ProductVersion $PV ($TOOL)"

case "$TOOL" in
  wixl)
    command -v wixl >/dev/null 2>&1 || die "wixl nao encontrado (apt-get install wixl; ou MSI_TOOL=wix3 no Windows)"
    rm -f "$OUT"
    wixl -v -a x64 \
      -D WixlBuild=1 -D "StageDir=$PKG" -D "RepoRoot=$ROOT" -D "ProductVersion=$PV" \
      -o "$OUT" "$WXS" >"$LOG" 2>&1 || { tail -n 30 "$LOG" >&2; die "wixl falhou (log: $LOG)"; }
    ;;
  wix3)
    command -v candle >/dev/null 2>&1 && command -v light >/dev/null 2>&1 \
      || die "candle/light (WiX Toolset v3) nao estao no PATH"
    # candle e light sao programas Windows: no Git Bash os caminhos viram o formato do Windows.
    if command -v cygpath >/dev/null 2>&1; then
      W_PKG=$(cygpath -w "$PKG"); W_ROOT=$(cygpath -w "$ROOT"); W_WXS=$(cygpath -w "$WXS"); W_OUT=$(cygpath -w "$OUT")
    else
      W_PKG=$PKG; W_ROOT=$ROOT; W_WXS=$WXS; W_OUT=$OUT
    fi
    OBJ="$ROOT/target/msi/rusty.wixobj"
    W_OBJ=$(command -v cygpath >/dev/null 2>&1 && cygpath -w "$OBJ" || echo "$OBJ")
    rm -f "$OUT"
    candle -nologo -arch x64 -dWixlBuild=0 "-dStageDir=$W_PKG" "-dRepoRoot=$W_ROOT" "-dProductVersion=$PV" \
      -out "$W_OBJ" "$W_WXS" >"$LOG" 2>&1 || { tail -n 30 "$LOG" >&2; die "candle falhou (log: $LOG)"; }
    light -nologo -out "$W_OUT" "$W_OBJ" >>"$LOG" 2>&1 || { tail -n 30 "$LOG" >&2; die "light falhou (log: $LOG)"; }
    ;;
  *) die "MSI_TOOL desconhecido: $TOOL (wixl ou wix3)" ;;
esac

[ -f "$OUT" ] || die "o MSI nao foi gerado: $OUT"
echo "build-msi: $OUT ($(stat -c %s "$OUT") bytes)"
