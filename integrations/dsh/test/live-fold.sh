#!/usr/bin/env bash
# One real dsh session, four tasks: work that prints a large file, a request
# to fold the finished work, and then a question whose answer is only in the
# folded originals. Needs dsh (0.3.0-rc.4 or later), a built memst, and a
# model dsh can reach (DEEPSEEK_API_KEY, or a provider in the profile).
#
#   MEMST_BIN=target/debug/memst integrations/dsh/test/live-fold.sh
#
# A new DSH_HOME, the store and the project are made in a temporary
# directory and left there, printed at the end. The profile made here turns
# off dsh's upload of the session log with model requests; the test does
# not need it.
set -uo pipefail

here="$(cd "$(dirname "$0")/.." && pwd)"
DSH="${DSH:-dsh}"
work="$(mktemp -d)"
export DSH_HOME="$work/dsh-home"
export MEMST_BIN="$(realpath "${MEMST_BIN:-memst}" 2>/dev/null || echo "${MEMST_BIN:-memst}")"
export MEMST_STORE="$work/store" MEMST_OWNER="${MEMST_OWNER:-tester}" MEMST_OFFLOAD_TOKENS="${MEMST_OFFLOAD_TOKENS:-1500}"
mkdir -p "$work/project" && cd "$work/project"

"$DSH" plugin --profile headless add "$here" > "$work/install.log" 2>&1 || { echo "FAIL: the plugin did not install; see $work/install.log"; exit 1; }
cat > "$DSH_HOME/profiles/headless/cordis.patch.yml" <<'P'
- id: session-log-deepseek
  config:
    enabled: false
P

# A log too large to keep in the conversation, with one line that matters.
for n in $(seq 1 900); do
  if [ "$n" -eq 612 ]; then echo "2026-12-01 03:14:07 ERROR E-7731 shard 12: checksum mismatch after 4 retries (operator: mireille)"
  else echo "2026-12-01 03:$(printf '%02d' $((n % 60))):00 INFO request $n served in $((n % 37 + 3)) ms"; fi
done > service.log
printf 'region: eu-west-3\nreplicas: 5\nrelease: 2026.48.2\n' > deploy.yml
# dsh tells the model to search a file and not print it, so the large output
# comes from a program, which can only be run.
printf '#!/bin/sh\necho "nightly report"\ncat "$(dirname "$0")/service.log"\n' > report.sh && chmod +x report.sh

session=""
run() { # task
  local more=(); [ -z "$session" ] || more=(--session-id "$session")
  timeout "${TASK_TIMEOUT:-300}" "$DSH" headless --approval-policy never "${more[@]}" "$1" < /dev/null 2>> "$work/stderr.log" || echo "(the task ended with status $?)"
  [ -n "$session" ] || session="$(ls "$MEMST_STORE/memory/$MEMST_OWNER/context" 2>/dev/null | head -1)"
}
context="$MEMST_STORE/memory/$MEMST_OWNER/context"
failed=0
check() { if eval "$2"; then echo "ok: $1"; else echo "FAIL: $1"; failed=1; fi; }

echo "== 1: work that prints a large file"
run "Run ./report.sh as it is, with no pipe or filter, and tell me which shard its output says reported error E-7731."
echo; echo "== 2: more work (session $session)"
run "Read deploy.yml and tell me the region and the release."
echo; echo "== 3: asked to fold"
run "That work is finished. Use context_fold to replace everything before this message with one short summary. Keep the shard number and the release; leave other details out."
echo; echo "== 4: asked for a detail the summary left out"
answer="$(run "From the report's line about E-7731: at what exact time was it, how many retries, and who was the operator? Do not run the report or read its log again: the originals of folded work can be read back with context_fold.")"
echo "$answer"

echo
check "the session was archived" '[ -n "$session" ] && [ -s "$context/$session/log.jsonl" ]'
check "one session, not four" '[ "$(ls "$context" | wc -l)" -eq 1 ]'
check "the large output was put aside" 'ls "$context/$session/tool-out"/t*.txt >/dev/null 2>&1'
check "the model folded the finished work" 'grep -q "\"id\":\"f0" "$context/$session/folds.json" 2>/dev/null'
# dsh's log is compressed; that the fold is on its surface shows in what it sent back to be archived.
check "dsh sends the fold in place of the folded messages" 'grep -q "\"order\":\[\"m000001\",\"f000001\"" "$context/$session/state.json"'
check "the answer has the time" 'grep -q "03:14:07" <<<"$answer"'
check "the answer has the retries" 'grep -qiE "\b(4|four)\b" <<<"$answer"'
check "the answer has the operator" 'grep -qi "mireille" <<<"$answer"'
"$MEMST_BIN" --store "$MEMST_STORE" mcp --owner "$MEMST_OWNER" audit 2>/dev/null | grep -E "context_replace" | tail -3
grep -h "^memst:" "$work/stderr.log" | sort | uniq -c | head -5
[ "$failed" -eq 0 ] && echo "PASS: folded work was read back when it was needed"
echo "(dsh home, store and project are in $work)"
exit "$failed"
