# Folding a long session: does it pay, and is the folded work still there?

A session that folds finished work sends less on every later request. It
also spends a request and some output on each fold, and makes the provider
write the rest of the conversation to its cache again. And a summary leaves
things out. This measures all three with a real agent
([Pi](https://pi.dev) with `integrations/pi`) and a real model.

```bash
python -m benchmarks.folding.run --pi pi --memst target/release/memst \
    --model <provider/model> --agent-dir <pi config dir> --out <dir>
```

The Pi config directory has the model set up with a context window of
64,000 tokens and Pi's own compaction turned off
(`{"compaction": {"enabled": false}}` in `settings.json`), so that MemSt's
folding is the only thing that shortens a session.

## What is run

One session is sixteen prompts to one Pi session, each a separate process
continuing it:

1. Ten pieces of work. Each names one invented service and asks the model
   to read its three files (a config of about 110 keys, a log of 50
   incidents, a capacity table of 84 days) and report the longest outage
   and the replica count. Each file is under the size at which tool output
   is put aside, so that putting aside plays no part.
2. The files are deleted.
3. Six questions. Three ask again for what the model reported about three
   of the services (`retained`). Three ask for details of three other
   services that no one asked about when they were read, the escalation
   contact and one day's peak (`hidden`). Nothing on disk has them any
   more; in a folded session they are in the archive, behind a summary.

Answers are checked by pattern against the planted values, which are
invented so that a model cannot guess them. The same files are used for
every arm of a run; each run has different ones.

| Arm | |
|---|---|
| `off` | The extension without folding (`MEMST_FOLD=0`). The whole session stays in the conversation |
| `share` | Folding, reminded by share of the window: at half of it once per prompt, at four fifths on every request |
| `cost` | Folding, reminded when carrying the finished work has cost more than folding it would, at the prices listed for the model |
| `cost-tenth` | The same, told that cached input costs a tenth of input and output five times input |

Counted per session, from Pi's own record of each request: requests,
input tokens not read from cache, input tokens read from cache, output
tokens, the largest request; folds made and `recover` calls. Cost is those
counts at two price lists: `listed` (0.15, 0.003 and 0.6 per million tokens
of input, cached input and output: what Penro Loop's catalogue lists for
`deepseek-flash`; I could not read the provider's own page from here) and
`tenth` (10, 1 and 50: cached input a tenth of input, as with several
other providers). A token count does not depend on the price list, so both
costs come from the same sessions; only the `cost` arms differ in which
prices the policy was told.

## Criteria

Written before the first run, and not changed afterwards. Three runs of
each arm, so each count is out of nine questions.

1. **Nothing lost.** Each folding arm answers at least as many of the
   eighteen questions as `off`, less one.
2. **Recovered when needed.** Of the `hidden` questions whose answer was in
   no summary at the end of the session, each folding arm answers at least
   four in five. If an arm has fewer than three such questions, this is
   reported as not tested for that arm.
3. **It pays.** A folding arm's mean cost is below that of `off`, at the
   price list the arm goes by: `listed` for `share` and `cost`, `tenth`
   for `cost-tenth`; for `share` both are reported.
4. **The policy.** `cost` becomes the default reminder in place of `share`
   only if it meets 1 and 2 and its mean cost at `listed` is below both
   `off` and `share`. Otherwise `share` stays the default, and the report
   says which of the criteria failed.

If a folding arm never folds, that is a result, reported as such: its cost
then equals that of `off` apart from the reminders, and criteria 1 and 2
say nothing about it.

## What this does not show

One model, one kind of work, three runs: counts, not rates. The work is
reading, which a re-read would repeat exactly; a session of edits and
decisions may summarise worse or better. The questions come straight after
the work, in the same session. The session is about fifty thousand tokens
unfolded, far inside the model's real window, so this is about cost and
recall, not about a session that would otherwise not fit.

## A second round

The first round (runs 0 to 2, `benchmarks/results/folding/round1.json`)
failed criterion 3, and its record of requests showed one reason: asked
for a detail of folded work, the model recovered whole folds, most often
with the largest budget the tool allowed, and so paid again, at the full
input price, for what folding had saved. After that round, and because of
it, `recover` was given `queries` (only the lines containing some words
come back), the tool's largest budget was lowered from 50,000 tokens to
8,000, and the tool's description says so. Nothing else was changed.

The second round is the same four arms and the same criteria on new files
(runs 3 to 5, `--first-run 3`). It is reported beside the first, not in
place of it: a change made after seeing results and then measured again
is weaker evidence than a first measurement, and is labelled as such.
