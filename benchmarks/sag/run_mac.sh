#!/usr/bin/env bash
# The multi-hop search benchmark on another machine (written for a Mac; works on Linux).
#
#   benchmarks/sag/run_mac.sh                 # build, test, fetch data, replay from the journal
#   STEPS="replay" benchmarks/sag/run_mac.sh  # only some steps
#
# Steps, in order (STEPS chooses; the default is the first five, which need no key and
# make no request to any model):
#
#   build    cargo build of the command line and the benchmark runner
#   test     cargo test of memst-sag (TEST_ALL=1 for the whole workspace)
#   data     the six benchmark files from Hugging Face, at a pinned revision
#   journal  unpack the journal of every answer the hosted judge gave
#   replay   MuSiQue and 2WikiMultiHopQA from the journal; must match the committed runs
#   local    a judge on this machine: needs LOCAL_MODEL (and LOCAL_URL if not Ollama's)
#   memory   the sixty LongMemEval-S questions with that judge: needs LOCAL_MODEL,
#            MEMST_LLM_API_KEY for the agent's model, and the LongMemEval-S file
#
# Settings (environment):
#   LOCAL_MODEL   the model name your local server knows, e.g. qwen2.5:14b
#   LOCAL_URL     its chat completions address (default http://localhost:11434/v1/chat/completions)
#   LOCAL_LIMIT   how many MuSiQue questions for the local judge (default 100; try 10 first)
#   LOCAL_FORM    chat-number (default) or chat-order
#   WORKERS       parallel questions for the replay (default: the number of cores)
#   LOCAL_WORKERS parallel questions for the local judge (default 2)
#   OUT           where results go (default benchmarks/results/sag/mac)
#   AGENT_MODEL   the agent's model for the memory step (default deepseek-flash)
#
# No key is read from or written to any file. Nothing here spends money except the
# memory step, which calls the agent's model.
set -euo pipefail

cd "$(dirname "$0")/../.."
ROOT=$PWD
STEPS=${STEPS:-"build test data journal replay"}
OUT=${OUT:-benchmarks/results/sag/mac}
DATA=third/sag
JOURNAL=third/sag-journal
REVISION=5ec05b38deecc3318bb432c69865959c56058990
LOCAL_URL=${LOCAL_URL:-http://localhost:11434/v1/chat/completions}
LOCAL_LIMIT=${LOCAL_LIMIT:-100}
LOCAL_FORM=${LOCAL_FORM:-chat-number}
LOCAL_WORKERS=${LOCAL_WORKERS:-2}
AGENT_MODEL=${AGENT_MODEL:-deepseek-flash}
WORKERS=${WORKERS:-$( (sysctl -n hw.ncpu 2>/dev/null || nproc 2>/dev/null || echo 4) | head -1)}
BENCH=target/release/examples/bench
export HELIX_TELEMETRY_LEVEL=off

mkdir -p "$OUT"
say() { printf '\n== %s\n' "$*"; }
fail() { printf '\nFAILED: %s\n' "$*" >&2; exit 1; }
wants() { case " $STEPS " in *" $1 "*) return 0 ;; *) return 1 ;; esac; }

# Recall@10 and the rest of one result file, as one line.
score() {
python3 - "$@" <<'PY'
import json, sys
for path in sys.argv[1:]:
    rows = [json.loads(line) for line in open(path) if line.strip()]
    if not rows:
        print(f"{path}: no rows"); continue
    n = len(rows)
    mean = lambda f: sum(f(r) for r in rows) / n
    print(f"{path}: {n} questions | recall@10 {100 * mean(lambda r: r['metrics']['Recall@10']):.2f}"
          f" | all evidence in ten {100 * mean(lambda r: r['metrics']['AllEvidence@10']):.1f}%"
          f" | after the first round {100 * mean(lambda r: r['stages']['h0']['Recall@10']):.2f}"
          f" | BM25 alone {100 * mean(lambda r: r['stages']['bm25']['Recall@10']):.2f}"
          f" | judgments {mean(lambda r: r['judgments']):.1f}")
PY
}

# Are two runs the same, question by question? Prints what differs and fails if anything does.
same() {
python3 - "$1" "$2" <<'PY'
import json, sys
load = lambda p: {r["question_index"]: r for r in map(json.loads, filter(str.strip, open(p)))}
ours, theirs = load(sys.argv[1]), load(sys.argv[2])
missing = sorted(set(theirs) - set(ours))
differ = [i for i in sorted(set(ours) & set(theirs)) if ours[i]["documents"] != theirs[i]["documents"]]
print(f"{len(ours)} questions here, {len(theirs)} committed; {len(missing)} missing here; "
      f"{len(differ)} with a different first ten")
if differ:
    print("first differences (question_index):", differ[:10])
sys.exit(1 if missing or differ else 0)
PY
}

if wants build; then
    say "build"
    cargo build --release -p memst-cli
    cargo build --release -p memst-sag --example bench
    ./target/release/memst --version
fi

if wants test; then
    say "test"
    if [ "${TEST_ALL:-0}" = 1 ]; then
        cargo test --workspace --exclude memst-py
    else
        # tests/reference.rs holds the tokenizer, the chunker and 44 searches against a
        # fixture made by SAG2's own code: a dependency that behaves differently here shows there.
        cargo test -p memst-sag
    fi
fi

