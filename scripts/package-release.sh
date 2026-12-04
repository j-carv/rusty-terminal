#!/usr/bin/env bash
# Monta os artefatos de uma versao (ver docs/RELEASING.md):
#   dist/rusty-<versao>-windows-x64.zip   a pasta do programa, pronta para extrair
#   dist/rusty-<versao>-windows-x64.msi   o instalador por usuario (scripts/build-msi.sh; ver docs/INSTALL.md)
#   dist/rterm.exe                        copia avulsa do rterm.exe (o mesmo binario que esta no zip)
#   dist/SHA256SUMS.txt                   `sha256sum -c SHA256SUMS.txt` confere os arquivos
#
# Uso: scripts/package-release.sh <versao>        ex.: 0.1.0-alpha.1 (a tag e v0.1.0-alpha.1)
#      RELEASE_SKIP_BUILD=1 scripts/package-release.sh <versao>   so reempacota o que ja esta em target/
#      RELEASE_ALLOW_DIRTY=1 ...                  aceita alteracoes nao commitadas (so para testes)
#      MSI_TOOL=wix3 ...                          MSI com candle/light (padrao: wixl, do msitools)
#
# A versao do Cargo (Cargo.toml, prompt/, utils/) e a parte X.Y.Z da versao: alpha, beta e rc vao so
# para a tag, nunca para o Cargo. O .exe leva X.Y.Z no recurso de versao (build.rs le o Cargo).
#
# Requisitos: cargo com o alvo x86_64-pc-windows-gnu, x86_64-w64-mingw32-g++ (scripts/build-luau.sh),
# git, python3 ou zip, sha256sum. O codigo e validado por scripts/verify.sh; aqui so se compila em
# modo release, confere tamanho e empacota.
#
# Reprodutibilidade: ordem dos arquivos fixa (LC_ALL=C), datas = SOURCE_DATE_EPOCH (padrao: a data do
# commit HEAD), permissoes 0644 e zip sem entradas de diretorio nem campos extras. O .exe ainda depende
# do caminho de build e do compilador: dois builds do mesmo commit podem diferir em bytes.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
# shellcheck source=lib.sh
. "$ROOT/scripts/lib.sh"

WIN=x86_64-pc-windows-gnu
REL="$ROOT/target/$WIN/release"
STAGE="$ROOT/target/release-stage"
DIST="$ROOT/dist"
EXE_LIMIT=1048576 # rterm.exe < 1 MiB (regra dura, scripts/check-size.sh)

die() { echo "package-release: $*" >&2; exit 1; }

