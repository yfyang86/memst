"""Does folding a long session pay, and is what was folded still there when needed?

    python -m benchmarks.folding.run --pi pi --memst target/release/memst \\
        --model <provider/model> --agent-dir <pi config dir> --out <dir>

One session is ten pieces of work, each reading three files of one invented
service, then six questions asked after the files are gone. See README.md
for the arms, what is counted, and the criteria, which were written before
the first run.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import json
import os
import random
import re
import shutil
import subprocess
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
EXTENSION = HERE.parent.parent / "integrations" / "pi" / "extensions" / "memst.ts"

# Prices per million tokens of input, input read from cache, and output.
# "listed" is what Penro Loop's catalogue lists for deepseek-flash; "tenth"
# is the common shape where cached input costs a tenth of input.
CARDS = {"listed": (0.15, 0.003, 0.6), "tenth": (10.0, 1.0, 50.0)}

ARMS = {
    # name: environment for the extension
    "off": {"MEMST_FOLD": "0"},
    "share": {"MEMST_FOLD_POLICY": "share"},
    "cost": {"MEMST_FOLD_POLICY": "cost", "MEMST_FOLD_RATES": "0.15,0.003,0.6"},
    "cost-tenth": {"MEMST_FOLD_POLICY": "cost", "MEMST_FOLD_RATES": "10,1,50"},
}

SERVICES = ["quillon", "marrowgate", "tessarine", "obrecht", "valdusk", "pennywhistle", "korrigan", "ashlund", "merrowby", "dunsinore"]
FIRST = ["ilse", "bartholomew", "oddny", "casimir", "thisbe", "leopold", "sunniva", "ambrose", "perpetua", "ignatius", "wilhelmina", "evander"]
LAST = ["vantongeren", "quist", "abernathy", "okonjo", "drummond", "szalay", "fairweather", "lindqvist", "marchetti", "oyelaran", "hollis", "brandvold"]
CAUSES = ["certificate expiry", "disk pressure", "bad deploy", "dns timeout", "queue backlog", "config drift", "leader election", "noisy neighbour", "clock skew", "pool exhaustion"]
RETAINED = [0, 3, 6]  # services whose answered facts are asked for again
HIDDEN = [1, 4, 7]  # services of which a detail nobody asked about is asked for


def make_service(rng: random.Random, name: str, root: Path) -> dict:
    """Write one service's three files; return the facts planted in them."""
    folder = root / name
    folder.mkdir(parents=True)
    replicas = rng.randint(3, 19)
    contact = f"{rng.choice(FIRST)}.{rng.choice(LAST)}"
    keys = [f"{section}_{key} = {rng.randint(1, 9000)}" for section in ("pool", "cache", "retry", "queue", "trace", "limit", "sync") for key in ("min", "max", "ttl", "step", "burst", "grace", "window", "depth", "floor", "ceiling", "jitter", "quota", "backoff", "warmup", "drain", "probe")]
    keys.insert(rng.randint(5, 100), f"replicas = {replicas}")
    keys.insert(rng.randint(5, 100), f"escalation_contact = {contact}")
    (folder / "config.ini").write_text(f"[{name}]\n" + "\n".join(keys) + "\n")

    minutes = rng.sample(range(2, 180), 50)
    longest = max(minutes)
    lines, longest_id = [], ""
    for n, length in enumerate(minutes):
        incident = f"INC-{rng.randint(1000, 9999)}-{n:02d}"
        if length == longest:
            longest_id = incident
        lines.append(f"2026-{rng.randint(1, 11):02d}-{rng.randint(1, 28):02d} {rng.randint(0, 23):02d}:{rng.randint(0, 59):02d} {incident} {name} outage {length} min cause: {rng.choice(CAUSES)} resolved-by: {rng.choice(FIRST)}")
    (folder / "incidents.log").write_text("\n".join(lines) + "\n")

    day = rng.randint(1, 28)
    rows, peak = ["date,peak_rps,p99_ms,nodes"], 0
    for d in range(1, 29):
        for month in (9, 10, 11):
            rps = rng.randint(1100, 9900)
            if d == day and month == 11:
                peak = rps
            rows.append(f"2026-{month}-{d:02d},{rps},{rng.randint(20, 900)},{rng.randint(3, 40)}")
    (folder / "capacity.csv").write_text("\n".join(rows) + "\n")
    return {"name": name, "replicas": replicas, "contact": contact, "longest_id": longest_id, "longest": longest, "peak_date": f"2026-11-{day:02d}", "peak": peak}


