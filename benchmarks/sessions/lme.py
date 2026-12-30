"""Round 7: questions we did not write.

    python -m benchmarks.sessions.lme --data third/longmemeval/longmemeval_s_cleaned.json \\
        --memst target/release/memst --model <model>

LongMemEval-S questions put to an agent with MemSt's memory tools. Each
question has its own history of about fifty sessions. The history is
written into memory as transcripts, with its own dates; no notes are made.
A plain MCP client is then asked the question and may search memory as
often as it likes. Answers are graded by the question-answering harness's
judge, so that they can be set beside that harness's pipelines on the same
questions (`benchmarks/results/full-longmemeval-raw`). See README.md,
"Round 7".
"""

import argparse
import json
import os
import random
import re
import shutil
import subprocess
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from benchmarks.harness import scoring
from benchmarks.harness.data import load_longmemeval
from benchmarks.harness.llm import ChatClient

from . import mcp_agent
from .scenarios import ABSTAIN

TOOLS = "memory_search,memory_read,memory_get"
PIPELINES = ["raw-bm25", "raw-dense", "dense-wide-reason", "rerank-reason"]


def write_history(store: Path, owner: str, turns) -> int:
    """The history as transcripts: one file per session, in time order, each
    entry with the time the benchmark gives it."""
    folder = store / "memory" / owner / "transcripts"
    folder.mkdir(parents=True, exist_ok=True)
    sessions = {}
    for turn in turns:
        sessions.setdefault(turn.session, []).append(turn)
    for number, (session, entries) in enumerate(sessions.items()):
        name = f"s{number:03d}-" + re.sub(r"[^A-Za-z0-9_-]", "_", session)[:50]
        lines = []
        for entry in entries:
            at = (entry.iso or "2023-01-01T00:00:00+00:00").replace("+00:00", ".000Z")
            lines.append(json.dumps({"at": at, "role": "assistant" if entry.speaker == "assistant" else "user", "text": entry.text[:90_000]}))
        (folder / f"{name}.jsonl").write_text("\n".join(lines) + "\n")
    return len(sessions)


