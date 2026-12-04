# Funcoes compartilhadas pelos scripts .sh (nao executar diretamente).

# Prefixo Wine privado deste checkout. Cada worktree tem o seu target/, logo o seu wineserver e o
# seu namespace de janelas. Com o ~/.wine compartilhado, tests/window.rs (FindWindowW so com a
# classe) podia pegar a janela rterm de outro checkout que roda ao mesmo tempo. Um WINEPREFIX ja
# definido no ambiente continua valendo. Ver docs/ENVIRONMENT.md, "Prefixo Wine por checkout".
_rterm_checkout="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

# O Wine 9.0 do Ubuntu 24.04 aborta na partida ("free(): invalid pointer", antes de criar o prefixo)
# quando TMPDIR esta definida, com qualquer valor. Os scripts e o runner do cargo herdam o ambiente
# daqui, entao ela sai. Ver docs/ENVIRONMENT.md, "Container novo".
unset TMPDIR
export WINEPREFIX="${WINEPREFIX:-$_rterm_checkout/target/wineprefix}"

# Build de release (cargo build --release mais os argumentos dados): a biblioteca padrao e recompilada
# junto (-Zbuild-std, componente rust-src do rust-toolchain.toml) sem o recurso "backtrace", que o
# Rusty nao usa (tem o proprio registro de falhas, platform/crash.rs) e que pesa ~140 KB em cada
# binario. RUSTC_BOOTSTRAP=1 libera a opcao -Z no toolchain estavel fixado e vale so para este
# comando: testes, clippy e builds de debug continuam no estavel puro. Exige --target nos argumentos.
# Ver docs/ENVIRONMENT.md, "Passe de tamanho E".
cargo_release() {
  RUSTC_BOOTSTRAP=1 cargo build --release -Zbuild-std=std,panic_abort -Zbuild-std-features=panic-unwind "$@"
}

repo_root() { cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd; }

# Milestone atual: variavel MILESTONE ou a linha "**Milestone atual:** Mx" do PROGRESS.md.
current_milestone() {
  if [ -n "${MILESTONE:-}" ]; then echo "$MILESTONE"; return; fi
  sed -n 's/^\*\*Milestone atual:\*\* *\(M[0-9]*\).*/\1/p' "$ROOT/PROGRESS.md" | head -n1
}

# Limites de RAM do milestone dado, de scripts/ram-limits.txt: alvo_ws falha_ws alvo_priv falha_priv
# (so os que a linha tiver; vazio se o milestone nao tiver linha). Ver o cabecalho do arquivo.
ram_limit_fields() {
  awk -v m="$1" '$1 !~ /^#/ && $1 == m { $1 = ""; sub(/^ +/, ""); print; exit }' "$ROOT/scripts/ram-limits.txt"
}

# Cria o prefixo $WINEPREFIX se ainda nao existe: wineboot -i sem janelas (alguns segundos no
# container; o primeiro uso pode demorar mais). So volta depois que o wineserver dele terminou.
# Idempotente: o marcador $WINEPREFIX/.rterm-ready diz que a criacao acabou. Uma trava (flock)
# impede dois scripts do mesmo checkout de criar o mesmo prefixo ao mesmo tempo. Log da criacao
# em target/wineprefix-init.log.
ensure_wineprefix() {
  local ready="$WINEPREFIX/.rterm-ready" log
  [ -e "$ready" ] && return 0
  log="$(dirname "$WINEPREFIX")/wineprefix-init.log"
  mkdir -p "$(dirname "$WINEPREFIX")"
  (
    flock 9
    if [ -e "$ready" ]; then exit 0; fi
    echo "wine: criando o prefixo $WINEPREFIX (so na primeira vez)" >&2
    # winemenubuilder desligado: nao cria atalhos em ~/.local para cada checkout.
    if ! WINEDEBUG=-all WINEDLLOVERRIDES="winemenubuilder.exe=d" timeout 600 wineboot -i >"$log" 2>&1; then
      echo "wine: nao foi possivel criar o prefixo; veja $log" >&2
      exit 1
    fi
    WINEDEBUG=-all timeout 300 wineserver -w || true
    touch "$ready"
  ) 9>"$WINEPREFIX.lock"
}

# Prepara o Wine para programas com janela: o prefixo deste checkout (ensure_wineprefix) e um
# $DISPLAY (Xvfb). Todo script que roda o Wine com janela chama isto antes. Define XVFB_PID se
# subiu um servidor; quem chama deve encerra-lo (kill "$XVFB_PID") no trap de saida. Falha (codigo
# 1) se nao houver como obter um display: quem chama usa `set -e`, entao o script para.
ensure_display() {
  ensure_wineprefix
  _ensure_xvfb
}

# CHECK_DISPLAY e so o NUMERO do display, sem os dois-pontos: CHECK_DISPLAY=77 e o display :77
# (socket /tmp/.X11-unix/X77, lock /tmp/.X77-lock). Padrao 97. Se o numero ja tem um servidor que
# responde, ele e usado como esta; se o numero tem so restos (socket ou lock de um servidor morto),
# eles sao removidos e um Xvfb novo sobe ali; se um servidor vivo ocupa o numero mas nao responde
# (subindo ou travado), ele nao e tocado e o proximo numero e tentado.

