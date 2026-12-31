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
#   probe    one small request to the local server, to see that it answers in the form asked
#            (the local and memory steps run it first by themselves)
#   memory   the sixty LongMemEval-S questions with that judge: needs LOCAL_MODEL,
#            MEMST_LLM_API_KEY for the agent's model, and the LongMemEval-S file
#   embed    the same sixty questions searched by meaning with an embedding model on this
#            machine, no judge: needs EMBED_MODEL (and EMBED_URL), and MEMST_LLM_API_KEY
#
# With LM Studio and a Qwen3 model:
#   STEPS=local LOCAL_MODEL=qwen3-14b LOCAL_URL=http://<host>:<port>/v1/chat/completions \
#       LOCAL_SUFFIX=/no_think LOCAL_LIMIT=10 benchmarks/sag/run_mac.sh
#
# Settings (environment):
#   LOCAL_MODEL   the model name your local server knows, e.g. qwen2.5:14b
#   LOCAL_URL     its chat completions address (default http://localhost:11434/v1/chat/completions)
#   LOCAL_LIMIT   how many MuSiQue questions for the local judge (default 100; try 10 first)
#   LOCAL_FORM    chat-number (default), chat-order, or embed (rank with EMBED_MODEL: no chat
#                 model is asked; LOCAL_MODEL is not needed)
#   LOCAL_PER_REQUEST  passages per request for chat-number (default 25; a small model judges
#                 better with 5, or with 1 at many more requests)
#   LOCAL_OFFSET  the first question (default 0), to run questions the settings were not tried on
#   LOCAL_REPLY   how the server is told to reply: json-schema (default here; LM Studio,
#                 llama.cpp, Ollama), json-object (DeepSeek, OpenAI) or text
#   LOCAL_SUFFIX  text added to the judge's instructions, e.g. /no_think for Qwen3 (a model
#                 that thinks before each of fourteen requests a question is very slow)
#   EMBED_MODEL   an embedding model the local server serves, e.g. text-embedding-qwen3-emb-4b
#   EMBED_URL     its address (default: LOCAL_URL with /embeddings in place of /chat/completions)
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
LOCAL_REPLY=${LOCAL_REPLY:-json-schema}
LOCAL_SUFFIX=${LOCAL_SUFFIX:-}
LOCAL_PER_REQUEST=${LOCAL_PER_REQUEST:-25}
LOCAL_OFFSET=${LOCAL_OFFSET:-0}
EMBED_URL=${EMBED_URL:-${LOCAL_URL%/chat/completions}/embeddings}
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

# One small request in the form the judge will use. Stops with the server's own message if it
# refuses, and says whether the reply could be read and whether the model thought first.
probe() {
    [ -n "${LOCAL_MODEL:-}" ] || fail "set LOCAL_MODEL to the model your local server serves (and LOCAL_URL if it is not $LOCAL_URL)"
    python3 - "$LOCAL_URL" "$LOCAL_MODEL" "$LOCAL_REPLY" "$LOCAL_SUFFIX" <<'PY' || fail "the local server did not give a usable reply; nothing was run"
import json, re, sys, time, urllib.request, urllib.error
url, model, reply, suffix = sys.argv[1:5]
body = {"model": model, "temperature": 0, "messages": [
    {"role": "system", "content": 'You judge passages. Answer with one JSON object: {"scores": {"<id>": <number from 0 to 1>, ...}} with every candidate id.' + suffix},
    {"role": "user", "content": 'state: {"question": "Where was Maria Keller born?"}\n\ncandidates: [{"id": 1, "title": "Maria Keller", "passage": "Maria Keller was born in Bremen."}, {"id": 2, "title": "Bread", "passage": "Bread is baked from flour."}]'}]}
if reply == "json-object":
    body["response_format"] = {"type": "json_object"}
elif reply == "json-schema":
    each = {"1": {"type": "number"}, "2": {"type": "number"}}
    body["response_format"] = {"type": "json_schema", "json_schema": {"name": "judgment", "strict": True, "schema": {"type": "object", "properties": {"scores": {"type": "object", "properties": each, "required": ["1", "2"], "additionalProperties": False}}, "required": ["scores"], "additionalProperties": False}}}
started = time.time()
try:
    request = urllib.request.Request(url, json.dumps(body).encode(), {"Content-Type": "application/json", "Authorization": "Bearer none"})
    answer = json.load(urllib.request.urlopen(request, timeout=600))
except urllib.error.HTTPError as error:
    print(f"the server answered {error.code}: {error.read().decode(errors='replace')[:400]}")
    print("try LOCAL_REPLY=json-schema, json-object or text")
    sys.exit(1)
except Exception as error:
    print(f"no answer from {url}: {error}")
    sys.exit(1)
text = answer["choices"][0]["message"].get("content") or ""
thought = len("".join(re.findall(r"<think>(.*?)</think>", text, re.S)).strip()) + len(answer["choices"][0]["message"].get("reasoning_content") or "")
rest = text.rsplit("</think>", 1)[-1]
try:
    scores = json.loads(rest[rest.index("{"):rest.rindex("}") + 1])["scores"]
    scores = {str(k): float(v) for k, v in scores.items()}
except Exception:
    print(f"the reply could not be read as scores: {text[:300]!r}")
    sys.exit(1)
print(f"probe: {time.time() - started:.1f} s, reply as {reply}, scores {scores}"
      + (f"; the model thought first ({thought} characters): set LOCAL_SUFFIX=/no_think if it is a Qwen3 model" if thought else ""))
if not (scores.get("1", 0) > scores.get("2", 1)):
    print("note: it did not score the passage that answers the question above the one about bread")
PY
}