def ask(args, conversation, judge_client) -> dict:
    question = conversation.questions[0]
    work = Path(tempfile.mkdtemp(prefix=f"lme-{question.id}-", dir=args.work))
    store = work / "store"
    try:
        sessions = write_history(store, "tester", conversation.turns)
        passes, pass_seconds, built = 0, 0.0, {}
        embed_seconds = 0.0
        if args.embedder != "none":
            # Make every vector before the question, as `memst mcp embed`
            # does for a memory that already exists. The server the agent
            # talks to takes the embedder from the environment.
            started = time.time()
            subprocess.run([args.memst, "--store", str(store), "mcp", "--owner", "tester", "--embedder", args.embedder, "embed"], capture_output=True, text=True, timeout=3600)
            embed_seconds = round(time.time() - started, 1)
        if args.with_pass:
            # The offline pass reads the whole history, a part at a time,
            # and writes notes and pages from it.
            env = dict(os.environ, MEMST_LLM_API_URL=args.api_url, MEMST_LLM_MODEL=args.model, MEMST_LLM_API_KEY=os.environ.get("MEMST_LLM_API_KEY", "proxy-injected"))
            started = time.time()
            command = [args.memst, "--store", str(store), "mcp", "--owner", "tester", "dream", "--apply", "--max-chars", str(args.pass_chars)] + (["--llm-extra", args.extra] if args.extra else [])
            while passes < args.passes_max:
                done = subprocess.run(command, env=env, capture_output=True, text=True, timeout=900)
                if "Read " not in done.stdout:
                    break  # nothing left to read (or the pass failed; either way, stop)
                passes += 1
            pass_seconds = round(time.time() - started, 1)
            root = store / "memory" / "tester"
            built = {"notes": len(list((root / "notes").glob("*.md"))), "pages": len(list((root / "pages").glob("*.md")))}
        today = f"Today's date: {question.date}\n" if question.date else ""
        prompt = f"{today}{question.text}\n\nAnswer briefly, from what I have told you in our earlier conversations. If you cannot find it, say that you do not know."
        try:
            reply = mcp_agent.run(args.memst, str(store), "tester", prompt, args.model, args.api_url, TOOLS, json.loads(args.extra) if args.extra else None, max_steps=args.max_steps, timeout=args.timeout)
        except Exception as error:
            reply = {"answer": "", "prompt_tokens": 0, "model_calls": 0, "tools": [], "seconds": 0.0, "error": str(error)[:300]}
        # What the server's audit log says of its searches in hops.
        hops = {"searches": 0, "fell_back": 0, "judgments": 0, "cost": 0.0}
        log = store / "mcp-audit.jsonl"
        if args.search == "hops" and log.exists():
            for line in log.read_text().splitlines():
                entry = json.loads(line)
                if entry.get("tool") != "search_hops":
                    continue
                note = entry.get("note") or ""
                if entry.get("outcome") == "ok":
                    hops["searches"] += 1
                    hops["early"] = hops.get("early", 0) + ("found the passages enough" in note)
                    hops["lacking"] = hops.get("lacking", 0) + ("verdict: lacking" in note)
                    found = re.search(r"(\d+) judgments", note)
                    hops["judgments"] += int(found.group(1)) if found else 0
                    cost = re.search(r"cost so far \$([0-9.]+)", note)
                    hops["cost"] = max(hops["cost"], float(cost.group(1)) if cost else 0.0)
                else:
                    hops["fell_back"] += 1
                    hops.setdefault("why", note[:160])
        # The benchmark gives some answers as numbers, and a model may
        # return no text at all.
        prediction, gold = str(reply.get("answer") or ""), str(question.answer if question.answer is not None else "")
        # Scored as the harness scores its own answers. A question whose id
        # ends in _abs asks about something the history never says, and is
        # right if the answer says so.
        abstained = scoring.is_abstention(prediction)
        if question.abstain:
            f1 = correct = float(abstained)
        else:
            f1 = 0.0 if abstained else scoring.token_f1(prediction, gold)
            correct = float(bool(prediction) and not abstained and scoring.judge(judge_client, question.text, gold, prediction, category=question.category))
        row = {
            "question_id": question.id, "category": question.category, "question": question.text, "gold": gold, "prediction": prediction,
            "f1": f1, "judged_correct": correct, "abstained": abstained,
            "sessions": sessions, "turns": len(conversation.turns), "passes": passes, "pass_seconds": pass_seconds, "embed_seconds": embed_seconds, **({"hops": hops} if args.search == "hops" else {}), **({"built": built} if built else {}), **{k: v for k, v in reply.items() if k != "answer"},
        }
        print(f"  {question.id} {question.category:16} {'ok  ' if row['judged_correct'] else 'FAIL'} {prediction[:70]!r}", flush=True)
        return row
    finally:
        if not args.keep:
            shutil.rmtree(work, ignore_errors=True)


def interval(values, samples=2000, seed=0):
    r = random.Random(seed)
    n = len(values)
    means = sorted(sum(values[r.randrange(n)] for _ in range(n)) / n for _ in range(samples))
    return sum(values) / n, means[int(0.025 * samples)], means[int(0.975 * samples) - 1]


def fair(row) -> float:
    """The harness knows an abstention by a list of phrases its own reader
    is prompted to use; an agent that says "I don't know" is marked wrong.
    This counts an abstention question as right when the answer says, in
    any of the usual ways, that it does not know."""
    if row["category"] == "abstention":
        return float(bool(re.search(ABSTAIN, row["prediction"].lower())))
    return row["judged_correct"]


