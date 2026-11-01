# Funcoes compartilhadas pelos scripts .sh (nao executar diretamente).

repo_root() { cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd; }

# Milestone atual: variavel MILESTONE ou a linha "**Milestone atual:** Mx" do PROGRESS.md.
current_milestone() {
  if [ -n "${MILESTONE:-}" ]; then echo "$MILESTONE"; return; fi
  sed -n 's/^\*\*Milestone atual:\*\* *\(M[0-9]*\).*/\1/p' "$ROOT/PROGRESS.md" | head -n1
}

# Limite de RAM em KB para o milestone dado, de scripts/ram-limits.txt.
ram_limit_kb() {
  awk -v m="$1" '$1 !~ /^#/ && $1 == m { print $2; exit }' "$ROOT/scripts/ram-limits.txt"
}