# Socket e lock do display de numero $1.
_x_socket() { echo "/tmp/.X11-unix/X$1"; }
_x_lock() { echo "/tmp/.X$1-lock"; }

# Sai 0 se um processo vivo e dono do lock do display $1 (o pid escrito no lock). Em duvida (pid
# reaproveitado por outro processo) conta como dono: o pior caso e pular o numero, nunca tirar o
# socket de um servidor vivo.
_x_owner_alive() {
  local lock pid
  lock=$(_x_lock "$1")
  [ -r "$lock" ] || return 1
  pid=$(tr -dc '0-9' <"$lock")
  [ -n "$pid" ] || return 1
  kill -0 "$pid" 2>/dev/null || [ -d "/proc/$pid" ]
}

# Sai 0 se o servidor do display $1 responde. Usa xdpyinfo ou xset se existirem; senao um connect()
# ao socket (um socket velho, sem servidor, da ECONNREFUSED); senao, o dono vivo do lock.
_x_answers() {
  local n=$1
  if command -v xdpyinfo >/dev/null 2>&1; then xdpyinfo -display ":$n" >/dev/null 2>&1; return; fi
  if command -v xset >/dev/null 2>&1; then xset -display ":$n" q >/dev/null 2>&1; return; fi
  if command -v python3 >/dev/null 2>&1; then
    python3 -I -c 'import socket, sys
s = socket.socket(socket.AF_UNIX)
s.settimeout(3)
try:
    s.connect(sys.argv[1])
except OSError:
    sys.exit(1)' "$(_x_socket "$1")" 2>/dev/null
    return
  fi
  _x_owner_alive "$1"
}

# Sobe um Xvfb no display $1, se o numero estiver livre, sob um flock por numero (dois scripts
# nao limpam nem sobem o mesmo numero ao mesmo tempo). Saidas: 0 e pid do Xvfb que subiu (ou nada,
# se ja havia um servidor que responde); 2 se um servidor vivo ocupa o numero mas nao responde;
# 3 se o Xvfb nao subiu.
_xvfb_start() {
  local n=$1 pid i
  (
    flock 9 || exit 3
    _x_answers "$n" && exit 0
    _x_owner_alive "$n" && exit 2
    rm -f "$(_x_socket "$n")" "$(_x_lock "$n")"
    # 9>&-: o Xvfb nao herda o flock (senao ele ficaria preso enquanto o servidor vivesse).
    Xvfb ":$n" -screen 0 1280x800x24 >/dev/null 2>&1 9>&- &
    pid=$!
    for i in $(seq 50); do
      if _x_answers "$n"; then echo "$pid"; exit 0; fi
      kill -0 "$pid" 2>/dev/null || exit 3
      sleep 0.1
    done
    kill "$pid" 2>/dev/null
    exit 3
  ) 9>"/tmp/.rterm-xvfb-$1.flock"
}

# Garante um $DISPLAY que responde (Xvfb). Uso interno de ensure_display.
_ensure_xvfb() {
  XVFB_PID=""
  local n out rc i
  # Um display local ja ligado que responde (:0, :74...) e usado como esta.
  if [[ "${DISPLAY:-}" =~ ^:([0-9]+)(\.[0-9]+)?$ ]] && _x_answers "${BASH_REMATCH[1]}"; then return 0; fi
  n=${CHECK_DISPLAY:-97}
  for i in $(seq 10); do
    rc=0
    out=$(_xvfb_start "$n") || rc=$?
    if [ "$rc" -eq 0 ]; then
      XVFB_PID=$out
      export DISPLAY=":$n"
      return 0
    fi
    n=$((n + 1))
  done
  echo "lib.sh: nenhum display X livre a partir de :${CHECK_DISPLAY:-97} (Xvfb instalado?)" >&2
  return 1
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

# Linha "working_set_kb=N private_kb=M" de um processo Wine com uma janela vazia
# (scripts/ram-baseline/empty_window.rs): o piso do Wine para qualquer programa com janela.
# Precisa de $DISPLAY (ensure_display). Sai vazia se a medicao falhar.
wine_window_baseline_line() {
  local root out
  root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
  mkdir -p "$root/target/ram-baseline"
  rustc --edition 2021 --target x86_64-pc-windows-gnu -C opt-level=z -C panic=abort \
    "$root/scripts/ram-baseline/empty_window.rs" -o "$root/target/ram-baseline/empty_window.exe" || return 1
  out=$(WINEDEBUG=-all timeout 60 wine "$root/target/ram-baseline/empty_window.exe" 2>/dev/null | tr -d '\r' | grep working_set_kb= | tail -n1)
  printf '%s\n' "$out"
}

# Working set (KB) da janela vazia: so o numero (bench.sh e check-ram.sh).
wine_window_baseline_kb() {
  sed -n 's/.*working_set_kb=\([0-9]*\).*/\1/p' <<<"$(wine_window_baseline_line)"
}