if wants data; then
    say "data (osunlp/HippoRAG_2 at $REVISION)"
    mkdir -p "$DATA"
    for name in musique 2wikimultihopqa hotpotqa; do
        for part in "" _corpus; do
            file="$DATA/$name$part.json"
            if [ ! -s "$file" ]; then
                echo "fetching $name$part.json"
                curl -fsSL --retry 3 -o "$file.part" \
                    "https://huggingface.co/datasets/osunlp/HippoRAG_2/resolve/$REVISION/$name$part.json"
                mv "$file.part" "$file"
            fi
        done
    done
    ls -l "$DATA" | awk 'NR>1 {print "  " $NF ": " $5 " bytes"}'
fi

if wants journal; then
    say "journal"
    if [ ! -d "$JOURNAL/journal" ]; then
        mkdir -p "$JOURNAL"
        tar -xJf benchmarks/results/sag/journal-jev.tar.xz -C "$JOURNAL"
    fi
    echo "$(find "$JOURNAL/journal" -type f | wc -l | tr -d ' ') answers in $JOURNAL/journal"
fi

if wants replay; then
    say "replay from the journal (no request is made)"
    [ -x "$BENCH" ] || fail "no $BENCH: run the build step"
    [ -d "$JOURNAL/journal" ] || fail "no journal: run the journal step"
    status=0
    for name in musique 2wikimultihopqa; do
        [ -s "$DATA/$name.json" ] || fail "no $DATA/$name.json: run the data step"
        rows="$OUT/$name-replay.jsonl"
        rm -f "$rows"
        "$BENCH" "$DATA" "$name" jev "$rows" --journal "$JOURNAL/journal" --offline --workers "$WORKERS" \
            2> "$OUT/$name-replay.log" | tail -1 > "$OUT/$name-replay.summary" || true
        cat "$OUT/$name-replay.summary"
        grep -q '"requests":0' "$OUT/$name-replay.summary" || { echo "  requests were made, or the run did not finish"; status=1; }
        grep -q '"failed":\[\]' "$OUT/$name-replay.summary" || { echo "  some questions failed; see $OUT/$name-replay.log"; status=1; }
        score "$rows" "benchmarks/results/sag/sprint32/$name-jev.jsonl"
        same "$rows" "benchmarks/results/sag/sprint32/$name-jev.jsonl" || status=1
    done
    if [ $status = 0 ]; then
        echo
        echo "PASS: this machine gives the committed results (MuSiQue 86.27, 2Wiki 97.67)."
    else
        fail "the replay differs from the committed runs. A message naming a hash in the log means this machine built a different request: note the question and stop."
    fi
fi

if wants local; then
    say "a judge on this machine"
    [ -n "${LOCAL_MODEL:-}" ] || fail "set LOCAL_MODEL to the model your local server serves (and LOCAL_URL if it is not $LOCAL_URL)"
    [ -x "$BENCH" ] || fail "no $BENCH: run the build step"
    tag=$(printf '%s' "$LOCAL_MODEL" | tr -c 'A-Za-z0-9._-' '_')
    rows="$OUT/musique-$LOCAL_FORM-$tag.jsonl"
    echo "model $LOCAL_MODEL at $LOCAL_URL, $LOCAL_LIMIT questions, as $LOCAL_FORM"
    echo "rows: $rows (an interrupted run continues from them)"
    started=$(date +%s)
    "$BENCH" "$DATA" musique "$LOCAL_FORM" "$rows" --limit "$LOCAL_LIMIT" --workers "$LOCAL_WORKERS" \
        --journal "$OUT/journal-$tag" --url "$LOCAL_URL" --model "$LOCAL_MODEL" | tail -1 | tee "$OUT/musique-$LOCAL_FORM-$tag.summary"
    echo "minutes: $(( ($(date +%s) - started) / 60 ))"
    score "$rows"
    cat <<'NOTE'
To compare, on the first hundred MuSiQue questions: Jev 87.17, deepseek-flash by number
86.33 and by order 83.00, BM25 alone about 54.
A reply that cannot be read does not stop the run: its passages count as not needed. If
recall@10 is near BM25's, open a file under the journal folder and look at what the model wrote.
NOTE
fi

if wants memory; then
    say "memory: sixty LongMemEval-S questions with the local judge, no hops"
    [ -n "${LOCAL_MODEL:-}" ] || fail "set LOCAL_MODEL"
    [ -n "${MEMST_LLM_API_KEY:-}" ] || fail "set MEMST_LLM_API_KEY for the agent's model ($AGENT_MODEL)"
    LME=third/longmemeval/longmemeval_s_cleaned.json
    [ -s "$LME" ] || fail "no $LME (see benchmarks/harness/README.md for the download)"
    grep -q "Round 16" benchmarks/sessions/README.md || fail "write the criterion and what you expect as 'Round 16' in benchmarks/sessions/README.md first, as every round has"
    MEMST_JUDGE_URL=$LOCAL_URL MEMST_JUDGE_MODEL=$LOCAL_MODEL MEMST_JUDGE_KEY=${MEMST_JUDGE_KEY:-none} \
    python3 -m benchmarks.sessions.lme --data "$LME" --memst target/release/memst --model "$AGENT_MODEL" \
        --workers "$LOCAL_WORKERS" --search hops --search-hops 0 --judge "$LOCAL_FORM" \
        --compare benchmarks/results/sessions-round14-judge-only/answers.jsonl \
        --out benchmarks/results/sessions-round16-local-judge
    echo "To compare: 83.3% with Jev and no hops, 83.3% with embeddings, 71.7% by keyword."
fi

say "done: $STEPS"
case "$OUT" in /*) echo "results in $OUT" ;; *) echo "results in $ROOT/$OUT" ;; esac
