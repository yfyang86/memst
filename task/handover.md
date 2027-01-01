# Handover

Written 2026-11-20; updated on 2026-12-30 after sprint 35 and release
1.4.0. Sprints 1 to 35 are on `main`, tagged `v1.4.0`. The next thing to
do is the Mac test below ("Tasks for the Mac, after 1.4.0").

Where to read more: `docs/ROADMAP.md` (what each sprint did, in detail),
`CodeReview/CR-20261114.md` (findings 1 to 111, each marked fixed or open),
`benchmarks/sessions/README.md` (the memory-in-use evaluation, rounds 1 to
15), `benchmarks/sag/README.md` (the multi-hop search, sprints 31 to
35), `docs/mcp.md` (the agent memory and its tools),
`docs/deletion-design.md`.

## Sprints

| Id | Name | Status |
|---|---|---|
| 1 | Green build and CI | Done |
| 2 | One graph per store | Done |
| 3 | Extraction into HelixDB | Done |
| 4 | Non-destructive, time-aware graph | Done |
| 5 | Evaluation harness | Done |
| 5b | Full evaluation and read path | Done, including the full-scale runs |
| 5c | A narrower job for the graph | Done: the graph did not pass; reported as a negative result |
| 6 | Security and MCP | Done |
| 7 | Four-layer memory in the store | Done |
| 8 | Pi as the default agent | Done |
| 9 | Dreaming on a branch (the offline pass) | Done |
| 10 | Evaluate memory in use | Done: 5 of 7 criteria passed; forgetting failed and was fixed |
| 11 | Hardening and release | Done, except the release workflow has never run |
| 12 | Contradicted notes and a sounder forget | Done: 1 of 3 criteria on the first run, 3 of 3 after fixes |
| 13 | Memory at realistic size | Done: 4 of 5 on the first run, 5 of 5 after fixes. Not done: pages plus search against search alone |
| 14 | Deletion and locking in the session store | Done; the cascade from a deleted message is partial |
| 15 | What versioning is worth | Done: as-of reads, merging two copies, round 4 |
| 16 | A second agent, a second model, and the release | Done, except the release itself (below) |
| 17 | A harder, independent test | Done: Pi passes a long history of facts said in passing (96/96), a plain client fails it (20/96); an agent on LongMemEval questions is 20 to 30 points below the harness's read paths |
| 18 | Whom a note is about | Done: wrong answers at 5,000 notes fell from 9 to 3 of 120 (could be chance one time in seven) |
| 19 | What deletion and forgetting do not reach | Done in two of three parts; matching by meaning not done |
| 20 | Pages and the offline pass at size | Done: the pass is bounded at 5,000 notes and corrects 8 of 10 after a fix; pages and notes not shown to help or hurt |
| 21 | The read path in the memory tools | Done: 61.7% to 71.7% on sixty LongMemEval-S questions; ten points still to the harness's best |
| 22 | Search by meaning in the memory tools | Done: 71.7% to 83.3% on sixty LongMemEval-S questions (+11.7 points, interval +1.7 to +21.7) |
| 23 | Matching by meaning for stale notes and forgetting | Done: 0 of 30 without the embedder, 27 of 30 with it, on notes changed since in other words |
| 24 | A plain client's sessions, and the lock | Done; negative: a model asked to record what is said recorded none of eighty facts. A `record` command for clients' hooks was added |
| 25 | Release 1.2.0 | Done: `dev` merged into `main` and tagged `v1.2.0` (see "The release") |
| 26 | A session that fits its window: archive and folds | Done: Penro Loop's technique on MemSt's storage; hosts call it, forgetting reaches it |
| 27 | The Pi plugin folds | Done: `context_fold` in Pi, tool output put aside, reminder by share of the window; one live session passes |
| 28 | The dsh plugin | Done: `integrations/dsh`, memory and folding in DeepSeek Harness, no web client; one live session passes |
| 29 | When to fold, and whether it pays | Done: `context_advise` and `MEMST_FOLD_POLICY=cost`; `benchmarks/folding`, two rounds. Nothing lost (18 of 18 in every arm); folding did not pay at the model's listed prices, so the default stays the share of the window; `recover` by words added after round 1 |
| 30 | Release 1.3.0 | Version set and release notes written; see "The release" for the tag |
| 31 | Multi-hop search after SAG2: the engine without a model | Done: `memst-sag` gives the same pools, terms and final ten as SAG2's code on 3,000 questions; no real judge yet (`benchmarks/results/sag/sprint31/REPORT.md`) |
| 32 | Judges for the multi-hop search | Done: Jev reproduces the paper within the model's own variation (MuSiQue 86.27 against 86.62); a chat judge by number is close on 100 questions; answers journaled for replay (`benchmarks/results/sag/sprint32/REPORT.md`) |
| 33 | The multi-hop search behind the memory tools, and `memst corpus` | Done: `--search hops --judge <kind>`, off by default; sixty LongMemEval-S questions at 85.0% against 71.7% by keyword and 83.3% with embeddings; with the judge and no hops 83.3% at a quarter of the cost (`benchmarks/sessions/README.md`, round 14) |
| 34 | What the search knows about its own result | Done: a gate that asks the judge whether the result is enough; on unseen questions it keeps recall within 0.4 points with 89% (MuSiQue) and 67% (2Wiki) of the judgments, and marks results that are incomplete 1.8 and 4.6 times as often as any; most misses are broken bridges; in memory the gate did not help and is off (`benchmarks/results/sag/sprint34/REPORT.md`) |
| 35 | Better bridge terms, and release 1.4.0 | Done: the judge chooses the terms of a hop (+1.46 recall points on MuSiQue, +1.12 on 2Wiki, on unseen questions); version set to 1.4.0 and release notes written; see "The release" for the tag (`benchmarks/results/sag/sprint35/REPORT.md`) |

