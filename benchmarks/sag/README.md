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
