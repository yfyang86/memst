# Sprint 32: real judges

`memst-sag` now has judges that ask a model: the hosted decision model SAG2 was measured with
(Jev, `typesafe/jev-1.13` through OpenRouter) and any chat model, in two forms. Every answer is
kept in a journal on disk. The criteria are in `benchmarks/sag/README.md`; the subset criteria
were committed before any measuring request (`83791b8`), the bounds for the full sets before
those runs (`7ee4942`).

## Result: every criterion passes

Each number is on the same questions as the reference's published per-question records.

| # | What | Pass | Ours | Reference |
|---|---|---|---|---|
| 1 | MuSiQue, first 600, recall@10 | ±1.5 | 86.36 | 87.11 |
| 2 | — after hop 0 / after hop 1 | ±1.5 each | 68.38 / 83.38 | 68.65 / 83.86 |
| 3 | — judgments per question | ±2% | 331.71 | 331.93 |
| 4 | — cost | ≤ $2.90 | $2.59 | $2.60 |
| 5 | 2Wiki, first 150, recall@10 | ±2.0 | 97.17 | 97.00 |
| 5 | HotpotQA, first 150, recall@10 | ±2.0 | 99.00 | 98.67 |
| 6 | Replay of the 600 from the journal | no request, same lists | 0 requests, 600 of 600 rows identical | |

The full sets, added when the key's limit was raised:

| | Pass | Ours | Reference (paper) |
|---|---|---|---|
| MuSiQue, 1,000: recall@10 | ±1.5 | 86.27 | 86.62 |
| — after hop 0 / hop 1 | ±1.5 each | 67.62 / 83.05 | 67.93 / 83.36 |
| — recall@1 / @2 / @5 | | 34.33 / 61.92 / 80.12 | 34.30 / 62.17 / 80.67 |
| — all evidence in the ten | | 68.5 | 69.5 |
| — judgments per question | | 330.83 | 331.32 |
| — by 2 / 3 / 4 gold passages | | 92.37 / 85.02 / 69.58 | 92.86 / 85.34 / 69.58 |
| 2WikiMultiHopQA, 1,000: recall@10 | ±2.0 | 97.67 | 97.42 |

## Why ours is not exactly the reference's

Not the requests. The reference's own client and loop were run with every request answered from
our journal, looked up by the hash of the request body: for 40 questions, all 120 requests were
found. The Rust side sends byte for byte what the reference sends, in every round.

The model itself varies from one call to the next. Thirty questions were run twice by us, with
identical requests:

| Pair | Documents shared in the final ten | Questions with the same ten |
|---|---|---|
| Our run 1 and our run 2 | 8.2 | 2 of 30 |
| Our run 1 and the reference | 8.2 | 5 of 30 |

Two of our own runs differ from each other as much as either differs from the reference. On the
full MuSiQue set recall@10 is higher than the reference's for 30 questions, lower for 38, equal
for 932. So the remaining 0.35 points are within what the hosted model does on its own, and a
published SAG2 figure should be read as about ±0.5.

This matters for the next sprints: a threshold on a Jev score is a threshold on a number that
moves between calls. The journal fixes one draw of it.

## A chat model as judge

`deepseek-flash`, first 100 MuSiQue questions, same loop, compared with Jev on the same 100:

| Judge | Hop 0 | Hop 1 | Recall@10 | All evidence | Difference to Jev (95% interval) |
|---|---|---|---|---|---|
| Jev | 64.92 | 84.75 | 87.17 | 68 | |
| Chat, a number per passage | 68.58 | 83.58 | 86.33 | 69 | −0.83 (−5.25 to +3.33) |
| Chat, an order | 66.58 | 81.58 | 83.00 | 60 | −4.17 (−8.25 to 0.00) |

- **What was expected was half wrong.** Both forms are below Jev, as expected, but the number
  form is above the order form by 3.33 points (0.67 to 6.17), the opposite of the paper's general
  model (64.52 by number, 76.90 by order) and of what was written before the run.
- **The number form is not distinguishable from Jev on 100 questions.** The interval is wide; it
  rules out a loss of more than about five points, not a loss of two. The paper's general model
  lost 22. The likely reasons are that this model reasons before it answers and that it is asked
  for 25 passages at a time with the evidence in view, but neither was tested.
- **It costs far more.** Per question: about 68,000 input and 35,000 output tokens in 14 requests
  for the number form (50,000 and 13,000 in 3 for the order form), and minutes of waiting, where
  Jev takes 103,000 input tokens at $0.0043 and a second and a half. The service reported no
  price, so there is no dollar figure.

So MemSt is not tied to one hosted judge for quality; it is tied to it for cost and speed.
Whether the chat judge holds on 1,000 questions and on other models is open.

## What was spent

Jev: $9.53 of the $25 limit ($0.02 key test and five questions, $4.31 MuSiQue, $4.41 2Wiki, $0.67
HotpotQA, $0.13 the repeated thirty). $15.47 remains. Every run had a cap; none reached it.

## What is kept

- `*.jsonl` here: one line per question (metrics by stage, judgments, the ten documents by
  number, how many gold passages each pool held).
- `../journal-jev.tar.xz`, `../journal-chat.tar.xz`: every answer the models gave, by the hash of
  the request. Unpacked and given as `--journal` with `--offline`, the runs repeat exactly with no
  key and no cost. Sprints 34 and 35 work from these.

## Not done

- A local reranker and the open-weight decision models: both need a machine to host them.
- HotpotQA beyond 150 questions.
- The chat judge on more than 100 questions or on a second model.
- Nothing in MemSt calls the crate yet; that is sprint 33.

## Reproducing

```bash
cargo run --release -p memst-sag --example bench -- <data dir> musique jev out.jsonl --journal <dir> --budget 5
python benchmarks/sag/compare.py out.jsonl <SAG-Benchmark>/sag2/results/controls/sag2_h2/questions.jsonl
python benchmarks/sag/payload_check.py <SAG-Benchmark>/sag2/scripts <data dir> <journal dir> 40 <reference dir>
```

The runner sends a placeholder as key; the key itself is put in by the proxy of the environment
the run was made in. Elsewhere, pass a judge your own key through `Decision::new`.