Future work, not scheduled: **a second client**. Everything was tested with
Pi and with a plain MCP client we wrote. A client written by someone else
(Claude Code over MCP) has not been tried, and it is where recording
through hooks with `memst mcp record` would be tested.

Candidates ahead of 21, by size of the known gap: give `memory_read` the
harness's read path (finding 98); record a plain client's sessions
(finding 97); matching by meaning (finding 103).

## Sprints 31 to 35: where it stands

**What was built.** A search that goes on from what it finds, after SAG2
(arXiv:2610.22588), as the crate `memst-sag`: a lexical index built with
no model, a judge that says which passages are needed, and hops along the
rare words and names of those passages.

- `memst corpus index <folder> --out <file>` and
  `memst corpus search <file> "<question>" [--judge ...] [--gate] [--follow] [--trace]`.
- `memst mcp --owner <name> --search hops --judge jev|chat-number|chat-order serve`,
  with `--search-hops 0|1|2`, `--search-gate`, `--search-follow`. Off by
  default: the judge is sent the entries it is asked about.
- The judge's key is `MEMST_JUDGE_KEY` in the environment; its address and
  model are `--judge-url` and `--judge-model`; `MEMST_JUDGE_BUDGET` is a
  limit in dollars for one process.
- Every answer of a judge can be journaled (`--journal` in the examples),
  and a run replayed from the journal with no key.

**What is verified** (on Linux x86-64, in a cloud container).

- Against SAG2's own code with a stand-in judge: the same word lists,
  first pools, terms and final ten for all 3,000 questions of MuSiQue,
  2WikiMultiHopQA and HotpotQA.
- With Jev 1.13: recall@10 86.27 on MuSiQue (paper 86.62) and 97.67 on
  2Wiki (97.42), 1,000 questions each.
- In memory, sixty LongMemEval-S questions: 85.0% with hops, 83.3% with
  the judge and no hops, against 71.7% by keyword and 83.3% with
  embeddings.
- The gate and the judge-chosen terms, each on questions they were not
  fitted on (`benchmarks/results/sag/sprint34`, `sprint35`).

**What is not.**

- Nothing was built or run on macOS. The crate brings new dependencies
  (`jieba-rs`, `fancy-regex`, `feruca`, and `include-flate-compress`
  pinned at 0.3.1 so that `zstd-sys` stays at 2.0.16).
