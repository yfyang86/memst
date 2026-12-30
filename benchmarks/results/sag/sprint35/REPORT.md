# Sprint 35: the step from one passage to the next

Diagnosis, the change and the criteria: `benchmarks/sag/README.md`,
"Sprint 35", committed in `1f14a22` before the test questions were run.
Judge: Jev 1.13. The comparison is with the journaled search of sprint 32
on the same questions; the new runs make new requests from the second
round on.

## The criteria

| # | Criterion | Result | |
|---|---|---|---|
| B1 | MuSiQue: recall@10 at least 1.0 point above the journaled search | 87.67 against 86.21: +1.46 (95% interval −0.38 to +3.42) | pass |
| B2 | MuSiQue: fewer needed passages classed "bridge broke" | 31 against 46 | pass |
| B3 | 2Wiki: recall@10 at most 0.5 point below | 98.88 against 97.75: +1.12 (+0.25 to +2.12) | pass |

200 questions each, run once. On MuSiQue 14 questions gained and 8 lost;
on 2Wiki 6 gained and none lost.

**What we expected and what happened.** We expected about half of the
fitting figure (+2.33) to remain on MuSiQue, and +1.46 did; its interval
includes zero, so B1 passes on the number it was set at and is not
established beyond doubt. A fair statement is "between no gain and three
points, most likely one to two". On 2Wiki we expected little room to show
anything and the gain is clear: half of its broken bridges are mended.

## What changed inside

| | MuSiQue, by weight | by the judge | 2Wiki, by weight | by the judge |
|---|---|---|---|---|
| all evidence in ten | 66.0% | 69.5% | 93.0% | 96.0% |
| needed passages brought in by hops, a question | 0.52 | 0.60 | 0.66 | 0.69 |
| share of what hops bring in that is needed | 0.26% | 0.30% | 0.34% | 0.35% |
| missed: bridge broke | 46 | 31 | 16 | 8 |
| missed: judged not needed | 32 | 43 | 0 | 0 |
| missed: outranked | 5 | 3 | 1 | 0 |

More needed passages reach the judge, and on MuSiQue the judge then
turns down more of them (43 against 32): part of what the better terms
bring in is lost at the next step. The yield of a hop stays tiny either
way: of about 200 passages the two hops bring in, well under one is
needed. That is the cost the design note calls false bridges, and the
judge pays it passage by passage; choosing terms raises the yield by a
sixth, not by a factor.

## Cost

Per question: 120 more judgments, of terms (short), on top of about 332
of passages. In money, measured on these runs: about $0.0042 for the
second and third rounds with chosen terms, against about $0.0029 by
weight; a whole question about $0.0056 against $0.0043, a third more.

Spent this sprint: $2.79 ($1.10 on the fitting questions for two
variants, $0.84 on MuSiQue's test questions, $0.85 on 2Wiki).

## Not done, and departures from the plan

- **No sweep of the four sizes.** Two settings were bought (terms chosen
  by the judge; forty terms by weight, +0.56 with an interval from −1.56
  to +2.67, dropped). The diagnosis says a third hop is not what is
  missing, and that pool depth matters for 17 of 119 broken bridges; a
  larger pool was not tried.
- **No coreference check and no probe set of false bridges.** The plan
  had a check that a followed term names the same thing in the passages
  it brings. The measurements pointed elsewhere: passages wrongly kept
  are rare (outranked: 3 to 5 in 200 questions), and what is lost is lost
  by not choosing the right term. The judge's choice of terms is the
  per-term decision of the plan; the check on sameness was not built.
- **Not tried in memory.** `--search-follow` exists for the memory
  server and has not been measured there; round 14 says hops add little
  on conversations, so we expect little.
- 19 of 119 broken bridges share no term with any needed seed. No choice
  of terms reaches those; they need a search by meaning or a rewritten
  question.

## Files

- `bridges-musique-fit.json`: the diagnosis.
- `musique-test-follow60.jsonl`, `2wiki-follow60.jsonl`, `musique-fit-follow60.jsonl`,
  `musique-fit-terms40.jsonl`: one row per question.
- `../journal-jev.tar.xz` also holds these runs' answers.
