# Multi-hop lexical search (after SAG2): checks

`memst-sag` is a Rust port of SAG2 (`Zleap-AI/SAG-Benchmark`, directory `sag2/`, commit `bb7f827`, MIT).
This directory holds what the port is checked against and the results.

## Sprint 31: the engine without a model

The reference is SAG2's own Python code, run on the three paper datasets (MuSiQue, 2WikiMultiHopQA,
HotpotQA; 1,000 questions each, from `osunlp/HippoRAG_2` at revision `5ec05b38`), with a **stand-in judge**
in place of the hosted one: a gold passage scores `0.9 + 0.1·h`, any other `0.5·h`, where `h` is a hash of
the question and the passage number. It needs no model and no key, and the port given the same judge
has to make the same choices at every step. `reference.py` writes, per question, the hop-0 list, the
search terms of each hop, the pools and the final list.

### Criteria (written before the index and the loop were built)

The tokenizer was compared while it was being written (MuSiQue: 24,312 of 24,312 texts give the same
words), so it is reported, not a criterion. The rest was fixed before any of it existed:

| # | What | Pass |
|---|---|---|
| 1 | Words: texts and questions of all three datasets | ≥ 99.9% give the same word list |
| 2 | Hop 0 (BM25): the 100 passages and their order | the same for ≥ 99% of the 3,000 questions |
| 3 | Hop 0 recall@10 | within 0.2 points of the reference run on each dataset, and within 1.0 of the BM25 figures the paper uses (54.50 / 71.58 / 86.95) |
| 4 | Search terms: the twenty terms of hop 1 | the same list for ≥ 97% of questions |
| 5 | Whole loop with the stand-in judge: the final ten passages | the same set for ≥ 97% of questions; recall@10 within 0.3 points on each dataset |
| 6 | Speed | MuSiQue index built in under 15 s (the reference took 14.9 s); the loop without judge time under 50 ms per question on one core |

A criterion that fails is reported as failed, with the cause if it was found. Differences that remain
are listed with an example each.

### Measured, not judged

With a judge that knows the gold passages (score 1 for gold, 0 otherwise) the loop shows what the
lexical side alone allows: the share of gold passages that enter a pool at all by hop 0, 1 and 2, and
the share that never do. That is the ceiling any judge works under, and the bridge-breakage rate the
design note asks to be recorded.

### Result

All six pass; every step is the same for all 3,000 questions. The numbers, the ceiling measured
with a judge that knows the gold passages, and what differs from the plan are in
`benchmarks/results/sag/sprint31/REPORT.md`.

## Files

| File | What |
|---|---|
| `reference.py` | Runs SAG2's code with the stand-in judge on a dataset and writes what it did |
| `fixture.py` | Writes `memst-sag/tests/fixture/reference.json`, the small corpus `cargo test` compares against |
| `../../memst-sag/examples/tokens.rs` | Compares word lists with the reference |
| `../../memst-sag/examples/parity.rs` | Compares the index, hop 0, the terms, the pools and the final list; measures the ceiling |

## Sprint 32: real judges

The hosted decision model (Jev, `typesafe/jev-1.13` through OpenRouter) and a chat model in two
forms, behind the `Judge` trait, with a journal of answers on disk.

The key for Jev allows $5. The reference's full MuSiQue run cost $4.33, so the runs are subsets,
and each is compared **on the same questions** with the per-question records SAG2 published
(`results/controls/sag2_h2/questions.jsonl` for MuSiQue, `results/benchmarks/*/questions.jsonl`
for the other two). Comparing the same questions removes the sampling error of a subset; what
remains is whatever the model does differently from one day to another.

### Criteria (written before any request to a judge was made for a measurement)

One test request was made to check the key (two made-up passages).

