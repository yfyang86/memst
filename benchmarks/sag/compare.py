"""Compare a run of `memst-sag`'s bench example with SAG2's published per-question records.

    python compare.py <ours.jsonl> <reference questions.jsonl> [<other ours.jsonl> ...]

Only questions present in every file are counted, so each number is on the same questions.
Prints one JSON object.
"""
import json, sys

def load(path):
    rows = {}
    for line in open(path):
        row = json.loads(line)
        rows[row["question_index"]] = row
    return rows

ours, reference = load(sys.argv[1]), load(sys.argv[2])
others = [load(p) for p in sys.argv[3:]]
keys = sorted(k for k in ours if k in reference and all(k in o for o in others))
mean = lambda xs: round(100 * sum(xs) / len(xs), 2) if xs else None
out = {"questions": len(keys), "ours": {}, "reference": {}}
for k in ("Recall@1", "Recall@2", "Recall@5", "Recall@10", "AllEvidence@10"):
    out["ours"][k] = mean([ours[i]["metrics"][k] for i in keys])
    if k in reference[keys[0]]["metrics"]:
        out["reference"][k] = mean([reference[i]["metrics"][k] for i in keys])
if "stage_results" in reference[keys[0]]:
    out["by stage, Recall@10 (ours / reference)"] = {s: [mean([ours[i]["stages"][s]["Recall@10"] for i in keys]), mean([reference[i]["stage_results"][s]["metrics"]["Recall@10"] for i in keys])] for s in ("bm25", "h0", "h1", "h2")}
    a, b = sum(ours[i]["judgments"] for i in keys) / len(keys), sum(reference[i]["candidate_judgments"] for i in keys) / len(keys)
    out["judgments per question (ours / reference)"] = [round(a, 2), round(b, 2), f"{100 * (a - b) / b:+.2f}%"]
    by = {}
    for i in keys:
        by.setdefault(ours[i]["gold"], []).append(i)
    out["Recall@10 by number of gold passages (n, ours, reference)"] = {g: [len(v), mean([ours[i]["metrics"]["Recall@10"] for i in v]), mean([reference[i]["metrics"]["Recall@10"] for i in v])] for g, v in sorted(by.items())}
same = [len(set(ours[i]["retrieved_docs"]) & set(reference[i]["retrieved_docs"])) for i in keys]
out["final ten: questions with the same ten documents %"] = mean([s == min(10, len(reference[i]["retrieved_docs"])) for s, i in zip(same, keys)])
out["final ten: documents shared, mean of 10"] = round(sum(same) / len(same), 2)
diff = [ours[i]["metrics"]["Recall@10"] - reference[i]["metrics"]["Recall@10"] for i in keys]
out["questions where recall@10 is higher / equal / lower than the reference's"] = [sum(d > 1e-9 for d in diff), sum(abs(d) <= 1e-9 for d in diff), sum(d < -1e-9 for d in diff)]
for n, other in enumerate(others):
    out[f"other run {n + 1}"] = {k: mean([other[i]["metrics"][k] for i in keys]) for k in ("Recall@5", "Recall@10", "AllEvidence@10")}
print(json.dumps(out, indent=1))
