#!/usr/bin/env bash
# Falha se algum Cargo.toml do workspace (raiz e utils/) tiver dependencia que nao esteja na
# tabela aprovada de DEPS.md.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"

# Crates aprovados: primeira coluna das linhas de tabela de DEPS.md (pula cabecalho e separador).
approved=$(awk -F'|' '/^\|/ { n++; if (n > 2) { gsub(/[ `]/, "", $2); if ($2 != "") print $2 } }' "$ROOT/DEPS.md")

# Entradas de dependencia em cada Cargo.toml do workspace: chaves dentro de [*dependencies] e
# tabelas no formato [dependencies.nome].
found=$(for manifest in "$ROOT/Cargo.toml" "$ROOT"/utils/Cargo.toml "$ROOT"/mods-dll/Cargo.toml "$ROOT"/ui-dll/Cargo.toml "$ROOT"/setup/Cargo.toml; do awk '
  /^\[/ {
    sec = $0; gsub(/[\[\] \t]/, "", sec); insec = 0
    if (sec ~ /(^|\.)(dev-|build-)?dependencies$/) insec = 1
    else if (match(sec, /(^|\.)(dev-|build-)?dependencies\./)) {
      name = substr(sec, RSTART + RLENGTH); print name
    }
    next
  }
  insec && /^[ \t]*[A-Za-z0-9_-]+[ \t]*=/ {
    k = $0; sub(/[ \t]*=.*/, "", k); gsub(/[ \t]/, "", k); print k
  }
' "$manifest"; done)

status=0
for dep in $found; do
  if ! grep -qx -- "$dep" <<<"$approved"; then
    echo "check-deps: dependencia nao aprovada em DEPS.md: $dep" >&2
    status=1
  fi
done
[ "$status" -eq 0 ] && echo "check-deps: ok ($(wc -w <<<"$found") dependencias, todas aprovadas)"
exit "$status"
