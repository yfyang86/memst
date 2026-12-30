//! Check this crate against SAG2's own code on one of the paper's datasets, without a model.
//!
//!     cargo run --release -p memst-sag --example parity -- <data dir> <reference dir> <dataset> <out.json>
//!
//! `<reference dir>` holds what `benchmarks/sag/reference.py` wrote. See `benchmarks/sag/README.md`.
use memst_sag::{Builder, Config, Evidence, Index, Passage};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader};
use std::time::Instant;

fn h(question: &str, passage: u32) -> f64 {
    let digest = Sha256::digest(format!("{question}\n{passage}").as_bytes());
    u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]]) as f64 / 4294967296.0
}

fn gold_of(name: &str, sample: &Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |doc: String| {
        if !out.contains(&doc) {
            out.push(doc)
        }
    };
    if name == "musique" {
        for p in sample["paragraphs"].as_array().unwrap() {
            if p["is_supporting"].as_bool().unwrap_or(false) {
                let text = p["paragraph_text"].as_str().filter(|t| !t.is_empty()).or(p["text"].as_str()).unwrap_or("");
                push(format!("{}\n{}", p["title"].as_str().unwrap(), text));
            }
        }
    } else {
        let titles: HashSet<&str> = sample["supporting_facts"].as_array().unwrap().iter().map(|f| f[0].as_str().unwrap()).collect();
        let separator = if name == "hotpotqa" { "" } else { " " };
        for entry in sample["context"].as_array().unwrap() {
            let title = entry[0].as_str().unwrap();
            if titles.contains(title) {
                let sentences: Vec<&str> = entry[1].as_array().unwrap().iter().map(|s| s.as_str().unwrap()).collect();
                push(format!("{title}\n{}", sentences.join(separator)));
            }
        }
    }
    out
}

/// The first `k` distinct documents of a passage list, as the `title\ntext` strings recall is counted on.
fn documents(index: &Index, full: &HashMap<u32, String>, ids: impl Iterator<Item = u32>, k: usize) -> Vec<String> {
    let mut seen = HashSet::new();
    ids.map(|id| index.passage(id).document).filter(|d| seen.insert(*d)).take(k).map(|d| full[&d].clone()).collect()
}

