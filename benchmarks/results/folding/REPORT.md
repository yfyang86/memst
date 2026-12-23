# Folding a long session: results

Pi 0.73.1 with `integrations/pi`, `deepseek-flash`, 23 December 2026.
What was run and the criteria are in
[benchmarks/folding/README.md](../../folding/README.md); the criteria were
committed before the first run, and the second round and its one change
were committed before it was run. Per-session results are in
`round1.json` and `round2.json`.

## Round 1 (runs 0 to 2)

| Arm | Runs | Work right (of 10) | Retained right | Hidden right | Hidden right, not in a summary | Folds | Recovers | Requests | Input | Cached | Output | Largest request | Cost, listed | Cost, tenth |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| off | 3 | 10.0 | 9/9 | 9/9 | 9/9 | 0.0 | 0.0 | 36 | 46588 | 993451 | 4312 | 47226 | 0.0126 (1.00x) | 1.6749 (1.00x) |
| share | 3 | 10.0 | 9/9 | 9/9 | 5/5 | 3.3 | 3.3 | 39 | 63617 | 928725 | 5629 | 46835 | 0.0157 (1.25x) | 1.8464 (1.10x) |
| cost | 3 | 10.0 | 9/9 | 9/9 | 9/9 | 0.3 | 0.3 | 37 | 63632 | 1019435 | 4890 | 50026 | 0.0155 (1.24x) | 1.9003 (1.13x) |
| cost-tenth | 3 | 10.0 | 9/9 | 9/9 | 2/2 | 4.3 | 3.3 | 48 | 104005 | 652245 | 7202 | 46384 | 0.0219 (1.74x) | 2.0524 (1.23x) |

## Round 2 (runs 3 to 5, new files)

After round 1, `recover` was given `queries` and the tool's largest
budget was lowered from 50,000 tokens to 8,000. Nothing else changed.

| Arm | Runs | Work right (of 10) | Retained right | Hidden right | Hidden right, not in a summary | Folds | Recovers | Requests | Input | Cached | Output | Largest request | Cost, listed | Cost, tenth |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| off | 3 | 10.0 | 9/9 | 9/9 | 9/9 | 0.0 | 0.0 | 40 | 47573 | 1094443 | 4506 | 48320 | 0.0131 (1.00x) | 1.7955 (1.00x) |
| share | 3 | 10.0 | 9/9 | 9/9 | 9/9 | 1.0 | 2.7 | 44 | 59225 | 984576 | 4792 | 48196 | 0.0147 (1.12x) | 1.8164 (1.01x) |
| cost | 3 | 10.0 | 9/9 | 9/9 | 7/7 | 0.7 | 1.7 | 43 | 54103 | 1161856 | 5470 | 49464 | 0.0149 (1.13x) | 1.9764 (1.10x) |
| cost-tenth | 3 | 10.0 | 9/9 | 9/9 | 7/7 | 4.3 | 5.3 | 47 | 75802 | 589013 | 6347 | 25298 | 0.0169 (1.29x) | 1.6644 (0.93x) |

Columns are means per session, except the three counts of right answers,
which are totals over the three runs. Costs are in dollars at `listed`
and in the price list's own units at `tenth`; in brackets, the ratio to
`off` in the same round.

## Against the criteria

| | Round 1 | Round 2 |
|---|---|---|
| 1. Nothing lost | Met by all three folding arms: 18 of 18, as `off` | The same |
| 2. Recovered when needed | `share` 5 of 5, `cost` 9 of 9. `cost-tenth` not tested (2 such questions) | `share` 9 of 9, `cost` 7 of 7, `cost-tenth` 7 of 7 |
| 3. It pays | **Not met by any arm.** `share` 1.25 times the cost of `off` at `listed` and 1.10 at `tenth`; `cost` 1.24; `cost-tenth` 1.23 at `tenth` | **Not met** by `share` (1.12 at `listed`, 1.01 at `tenth`) or `cost` (1.13). **Met** by `cost-tenth` at `tenth`: 0.93 |
| 4. The policy | `cost` does not become the default | The same |

So the default reminder stays `share`. Criterion 3 is the one that
failed: at the prices listed for this model, no way of folding cost less
than carrying the whole session.

Two things about criterion 2 as I defined it. It counts a question as
needing recovery if its answer is in no summary at the end of the
session, which is also true in a session that folded nothing: most of the
9 of 9 for `cost` in round 1 are that, since that arm folded once in
three sessions. And a summary written during the questions can contain an
answer that had to be recovered first. A better count, made afterwards
and not one of the criteria: hidden questions in whose turn the model
called `recover`. Round 1: 12, all answered right. Round 2: 21, all
answered right. No question in either round was answered wrongly by any
arm.

## What the numbers say

**Folding did what it is for.** In `cost-tenth`, which folded most
(4.3 folds a session), input read from cache fell from about 1.0 million
tokens a session to about 0.6 million, and in round 2 the largest request
was 25,000 tokens where the unfolded session reached 48,000.

**It was paid for three times over.** Input not read from cache rose from
about 47,000 tokens a session to 76,000 to 104,000: the conversation after
each fold is written to the cache again, and recovered material comes
back at the full input price. Output rose by a quarter to two thirds (the
summaries). And folding took more requests (47 or 48 against 36 to 40).

**Reading back by words is much cheaper than reading back folds.** In
round 1 the model never had the option, and asked for whole folds at the
largest budget: `cost-tenth` recovered 67,670 tokens in 10 calls. In
round 2, 28 of 29 `recover` calls gave words, and the same arm recovered
29,443 tokens in 16 calls, while answering 9 hidden questions from the
archive where round 1 had 6. This is the change that moved `cost-tenth`
from 1.23 times the cost of `off` to 0.93 at the price list it was told.
It is one round, measured after a change that the first round prompted.

**Where cached input is nearly free, there is little to save.** At the
listed prices cached input costs a fiftieth of input. Carrying a million
cached tokens through a session costs $0.003; the extra uncached input
and output of folding cost more than that. The `cost` arm, told these
prices, mostly declined to advise folding (one fold in three sessions in
round 1, two in round 2), which is the right direction, and the sessions
in which it did advise cost more than those in which it did not ($0.0214,
$0.0154 and $0.0157 against $0.0118 to $0.0136). The policy's price of
a fold is too low for a session like this one: it counts neither the cost
of reading folded work back, nor that a session may end before a fold has
earned its price. Three of the six questions here needed folded detail,
which is a high rate by design.

**The differences are small next to the spread.** Sessions of the same
arm differ by a factor of up to 1.6 in cost, because the model takes 26 to
47 requests for the same work. Run by run: `cost-tenth` cost more than
every `off` run at `listed` in both rounds; at `tenth` in round 2,
two of its three runs cost less than every `off` run and the third
(1.72) lies between two of them (1.69, 1.73). Nothing else is separated
run by run, so "1.12 times" for `share` in round 2 is a mean of three
and no more.

## What follows

- The default stays `share`. On a model with a large window and cheap
  cached input, that means the model is seldom asked to fold, which this
  measurement supports.
- `cost` is there for a provider whose cached input costs a tenth of
  input, as a setting, on the evidence of one round.
- The two terms the policy lacks (expected cost of reading back, and a
  horizon) are in Penro Loop's controller as estimates learned during the
  session. Porting them is the next step if the policy is to be trusted
  at any price list; it would need sessions several times longer than
  these to test.
- Not measured: a session that does not fit its window without folding,
  which is where folding is not a matter of cost. The live tests of both
  plugins show the mechanics working there; nothing here shows how well
  work survives it.
