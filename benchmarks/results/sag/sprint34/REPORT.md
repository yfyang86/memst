# Sprint 34: what the search knows about its own result

Criteria and the fitting half: `benchmarks/sag/README.md`, "Sprint 34",
committed in `d69e6a8` before anything was run on the test questions.
Judge: Jev 1.13 through OpenRouter. Everything but the new question is
replayed from sprint 32's journal.

## The criteria

MuSiQue, the 500 odd-numbered questions, gate at stop 0.7 and mark 0.2:

| # | Criterion | Result | |
|---|---|---|---|
| K1 | recall@10 at most 1.0 point below every hop | 85.83 against 86.08: −0.25 (95% interval −0.77 to +0.22) | pass |
| K2 | judgments at most 95% of every hop | 294.9 against 331.1: 89.1% | pass |
| K3 | marked results incomplete ≥ 1.5 times as often as all; unmarked complete ≥ 8 points more often | 60.4% against 32.8%: 1.84 times; 78.4% against 67.2%: +11.2 | pass |
| K4 | AUC of "enough" against completeness ≥ 0.75 after each round | 0.852, 0.784, 0.779 | pass |

2WikiMultiHopQA, 1,000 questions, same thresholds, nothing refitted:

| # | Criterion | Result | |
|---|---|---|---|
| K5 | recall@10 at most 1.0 point below every hop; marked results incomplete ≥ 1.5 times as often as all | 97.28 against 97.67: −0.40 (−0.68 to −0.15); 33.8% against 7.4%: 4.6 times | pass |

**What we expected and what happened.** K1 to K4 as expected, K3 by as
much as on the fitting half and not less. For K5 we expected the mark to
fire on a fifth of 2Wiki's questions; it fires on 13.3%. It is still
wrong two times in three there (see below), which is the weakness we
named, at a smaller size.

## Every question, nothing left out

Of all questions, the gate on:

| | MuSiQue (fit) | MuSiQue (test) | 2Wiki |
|---|---|---|---|
| answered, and the ten are complete | 54.8% | 55.8% | 83.8% |
| answered, and they are not | 13.0% | 15.4% | 2.9% |
| marked as lacking, and they are not complete | 18.8% | 17.4% | 4.5% |
| marked as lacking, though they are complete | 13.4% | 11.4% | 8.8% |

Without the mark the second row would be 32.8% on MuSiQue's test half and
7.4% on 2Wiki: the mark takes about half of the incomplete results out of
what is presented as an answer, and takes about a tenth of the questions
with them that were in fact complete. Whether that trade is worth making
depends on what a wrong answer costs; the library gives the verdict and
leaves the choice to the caller.

Stopping early: 101 of 500 MuSiQue questions stop before the last hop,
88% of them complete (91% had every hop been made). On 2Wiki 627 of 1,000
stop early, 98.1% complete (99.5%), and the search makes 66.7% of the
judgments.

## Why passages are missed

Needed passages missing from the first ten, every hop made:

| | MuSiQue (fit) | MuSiQue (test) | 2Wiki |
|---|---|---|---|
| needed passages | 1,332 | 1,316 | 2,567 |
| missing | 214 | 209 | 78 |
| the bridge broke: never brought in, though a needed passage was a seed | 56% | 60% | 97% |
| the judge scored it below 0.1, or followed no needed passage | 37% | 31% | 1% |
| scored higher and outranked by ten others | 4% | 6% | 1% |
| first-hop miss: nothing needed in the first pool | 3% | 3% | 0% |

The search does not fail at its first step, and the judge fails only on
MuSiQue. What fails everywhere is the step from a found passage to the
next: the terms taken from the seeds do not reach it. That is sprint 35's
subject. (In a search in use this class is not visible: it needs the
answer key. `memst_sag::assess::failures`.)

## Can the judge's numbers be read as probabilities?

As an order, yes: within a round the score separates needed passages from
the rest with AUC 0.97 to 0.99 on MuSiQue and 0.99 to 1.00 on 2Wiki.

As a number, no. Of the passages scored 0.5 or more:

| | first round | last round |
|---|---|---|
| MuSiQue (test) | 66% are needed | 81% |
| 2Wiki | 77% | 98.5% |

The same holds for the answer to "enough?". An answer below 0.2 goes with
a complete result in 11% of MuSiQue's first rounds, 40% of its last
rounds, and 66% of 2Wiki's last rounds. So a threshold is a statement
about one judge, one round and one kind of corpus. The two thresholds
here did carry from MuSiQue to 2Wiki in what they were asked to do, and
did not carry to conversations (below).

Two calls with the same request differ little: over the thirty questions
of sprint 32 that were run twice, the score of a passage in both first
tens differs by 0.02 on average (0.05 at the ninetieth percentile); 2% of
them cross 0.5 and 6% cross 0.1.

Summaries of the scores (the best, the second, how many pass a
threshold) do not tell a complete result from an incomplete one: AUC
0.67 at best on the fitting half, where asking gives 0.78 to 0.87. A
fitted combination of both reached 0.82 in cross-validation there and was
not taken further: five more numbers to fit for four points.

## In memory (LongMemEval-S, round 15)

`benchmarks/sessions/README.md`, round 15. With the gate at the same
thresholds: 80.0% judged right against 85.0% with every hop (−5.0, −11.7
to 0.0), at the same cost. G1 passes on its threshold exactly and G2
fails. Of 290 searches, 11 stopped early and 53 were marked. The gate
fitted on encyclopedia questions does nothing useful on conversations.

## Cost

$1.09 on the judge this sprint: $0.25 for "enough?" on MuSiQue (three
rounds of 1,000 questions), $0.25 on 2Wiki, $0.60 for round 15. Asking
costs about $0.00008 a round.

## Not done

- The mark was not tried as a trigger for another search method (the
  design note's escalation): there is no second method to escalate to.
- A chat model was not asked "enough?"; only the decision model answers
  it, and `Chat` gives `None`.
- No judge of our own was trained or calibrated.
- The gate was not refitted for conversations: sixty questions are too
  few to fit and test on.

## Files

- `musique-fit.json`, `musique-test.json`, `2wiki-test.json`: everything
  above, as written by `benchmarks/sag/assess.py`.
- `*-gated.jsonl`: one row per question from the gated search.
- `../journal-jev.tar.xz` now also holds the answers to "enough?".
