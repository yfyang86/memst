"""Write the small fixture `memst-sag/tests/fixture/reference.json` from SAG2's own code.

    python fixture.py <sag2/scripts dir> <out file>

A made-up corpus (English, Chinese, accented names, chains of two and three facts) is indexed and
searched by the reference with the stand-in judge of `reference.py`; a few texts are cut into passages
by the reference's chunker. The Rust tests then have to give the same, with no network and no model.
"""
import asyncio, hashlib, json, sys, tempfile
from pathlib import Path

scripts, out = sys.argv[1], Path(sys.argv[2])
sys.path.insert(0, scripts)
import sag2
from chunking import chunk_document

PEOPLE = ["Maria Keller", "Jesús Aranguren", "Tomás O'Brien", "Ingrid Solberg", "Pavel Novák", "Chiara Lombardi", "J. R. Whitcombe", "Anna-Lena Graf"]
TOWNS = ["Brixen", "Portugalete", "Kilkenny", "Tromsø", "Olomouc", "Bergamo", "Whitby", "Lindau"]
REGIONS = ["South Tyrol", "Biscay", "Leinster", "Troms", "Moravia", "Lombardy", "North Yorkshire", "Bavaria"]
FILMS = ["The Long Road", "Salt and Iron", "A Half-Ounce of Luck", "Northern Lamp", "The Glass Orchard", "Quiet Harbour", "Version 2.1", "Winter Ledger"]
docs, questions = [], []
for i, (person, town, region, film) in enumerate(zip(PEOPLE, TOWNS, REGIONS, FILMS)):
    year = 1961 + 7 * i
    docs.append({"title": film, "text": f"{film} is a {year + 30} film directed by {person}. It was shot over {11 + i} weeks and won {1 + i % 3} prizes. Critics praised the photography."})
    docs.append({"title": person, "text": f"{person} (born {year}) is a film director. {person.split()[-1]} grew up in {town} and studied painting before turning to cinema. Her first short was shown in {year + 22}."})
    docs.append({"title": town, "text": f"{town} is a town in {region}. It has a cathedral, a river port and about {20 + 3 * i},000 inhabitants. The weekly market is held on Thursdays."})
    docs.append({"title": region, "text": f"{region} is a region known for its {['apples', 'steel', 'horses', 'fishing', 'beer', 'silk', 'moors', 'hops'][i]}. Its administrative seat changed in {1800 + 13 * i}."})
    questions.append((f"In which town did the director of the film {film} grow up?", [film, person]))
    questions.append((f"What is the region of the town where the director of {film} grew up known for?", [film, person, town, region]))
for i in range(40):
    docs.append({"title": f"Road {i}", "text": f"Road number {i} is a long road between two market towns. A film was once shot near it, and a director complained about the weather in {1970 + i}."})
docs += [
    {"title": "中国科学院计算技术研究所", "text": "中国科学院计算技术研究所成立于1956年。小明硕士毕业于这里，后来去了杭州工作。研究所位于北京。"},
    {"title": "小明", "text": "小明是一名工程师。他在杭州的一家公司研究搜索引擎，曾经在北京读书。"},
    {"title": "杭州", "text": "杭州是浙江省的省会。西湖位于杭州，是著名的风景名胜区。"},
    {"title": "浙江省", "text": "浙江省位于中国东南沿海。省内多山，盛产茶叶和丝绸。"},
    {"title": "Jesús Aranguren", "text": "A duplicate title with other text: Jesús Aranguren also wrote about steel in Biscay."},
    {"title": "Salt Works", "text": "The salt works near the river were designed by Engineer Pavel Novak in 1987. Salt was shipped by barge for decades."},
    {"title": "The Long Road", "text": FILMS[0] + " is a 1991 film directed by Maria Keller. It was shot over 11 weeks and won 1 prizes. Critics praised the photography."},
]
questions += [
    ("小明工作的城市是哪个省的省会？", ["小明", "杭州"]),
    ("Where did jesus aranguren grow up?", ["Jesús Aranguren"]),
    ("What did Tomas O'Brien direct?", ["Tomás O'Brien", "A Half-Ounce of Luck"]),
    ("Who designed the salt works, and where did that engineer grow up?", ["Salt Works", "Pavel Novák"]),
    ("the of and", []),
    ("zebra quartz xylophone", []),
]