| # | What | Pass |
|---|---|---|
| 1 | MuSiQue, first 600 questions, Jev: recall@10 of the final list | within 1.5 points of the reference on the same 600 |
| 2 | The same run by stage: recall@10 after hop 0 and after hop 1 | each within 1.5 points of the reference on the same 600 |
| 3 | Judgments per question | mean within 2% of the reference on the same 600 |
| 4 | Cost of the 600 | at most $2.90 (the reference's price for 600 is $2.60) |
| 5 | 2WikiMultiHopQA and HotpotQA, first 150 questions each, Jev: recall@10 | each within 2.0 points of the reference on the same 150 |
| 6 | Replay | the MuSiQue run again from the journal makes no request and writes the same lists |

Reported, not judged: for how many questions the final ten are the same documents as the
reference's; all-evidence@10; recall by number of gold passages.

### Measured: a chat model as judge

`deepseek-flash` on the first 100 MuSiQue questions, asked for a number per passage and asked for
an order. The paper's general model reached 64.52 (number) and 76.90 (order) on the full set where
Jev reached 86.62. Expected here, stated before the run: both below Jev on the same 100, and the
order form above the number form. Neither is a criterion; the result is reported either way.

Not done in this sprint: a local reranker (the paper's best one is five points under Jev and needs
a GPU) and the open-weight decision models, which need a machine to host them.

### Added during the sprint: the full sets

After the subset runs passed, the key's limit was raised to $25. Before running further, this was
added: the remaining 400 MuSiQue questions and the remaining 850 of 2WikiMultiHopQA are run with
Jev, capped at $1.90 and $3.95, because sprint 34 needs both sets whole. The same bounds then apply
to the full sets, against the reference's own full runs: MuSiQue recall@10 within 1.5 points of
86.62, with hop 0 and hop 1 within 1.5 of 67.93 and 83.36; 2WikiMultiHopQA within 2.0 of 97.43.
HotpotQA stays at 150 questions.

### Result

Every criterion passes, on the subsets and on the full sets: MuSiQue 86.27 against 86.62, 2Wiki
97.67 against 97.42, with byte-identical requests; the rest is the hosted model varying between
calls. The chat judge by number reached 86.33 where Jev reached 87.17 on the same 100 questions,
and beat the order form, against what was expected. `benchmarks/results/sag/sprint32/REPORT.md`.

| File | What |
|---|---|
| `compare.py` | Compares a run with the reference's per-question records, on the same questions |
| `payload_check.py` | Runs the reference's client and loop from our journal: proves the requests are the same |
| `../../memst-sag/examples/bench.rs` | Runs a dataset with a judge, with a journal and a budget |

## Sprint 34: what the search knows about its own result

The search of sprints 31 to 33 returns ten passages and says nothing about
them. This sprint asks what it can know: why it misses what it misses,
whether the judge's numbers can be read as probabilities, and whether it
can tell a complete result from an incomplete one, so as to stop early
when it has enough and to say so when it has not.

Everything is worked out from the journal of sprint 32 (every hop of
every question, replayed without a request), plus one new request per
round and question: the judge is asked whether the ten best passages
together state everything the question needs (`Judge::enough`; the
wording is ours, `judge::ENOUGH`). That costs about $0.0002 a question.

**The split.** MuSiQue's even-numbered questions (500) are for looking and
fitting; the odd-numbered (500) and 2WikiMultiHopQA (1,000) are for
testing, once. Until this section was committed, nothing was computed on
the test questions beyond what sprint 32 reported for the whole sets.

### What the fitting half showed

`python benchmarks/sag/assess.py <traces> --gated <gated> --only even`

- **Why passages are missed.** 214 of 1,332 needed passages are missing
  from the first ten. 56% were never brought in though a needed passage
  had been found and used as a seed (the bridge broke); 37% the judge
  scored below 0.1; 4% it scored higher and still ranked out; 3% are
  first-hop misses.
- **The judge's scores.** They order passages very well (AUC 0.97 to
  0.99) and the same number means different things in different rounds:
  of the passages scored 0.5 or more, 66% are needed in the first round
  and 80% in the last.
- **Summaries of the scores say little about the whole result.** The best
  score, the second best, how many pass 0.5: none predicts whether the ten
  are complete better than AUC 0.67, and after the first round none better
  than 0.56.
- **Asking does.** The answer to "are these enough?" separates complete
  from incomplete results with AUC 0.87 after the first round, 0.82 after
  the second, 0.78 after the last. It is not a probability: an answer
  below 0.2 goes with a complete result 10% of the time after the first
  round and 42% after the last.

### The gate

`Gate { stop: 0.7, flag: 0.2 }`, fixed on the fitting half. After each
round the judge is asked; at 0.7 or more the search stops and makes no
further hop; when it ends below 0.2 the result is marked `Lacking`.
On the fitting half: recall@10 85.90 against 86.45 with every hop, 87.9%
of the judgments, 114 questions stopped early (89.5% of them complete);
32.2% marked, of which 58.4% are incomplete against 31.8% overall; of the
rest 80.8% are complete.