- No judge that runs on the user's machine. Every figure with a judge
  uses a hosted model. This is the gap the Mac can close.
- One run each in memory; the agent and the judge both vary between runs.
- `--search-follow` and a chat model as judge were not measured in memory.
- The hops were not combined with embeddings for the first search.
- The `v1.3.0` release is still the faulty first build; `v1.4.0`
  supersedes it.

## Tasks for the Mac, after 1.4.0

In order. Tasks 0 to 2 need no key and cost nothing. Keys are only ever
in the environment, never in a file of the repository.

One script does tasks 0 and 1 (build, test, data, journal, replay, and
the comparison with the committed runs), and tasks 3 and 4 when asked:

```bash
benchmarks/sag/run_mac.sh                                             # tasks 0 and 1
STEPS=local LOCAL_MODEL=<model> LOCAL_LIMIT=10 benchmarks/sag/run_mac.sh   # task 3
STEPS=memory LOCAL_MODEL=<model> benchmarks/sag/run_mac.sh            # task 4
```

It ends with `PASS` when the replay gives the committed results; its
header lists the settings. The commands below are what it runs.

**State on 2027-01-01.** Task 3 is done: Qwen3 14B through LM Studio,
five passages a request, gives 62.59 on ninety unseen MuSiQue questions
against 48.98 for BM25 alone and 86.85 for Jev. It helps and is far from
a hosted judge; see sprint 36 in `benchmarks/sag/README.md`. Task 4
(memory with that judge) was not run.

**State on 2026-12-31.** Tasks 0 and 1 are done on the Mac: the replay
passes (86.27 and 97.67, identical first tens). Task 3 gave no result the
first time: LM Studio refuses the `json_object` reply format the judge
asked for. That is fixed (`LOCAL_REPLY`, default `json-schema` in the
script; `LOCAL_SUFFIX=/no_think` for a Qwen3 model), and the criteria for
the rerun are in `benchmarks/sag/README.md` under sprint 36. Rebuild
first: `STEPS="build local" ...`. For an embedding model served by the
same server there is a step `embed` (`EMBED_MODEL=...`), which repeats
round 11 with it; it wants a "Round 17" written first.

- [ ] **0. Build and test.**
  ```bash
  git checkout main && git pull
  cargo build --release -p memst-cli
  cargo test --workspace
  (cd integrations/pi && npm ci && MEMST_BIN=$PWD/../../target/release/memst npm test)
  ./target/release/memst --version      # memst 1.4.0
  ```
  Here: 579 Rust tests (without the Python bindings) and 6 Pi tests. The
  ones most likely to differ on a Mac are `memst-sag`'s
  (`cargo test -p memst-sag`): `tests/reference.rs` compares the
  tokenizer, the chunker and 44 searches with a fixture made by SAG2's
  code, so a difference in a dependency shows there. If anything fails,
  stop and fix that first.

- [ ] **1. The same answers from the same journal.** This checks that the
  search is the same program on the Mac, with no model in the way.
  ```bash
  # The data: six files from the dataset osunlp/HippoRAG_2 on Hugging Face,
  # revision 5ec05b38deecc3318bb432c69865959c56058990:
  # {musique,2wikimultihopqa,hotpotqa}.json and the three *_corpus.json
  mkdir -p third/sag && cd third/sag && for f in musique 2wikimultihopqa hotpotqa; do for g in "" _corpus; do \
    curl -sSLO https://huggingface.co/datasets/osunlp/HippoRAG_2/resolve/5ec05b38deecc3318bb432c69865959c56058990/$f$g.json; done; done; cd ../..
  mkdir -p third/sag-journal && tar -xJf benchmarks/results/sag/journal-jev.tar.xz -C third/sag-journal
  cargo build --release -p memst-sag --example bench
  ./target/release/examples/bench third/sag musique jev /tmp/musique.jsonl \
      --journal third/sag-journal/journal --offline --workers 8
  ```
  The last line printed must show `"requests":0` and `"failed":[]`.
  Then compare with what is committed; the two numbers should be 86.27
  and 86.27:
  ```bash
  python3 -c "
  import json,sys
  for p in sys.argv[1:]:
      r=[json.loads(l) for l in open(p)]; print(p, len(r), round(100*sum(x['metrics']['Recall@10'] for x in r)/len(r),2))
  " /tmp/musique.jsonl benchmarks/results/sag/sprint32/musique-jev.jsonl
  ```
  A request that is not in the journal (an error naming a hash) means the
  Mac built a different request: say which question, and stop.

