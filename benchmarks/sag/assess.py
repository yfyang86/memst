"""Sprint 34: what the search knows about its own result.

    python benchmarks/sag/assess.py <traces.jsonl> [--gated <gated.jsonl>] [--only even|odd] [--out <file.json>]

`traces.jsonl` is written by `cargo run --release -p memst-sag --example bench -- ... --trace --enough`
(every hop made, and the judge asked after each round whether the best ten are enough);
`gated.jsonl` by the same with `--gate STOP,FLAG` in place of `--trace --enough`. Both replay
from the journal. Prints, and writes as JSON: recall by round; why needed passages were
missed; how the judge's scores and its "enough" answer relate to the truth; and what the gate
did. An abstention is never left out of a denominator.
"""
import argparse
import collections
import json
import random


def load(path, only):
    rows = [json.loads(line) for line in open(path)]
    keep = {"even": 0, "odd": 1}.get(only)
    return [r for r in rows if keep is None or r["question_index"] % 2 == keep]


def auc(scores, labels):
    """The chance that a positive case has the higher score."""
    order = sorted(range(len(scores)), key=lambda i: scores[i])
    ranks, i = [0.0] * len(scores), 0
    while i < len(order):
        j = i
        while j + 1 < len(order) and scores[order[j + 1]] == scores[order[i]]:
            j += 1
        for k in range(i, j + 1):
            ranks[order[k]] = (i + j) / 2 + 1
        i = j + 1
    pos = [r for r, y in zip(ranks, labels) if y]
    neg = len(labels) - len(pos)
    if not pos or not neg:
        return None
    return round((sum(pos) - len(pos) * (len(pos) + 1) / 2) / (len(pos) * neg), 3)


def interval(values, seed=7, draws=10000):
    random.seed(seed)
    n = len(values)
    means = sorted(sum(random.choices(values, k=n)) / n for _ in range(draws))
    return round(means[int(0.025 * draws)], 2), round(means[int(0.975 * draws)], 2)


def pct(x, n):
    return round(100 * x / n, 2) if n else None


def bins(pairs, width=0.1):
    table = collections.defaultdict(lambda: [0, 0, 0.0])
    for score, truth in pairs:
        cell = table[min(int(score / width), int(1 / width) - 1)]
        cell[0] += 1
        cell[1] += truth
        cell[2] += score
    total = sum(cell[0] for cell in table.values())
    # Expected calibration error: how far the mean score of a bin is from its rate of truth.
    ece = sum(cell[0] * abs(cell[2] / cell[0] - cell[1] / cell[0]) for cell in table.values()) / max(total, 1)
    rows = [{"from": round(k * width, 2), "n": cell[0], "true": round(cell[1] / cell[0], 3), "mean_score": round(cell[2] / cell[0], 3)} for k, cell in sorted(table.items())]
    return {"bins": rows, "ece": round(ece, 4)}