### Criteria (written before anything was run on the test questions)

On MuSiQue's odd-numbered questions, with the thresholds above:

| # | Criterion | Passes if |
|---|---|---|
| K1 | Stopping early costs little recall | recall@10 with the gate at most 1.0 point below every hop |
| K2 | It saves work | judgments a question, the asking included, at most 95% of every hop |
| K3 | The mark means something | marked results are incomplete at least 1.5 times as often as all results, and unmarked results are complete at least 8 points more often than all |
| K4 | The asked answer separates | AUC of "enough" against completeness at least 0.75 after each round |

On 2WikiMultiHopQA, same thresholds, nothing refitted:

| # | Criterion | Passes if |
|---|---|---|
| K5 | The gate carries over | recall@10 at most 1.0 point below every hop, and marked results incomplete at least 1.5 times as often as all |

Reported without a threshold, for both: the classes of failure; the
calibration tables by round; the outcome of every question in one table
(answered and complete, answered and incomplete, declined, declined
though complete), so that nothing declined leaves a denominator; and how
far two calls of the judge on the same request differ (the thirty
repeated questions of sprint 32).

Expected beforehand. K1, K2 and K4 should hold: the two halves are drawn
alike. K3 is closer: the lift on the fitting half is 1.84 and the gain
12 points, so it should pass, by less. K5 is the open one. 2Wiki's
results are complete far more often (all evidence in ten: about 93%), so
few are incomplete to be marked, and a threshold fitted where a third are
incomplete will likely mark too many; we expect the recall part to pass
and the mark's lift to pass with a wide margin of error, and would not be
surprised by a mark that fires on a fifth of the questions where one in
fourteen is incomplete. If so, that is the finding: the threshold is a
cardinal use of an ordinal instrument and does not travel.

### Result

All five criteria pass. `benchmarks/results/sag/sprint34/REPORT.md`.

| | MuSiQue (test half) | 2Wiki |
|---|---|---|
| recall@10, gate against every hop | 85.83 / 86.08 | 97.28 / 97.67 |
| judgments, share of every hop | 89.1% | 66.7% |
| marked as lacking | 28.8%, of which 60.4% incomplete (all: 32.8%) | 13.3%, of which 33.8% incomplete (all: 7.4%) |
| unmarked and complete | 78.4% | 96.7% |
| AUC of "enough?" after rounds 1, 2, 3 | 0.85, 0.78, 0.78 | 0.94, 0.91, 0.91 |

Of the needed passages that are missed, 60% on MuSiQue and 97% on 2Wiki
are missed because the terms taken from a found passage did not reach
the next one; first-hop misses are 3% and none. The judge's scores order
passages very well and are not probabilities: the same number means
something else in another round and on another corpus. On conversations
the gate fitted here does not help (`benchmarks/sessions/README.md`,
round 15).

## Sprint 35: the step from one passage to the next

Sprint 34 found that most needed passages that are missed were never
brought in, though a needed passage had been found and used as a seed.
This sprint asks why, and tries one change. Looking and fitting are again
on MuSiQue's even-numbered questions.

### Why bridges break (fitting half, from the journal)

`cargo run --release -p memst-sag --example bridges -- <data> musique <journal> --only even`

119 such passages in 500 questions. For each: does any term that a needed
seed could give occur in it, was that term among the twenty searched, and
how high does the passage stand under it?

| | passages |
|---|---|
| a linking term exists and was not among the twenty searched | 83 |
| of those, the passage stands in the first five under that term | 37 |
| a searched term occurs in it, and it did not come within the pool | 17 |
| no term of a needed seed occurs in it | 19 |

By titles: in 75 of the 119 no title links the passage to anything found,
in either direction, so a rule about titles would not have helped; and in
none does the title stand only in a passage of the last hop, so a third
hop is not what is missing. The terms are: a seed gives hundreds of
candidate terms and twenty are searched, chosen by rarity and by standing
near the question's words, with nothing that knows what the question
still needs.

### The change

`Config::chosen_from = Some(60)`: the sixty weightiest candidate terms of
a hop are put to the judge, which says of each whether a passage about it
is needed next (`Judge::follow`; our wording, `judge::FOLLOW`), and the
twenty it rates highest are searched. The judge's answers are used as an
order only.

