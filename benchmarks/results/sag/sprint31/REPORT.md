# Sprint 31: the search engine without a model

`memst-sag` is a Rust reimplementation of SAG2's index and search loop. This sprint checked it
against SAG2's own Python code (commit `bb7f827`) with a judge that needs no model; the criteria
are in `benchmarks/sag/README.md` and were committed before the index and the loop existed
(commit `7ac3926`).

## Result: all six criteria pass

Three datasets, 1,000 questions each.

| # | What | Pass | MuSiQue | 2Wiki | HotpotQA |
|---|---|---|---|---|---|
| 1 | Texts and questions with the same word list | ≥ 99.9% | 100% (24,312) | 100% (13,238) | 100% (20,622) |
| 2 | Hop 0: same 100 passages in the same order | ≥ 99% | 100% | 100% | 100% |
| 3 | Hop 0 recall@10, ours / reference / paper | ±0.2 / ±1.0 | 54.50 / 54.50 / 54.50 | 71.63 / 71.63 / 71.58 | 87.00 / 87.00 / 86.95 |
| 4 | Hop 1: same twenty search terms | ≥ 97% | 100% | 100% | 100% |
| 5 | Whole loop, stand-in judge: same final ten | ≥ 97% | 100% | 100% | 100% |
| 5 | Recall@10 with the stand-in judge, ours / reference | ±0.3 | 90.81 / 90.81 | 97.05 / 97.05 | 99.05 / 99.05 |
| 6 | Index build (reference: 14.9 s for MuSiQue) | < 15 s | 1.0 s | 0.6 s | 1.0 s |
| 6 | Loop without judge time, per question, one core | < 50 ms | 8.2 ms | 6.7 ms | 7.6 ms |

Every pool of every hop is the same for all 3,000 questions, and the final ten come in the same
order. BM25 scores agree to 6·10⁻¹⁶ relative. The recall under the stand-in judge says nothing
about a real judge; it is there only because both sides must reach the same number.

## Measured: what the lexical side allows

With a judge that knows the gold passages (1 for gold, 0 otherwise), the share of gold passages
that are in any pool at all:

| | by hop 0 | by hop 1 | by hop 2 | never |
|---|---|---|---|---|
| MuSiQue (2,648 gold passages) | 71.22% | 89.58% | 91.43% | 8.57% |
| — questions with 2 gold passages (518) | 77.90% | 94.31% | 94.69% | 5.31% |
| — with 3 (316) | 73.73% | 91.03% | 92.30% | 7.70% |
| — with 4 (166) | 57.23% | 80.12% | 85.09% | 14.91% |
| 2WikiMultiHopQA (2,470) | 74.45% | 96.84% | 97.17% | 2.83% |
| HotpotQA (2,000) | 96.10% | 99.10% | 99.10% | 0.90% |

Questions with every gold passage in a pool by hop 2: MuSiQue 81.8%, 2Wiki 93.1%, HotpotQA 98.2%.

What this says, with its limits:

- On MuSiQue a perfect judge still never sees 8.57% of the gold passages. The paper's judge
  reaches recall@10 86.62 where the pool ceiling is 91.43. The two are averaged differently (per
  question and per passage), so the split is rough: of the 13 points missing from 100, about 9
  are lost before any judgment and about 5 after. The search terms, not the judge, are the larger
  loss. On four-fact questions 14.9% of the gold passages never enter a pool.
- The second hop adds 1.85 points of pool coverage on MuSiQue, 0.33 on 2Wiki and nothing on
  HotpotQA: most of what a hop can reach is reached by the first.
- This is a ceiling under a judge that picks perfect seeds. A real judge picks worse seeds, so its
  pools hold less. It is also counted on passages in pools, not on the final ten.

These are the numbers the design note asks to be recorded as bridge breakage; sprint 34 turns them
into per-question signals, and sprint 35 works on the terms.

## What differs from the plan

- **The index is the crate's own, not Tantivy.** The reference scores with a field-weighted term
  frequency, one document length over all fields and SQLite's IDF, and it needs exact phrases and
  "best passages holding this phrase under another query's scores". Tantivy's BM25 cannot be given
  those, and without them the port could not be compared passage for passage. The index is an
  inverted file with positions, kept in memory and saved as one compressed file.
- **The tokenizer needed no approximation.** jieba-rs 0.12 in search mode gives the reference's
  words exactly, Chinese included. What SQLite's tokenizer then does to each word (split at signs,
  accents off Latin letters) was measured character by character and is kept as a table of 190
  letters.
- **The speed-up the reference has for long questions** (searching the rarest 55% of the words
  first) is not ported. It returns the same list by construction, and the loop is already under
  10 ms.

## What is not done

- No real judge yet: sprint 32 (Jev through OpenRouter, a general model, a local reranker).
- The index is built in one go. Adding and removing single documents, which memory needs, is
  sprint 33.
- Scripts without capital letters have no name phrases; Chinese terms are the tokenizer's words
  only. The fixture covers Chinese for parity, not for quality.

## Reproducing

```bash
python benchmarks/sag/reference.py <SAG-Benchmark>/sag2/scripts <data dir> musique <reference dir>
cargo run --release -p memst-sag --example tokens -- <data dir> <reference dir> musique
cargo run --release -p memst-sag --example parity -- <data dir> <reference dir> musique out.json
```

The data is `osunlp/HippoRAG_2` at revision `5ec05b38deecc3318bb432c69865959c56058990`
(`musique.json`, `musique_corpus.json`, and the same for `2wikimultihopqa` and `hotpotqa`). The
reference needs Python with `jieba`, `regex`, `tiktoken`, `pyuca`, `aiohttp` and a C compiler.
`cargo test -p memst-sag` runs the same comparison on a small made-up corpus with no download.
