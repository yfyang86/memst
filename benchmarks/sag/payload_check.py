"""Run SAG2's own client and loop, answering each request from memst-sag's journal by the hash of the request.
If every request is found, the Rust side sent byte-for-byte what the reference would have sent."""
import asyncio, hashlib, json, sys
from pathlib import Path
scripts, data, journal, n = sys.argv[1], Path(sys.argv[2]), Path(sys.argv[3]), int(sys.argv[4])
sys.path.insert(0, scripts)
import sag2
from benchmark_data import DatasetLoader
URL = "https://openrouter.ai/api/alpha/decisions"
class Replay(sag2.JevClient):
    hits = misses = 0
    async def request(self, payload):
        body = sag2.compact_json(payload)
        name = hashlib.sha256(f"{URL}\n{body}".encode()).hexdigest()
        file = journal / name[:2] / f"{name}.json"
        if not file.exists():
            Replay.misses += 1
            raise LookupError(name)
        Replay.hits += 1
        return json.loads(file.read_text())
loader = DatasetLoader("musique", str(data))
index = sag2.CorpusIndex(Path(sys.argv[5]) / "musique.sqlite", loader.load_corpus(), sag2.corpus_fingerprint(data / "musique_corpus.json"), 2200)
async def main():
    client = Replay(None, URL, "typesafe/jev-1.13", "x")
    whole = 0
    for record in loader.get_question_records()[:n]:
        try:
            await sag2.search_sag2(index, client, record["question"]); whole += 1
        except LookupError as e:
            print("not in the journal:", record["question"][:60])
    print(f"{whole} of {n} questions replayed whole; requests found {Replay.hits}, not found {Replay.misses}")
asyncio.run(main())