On the first 143 fitting questions (the run stopped at its spending
limit of $0.60), against the journaled search on the same questions:
recall@10 88.99 against 86.66, +2.33 (95% interval +0.06 to +4.84); all
evidence in ten 74.8% against 68.5%; broken bridges 22 against 28. The
other variant tried, forty terms by weight in place of twenty, gave +0.56
(−1.56 to +2.67) on 150 and was dropped. Nothing else was tried. New
requests are not replays, so part of any difference is the judge varying
between calls (sprint 32: about half a point on a whole set).

Not done from the plan: a sweep of pool, seeds, terms and hops. Each
setting costs about $3 per thousand questions in new requests; the
diagnosis above said where to look, and two settings were bought.

### Criteria (written before anything was run on the test questions)

MuSiQue, the first 200 odd-numbered questions; 2WikiMultiHopQA, the first
200 questions. Each run once, each with a spending limit of $1.00.
Compared with the journaled search of sprint 32 on the same questions.

| # | Criterion | Passes if |
|---|---|---|
| B1 | Choosing terms finds more on MuSiQue | recall@10 at least 1.0 point above the journaled search |
| B2 | It mends bridges | fewer needed passages classed "bridge broke" than in the journaled search, on MuSiQue |
| B3 | It does no harm where little is missed | on 2Wiki, recall@10 at most 0.5 point below the journaled search |

Reported without a threshold: all evidence in ten; the classes of
failure; what share of the passages a hop brings in are needed (the yield
of the pool); judgments and cost a question.

Expected beforehand. The fitting figure was chosen from two, on 143
questions, and its interval nearly touches zero: we expect about half of
it to remain, between +1 and +2 points, so B1 is even odds. B2 should
pass if B1 does. On 2Wiki 97.7% is already found and the 78 misses are
nearly all broken bridges, so there is something to gain and little room
to show it in 200 questions; B3 should pass.

### Result

All three criteria pass. `benchmarks/results/sag/sprint35/REPORT.md`.

| | MuSiQue (200 unseen) | 2Wiki (200) |
|---|---|---|
| recall@10, terms chosen by the judge / by weight | 87.67 / 86.21 | 98.88 / 97.75 |
| difference (95% interval) | +1.46 (−0.38 to +3.42) | +1.12 (+0.25 to +2.12) |
| all evidence in ten | 69.5% / 66.0% | 96.0% / 93.0% |
| needed passages classed "bridge broke" | 31 / 46 | 8 / 16 |

B1 passes on its threshold with an interval that includes zero; on 2Wiki
the gain is clearer than we expected. It costs 120 more short judgments
a question and about a third more money.

## Sprint 36: a judge on one's own machine

Every figure above with a judge uses a hosted model. This asks whether
the search works with a model served on the user's machine.

**The first run, 2026-12-31, on a Mac.** `run_mac.sh` with its default
steps: MuSiQue 86.27 and 2WikiMultiHopQA 97.67 from the journal, no
request made, every first ten the same as the committed runs
(`benchmarks/results/sag/mac/*-replay.*`). So the search is the same
program on macOS. The local judge (LM Studio, `qwen3-14b`) gave no
result: the server refused every request, `'response_format.type' must be
'json_schema' or 'text'`, because the chat judge always asked for
`json_object`. No question was put to the model.

**What changed.** A chat judge can be told how to reply
(`--judge-reply json-object|json-schema|text`; `--reply` in the bench).
With `json-schema` the schema names every candidate of the request, so a
server that holds a model to a schema returns a score for each. What a
model wrote in `<think>` is dropped before the reply is read, text can be
added to the instructions (`--judge-suffix /no_think`), and replies that
hold no JSON object are counted (`unread_replies`). The default is
unchanged, so the committed journals replay as before. The script sends
one small request first and stops with the server's message if it is
refused.

**Criteria, written before the run that uses them.** On the first hundred
MuSiQue questions, with `chat-number`, `json-schema` and `/no_think`:

- L1 (it works): no failed question, and under 5% of replies unread.
- L2 (it helps): recall@10 at least ten points over BM25 alone on the
  same questions (about 54, so 64).
- L3 (how near): the difference to Jev's 87.17 and to `deepseek-flash`'s
  86.33 on the same questions, with an interval. No threshold.