- [ ] **2. A folder of your own.** No judge, nothing leaves the machine:
  ```bash
  ./target/release/memst corpus index docs --out /tmp/docs.sag
  ./target/release/memst corpus search /tmp/docs.sag "which sprint added the dsh plugin?" --trace
  ```

- [ ] **3. A judge on the Mac.** The open question of the whole feature:
  does it work without a hosted judge? Any server that speaks the chat
  completions interface will do (Ollama, LM Studio, llama.cpp, MLX); name
  its address and model. The first hundred MuSiQue questions, as in
  sprint 32:
  ```bash
  ./target/release/examples/bench third/sag musique chat-number /tmp/musique-local.jsonl \
      --limit 100 --workers 2 --journal /tmp/journal-local \
      --url http://localhost:11434/v1/chat/completions --model <model>
  ```
  To compare on the same hundred questions: Jev 87.17, `deepseek-flash`
  by number 86.33 and by order 83.00, BM25 alone about 54. Write down the
  model, the recall@10 from the script of task 1, and the minutes it
  took. A question makes about fourteen requests of twenty-five passages
  each, so a small model on a laptop may take hours; start with
  `--limit 10`. A reply that cannot be read does not stop the run: its
  passages count as not needed. So a model that does not keep to the
  format shows as a recall near BM25's 54; if the number is low, open a
  file under `/tmp/journal-local` and look at what the model wrote.

- [ ] **4. Memory with that judge** (only if task 3 gave a usable judge).
  Round 14's sixty questions with a local judge and no hops, the setting
  that was best for its cost. It needs
  `third/longmemeval/longmemeval_s_cleaned.json` and the agent's model
  key (`MEMST_LLM_API_KEY`), as in the tasks further down.
  ```bash
  MEMST_JUDGE_URL=http://localhost:11434/v1/chat/completions MEMST_JUDGE_MODEL=<model> \
  python -m benchmarks.sessions.lme --data third/longmemeval/longmemeval_s_cleaned.json \
      --memst target/release/memst --model deepseek-flash --workers 2 \
      --search hops --search-hops 0 --judge chat-number \
      --compare benchmarks/results/sessions-round14-judge-only/answers.jsonl \
      --out benchmarks/results/sessions-round16-local-judge
  ```
  Before running it, add a "Round 16" to `benchmarks/sessions/README.md`
  with the criterion and what you expect, as every round has. A fair
  criterion: not below keyword search's 71.7%. To compare: 83.3% with Jev
  and no hops, 83.3% with embeddings.

- [ ] **5. Round 14 again** (optional; needs an OpenRouter key as
  `MEMST_JUDGE_KEY`, about sixty cents). One run each is all there is, and
  the difference between hops (85.0%) and no hops (83.3%) is one
  question. A second run of each says how much of that is chance:
  ```bash
  python -m benchmarks.sessions.lme --data third/longmemeval/longmemeval_s_cleaned.json \
      --memst target/release/memst --model deepseek-flash --workers 6 \
      --search hops --judge jev --judge-budget 0.08 \
      --compare benchmarks/results/sessions-round14-hops/answers.jsonl \
      --out benchmarks/results/sessions-round14-hops-again
  ```

- [ ] **6. Push the results** to a branch and open a pull request to
  `dev`, saying which tasks were run and on what machine and model.

- [ ] **7. The old release.** Delete the `v1.3.0` release and tag on
  GitHub, or add a line to it that 1.4.0 supersedes it.

