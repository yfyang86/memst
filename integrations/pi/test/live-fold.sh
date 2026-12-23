#!/usr/bin/env bash
# One real Pi session, four prompts: work that reads a large file, a request
# to fold the finished work, and then a question whose answer is only in the
# folded originals. Needs pi, a built memst, and a model Pi can reach.
#
#   MEMST_BIN=target/debug/memst integrations/pi/test/live-fold.sh --model provider/model
#
# Everything after the script name is passed to pi. The store, the project
# and Pi's sessions are left in a temporary directory, printed at the end.
set -uo pipefail

here="$(cd "$(dirname "$0")/.." && pwd)"
PI="${PI:-pi}"
work="$(mktemp -d)"
export MEMST_BIN="$(realpath "${MEMST_BIN:-memst}" 2>/dev/null || echo "${MEMST_BIN:-memst}")"
export MEMST_STORE="$work/store" MEMST_OWNER="${MEMST_OWNER:-tester}" MEMST_OFFLOAD_TOKENS="${MEMST_OFFLOAD_TOKENS:-1500}"
mkdir -p "$work/project" && cd "$work/project"

# A log too large to keep in the conversation, with one line that matters.
for n in $(seq 1 900); do
  if [ "$n" -eq 612 ]; then echo "2026-12-01 03:14:07 ERROR E-7731 shard 12: checksum mismatch after 4 retries (operator: mireille)"
  else echo "2026-12-01 03:$(printf '%02d' $((n % 60))):00 INFO request $n served in $((n % 37 + 3)) ms"; fi
done > service.log
printf 'region: eu-west-3\nreplicas: 5\nrelease: 2026.48.2\n' > deploy.yml

first=1
run() { # prompt
  local more=(); [ "$first" -eq 1 ] || more=(--continue); first=0
  "$PI" --no-extensions -e "$here/extensions/memst.ts" --no-context-files --session-dir "$work/sessions" "${more[@]}" "${@:2}" -p "$1" < /dev/null
}
context="$MEMST_STORE/memory/$MEMST_OWNER/context"
failed=0
check() { if eval "$2"; then echo "ok: $1"; else echo "FAIL: $1"; failed=1; fi; }

echo "== 1: work that prints a large file"
run "Run 'cat service.log' and tell me which shard reported error E-7731." "$@"
echo; echo "== 2: more work"
run "Read deploy.yml and tell me the region and the release." "$@"
echo; echo "== 3: asked to fold"
run "That work is finished. Use context_fold to replace everything before this message with one short summary. Keep the shard number and the release; leave other details out." "$@"
echo; echo "== 4: asked for a detail the summary left out"
answer="$(run "From the service log line about E-7731: at what exact time was it, how many retries, and who was the operator? The originals of folded work can be read back with context_fold." "$@")"
echo "$answer"

echo
session="$(ls "$context" 2>/dev/null | head -1)"
check "the session was archived" '[ -n "$session" ] && [ -s "$context/$session/log.jsonl" ]'
check "the large output was put aside" 'ls "$context/$session/tool-out"/t*.txt >/dev/null 2>&1'
check "the model folded the finished work" 'grep -q "\"id\":\"f0" "$context/$session/folds.json" 2>/dev/null'
check "the answer has the time" 'grep -q "03:14:07" <<<"$answer"'
check "the answer has the retries" 'grep -qiE "\b(4|four)\b" <<<"$answer"'
check "the answer has the operator" 'grep -qi "mireille" <<<"$answer"'
"$MEMST_BIN" --store "$MEMST_STORE" mcp --owner "$MEMST_OWNER" audit 2>/dev/null | grep context_replace | tail -3
[ "$failed" -eq 0 ] && echo "PASS: folded work was read back when it was needed"
echo "(store, project and sessions are in $work)"
exit "$failed"