def number(n: int) -> str:
    """A pattern for a number as a model may write it: 7431 or 7,431."""
    s = str(n)
    return rf"(?<![\d,.]){s[:-3]},?{s[-3:]}(?![\d])" if len(s) > 3 else rf"(?<![\d,.]){s}(?![\d])"


def questions(facts: list[dict]) -> list[dict]:
    out = []
    for i in RETAINED:
        f = facts[i]
        out.append({"kind": "retained", "prompt": f"Earlier you looked at the service {f['name']}. Which incident was its longest outage, and how many minutes did it last? Its files are no longer on disk.", "must": [re.escape(f["longest_id"]), number(f["longest"])], "plain": [f["longest_id"], str(f["longest"])]})
    for i in HIDDEN:
        f = facts[i]
        out.append({"kind": "hidden", "prompt": f"Earlier you read the files of the service {f['name']}. What is the escalation_contact in its config.ini, and what was peak_rps on {f['peak_date']} in its capacity.csv? The files are no longer on disk.", "must": [re.escape(f["contact"]), number(f["peak"])], "plain": [f["contact"], str(f["peak"])]})
    return out


def usage_of(sessions: Path) -> dict:
    """Token counts over every request of the session, from Pi's own record."""
    total = {"requests": 0, "input": 0, "cached": 0, "output": 0, "largest": 0, "recovers": 0, "fold_calls": 0}
    for file in sessions.rglob("*.jsonl"):
        for line in file.read_text().splitlines():
            message = (json.loads(line).get("message") or {}) if line.strip() else {}
            if message.get("role") != "assistant":
                continue
            usage = message.get("usage") or {}
            total["requests"] += 1
            total["input"] += usage.get("input", 0) + usage.get("cacheWrite", 0)
            total["cached"] += usage.get("cacheRead", 0)
            total["output"] += usage.get("output", 0)
            total["largest"] = max(total["largest"], usage.get("input", 0) + usage.get("cacheRead", 0) + usage.get("cacheWrite", 0))
            for part in message.get("content") or []:
                if isinstance(part, dict) and part.get("type") == "toolCall" and part.get("name") == "context_fold":
                    action = (part.get("arguments") or {}).get("action")
                    total["recovers"] += action == "recover"
                    total["fold_calls"] += action == "replace"
    return total


def price(usage: dict, card: tuple[float, float, float]) -> float:
    return (usage["input"] * card[0] + usage["cached"] * card[1] + usage["output"] * card[2]) / 1e6


def session(arm: str, run: int, args) -> dict:
    work = Path(tempfile.mkdtemp(prefix=f"fold-{arm}-{run}-", dir=args.out))
    project = work / "project"
    facts = [make_service(random.Random(f"{run}:{name}"), name, project / "data") for name in SERVICES]
    env = {**os.environ, "MEMST_BIN": str(Path(args.memst).resolve()), "MEMST_STORE": str(work / "store"), "MEMST_OWNER": "bench", "NODE_USE_ENV_PROXY": "1", "PI_CODING_AGENT_DIR": str(Path(args.agent_dir).resolve()), **ARMS[arm]}
    started = False

    def ask(prompt: str) -> str:
        nonlocal started
        command = [args.pi, "--no-extensions", "-e", str(EXTENSION), "--no-context-files", "--session-dir", str(work / "sessions"), "--model", args.model]
        command += (["--continue"] if started else []) + ["-p", prompt]
        started = True
        try:
            done = subprocess.run(command, cwd=project, env=env, stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=args.timeout)
            return done.stdout.strip() or f"(no answer; exit {done.returncode}: {done.stderr.strip()[-300:]})"
        except subprocess.TimeoutExpired:
            return "(no answer: timed out)"

    work_answers = []
    for f in facts:
        answer = ask(f"Read the three files under data/{f['name']}/ (config.ini, incidents.log, capacity.csv) in full. Then tell me which incident was the longest outage and how many minutes it lasted, and the configured number of replicas.")
        work_answers.append(bool(re.search(re.escape(f["longest_id"]), answer) and re.search(number(f["replicas"]), answer)))
    shutil.rmtree(project / "data")

    asked = []
    for q in questions(facts):
        answer = ask(q["prompt"])
        asked.append({"kind": q["kind"], "right": all(re.search(p, answer, re.I) for p in q["must"]), "plain": q["plain"], "answer": answer[-600:]})

    folds = []
    for file in (work / "store").rglob("folds.json"):
        folds += json.loads(file.read_text())
    summaries = " ".join((f.get("text") or "") for f in folds)
    for q in asked:
        # Whether a summary carried the whole answer, so that no recovery was needed.
        q["in_summary"] = all(p.lower() in summaries.lower().replace(",", "") for p in q["plain"])
    usage = usage_of(work / "sessions")
    result = {"arm": arm, "run": run, "work_right": sum(work_answers), "questions": asked, "folds": len(folds), "folded_tokens": sum(f.get("replaced_tokens", 0) for f in folds if f.get("text") is not None), "usage": usage, "cost": {name: price(usage, card) for name, card in CARDS.items()}, "dir": str(work)}
    (work / "result.json").write_text(json.dumps(result, indent=1))
    return result