def h(question, chunk):
    return int(hashlib.sha256(f"{question}\n{chunk}".encode()).hexdigest()[:8], 16) / 2**32

class Stub:
    gold = set()
    async def score(self, query, candidates, evidence, *, context=None):
        scored = [{**c, "jev_score": (0.9 + 0.1 * h(query, c["id"])) if c["title"] in self.gold else 0.5 * h(query, c["id"]), "jev_model": "stub"} for c in candidates]
        return scored, {"requests": 1, "judgments": len(candidates), "batches": [], "input_tokens": 0, "output_tokens": 0}

async def main():
    with tempfile.TemporaryDirectory() as directory:
        index = sag2.CorpusIndex(Path(directory) / "fixture.sqlite", docs, "fixture", 2200)
        stub, rows = Stub(), []
        for small in (False, True):
            sizes = dict(candidate_k=12, seed_k=3, expansion_term_limit=6) if small else {}
            for question, gold in questions:
                stub.gold = set(gold)
                result = await sag2.search_sag2(index, stub, question, **sizes)
                rows.append({
                    "question": question, "gold": gold, "small": small,
                    "words": [p.replace('""', '"') for p in sag2.re.findall(r'"((?:""|[^"])*)"', index.match_query(question))],
                    "hop0": [[c["id"], -c["score"]] for c in result["baseline"]],
                    "terms": [[[t["term"], t["score"]] for t in step["term_scores"]] for step in result["trace"] if step["stage"] == "expansion"],
                    "searched": [[q["term"] for q in step["expansion_queries"]] for step in result["trace"] if step["stage"] == "expansion"],
                    "pools": [step["candidate_ids"] for step in result["trace"] if step["stage"] in ("bm25", "expansion")],
                    "judged": [[[s["id"], s["score"]] for s in step["scores"]] for step in result["trace"] if step["stage"] == "jev"],
                    "evidence": [step["evidence_ids"] for step in result["trace"] if step["stage"] == "jev"],
                    "final": [[c["id"], c["jev_score"]] for c in result["candidates"]],
                })
        passages = [[r["id"], r["document_id"], r["title"], r["heading"], r["content"]] for r in index.db.execute("SELECT id,document_id,title,heading,content FROM chunks ORDER BY id")]
        aliases = index.aliases
    sentence = "This sentence is exactly forty units long. "
    texts = [
        ("guide.md", "---\ntitle: x\n---\n# Guide\n\nIntro text. Second sentence here!\n\n## Install ##\n\nRun this:\n\n```sh\ncargo build\n\ncargo test\n```\n\n### Notes\n\n" + sentence * 9 + "\n\n## Use\n\nCall it. 然后再试一次。好了！\n\n~~~\nopen fence without an end\n", 200),
        ("notes.txt", sentence * 20 + "A sentence with J. R. R. Tolkien in it.  \n\nAnd a new paragraph (with \"quotes.\") Done?", 200),
        ("main.rs", "fn main() {\n    println!(\"hi\");\n}\n\n" + "// a comment line that is here to fill the file\n" * 12, 160),
        ("plain.txt", "  One.  Two!   Three?\r\nFour\rFive. " + "很长的句子没有句号" * 40 + "。短句。", 100),
        ("tiny.md", "# Only a heading\n", 2200),
        ("word.txt", "word " * 300, 160),
    ]
    chunks = [{"path": path, "source": source, "target": target, "chunks": [[c["heading"], c["spans"], c["content"]] for c in chunk_document(source, target, path)]} for path, source, target in texts]
    tokens = [[t, sag2.tokenize(t)] for t in ["小明硕士毕业于中国科学院计算所，后在日本京都大学深造", "A half-ounce of A.H.G. v2.1 costs 5% more — naïve café, O'Brien's C++ & F#.", "结巴分词 jieba-rs 0.12 支持 HMM 模型", "ＦＵＬＬ　ｗｉｄｔｈ and ﬁgures ①②", "Здравствуйте, мир! שלום 12:30 3.14"]]
    out.write_text(json.dumps({"docs": docs, "passages": passages, "aliases": aliases, "searches": rows, "chunks": chunks, "tokens": tokens}, ensure_ascii=False, indent=1))
    print(len(docs), "documents,", len(passages), "passages,", len(rows), "searches,", sum(len(c["chunks"]) for c in chunks), "chunks ->", out)
asyncio.run(main())