[ $# -eq 1 ] || { echo "uso: scripts/package-release.sh <versao>   (ex.: 0.1.0-alpha.1)" >&2; exit 2; }
VERSION=$1
if ! [[ "$VERSION" =~ ^([0-9]+\.[0-9]+\.[0-9]+)(-(alpha|beta|rc)\.[0-9]+)?$ ]]; then
  echo "package-release: versao invalida: $VERSION (formato X.Y.Z ou X.Y.Z-alpha.N / -beta.N / -rc.N)" >&2
  exit 2
fi
BASE=${BASH_REMATCH[1]}
NAME="rusty-$VERSION-windows-x64"

# A versao do Cargo tem de ser a base da versao publicada.
for manifest in Cargo.toml prompt/Cargo.toml utils/Cargo.toml; do
  v=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$manifest" | head -n 1)
  [ "$v" = "$BASE" ] || die "$manifest tem version = \"$v\", esperado \"$BASE\" (alpha/beta/rc nao entram no Cargo)"
done

if [ -n "$(git status --porcelain --untracked-files=no)" ] && [ "${RELEASE_ALLOW_DIRTY:-0}" != 1 ]; then
  die "ha alteracoes nao commitadas (RELEASE_ALLOW_DIRTY=1 para ignorar em teste)"
fi
SDE=${SOURCE_DATE_EPOCH:-$(git log -1 --format=%ct)}
COMMIT=$(git rev-parse --short=12 HEAD)

if [ "${RELEASE_SKIP_BUILD:-0}" != 1 ]; then
  # Mesmas flags do verify.sh (o cache do target/ e o mesmo).
  export RUSTFLAGS="-D warnings"
  echo "package-release: build release ($WIN)"
  cargo_release --workspace --target "$WIN"
  scripts/build-luau.sh
fi

for exe in rterm.exe rusty-config.exe rusty-prompt.exe rusty-utils.exe; do
  [ -f "$REL/$exe" ] || die "falta $REL/$exe (rode sem RELEASE_SKIP_BUILD=1)"
done
[ -f "$ROOT/target/mods/rusty-luau.dll" ] || die "falta target/mods/rusty-luau.dll (scripts/build-luau.sh)"
[ -f "$REL/rusty_mods.dll" ] || die "falta $REL/rusty_mods.dll (cargo build --release --workspace)"
[ -f "$REL/rusty_ui.dll" ] || die "falta $REL/rusty_ui.dll (cargo build --release --workspace)"
scripts/check-size.sh || die "tamanho acima do limite (scripts/check-size.sh)"

# ---- staging: a arvore do zip, com o mesmo layout do repositorio para que scripts/install.ps1 ache
# os arquivos com a mesma busca que usa no repositorio (rterm.exe na raiz; shell\ e utils\shell\).
rm -rf "$STAGE"
PKG="$STAGE/$NAME"
mkdir -p "$PKG/scripts" "$PKG/shell" "$PKG/utils/shell" "$PKG/docs"

FILES=(
  "$REL/rterm.exe:rterm.exe"
  "$REL/rusty-config.exe:rusty-config.exe"
  "$REL/rusty-prompt.exe:rusty-prompt.exe"
  "$REL/rusty-utils.exe:rusty-utils.exe"
  "$ROOT/target/mods/rusty-luau.dll:rusty-luau.dll"
  "$REL/rusty_mods.dll:rusty_mods.dll"
  "$REL/rusty_ui.dll:rusty_ui.dll"
  "$ROOT/README.md:README.md"
  "$ROOT/README.en.md:README.en.md"
  "$ROOT/config.example.ini:config.example.ini"
  "$ROOT/scripts/install.ps1:scripts/install.ps1"
  "$ROOT/scripts/uninstall.ps1:scripts/uninstall.ps1"
  "$ROOT/shell/rusty-init.ps1:shell/rusty-init.ps1"
  "$ROOT/utils/shell/rusty-unix.ps1:utils/shell/rusty-unix.ps1"
  "$ROOT/docs/INSTALL.md:docs/INSTALL.md"
  "$ROOT/docs/WINDOWS-CHECKLIST.md:docs/WINDOWS-CHECKLIST.md"
  "$ROOT/docs/MODS.md:docs/MODS.md"
  "$ROOT/docs/MODDING.md:docs/MODDING.md"
  "$ROOT/docs/MODDING.en.md:docs/MODDING.en.md"
  "$ROOT/LICENSE:LICENSE"
  "$ROOT/vendor/luau/LICENSE.txt:docs/LICENSE-luau.txt"
  "$ROOT/vendor/luau/lua_LICENSE.txt:docs/LICENSE-lua.txt"
)
for pair in "${FILES[@]}"; do
  src=${pair%%:*}
  dst=${pair#*:}
  [ -f "$src" ] || die "falta $src"
  cp "$src" "$PKG/$dst"
done
cp -r "$ROOT/docs/mods-examples" "$PKG/docs/mods-examples"
cp -r "$ROOT/docs/mods-template" "$PKG/docs/mods-template"

{
  echo "Rusty $VERSION"
  echo "commit: $COMMIT"
  echo "data: $(date -u -d "@$SDE" +%Y-%m-%dT%H:%M:%SZ)"
  echo "alvo: $WIN (MinGW-w64)"
  if [[ "$VERSION" == *-* ]]; then
    echo "status: pre-release. Validado sob Wine 9; validacao em Windows real pendente (docs/WINDOWS-CHECKLIST.md)."
  fi
} > "$PKG/VERSION.txt"

# Datas fixas e lista ordenada: mesma entrada, mesmo zip.
find "$PKG" -exec touch -h -d "@$SDE" {} +
(cd "$STAGE" && find "$NAME" -type f | LC_ALL=C sort) > "$STAGE/list.txt"

# ---- zip: `zip` quando existe; senao o modulo zipfile do Python (mesmo resultado, mesma ordem).
ZIP_TMP="$STAGE/$NAME.zip"
rm -f "$ZIP_TMP"
if [ -z "${RUSTY_ZIP_PYTHON:-}" ] && command -v zip >/dev/null 2>&1; then
  (cd "$STAGE" && zip -X -D -9 -q "$ZIP_TMP" -@ < "$STAGE/list.txt")
else
  python3 -I - "$STAGE" "$ZIP_TMP" "$SDE" <<'PY'
import os
import sys
import time
import zipfile

stage, out, sde = sys.argv[1], sys.argv[2], int(sys.argv[3])
with open(os.path.join(stage, "list.txt"), encoding="utf-8") as f:
    names = [line.rstrip("\n") for line in f if line.strip()]
stamp = time.gmtime(sde)[:6]
with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
    for name in names:
        info = zipfile.ZipInfo(name, date_time=stamp)
        info.compress_type = zipfile.ZIP_DEFLATED
        info.external_attr = 0o644 << 16
        with open(os.path.join(stage, name), "rb") as f:
            z.writestr(info, f.read(), compresslevel=9)
PY
fi

# ---- dist/: so os artefatos desta versao.
rm -rf "$DIST"
mkdir -p "$DIST"
cp "$ZIP_TMP" "$DIST/$NAME.zip"
cp "$REL/rterm.exe" "$DIST/rterm.exe"
# O MSI sai da mesma pasta de pacote que o zip (installer/rusty.wxs; ver scripts/build-msi.sh).
"$ROOT/scripts/build-msi.sh" "$VERSION" "$PKG" "$DIST/$NAME.msi" || die "MSI falhou (scripts/build-msi.sh; wixl do msitools, ou MSI_TOOL=wix3)"
(cd "$DIST" && sha256sum "$NAME.zip" "$NAME.msi" rterm.exe > SHA256SUMS.txt)

# ---- conferencia do zip: testzip, entradas obrigatorias, rterm.exe igual ao avulso.
python3 -I - "$DIST/$NAME.zip" "$DIST/rterm.exe" "$NAME" <<'PY'
import hashlib
import sys
import zipfile

zip_path, exe_path, name = sys.argv[1], sys.argv[2], sys.argv[3]
required = [
    "rterm.exe", "rusty-config.exe", "rusty-prompt.exe", "rusty-utils.exe", "rusty-luau.dll", "rusty_mods.dll", "rusty_ui.dll",
    "README.md", "README.en.md", "config.example.ini", "VERSION.txt",
    "scripts/install.ps1", "scripts/uninstall.ps1", "shell/rusty-init.ps1", "utils/shell/rusty-unix.ps1",
    "docs/INSTALL.md", "docs/WINDOWS-CHECKLIST.md", "docs/MODS.md", "docs/MODDING.md", "docs/mods-template/hello/mod.ini",
]
with zipfile.ZipFile(zip_path) as z:
    bad = z.testzip()
    if bad is not None:
        sys.exit(f"package-release: zip corrompido em {bad}")
    entries = z.namelist()
    missing = [r for r in required if f"{name}/{r}" not in entries]
    if missing:
        sys.exit(f"package-release: faltam no zip: {missing}")
    if not any(e.startswith(f"{name}/docs/mods-examples/") for e in entries):
        sys.exit("package-release: docs/mods-examples ausente no zip")
    if any(e.endswith("/") or not e.startswith(f"{name}/") for e in entries):
        sys.exit("package-release: entrada fora da pasta do pacote ou diretorio no zip")
    inside = hashlib.sha256(z.read(f"{name}/rterm.exe")).hexdigest()
with open(exe_path, "rb") as f:
    outside = hashlib.sha256(f.read()).hexdigest()
if inside != outside:
    sys.exit("package-release: rterm.exe do zip difere do avulso")
print(f"package-release: zip ok ({len(entries)} entradas)")
PY

echo "package-release: $DIST/$NAME.zip ($(stat -c %s "$DIST/$NAME.zip") bytes)"
echo "package-release: $DIST/$NAME.msi ($(stat -c %s "$DIST/$NAME.msi") bytes)"
echo "package-release: $DIST/rterm.exe ($(stat -c %s "$DIST/rterm.exe") bytes, limite < $EXE_LIMIT)"
echo "package-release: SHA256SUMS.txt:"
sed 's/^/        /' "$DIST/SHA256SUMS.txt"