What to expect to go wrong: the first build compiles `jieba-rs` with its
dictionary and takes a few minutes; the request asks a chat model for a JSON object with
`response_format`, which some local servers refuse (the run then fails
at once with the server's message); a run that is interrupted keeps its finished rows and
its journal, and the same command continues it.

## Sprint 22: where it stands

**What was built.** With an embedder, memory search ranks by keyword and
by nearness of meaning and joins the two orders, so a note or a transcript
entry can be found without sharing a word with the question.

- `memst mcp --owner <name> --embedder local serve` (or set
  `MEMST_EMBEDDER=local`; the Pi extension passes it on). `local` is BGE-M3
  on this machine: 2.2 GB, downloaded on first use to `MEMST_MODEL_DIR` or
  `~/.cache/memst/models`. The default is still `none`.
- `memst mcp --owner <name> --embedder local embed` makes every missing
  vector up front. A search makes at most 64 as it goes.
- Vectors are kept in `<store>/memory/<owner>/vectors/<model>/`, one file
  for the notes and one per session, keyed by a hash of the text. Every
  kind of forgetting removes the affected vectors at once. A server run
  without the embedder cannot tell which are stale and drops them all on a
  forget; they are made again.
- A text is listed by meaning only at cosine 0.45 or more (`NEAR_ENOUGH` in
  `memst-mcp/src/service.rs`), a figure chosen for BGE-M3 and not tuned.

**What is verified.** The unit tests, with a stand-in model
(`memst-mcp/tests/vectors.rs`): found without a shared word, vectors
reused, vectors gone on forgetting. And one manual run with the real
model: a 551-turn history embedded in 332 s on four CPU cores, a read in
3.5 s (most of it loading the model).

**What is not.**

- The whole workspace's tests were not run after this change here (the
  machine was busy embedding); only the memory crate's. CI runs them.
- **Measured since** (the Mac's run, all sixty questions, the same model
  through the local HTTP embedding service): 83.3% against 71.7% by
  keyword, +11.7 points with an interval of +1.7 to +21.7; `multi-session`
  18 of 27 to 24 of 27. With abstentions read fairly, 93.3%. The agent is
  8.3 points behind `dense-wide-reason` as scored, with an interval that
  includes no difference. One run; not replicated.
- Matching by meaning for stale notes and for forgetting was built on the
  embedder in sprint 23 (round 12: 27 of 30 against 0 of 30).

## Tasks for the Mac (sprint 22; done or superseded)

In order. Each is one command; all need the model key in the environment
(`MEMST_LLM_API_KEY`) and `third/longmemeval/longmemeval_s_cleaned.json`
(see `benchmarks/harness/README.md` for the download).

- [x] **0. Build and test.** Done: 522 Rust tests, 6 Pi tests. It found a
  fault: the HTTP embedder panicked when called from inside Tokio; fixed in
  `memst-core/src/embed.rs` with a regression test.
  ```bash
  cargo build --release -p memst-cli
  cargo test --workspace
  (cd integrations/pi && npm ci && MEMST_BIN=$PWD/../../target/release/memst npm test)
  ```
  There were 519 Rust tests before this sprint and it adds two, so about
  521, and 6 Pi tests; the whole set was not run here after the change.
  If anything fails, stop and fix that first.

- [x] **1. Round 11 in full: does search by meaning help?** Done, with
  `--embedder http`; see `benchmarks/results/sessions-round11-embeddings-full`. The criterion
  and what we expected are already in `benchmarks/sessions/README.md`,
  "Round 11", written before any run; the full run replaces the sixteen
  questions there with all sixty.
  ```bash
  python -m benchmarks.sessions.lme \
      --data third/longmemeval/longmemeval_s_cleaned.json \
      --memst target/release/memst --model deepseek-flash \
      --embedder local --workers 1 \
      --compare benchmarks/results/sessions-round10-read-path/answers.jsonl \
      --out benchmarks/results/sessions-round11-embeddings-full
  ```
  The first run downloads BGE-M3. Each of the sixty histories is embedded
  before its question; on four CPU cores that was five and a half minutes
  a history. `--workers 1` because embedding already uses every core; if
  the Mac's ONNX build uses the GPU, try `--workers 2`.
  Read `REPORT.md` in the output folder. The line to look at is "Against
  the compared run on the same 60 questions": round 10 was 71.7% as scored
  and 81.7% with abstentions read fairly; the harness's best read path is
  91.7%. If the interval on the difference includes zero, the honest
  reading is that it is not shown to help.

