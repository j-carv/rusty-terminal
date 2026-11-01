#!/usr/bin/env bash
# Falha se Cargo.toml tiver dependencia que nao esteja na tabela aprovada de DEPS.md.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"

# Crates aprovados: primeira coluna das linhas de tabela de DEPS.md (pula cabecalho e separador).
approved=$(awk -F'|' '/^\|/ { n++; if (n > 2) { gsub(/[ `]/, "", $2); if ($2 != "") print $2 } }' "$ROOT/DEPS.md")

# Entradas de dependencia no Cargo.toml: chaves dentro de [*dependencies] e
# tabelas no formato [dependencies.nome].
found=$(awk '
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
' "$ROOT/Cargo.toml")

status=0
for dep in $found; do
  if ! grep -qx -- "$dep" <<<"$approved"; then
    echo "check-deps: dependencia nao aprovada em DEPS.md: $dep" >&2
    status=1
  fi
done
[ "$status" -eq 0 ] && echo "check-deps: ok ($(wc -w <<<"$found") dependencias, todas aprovadas)"
exit "$status"
