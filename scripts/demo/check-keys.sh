#!/usr/bin/env bash
# End-to-end keyboard check under Wine (M4 item 7): presses real keys (SendInput) in the real
# rterm window, with keyecho.exe running inside as the console program, and compares
#   * the exact bytes rterm wrote to the PTY (RTERM_INPUT_LOG), and
#   * what the console program saw (console input records / raw VT bytes)
# with scripts/demo/keys.expected and keys-bytes.expected. See keyecho.rs, keyinject.rs and the
# Wine notes in BLOCKED.md for what each run can and cannot see under Wine 9.
#
# Not part of scripts/verify.sh: it needs a display, a private Wine prefix and about a minute.
# Prints the key-to-pixel latency of the run too (Wine numbers, not Windows ones).
#
# Usage: scripts/demo/check-keys.sh        env: EXE, CHECK_DISPLAY (as keyecho.sh)
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
DEMO="$ROOT/scripts/demo"
OUTDIR="$ROOT/target/demo"
mkdir -p "$OUTDIR"
export KEYECHO_CASE_TIMEOUT="${KEYECHO_CASE_TIMEOUT:-5}"
export RTERM_LATENCY_LOG=1

status=0
compare() { # name cases expected result
  local name=$1 expected=$2 result=$3
  if diff <(sed 's/[[:space:]]*$//' "$expected") <(sed 's/[[:space:]]*$//' "$result") >"$OUTDIR/$name.diff"; then
    echo "PASS  $name ($(wc -l <"$result") cases)"
  else
    echo "FAIL  $name"
    sed 's/^/        /' "$OUTDIR/$name.diff"
    status=1
  fi
}

# Run 1: console input records (what a console program sees under Wine 9, modifiers included).
RTERM_KEYECHO_EVENTS=0 "$DEMO/keyecho.sh" "$DEMO/keys.txt" "$OUTDIR/keys.result" >/dev/null
compare keys-records "$DEMO/keys.expected" "$OUTDIR/keys.result"
latency_err="$OUTDIR/keyecho-rterm.err"
cp "$latency_err" "$OUTDIR/keys-records-rterm.err"

# Run 2: raw VT input mode (ENABLE_VIRTUAL_TERMINAL_INPUT) read with ReadFile.
"$DEMO/keyecho.sh" "$DEMO/keys-bytes.txt" "$OUTDIR/keys-bytes.result" >/dev/null
compare keys-bytes "$DEMO/keys-bytes.expected" "$OUTDIR/keys-bytes.result"

# Latency of the records run: key down to the paint of its echo (keyecho prints a line per key).
grep -h -o 'latency key-to-pixel [0-9]* us' "$OUTDIR/keys-records-rterm.err" \
  | awk '{print $3}' | sort -n | awk '
    { v[NR] = $1 }
    END {
      if (NR == 0) { print "latency: no samples"; exit }
      printf "latency key-to-pixel under Wine: %d samples, median %.1f ms, p95 %.1f ms, max %.1f ms\n",
        NR, v[int((NR + 1) / 2)] / 1000, v[int(NR * 0.95 + 0.5)] / 1000, v[NR] / 1000
    }'
exit "$status"