if wants probe; then
    say "probe"
    probe
fi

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
    [ -x "$BENCH" ] || fail "no $BENCH: run the build step"
    grep -q -a "no vector for the question" "$BENCH" || fail "$BENCH is older than this script: run STEPS=build first"
    [ -s "$DATA/musique.json" ] || fail "no $DATA/musique.json: run the data step"
    if [ "$LOCAL_FORM" = embed ]; then
        [ -n "${EMBED_MODEL:-}" ] || fail "LOCAL_FORM=embed needs EMBED_MODEL (and EMBED_URL if it is not $EMBED_URL)"
        url=$EMBED_URL; model=$EMBED_MODEL; extra=()
        tag=$(printf '%s' "$EMBED_MODEL" | tr -c 'A-Za-z0-9._-' '_')
        echo "embedding model $model at $url, $LOCAL_LIMIT questions from $LOCAL_OFFSET"
    else
        probe
        url=$LOCAL_URL; model=$LOCAL_MODEL
        extra=(--reply "$LOCAL_REPLY" --per-request "$LOCAL_PER_REQUEST")
        [ -z "$LOCAL_SUFFIX" ] || extra+=(--suffix "$LOCAL_SUFFIX")
        tag=$(printf '%s' "$LOCAL_MODEL" | tr -c 'A-Za-z0-9._-' '_')
        [ "$LOCAL_PER_REQUEST" = 25 ] || tag="$tag-per$LOCAL_PER_REQUEST"
        echo "model $model at $url, $LOCAL_LIMIT questions from $LOCAL_OFFSET, as $LOCAL_FORM, $LOCAL_PER_REQUEST passages a request, reply as $LOCAL_REPLY${LOCAL_SUFFIX:+, with $LOCAL_SUFFIX}"
    fi
    rows="$OUT/musique-$LOCAL_FORM-$tag.jsonl"
    echo "rows: $rows (an interrupted run continues from them)"
    started=$(date +%s)
    "$BENCH" "$DATA" musique "$LOCAL_FORM" "$rows" --limit "$LOCAL_LIMIT" --offset "$LOCAL_OFFSET" --workers "$LOCAL_WORKERS" \
        --journal "$OUT/journal-$tag" --url "$url" --model "$model" "${extra[@]+"${extra[@]}"}" | tail -1 | tee "$OUT/musique-$LOCAL_FORM-$tag.summary"
    echo "minutes: $(( ($(date +%s) - started) / 60 ))"
    score "$rows"
    # The hosted judge on the same questions, from the committed run.
    python3 - "$rows" benchmarks/results/sag/sprint32/musique-jev.jsonl <<'PY'
import json, sys
load = lambda p: {r["question_index"]: r for r in map(json.loads, filter(str.strip, open(p)))}
ours, jev = load(sys.argv[1]), load(sys.argv[2])
same = [i for i in ours if i in jev]
if same:
    mean = lambda rows, f: 100 * sum(f(rows[i]) for i in same) / len(same)
    print(f"on the same {len(same)} questions: here {mean(ours, lambda r: r['metrics']['Recall@10']):.2f}"
          f" | Jev {mean(jev, lambda r: r['metrics']['Recall@10']):.2f}"
          f" | BM25 alone {mean(jev, lambda r: r['stages']['bm25']['Recall@10']):.2f}")