- [ ] **2. The same without the wide read's competition for attention**
  (optional). To see retrieval by itself, compare how often the answer's
  turn is among what `memory_read` returns, with and without the embedder.
  There is no script for this yet; it would be a small addition to
  `benchmarks/sessions/lme.py` using each question's `evidence` turn ids.

- [ ] **3. Memory at size with embeddings** (optional, slow). Round 8's
  size test with `MEMST_EMBEDDER=local` in the environment:
  ```bash
  for seed in 1 2 3; do MEMST_EMBEDDER=local python -m benchmarks.sessions.run \
      --round 3 --sizes 5000 --filler-seed $seed --subjects \
      --pi pi --memst target/release/memst --model <provider>/deepseek-flash \
      --workers 1 --timeout 3600 \
      --out benchmarks/results/sessions-round8-size/embeddings-$seed; done
  ```
  5,000 notes are embedded for each scenario run, so this is hours. The
  comparison is `benchmarks/results/sessions-round8-size/subjects-on-every-note-*`
  (3 wrong of 120). Do it only if task 1 shows a gain.

- [x] **4. Push the results** to `dev`, as with the full-scale harness
  runs, and say which tasks were run. The write-up in
  `benchmarks/sessions/README.md` ("Round 11 results"), the roadmap and
  the review log (finding 108) are then to be filled in from them.

- [ ] **5. The release**, when you want it: see "The release" below.

What to expect to go wrong: the model download needs network access to
Hugging Face; a run interrupted part-way keeps nothing (the runner writes
its answers at the end), so run it where it will not be put to sleep.

## Sprint 16

Updated 2026-11-20, after sprint 16.

- **Round 5** is run and written up (`benchmarks/sessions/README.md`,
  "Round 5"): a plain MCP client with no extension
  (`benchmarks/sessions/mcp_agent.py`, `--client mcp`) and Pi on
  `deepseek-v4-pro` each pass all of round 2's criteria, 70 of 70.
- **The manuscript** covers rounds 1 to 5, the deletion work and your
  full-scale runs. Rebuilt PDF: 15 pages.
- **A client we did not write** (Claude Code over MCP) was not tried; it
  needs an account or key.

### The release

Version 1.4.0 (sprints 31 to 35, the search in several hops) is set in the
same three places, with its section in `Release Note.md`. The Pi package
stays at 0.2.0 and the dsh plugin at 0.1.0: neither changed. To release
it, tag `main` once `dev` is merged there:

```bash
git checkout main && git pull && git tag -a v1.4.0 -m "MemSt 1.4.0" && git push origin v1.4.0
```

The `v1.3.0` release described below was never replaced. With 1.4.0 out it
no longer needs to be: delete the faulty release and its tag, or leave
them and say in the release's text that 1.4.0 supersedes it.

Version 1.3.0 (sprints 26 to 29) is set in the same three places, with its
section in `Release Note.md`; the Pi package is 0.2.0. To release it, tag
`main` once this is merged there:

```bash
git checkout main && git pull && git tag -a v1.3.0 -m "MemSt 1.3.0" && git push origin v1.3.0
```

The first `v1.3.0` tag was pushed on the commit before the version was set,
so its archive was built from source that says 1.2.0, and on `ubuntu-latest`,
so it needs glibc 2.43. The workflow now builds on `ubuntu-24.04`, refuses a
tag that does not match the workspace version, and fails if the program
needs a C library newer than 2.39. To replace that release: delete it on
GitHub, delete the tag (`git push origin :refs/tags/v1.3.0`), and tag
`main` again with the command above.

Version 1.2.0. The commands that made it, for the next one:

```bash
# 1. Set the version in three places, and the lock file
#    Cargo.toml ([workspace.package]), memst-py/Cargo.toml, pyproject.toml
cargo update --workspace

# 2. Put the release's section at the top of "Release Note.md"

# 3. dev into main (it was a fast-forward), then tag main and push the tag
git checkout main && git merge --ff-only dev && git push origin main
git tag -a v1.2.0 -m "MemSt 1.2.0" && git push origin v1.2.0
```