def summarise(rows, reference: Path) -> dict:
    ids = {r["question_id"] for r in rows}
    others = {name: {} for name in PIPELINES}
    if reference.exists():
        for line in reference.read_text().splitlines():
            row = json.loads(line)
            if row["pipeline"] in others and row["question_id"] in ids:
                others[row["pipeline"]][row["question_id"]] = row
    ours = {r["question_id"]: r for r in rows}
    categories = sorted({r["category"] for r in rows})
    def line(by_id, name):
        got = [by_id[i] for i in ids if i in by_id]
        return {
            "n": len(got),
            "judged": round(100 * sum(r["judged_correct"] for r in got) / max(1, len(got)), 1),
            "by_category": {c: round(100 * sum(r["judged_correct"] for r in got if r["category"] == c) / max(1, sum(1 for r in got if r["category"] == c)), 1) for c in categories},
            "prompt_tokens": round(sum(r.get("prompt_tokens", 0) for r in got) / max(1, len(got))),
        }
    table = {"agent with memory tools": line(ours, "agent")}
    paired = {}
    for name, by_id in others.items():
        if not by_id:
            continue
        table[name] = line(by_id, name)
        shared = [i for i in ids if i in by_id]
        mean, low, high = interval([100 * (ours[i]["judged_correct"] - by_id[i]["judged_correct"]) for i in shared])
        paired[name] = {"difference": round(mean, 1), "low": round(low, 1), "high": round(high, 1), "n": len(shared)}
    l1 = "raw-dense" in paired and paired["raw-dense"]["difference"] >= 0
    return {
        "table": table, "agent_minus": paired,
        "agent_reading_abstentions_fairly": round(100 * sum(fair(r) for r in rows) / max(1, len(rows)), 1),
        "criterion": {"name": "L1", "passed": bool(l1), "detail": f"agent minus raw-dense: {paired.get('raw-dense', {}).get('difference', 'n/a')} points"},
        "agent": {"tool_calls_mean": round(sum(len(r["tools"]) for r in rows) / max(1, len(rows)), 2), "model_calls_mean": round(sum(r["model_calls"] for r in rows) / max(1, len(rows)), 2), "seconds_mean": round(sum(r["seconds"] for r in rows) / max(1, len(rows)), 1), "errors": sum(1 for r in rows if r.get("error")), "no_answer": sum(1 for r in rows if not r["prediction"])},
    }