What we expect: L1 and L2 pass; recall between 70 and 80, below
`deepseek-flash`; minutes per question, not seconds. A score held to a
schema may come out as 0 or 1 more often than a hosted model's, which
would cost little while the order within a round holds.

Ten questions first (`LOCAL_LIMIT=10`) say whether the setup works and how
long a hundred will take; they are part of the hundred, not a separate
result.

```bash
STEPS="build local" LOCAL_MODEL=qwen3-14b LOCAL_SUFFIX=/no_think LOCAL_LIMIT=10 \
    LOCAL_URL=http://<host>:<port>/v1/chat/completions benchmarks/sag/run_mac.sh
```

**Results: ten questions, 2026-12-31** (LM Studio, `qwen3-14b`,
`/no_think`, `json-schema`;
`benchmarks/results/sag/mac/musique-chat-number-qwen3-14b.*`). The hundred
were not run, so L1 to L3 are not decided; what the ten show:

| | Qwen3 14B | BM25 alone | Jev, same ten |
|---|---|---|---|
| recall@10 | 48.33 | 43.33 | 90.00 |
| after the first round | 46.67 | | 60.00 |

It works as a setup: no failed question, no unread reply, 139 requests,
about 5,100 tokens in and 206 out per request. It does not work as a
judge. Of the 100 scores in the ten final lists, 88 are 0 and 12 are 1,
and nothing lies between: on seven questions exactly one passage has a 1,
on two none has. `deepseek-flash` on the same ten gives a 1 to two to four
passages a question. Qwen marks the passage that looks like the answer and
turns down the ones that lead to it, and with every other score at 0 the
order of the rest is the order they arrived in. On three questions the
hops made the result worse than the first round. Our expectation (70 to
80) was wrong by a wide margin.

### Two more ways to ask, and how they will be tested

1. **Fewer passages a request** (`--per-request`, `LOCAL_PER_REQUEST`).
   Twenty-five passages in one list is much for a small model. With 5, a
   question is about 66 requests of 1,200 tokens.
2. **An embedding model as the judge** (`embed`): the score of a passage
   is how near its vector is to that of the question with the three best
   passages found so far. It is an order by meaning and not a judgment,
   and it is fast: each passage is embedded once.

Also to try at no new code: `LOCAL_FORM=chat-order`, which asks only for
the needed passages in order.

The ten questions above have been seen, so they are where to choose:
run each way on questions 0 to 9. The one with the best recall@10 there
(an embedding judge wins a tie, being cheaper) is then run **once** on
questions 10 to 99, which nothing has been tried on, and L2 and L3 are
decided there: ten points over BM25 alone on those ninety, and the
difference to Jev on them with an interval.

What we expect now: fewer passages a request helps Qwen somewhat, since
the fault looks like strictness more than list length; the embedding
judge does best of the local ways and passes L2, at 65 to 75; nothing
local comes within ten points of Jev.

```bash
# on questions 0 to 9, each way (the script prints Jev and BM25 on the same questions):
STEPS="build local" LOCAL_LIMIT=10 LOCAL_FORM=embed EMBED_MODEL=text-embedding-qwen3-emb-4b LOCAL_URL=... benchmarks/sag/run_mac.sh
STEPS=local LOCAL_LIMIT=10 LOCAL_PER_REQUEST=5 LOCAL_MODEL=qwen3-14b LOCAL_SUFFIX=/no_think LOCAL_URL=... benchmarks/sag/run_mac.sh
STEPS=local LOCAL_LIMIT=10 LOCAL_FORM=chat-order LOCAL_MODEL=qwen3-14b LOCAL_SUFFIX=/no_think LOCAL_URL=... benchmarks/sag/run_mac.sh
# then the best one, once, on the ninety:
STEPS=local LOCAL_OFFSET=10 LOCAL_LIMIT=90 <the settings of the best> benchmarks/sag/run_mac.sh
```

### The three ways on questions 0 to 9 (2026-12-31)

`benchmarks/results/sag/mac/`, LM Studio, the chat model loaded with a
context of 16,000 tokens.

