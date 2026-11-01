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

# Garante um $DISPLAY (Xvfb) para executar programas com janela sob Wine. Define XVFB_PID se
# subiu um servidor; quem chama deve encerra-lo (kill "$XVFB_PID") no trap de saida.
ensure_display() {
  XVFB_PID=""
  if [ -n "${DISPLAY:-}" ] && [ -e "/tmp/.X11-unix/X${DISPLAY#:}" ]; then return; fi
  local n=${CHECK_DISPLAY:-97}
  if [ -e "/tmp/.X11-unix/X$n" ]; then export DISPLAY=":$n"; return; fi
  Xvfb ":$n" -screen 0 1280x800x24 >/dev/null 2>&1 &
  XVFB_PID=$!
  for _ in $(seq 50); do [ -e "/tmp/.X11-unix/X$n" ] && break; sleep 0.1; done
  export DISPLAY=":$n"
}

# Roda "$@" sob Wine com um stdin que nunca fecha. Wine 9 repassa ao filho do pseudo console os
# handles padrao do pai (BLOCKED.md); sem isso o cmd.exe le EOF e sai na hora.
wine_with_open_stdin() {
  local fifo
  fifo=$(mktemp -u)
  mkfifo "$fifo"
  exec 3<>"$fifo"
  rm -f "$fifo"
  local rc=0
  WINEDEBUG=-all timeout 60 wine "$@" <&3 2>/dev/null || rc=$?
  exec 3>&-
  return $rc
}

# Working set (KB) de um processo Wine com uma janela vazia (scripts/ram-baseline/empty_window.rs):
# o piso do Wine para qualquer programa com janela. Precisa de $DISPLAY (ensure_display).
wine_window_baseline_kb() {
  local root out
  root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
  mkdir -p "$root/target/ram-baseline"
  rustc --edition 2021 --target x86_64-pc-windows-gnu -C opt-level=z -C panic=abort \
    "$root/scripts/ram-baseline/empty_window.rs" -o "$root/target/ram-baseline/empty_window.exe" || return 1
  out=$(WINEDEBUG=-all timeout 60 wine "$root/target/ram-baseline/empty_window.exe" 2>/dev/null | tr -d '\r' | grep working_set_kb= | tail -n1)
  sed -n 's/.*working_set_kb=\([0-9]*\).*/\1/p' <<<"$out"
}