PY
    cat <<'NOTE'
To compare, on the first hundred MuSiQue questions: Jev 87.17, deepseek-flash by number
86.33 and by order 83.00, BM25 alone about 54.
A reply that cannot be read does not stop the run: its passages count as not needed, and it is
counted as "unread_replies" in the line above. A request is about 5,000 tokens and can pass
10,000: the server's context length for the model should be 16,000 or more.
NOTE
fi

if wants memory; then
    say "memory: sixty LongMemEval-S questions with the local judge, no hops"
    probe
    [ -n "${MEMST_LLM_API_KEY:-}" ] || fail "set MEMST_LLM_API_KEY for the agent's model ($AGENT_MODEL)"
    LME=third/longmemeval/longmemeval_s_cleaned.json
    [ -s "$LME" ] || fail "no $LME (see benchmarks/harness/README.md for the download)"
    grep -q "Round 16" benchmarks/sessions/README.md || fail "write the criterion and what you expect as 'Round 16' in benchmarks/sessions/README.md first, as every round has"
    MEMST_JUDGE_URL=$LOCAL_URL MEMST_JUDGE_MODEL=$LOCAL_MODEL MEMST_JUDGE_KEY=${MEMST_JUDGE_KEY:-none} \
    MEMST_JUDGE_REPLY=$LOCAL_REPLY MEMST_JUDGE_SUFFIX=$LOCAL_SUFFIX \
    python3 -m benchmarks.sessions.lme --data "$LME" --memst target/release/memst --model "$AGENT_MODEL" \
        --workers "$LOCAL_WORKERS" --search hops --search-hops 0 --judge "$LOCAL_FORM" \
        --compare benchmarks/results/sessions-round14-judge-only/answers.jsonl \
        --out benchmarks/results/sessions-round16-local-judge
    echo "To compare: 83.3% with Jev and no hops, 83.3% with embeddings, 71.7% by keyword."
fi

if wants embed; then
    say "memory: sixty LongMemEval-S questions searched by meaning with a local embedding model"
    [ -n "${EMBED_MODEL:-}" ] || fail "set EMBED_MODEL to the embedding model your local server serves (and EMBED_URL if it is not $EMBED_URL)"
    [ -n "${MEMST_LLM_API_KEY:-}" ] || fail "set MEMST_LLM_API_KEY for the agent's model ($AGENT_MODEL)"
    LME=third/longmemeval/longmemeval_s_cleaned.json
    [ -s "$LME" ] || fail "no $LME (see benchmarks/harness/README.md for the download)"
    python3 - "$EMBED_URL" "$EMBED_MODEL" <<'PY' || fail "the embedding server did not answer"
import json, sys, urllib.request
request = urllib.request.Request(sys.argv[1], json.dumps({"model": sys.argv[2], "input": ["a first sentence", "a second one"]}).encode(), {"Content-Type": "application/json", "Authorization": "Bearer none"})
try:
    data = json.load(urllib.request.urlopen(request, timeout=120))["data"]
except Exception as error:
    print(f"no vectors from {sys.argv[1]}: {error}"); sys.exit(1)
print(f"embedding probe: {len(data)} vectors of {len(data[0]['embedding'])} numbers")
PY
    grep -q "Round 17" benchmarks/sessions/README.md || fail "write the criterion and what you expect as 'Round 17' in benchmarks/sessions/README.md first, as every round has"
    tag=$(printf '%s' "$EMBED_MODEL" | tr -c 'A-Za-z0-9._-' '_')
    MEMST_EMBEDDING_API_URL=$EMBED_URL MEMST_EMBEDDING_MODEL=$EMBED_MODEL \
    python3 -m benchmarks.sessions.lme --data "$LME" --memst target/release/memst --model "$AGENT_MODEL" \
        --workers "$LOCAL_WORKERS" --embedder http \
        --compare benchmarks/results/sessions-round11-embeddings-full/answers.jsonl \
        --out "benchmarks/results/sessions-round17-embed-$tag"
    echo "To compare: 83.3% with BGE-M3 (round 11), 71.7% by keyword."
fi

say "done: $STEPS"
case "$OUT" in /*) echo "results in $OUT" ;; *) echo "results in $ROOT/$OUT" ;; esac