| | recall@10 | after round 1 | after one hop | all evidence | requests |
|---|---|---|---|---|---|
| BM25 alone | 43.33 | | | | |
| Qwen3 14B, 25 passages a request | 48.33 | 46.67 | 50.83 | 3 of 10 | 139 |
| Qwen3 14B, 5 a request | **68.33** | 50.00 | 56.67 | 4 of 10 | 659 |
| Qwen3-Embedding 4B as judge | 60.83 | 51.67 | 69.17 | 4 of 10 | 98 |
| Qwen3 14B, by order | not run | | | | |
| Jev / `deepseek-flash`, same ten | 90.00 / 95.00 | | | | |

- **Five passages a request** raises Qwen by twenty points. It still gives
  only 0 or 1, but now a 1 to 37 of the 100 passages in the final lists
  where it gave 12. We had written that this would help "somewhat" and
  that the fault was strictness more than list length; the list length
  was most of it.
- **The embedding model** is ahead after one hop (69.17) and loses eight
  points in the last round, where every passage is scored again against
  the question with what was found. Its scores all lie between 0.7 and
  0.9. We had expected it to be the best of the local ways; on these ten
  it is second.
- **By order** was not run: the form puts all hundred passages in one
  request, over 16,000 tokens, and the server refused it. It needs the
  model loaded with its full context (32,000).
- Ten questions are few: eight points is the gold passages of one
  question. The order of the two best is not established by this.

By the rule written before these runs, the way with the best recall@10
here goes to the test: **Qwen3 14B with five passages a request, once, on
questions 10 to 99**. About 5,900 requests.

```bash
STEPS=local LOCAL_OFFSET=10 LOCAL_LIMIT=90 LOCAL_PER_REQUEST=5 LOCAL_MODEL=qwen3-14b LOCAL_SUFFIX=/no_think LOCAL_URL=... benchmarks/sag/run_mac.sh
```

### The test: questions 10 to 99 (2027-01-01)

Qwen3 14B with five passages a request, `/no_think`, `json-schema`, once,
on the ninety questions nothing had been tried on
(`benchmarks/results/sag/mac/musique-chat-number-qwen3-14b-per5.*`;
5,866 requests, 14.6 million tokens in, 0.27 million out).

| | recall@10 | difference to Qwen (95% interval) |
|---|---|---|
| Qwen3 14B, 5 a request | **62.59** | |
| BM25 alone | 48.98 | +13.61 (+6.85 to +20.28) |
| `deepseek-flash`, 25 a request | 85.37 | −22.78 (−28.33 to −17.41) |
| Jev 1.13 | 86.85 | −24.26 (−30.74 to −18.06) |

After the first round 58.89, after one hop 63.24, at the end 62.59; all
evidence in the first ten for 37.8% of the questions.

- **L1 (it works): passes.** No failed question and no unread reply in
  5,866 requests.
- **L2 (it helps): passes** by the figure, 13.61 points over BM25 alone
  where ten were asked. The interval reaches below ten, so "about ten to
  fifteen points" is what the ninety support, not the threshold with
  room to spare. (We wrote "about 54" for BM25 on these questions from
  the figure for all thousand; on the first hundred it is 48.42. The
  criterion was stated as a difference and is judged as one.)
- **L3 (how near): far.** Twenty-four points under the hosted decision
  model and twenty-three under a hosted chat model asked in the same
  form. The expectation written before the very first run, 70 to 80, was
  wrong; the one written before this test, that nothing local comes
  within ten points of Jev, holds.

What the ninety say about why:

- Nearly all of Qwen's gain is in the first round: it reorders the first
  pool (48.98 to 58.89) and the hops add under four points, where they
  add nineteen for Jev on the thousand. For 20 of the 90 questions the
  final ten are worse than after the first round, for 26 better.
- It still gives 0 or 1: of the 900 scores in the final lists, 578 are
  0, 321 are 1 and one is 0.5. A judge with two values cannot order the
  seeds it accepts, and the hops follow whichever came first.
- The ten fitting questions gave 68.33 and the ninety 62.59: the choice
  on ten questions flattered it a little, as a choice does.

**Where this leaves a judge on one's own machine.** A 14-billion-parameter
general model, asked the way a hosted one is, makes the search better
than BM25 and much worse than a hosted judge, at about 65 requests a
question. It is not a replacement. What was not tried, in the order we
would try it: the embedding model for the order with Qwen only to accept
or refuse (each does the half it can); a model trained for this (a
reranker, or the open-weight decision models), which LM Studio does not
serve; a larger local model.
