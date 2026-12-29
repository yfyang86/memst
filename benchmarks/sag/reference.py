"""Run SAG2's own code (index, hop-0, the whole loop) with a stand-in judge, and write what it did.

    python reference.py <sag2/scripts dir> <data dir> <dataset> <out dir> [limit]

The stand-in judge needs no model: a gold passage scores 0.9 + 0.1*h, any other 0.5*h, where h is a hash
of the question and the chunk id. A port given the same judge has to return the same passages.
"""
import asyncio, hashlib, json, sys, time
from pathlib import Path

scripts, data, name, out = sys.argv[1], Path(sys.argv[2]), sys.argv[3], Path(sys.argv[4])
limit = int(sys.argv[5]) if len(sys.argv) > 5 else None
sys.path.insert(0, scripts)
import sag2
from benchmark_data import DatasetLoader

def h(question, chunk):
    return int(hashlib.sha256(f"{question}\n{chunk}".encode()).hexdigest()[:8], 16) / 2**32

class Stub:
    def __init__(self):
        self.gold = {}
    async def score(self, query, candidates, evidence, *, context=None):
        gold = self.gold[query]
        scored = [{**c, "jev_score": (0.9 + 0.1 * h(query, c["id"])) if c["full_doc"] in gold else 0.5 * h(query, c["id"]), "jev_model": "stub"} for c in candidates]
        return scored, {"requests": 1, "judgments": len(candidates), "batches": [], "input_tokens": 0, "output_tokens": 0}

loader = DatasetLoader(name, str(data))
corpus, records = loader.load_corpus(), loader.get_question_records()
out.mkdir(parents=True, exist_ok=True)
started = time.time()
index = sag2.CorpusIndex(out / f"{name}.sqlite", corpus, sag2.corpus_fingerprint(data / f"{name}_corpus.json"), 2200)
print(name, "indexed", index.total, "chunks of", index.document_count, "documents in", round(time.time() - started, 1), "s", flush=True)

with open(out / f"{name}.tokens.jsonl", "w") as f:
    for row in corpus:
        f.write(json.dumps({"title": sag2.tokenize(row["title"]), "text": sag2.tokenize(row["text"])}, ensure_ascii=False) + "\n")
    for record in records:
        f.write(json.dumps({"question": sag2.tokenize(record["question"])}, ensure_ascii=False) + "\n")
with open(out / f"{name}.stats.json", "w") as f:
    json.dump({"total": index.total, "document_count": index.document_count, "aliases": index.aliases, "title_phrases": sorted(" ".join(p) for p in index.title_phrases),
               "chunks": [[r["id"], r["document_id"], r["heading"], r["characters"]] for r in index.db.execute("SELECT id,document_id,heading,characters FROM chunks ORDER BY id")]}, f, ensure_ascii=False)

stub = Stub()
async def main():
    with open(out / f"{name}.loop.jsonl", "w") as f:
        for n, record in enumerate(records[:limit]):
            q = record["question"]
            stub.gold[q] = set(record["gold_docs"])
            result = await sag2.search_sag2(index, stub, q)
            f.write(json.dumps({
                "id": record["id"], "question": q, "expression": index.match_query(q),
                "hop0": [[c["id"], c["score"]] for c in result["baseline"]],
                "terms": [[[t["term"], t["score"], t["kind"]] for t in step["term_scores"]] for step in result["trace"] if step["stage"] == "expansion"],
                "pools": [step["candidate_ids"] for step in result["trace"] if step["stage"] in ("bm25", "expansion")],
                "judged": [len(step["scores"]) for step in result["trace"] if step["stage"] == "jev"],
                "final": [[c["id"], c["document_id"], c["jev_score"]] for c in result["candidates"]],
            }, ensure_ascii=False) + "\n")
            if n % 200 == 0: print(name, n, round(time.time() - started, 1), flush=True)
asyncio.run(main())
print(name, "done", round(time.time() - started, 1), "s")