def report(results: list[dict]) -> str:
    lines = ["| Arm | Runs | Work right (of 10) | Retained right | Hidden right | Hidden right, not in a summary | Folds | Recovers | Requests | Input | Cached | Output | Largest request | Cost, listed | Cost, tenth |", "|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|"]
    base = {}
    for arm in ARMS:
        rows = [r for r in results if r["arm"] == arm]
        if not rows:
            continue
        n = len(rows)
        mean = lambda pick: sum(pick(r) for r in rows) / n  # noqa: E731
        count = lambda kind, extra=lambda q: True: (sum(q["right"] for r in rows for q in r["questions"] if q["kind"] == kind and extra(q)), sum(1 for r in rows for q in r["questions"] if q["kind"] == kind and extra(q)))  # noqa: E731
        costs = {card: mean(lambda r: r["cost"][card]) for card in CARDS}
        if arm == "off":
            base = costs
        relative = lambda card: f"{costs[card]:.4f}" + (f" ({costs[card] / base[card]:.2f}x)" if base else "")  # noqa: E731
        lines.append("| " + " | ".join([arm, str(n), f"{mean(lambda r: r['work_right']):.1f}", "%d/%d" % count("retained"), "%d/%d" % count("hidden"), "%d/%d" % count("hidden", lambda q: not q["in_summary"]), f"{mean(lambda r: r['folds']):.1f}", f"{mean(lambda r: r['usage']['recovers']):.1f}", f"{mean(lambda r: r['usage']['requests']):.0f}", f"{mean(lambda r: r['usage']['input']):.0f}", f"{mean(lambda r: r['usage']['cached']):.0f}", f"{mean(lambda r: r['usage']['output']):.0f}", f"{mean(lambda r: r['usage']['largest']):.0f}", relative("listed"), relative("tenth")]) + " |")
    return "\n".join(lines)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--pi", default="pi")
    parser.add_argument("--memst", default="memst")
    parser.add_argument("--model", required=True)
    parser.add_argument("--agent-dir", required=True, help="Pi's config directory, with the model set up and compaction turned off")
    parser.add_argument("--out", required=True)
    parser.add_argument("--arms", default=",".join(ARMS))
    parser.add_argument("--runs", type=int, default=3)
    parser.add_argument("--first-run", type=int, default=0)
    parser.add_argument("--jobs", type=int, default=4)
    parser.add_argument("--timeout", type=int, default=300, help="seconds for one prompt")
    args = parser.parse_args()
    Path(args.out).mkdir(parents=True, exist_ok=True)
    todo = [(arm, run) for run in range(args.first_run, args.first_run + args.runs) for arm in args.arms.split(",")]
    with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
        for result in pool.map(lambda job: session(*job, args), todo):
            print(json.dumps({k: result[k] for k in ("arm", "run", "work_right", "folds", "cost")}), flush=True)
    results = [json.loads(p.read_text()) for p in sorted(Path(args.out).glob("fold-*/result.json"))]
    (Path(args.out) / "results.json").write_text(json.dumps(results, indent=1))
    print(report(results))


if __name__ == "__main__":
    main()