fn recall(gold: &[String], got: &[String]) -> f64 {
    gold.iter().filter(|g| got.contains(g)).count() as f64 / gold.len() as f64
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let (data, reference, name, out) = (&args[1], &args[2], args[3].as_str(), &args[4]);
    let corpus: Vec<Value> = serde_json::from_reader(std::fs::File::open(format!("{data}/{name}_corpus.json"))?)?;
    let samples: Vec<Value> = serde_json::from_reader(std::fs::File::open(format!("{data}/{name}.json"))?)?;

    let started = Instant::now();
    let mut builder = Builder::default();
    let mut full: HashMap<u32, String> = HashMap::new();
    for (i, row) in corpus.iter().enumerate() {
        let (title, text) = (row["title"].as_str().unwrap(), row["text"].as_str().unwrap());
        if builder.add(title, text, None, &i.to_string()).is_some() {
            full.insert(i as u32 + 1, format!("{}\n{}", title.trim(), text));
        }
    }
    let index = builder.finish();
    let build_seconds = started.elapsed().as_secs_f64();

    let stats: Value = serde_json::from_reader(std::fs::File::open(format!("{reference}/{name}.stats.json"))?)?;
    let same_chunks = stats["chunks"].as_array().unwrap().len() == index.len()
        && stats["chunks"].as_array().unwrap().iter().zip(index.passages()).all(|(theirs, ours)| {
            theirs[0].as_u64() == Some(ours.id as u64) && theirs[1].as_u64() == Some(ours.document as u64) && theirs[3].as_u64() == Some(ours.content.encode_utf16().count() as u64)
        });

    let config = Config::default();
    let (mut n, mut hop0_same, mut hop0_same_set, mut terms_same, mut terms_asked, mut final_same, mut final_same_order, mut pools_same) = (0usize, 0, 0, 0, 0, 0, 0, 0);
    let (mut bm25_ours, mut bm25_theirs, mut loop_ours, mut loop_theirs) = (0.0, 0.0, 0.0, 0.0);
    let mut score_gap: f64 = 0.0;
    let mut examples: Vec<Value> = Vec::new();
    let mut loop_seconds = 0.0;
    // With a judge that knows the gold passages: when does each gold passage first enter a pool?
    let (mut gold_total, mut entered) = (0usize, [0usize; 3]);
    let (mut questions_all_in, mut by_hops) = ([0usize; 3], HashMap::<usize, [usize; 5]>::new());

    for (sample, line) in samples.iter().zip(BufReader::new(std::fs::File::open(format!("{reference}/{name}.loop.jsonl"))?).lines()) {
        let theirs: Value = serde_json::from_str(&line?)?;
        let question = sample["question"].as_str().unwrap().trim();
        assert_eq!(theirs["question"].as_str().unwrap(), question);
        let gold = gold_of(name, sample);
        let gold_set: HashSet<&String> = gold.iter().collect();
        let is_gold = |p: &Passage| gold_set.contains(&full[&p.document]);
        n += 1;

        let mut judge = |q: &str, candidates: &[&Passage], _: &[Evidence]| Ok(candidates.iter().map(|p| if is_gold(p) { 0.9 + 0.1 * h(q, p.id) } else { 0.5 * h(q, p.id) }).collect::<Vec<f64>>());
        let clock = Instant::now();
        let found = index.search(question, &mut judge, &config)?;
        loop_seconds += clock.elapsed().as_secs_f64();

        let their_hop0: Vec<(u32, f64)> = theirs["hop0"].as_array().unwrap().iter().map(|x| (x[0].as_u64().unwrap() as u32, -x[1].as_f64().unwrap())).collect();
        let our_hop0: Vec<u32> = found.first_pool.iter().map(|hit| hit.id).collect();
        let same = our_hop0.iter().eq(their_hop0.iter().map(|x| &x.0));
        hop0_same += same as usize;
        hop0_same_set += (our_hop0.iter().collect::<HashSet<_>>() == their_hop0.iter().map(|x| &x.0).collect::<HashSet<_>>()) as usize;
        for (ours, theirs) in found.first_pool.iter().zip(&their_hop0) {
            if ours.id == theirs.0 {
                score_gap = score_gap.max((ours.score - theirs.1).abs() / theirs.1.abs().max(1e-9));
            }
        }
        if !same && examples.len() < 6 {
            let at = our_hop0.iter().zip(&their_hop0).position(|(a, b)| *a != b.0).unwrap_or(our_hop0.len().min(their_hop0.len()));
            examples.push(json!({"what": "hop 0", "question": question, "first difference at": at, "ours": found.first_pool.iter().skip(at).take(2).map(|h| json!([h.id, h.score])).collect::<Vec<_>>(), "theirs": their_hop0.iter().skip(at).take(2).map(|h| json!([h.0, h.1])).collect::<Vec<_>>(), "lengths": [our_hop0.len(), their_hop0.len()]}));
        }
        bm25_ours += recall(&gold, &documents(&index, &full, our_hop0.iter().copied(), 10));
        bm25_theirs += recall(&gold, &documents(&index, &full, their_hop0.iter().map(|x| x.0), 10));

        let their_terms: Vec<Vec<&str>> = theirs["terms"].as_array().unwrap().iter().map(|hop| hop.as_array().unwrap().iter().map(|t| t[0].as_str().unwrap()).collect()).collect();
        if let Some(first) = their_terms.first() {
            terms_asked += 1;
            let ours: Vec<&str> = found.trace.hops.get(1).map(|hop| hop.terms.iter().map(|t| t.term.as_str()).collect()).unwrap_or_default();
            if &ours == first {
                terms_same += 1;
            } else if examples.iter().filter(|e| e["what"] == "terms").count() < 4 {
                let at = ours.iter().zip(first).position(|(a, b)| a != b).unwrap_or(ours.len().min(first.len()));
                examples.push(json!({"what": "terms", "question": question, "first difference at": at, "ours": ours.iter().skip(at).take(3).collect::<Vec<_>>(), "theirs": first.iter().skip(at).take(3).collect::<Vec<_>>()}));
            }
        }
        let their_pools: Vec<Vec<u64>> = theirs["pools"].as_array().unwrap().iter().map(|p| p.as_array().unwrap().iter().map(|x| x.as_u64().unwrap()).collect()).collect();
        let our_pools: Vec<Vec<u64>> = found.trace.hops.iter().map(|hop| hop.pool.iter().map(|&x| x as u64).collect()).collect();
        pools_same += (their_pools == our_pools) as usize;

        let their_final: Vec<u32> = theirs["final"].as_array().unwrap().iter().map(|x| x[0].as_u64().unwrap() as u32).collect();
        let our_final: Vec<u32> = found.passages.iter().map(|p| p.id).collect();
        let (a, b): (HashSet<u32>, HashSet<u32>) = (our_final.iter().take(10).copied().collect(), their_final.iter().take(10).copied().collect());
        final_same += (a == b) as usize;
        final_same_order += our_final.iter().take(10).eq(their_final.iter().take(10)) as usize;
        if a != b && examples.iter().filter(|e| e["what"] == "final").count() < 4 {
            examples.push(json!({"what": "final", "question": question, "ours": our_final.iter().take(10).collect::<Vec<_>>(), "theirs": their_final.iter().take(10).collect::<Vec<_>>()}));
        }
        loop_ours += recall(&gold, &documents(&index, &full, our_final.iter().copied(), 10));
        loop_theirs += recall(&gold, &documents(&index, &full, their_final.iter().copied(), 10));

        // The ceiling: a judge that knows the answer.
        let mut oracle = |_: &str, candidates: &[&Passage], _: &[Evidence]| Ok(candidates.iter().map(|p| if is_gold(p) { 1.0 } else { 0.0 }).collect::<Vec<f64>>());
        let best = index.search(question, &mut oracle, &config)?;
        let mut first_seen: HashMap<&String, usize> = HashMap::new();
        for (hop, step) in best.trace.hops.iter().enumerate() {
            for &id in &step.pool {
                let doc = &full[&index.passage(id).document];
                if gold_set.contains(doc) {
                    first_seen.entry(doc).or_insert(hop);
                }
            }
        }
        gold_total += gold.len();
        let per_hops = by_hops.entry(gold.len()).or_insert([0; 5]);
        per_hops[0] += 1;
        per_hops[4] += gold.len();
        for hop in 0..3 {
            let inside = gold.iter().filter(|g| first_seen.get(g).map(|&at| at <= hop).unwrap_or(false)).count();
            entered[hop] += inside;
            per_hops[hop + 1] += inside;
            questions_all_in[hop] += (inside == gold.len()) as usize;
        }
    }
    let pct = |x: usize, of: usize| (10000.0 * x as f64 / of.max(1) as f64).round() / 100.0;
    let mean = |x: f64| (10000.0 * x / n as f64).round() / 100.0;
    let mut hops: Vec<Value> = by_hops.iter().map(|(k, v)| json!({"gold passages": k, "questions": v[0], "in a pool by hop 0": pct(v[1], v[4]), "by hop 1": pct(v[2], v[4]), "by hop 2": pct(v[3], v[4]), "never": pct(v[4] - v[3], v[4])})).collect();
    hops.sort_by_key(|v| v["gold passages"].as_u64());
    let report = json!({
        "dataset": name, "questions": n, "passages": index.len(), "documents": index.documents(),
        "index": {"build seconds": (build_seconds * 100.0).round() / 100.0, "same passages as the reference": same_chunks},
        "hop 0": {"same list, same order %": pct(hop0_same, n), "same set %": pct(hop0_same_set, n), "largest relative score difference": score_gap, "recall@10 ours": mean(bm25_ours), "recall@10 reference": mean(bm25_theirs)},
        "terms of hop 1": {"same list %": pct(terms_same, terms_asked), "questions with a hop 1": terms_asked},
        "pools": {"every pool the same %": pct(pools_same, n)},
        "loop with the stand-in judge": {"same ten %": pct(final_same, n), "same ten in the same order %": pct(final_same_order, n), "recall@10 ours": mean(loop_ours), "recall@10 reference": mean(loop_theirs), "ms per question": (loop_seconds * 100000.0 / n as f64).round() / 100.0},
        "with a judge that knows the gold passages": {"gold passages": gold_total, "in a pool by hop 0 %": pct(entered[0], gold_total), "by hop 1 %": pct(entered[1], gold_total), "by hop 2 %": pct(entered[2], gold_total), "never %": pct(gold_total - entered[2], gold_total), "questions with every gold passage in a pool by hop 0 / 1 / 2 %": [pct(questions_all_in[0], n), pct(questions_all_in[1], n), pct(questions_all_in[2], n)], "by number of gold passages": hops},
        "examples of differences": examples,
    });
    std::fs::write(out, serde_json::to_string_pretty(&report)?)?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}