def traces(rows):
    n = len(rows)
    out = {"questions": n}
    out["by_round"] = {
        f"h{h}": {"recall@10": pct(sum(r["stages"][f"h{h}"]["Recall@10"] for r in rows), n), "all_evidence@10": pct(sum(r["stages"][f"h{h}"]["AllEvidence@10"] for r in rows), n)}
        for h in range(3)
    }
    out["final"] = {"recall@10": pct(sum(r["metrics"]["Recall@10"] for r in rows), n), "all_evidence@10": pct(sum(r["metrics"]["AllEvidence@10"] for r in rows), n), "judgments": round(sum(r["judgments"] for r in rows) / n, 1)}
    # Why needed passages are missing from the first ten.
    passages, questions = collections.Counter(), collections.Counter()
    needed = sum(len(r["trace"]["gold_passages"]) for r in rows)
    for r in rows:
        kinds = [kind for _, kind in r["trace"]["failures"]]
        passages.update(kinds)
        questions.update(set(kinds))
    missing = sum(passages.values())
    out["failures"] = {
        "needed_passages": needed, "missing": missing,
        "by_class": {k: {"passages": v, "share_of_missing": pct(v, missing), "questions": questions[k]} for k, v in passages.most_common()},
        "questions_with_a_miss": sum(1 for r in rows if r["trace"]["failures"]),
    }
    # The judge's scores against the truth, round by round.
    out["scores"] = {}
    for h in range(3):
        pairs = [(score, gold) for r in rows if len(r["trace"]["hops"]) > h for _, score, gold in r["trace"]["hops"][h]["scored"]]
        if pairs:
            out["scores"][f"h{h}"] = {**bins(pairs), "auc": auc([p[0] for p in pairs], [p[1] for p in pairs])}
    # One threshold on the score, read as a statement about the passage: how often is it right, by round?
    out["score_at_least_half"] = {
        f"h{h}": (lambda sel: {"n": len(sel), "needed": pct(sum(sel), len(sel))})([gold for r in rows if len(r["trace"]["hops"]) > h for _, score, gold in r["trace"]["hops"][h]["scored"] if score >= 0.5])
        for h in range(3)
    }
    # The answer to "are these enough?" against whether they were.
    if rows and "enough" in rows[0]:
        out["enough"] = {}
        for h in range(3):
            pairs = [(r["enough"][h], r["stages"][f"h{h}"]["AllEvidence@10"]) for r in rows if len(r["enough"]) > h and r["enough"][h] is not None]
            if pairs:
                out["enough"][f"h{h}"] = {"n": len(pairs), "complete": pct(sum(p[1] for p in pairs), len(pairs)), "auc": auc([p[0] for p in pairs], [p[1] for p in pairs]), **bins(pairs, 0.2)}
    return out


def gated(rows, full):
    by = {r["question_index"]: r for r in full}
    rows = [r for r in rows if r["question_index"] in by]
    n = len(rows)
    base = [by[r["question_index"]] for r in rows]
    answered = [r for r in rows if r["verdict"] != "Lacking"]
    flagged = [r for r in rows if r["verdict"] == "Lacking"]
    early = [r for r in rows if r["ended"] == "the judge found the passages enough"]
    complete = lambda group: sum(r["metrics"]["AllEvidence@10"] for r in group)
    loss = [100 * (r["metrics"]["Recall@10"] - b["metrics"]["Recall@10"]) for r, b in zip(rows, base)]
    return {
        "questions": n,
        "recall@10": pct(sum(r["metrics"]["Recall@10"] for r in rows), n), "recall@10_every_hop": pct(sum(b["metrics"]["Recall@10"] for b in base), n),
        "recall_difference": round(sum(loss) / n, 2), "recall_difference_interval": interval(loss),
        "all_evidence@10": pct(complete(rows), n), "all_evidence@10_every_hop": pct(complete(base), n),
        "judgments": round(sum(r["judgments"] for r in rows) / n, 1), "judgments_every_hop": round(sum(b["judgments"] for b in base) / n, 1),
        "judgments_share": pct(sum(r["judgments"] for r in rows), sum(b["judgments"] for b in base)),
        "rounds": dict(sorted(collections.Counter(r["hops"] for r in rows).items())),
        "stopped_early": {"n": len(early), "complete": pct(complete(early), len(early)), "complete_with_every_hop": pct(complete([by[r["question_index"]] for r in early]), len(early))},
        "verdicts": dict(collections.Counter(r["verdict"] for r in rows)),
        "incomplete_base": pct(n - complete(rows), n),
        "flagged": {"n": len(flagged), "share": pct(len(flagged), n), "incomplete": pct(len(flagged) - complete(flagged), len(flagged))},
        "answered": {"n": len(answered), "share": pct(len(answered), n), "complete": pct(complete(answered), len(answered))},
        # Of all questions, abstentions included: answered and complete, answered and incomplete, declined.
        "of_all": {"answered_complete": pct(complete(answered), n), "answered_incomplete": pct(len(answered) - complete(answered), n), "declined": pct(len(flagged), n), "declined_though_complete": pct(complete(flagged), n)},
    }


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("traces")
    parser.add_argument("--gated")
    parser.add_argument("--only", choices=["even", "odd"])
    parser.add_argument("--out")
    args = parser.parse_args()
    full = load(args.traces, args.only)
    report = {"traces": traces(full)}
    if args.gated:
        report["gate"] = gated(load(args.gated, args.only), full)
    text = json.dumps(report, indent=1)
    if args.out:
        open(args.out, "w").write(text + "\n")
    print(text)


if __name__ == "__main__":
    main()