def render(summary, settings) -> str:
    categories = list(next(iter(summary["table"].values()))["by_category"])
    lines = [
        "# Memory in use, round 7 (LongMemEval-S questions put to an agent with memory tools): results",
        "",
        f"{settings['questions']} questions ({settings['per_type']} of each of: {', '.join(settings['types'])}; seed 7). Agent: a plain MCP client with `{settings['model']}`, reading transcripts only. Judge: `{settings['judge']}`, the harness's.",
        "",
        "| | Judged correct | " + " | ".join(categories) + " | Prompt tokens per question |",
        "|---|---|" + "---|" * len(categories) + "---|",
    ]
    for name, row in summary["table"].items():
        lines.append(f"| {name} | {row['judged']}% (n={row['n']}) | " + " | ".join(f"{row['by_category'][c]}%" for c in categories) + f" | {row['prompt_tokens']:,} |")
    lines += ["", "The agent against each pipeline on the same questions, in points (95% interval):", ""]
    lines += [f"- against `{name}`: {d['difference']:+} ({d['low']:+} to {d['high']:+})" for name, d in summary["agent_minus"].items()]
    c, a = summary["criterion"], summary["agent"]
    lines += ["", f"Reading abstentions fairly, the agent is at {summary['agent_reading_abstentions_fairly']}%."]
    lines += ["", f"L1: {'**pass**' if c['passed'] else '**fail**'} ({c['detail']}).", "", f"The agent, per question: {a['model_calls_mean']} model calls, {a['tool_calls_mean']} tool calls, {a['seconds_mean']} s. {a['errors']} question(s) had an error; {a['no_answer']} got no answer.", ""]
    return "\n".join(lines)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--data", default="third/longmemeval/longmemeval_s_cleaned.json")
    parser.add_argument("--memst", default="target/release/memst")
    parser.add_argument("--model", required=True)
    parser.add_argument("--api-url", default="https://api.deepseek.com")
    parser.add_argument("--extra", default='{"thinking":{"type":"disabled"}}')
    parser.add_argument("--judge-model", default="deepseek-flash")
    parser.add_argument("--types", default="knowledge-update,multi-session")
    parser.add_argument("--per-type", type=int, default=30)
    parser.add_argument("--max-steps", type=int, default=12)
    parser.add_argument("--workers", type=int, default=6)
    parser.add_argument("--timeout", type=int, default=180)
    parser.add_argument("--embedder", default="none", help="none, or the embedder the memory server searches by meaning with (local, http, auto)")
    parser.add_argument("--search", default="plain", help="plain, or hops: the memory server searches in several hops with a judge")
    parser.add_argument("--search-hops", default="2", help="with --search hops: hops after the first search, 0 to 2")
    parser.add_argument("--search-gate", action="store_true", help="with --search hops: the judge says after each round whether what was found is enough")
    parser.add_argument("--judge", default="jev", help="with --search hops: jev, chat-number or chat-order")
    parser.add_argument("--judge-budget", default="0.15", help="with --search hops: dollars one question's server may spend on the judge")
    parser.add_argument("--with-pass", action="store_true", help="run the offline pass over the whole history before asking, so that memory holds notes and pages as well as transcripts")
    parser.add_argument("--pass-chars", type=int, default=120_000, help="transcript text read by one pass")
    parser.add_argument("--passes-max", type=int, default=12)
    parser.add_argument("--compare", help="answers.jsonl of another run of this script, to set beside this one on the same questions")
    parser.add_argument("--reference", default="benchmarks/results/full-longmemeval-raw/answers.jsonl")
    parser.add_argument("--work")
    parser.add_argument("--keep", action="store_true")
    parser.add_argument("--out", default="benchmarks/results/sessions-round7-longmemeval")
    args = parser.parse_args()
    args.memst = str(Path(args.memst).resolve())
    os.environ["MEMST_EMBEDDER"] = args.embedder
    os.environ["MEMST_SEARCH"] = args.search
    if args.search == "hops":
        os.environ["MEMST_JUDGE"] = args.judge
        os.environ["MEMST_SEARCH_HOPS"] = args.search_hops
        if args.search_gate:
            os.environ["MEMST_SEARCH_GATE"] = "true"
        os.environ["MEMST_JUDGE_BUDGET"] = args.judge_budget
        # The key is put in on the way out where a proxy holds it; otherwise it is the caller's to set.
        os.environ.setdefault("MEMST_JUDGE_KEY", "proxy-injected")
    types = args.types.split(",")
    conversations = load_longmemeval(Path(args.data), per_type=args.per_type, types=types)
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    judge_client = ChatClient(args.api_url, args.judge_model, Path(args.work or tempfile.gettempdir()) / "round7-judge-cache.jsonl", api_key=os.environ.get("MEMST_LLM_API_KEY"), extra=json.loads(args.extra) if args.extra else None)
    print(f"{len(conversations)} questions", flush=True)
    with ThreadPoolExecutor(max_workers=args.workers) as pool:
        rows = list(pool.map(lambda c: ask(args, c, judge_client), conversations))
    (out / "answers.jsonl").write_text("".join(json.dumps(r) + "\n" for r in rows))
    settings = {"questions": len(rows), "per_type": args.per_type, "types": types, "model": args.model, "judge": args.judge_model}
    summary = summarise(rows, Path(args.reference))
    if args.compare and Path(args.compare).exists():
        other = {r["question_id"]: r for r in map(json.loads, Path(args.compare).read_text().splitlines())}
        shared = [r for r in rows if r["question_id"] in other]
        mean, low, high = interval([100 * (r["judged_correct"] - other[r["question_id"]]["judged_correct"]) for r in shared])
        summary["against_compared_run"] = {
            "n": len(shared), "this": round(100 * sum(r["judged_correct"] for r in shared) / len(shared), 1),
            "other": round(100 * sum(other[r["question_id"]]["judged_correct"] for r in shared) / len(shared), 1),
            "difference": round(mean, 1), "low": round(low, 1), "high": round(high, 1),
            "this_fair": round(100 * sum(fair(r) for r in shared) / len(shared), 1),
            "other_fair": round(100 * sum(fair(other[r["question_id"]]) for r in shared) / len(shared), 1),
            "this_prompt_tokens": round(sum(r.get("prompt_tokens", 0) for r in shared) / len(shared)),
            "by_category": {c: [sum(r["judged_correct"] for r in shared if r["category"] == c), sum(other[r["question_id"]]["judged_correct"] for r in shared if r["category"] == c), sum(1 for r in shared if r["category"] == c)] for c in sorted({r["category"] for r in shared})},
            "other_prompt_tokens": round(sum(other[r["question_id"]].get("prompt_tokens", 0) for r in shared) / len(shared)),
        }
    if args.embedder != "none":
        summary["embedding"] = {"embedder": args.embedder, "seconds_mean": round(sum(r["embed_seconds"] for r in rows) / len(rows), 1)}
    if args.search == "hops":
        summary["hops"] = {
            "judge": args.judge, "hops": int(args.search_hops), "budget_per_question": float(args.judge_budget),
            "cost_total": round(sum(r["hops"]["cost"] for r in rows), 4), "cost_mean": round(sum(r["hops"]["cost"] for r in rows) / len(rows), 4),
            "searches_mean": round(sum(r["hops"]["searches"] + r["hops"]["fell_back"] for r in rows) / len(rows), 2),
            "judgments_mean": round(sum(r["hops"]["judgments"] for r in rows) / len(rows), 1),
            "gate": bool(args.search_gate), "stopped_early": sum(r["hops"].get("early", 0) for r in rows), "marked_lacking": sum(r["hops"].get("lacking", 0) for r in rows), "searches": sum(r["hops"]["searches"] for r in rows),
            "fell_back": sum(r["hops"]["fell_back"] for r in rows), "questions_with_a_fallback": sum(1 for r in rows if r["hops"]["fell_back"]),
            "seconds_mean": round(sum(r.get("seconds", 0) for r in rows) / len(rows), 1),
        }
    if args.with_pass:
        summary["pass"] = {"passes_mean": round(sum(r["passes"] for r in rows) / len(rows), 1), "seconds_mean": round(sum(r["pass_seconds"] for r in rows) / len(rows), 1), "notes_mean": round(sum(r.get("built", {}).get("notes", 0) for r in rows) / len(rows), 1), "pages_mean": round(sum(r.get("built", {}).get("pages", 0) for r in rows) / len(rows), 1)}
    (out / "summary.json").write_text(json.dumps({"settings": settings, **summary}, indent=2))
    report = render(summary, settings)
    if "pass" in summary:
        p = summary["pass"]
        report += f"\nBefore the question, the offline pass read the history in {p['passes_mean']} passes on average ({p['seconds_mean']} s) and left {p['notes_mean']} notes and {p['pages_mean']} pages.\n"
    if "hops" in summary:
        h = summary["hops"]
        report += f"\nMemory was searched in hops with the judge `{h['judge']}`: {h['searches_mean']} searches and {h['judgments_mean']} judgments a question, ${h['cost_mean']} a question and ${h['cost_total']} in all (limit ${h['budget_per_question']} a question), {h['seconds_mean']} s a question. {h['fell_back']} searches in {h['questions_with_a_fallback']} questions fell back to plain search.\n"
        if h["gate"]:
            report += f"\nWith the gate: of {h['searches']} searches, {h['stopped_early']} stopped early and {h['marked_lacking']} ended marked as lacking.\n"
    if "embedding" in summary:
        report += f"\nBefore the question, every entry of the history was embedded with `{summary['embedding']['embedder']}`: {summary['embedding']['seconds_mean']} s a history on average.\n"
    if "against_compared_run" in summary:
        c = summary["against_compared_run"]
        report += f"\nAgainst the compared run on the same {c['n']} questions: {c['this']}% here, {c['other']}% there; {c['difference']:+} points ({c['low']:+} to {c['high']:+}). Reading abstentions fairly: {c['this_fair']}% here, {c['other_fair']}% there. By type (correct here, there, of): {c['by_category']}. Prompt tokens per question: {c['this_prompt_tokens']:,} here, {c['other_prompt_tokens']:,} there.\n"
    (out / "REPORT.md").write_text(report)
    print(report)


if __name__ == "__main__":
    main()