The tag starts `.github/workflows/release.yml`, which builds `memst` for
Linux x86-64 and attaches the archive to a GitHub release
of that name. `memst --version` and `memst.__version__` report the
workspace version.

1.2.0 is released: the tag is on `main` and the release holds the Linux
archive and its checksum. The workflow had a macOS target as well; its job
was cancelled before it started on both runs (the hand-started one and the
tag's), so the release has no Mac binary and both runs show as cancelled.
The target has been removed. On a Mac, build with
`cargo build --release -p memst-cli`.

## Runs that were yours

Done and merged on 20 November (commit `326f9c6`): the read-path pipelines
on all of LoCoMo and the raw pipelines on all 500 LongMemEval-S questions.
Still optional: regrade the full LoCoMo run with the stricter judge
(`rescore.py --judge-model deepseek-v4-pro`).

## How to run things

```bash
# Tests
cargo test --workspace                     # 579 pass without the Python bindings; needs Python <= 3.13 for memst-lib
(cd integrations/pi && npm ci && npm test) # 6 pass; needs MEMST_BIN or a built target/debug/memst

# Memory for an agent
memst --store ~/.memst mcp --owner <name> serve        # MCP server over stdio
memst --store ~/.memst mcp --owner <name> notes|review|history|dream|merge ...

# The memory-in-use evaluation (Pi and a model key are needed)
python -m benchmarks.sessions.run --round 2 --pi pi --memst target/release/memst --model <provider/model>
```

The model key is never in the repository. The harness and the offline pass
read `MEMST_LLM_API_URL`, `MEMST_LLM_MODEL` and `MEMST_LLM_API_KEY` from
the environment; Pi reads its own `models.json`.

Build notes: `CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0` keeps
the HelixDB test binaries small; `HELIX_TELEMETRY_LEVEL=off` in CI.

## Open items worth knowing

From the code review log, the ones most likely to matter next:

- **107.** An agent with the memory tools is ten points below the
  harness's best read path on sixty LongMemEval-S questions (81.7% against
  91.7%, abstentions read fairly), after sprint 21 closed half the gap.
  Retrieval in the tools is by keyword; the harness's is by embedding. An
  embedding model at read time is the decision that item, and finding 103,
  wait on.
- **97.** A client without the Pi extension records no sessions, so its
  memory holds only what the model chose to note: 4 of 80 facts said in
  passing.
- **100.** Look-alike notes about other teams: 9 wrong of 120 before notes
  had subjects, 3 after. Two of the three are the stale-note scenario.
- **80, 81.** Matching a note to what the user said later, and finding
  what still says a forgotten thing, are by shared words. Statements in
  wholly different words are missed.
- **101.** Deleting a message removes memory items that say they were
  made from it; ones that do not say, and the operations log, are not
  reached.
- **111.** A client without the Pi extension still records no sessions:
  asking the model to does not work. `memst mcp record` is there for a
  client's hooks and has not been tried with one.
- **102.** The native search index is loaded afresh for every operation,
  so indexing is still linear in its size (12.6 ms a message at 2,000).
  Finding 91, as first written, was wrong; see the log.
- **68, 83.** Memory operations are linear in the number of notes (about
  130 ms a write at 5,000). The limit is 10,000 notes per owner.
- **70.** An agent with a shell can reach the memory files directly.
- **94.** A note does not show that it has earlier versions; with the notes
  alone an agent reports the present text as the past.
- Not done in sprints 10 and 13: pages plus search against search alone.
- The three-way merge in `memst-repo` (for the session store) is still
  connected to nothing; the merge that works is the one for agent memory
  (`memst mcp merge`).

## A caution about the evaluation numbers

Each cell of the memory-in-use tables is ten runs. An unchanged repeat of
one cell gave 9/10 where the first run gave 6/10. Differences of one or two
in ten between conditions are not findings. The scenarios were written by
the people who built the system, and every second run was made on the
scenarios its fixes were written against.
