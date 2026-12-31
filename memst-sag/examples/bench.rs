//! Run the search with a real judge on one of the paper's datasets.
//!
//!     cargo run --release -p memst-sag --example bench -- <data dir> <dataset> <judge> <out.jsonl>
//!         [--limit N] [--offset N] [--workers N] [--journal DIR] [--budget DOLLARS] [--offline] [--trace] [--enough] [--only even|odd] [--gate STOP,FLAG] [--follow N] [--terms L] [--pool B]
//!         [--url URL --model NAME] [--reply json-object|json-schema|text] [--suffix TEXT] [--per-request N]
//!
//! `<judge>` is `jev` (the hosted decision model), `embed` (an embedding model at `--url`, ranking
//! by nearness of meaning), `chat-number` or `chat-order` (a chat model, by
//! default `deepseek-flash` at api.deepseek.com). Keys are not read: a proxy puts them in. One line
//! is written per question, and a question already in the file is not run again.
use memst_sag::judge::{Chat, Decision, Embedding, Form, Reply, Service};
use memst_sag::{Builder, Config, Index, Judge};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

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

fn metrics(index: &Index, full: &HashMap<u32, String>, gold: &[String], ids: impl Iterator<Item = u32>) -> Value {
    let mut seen = HashSet::new();
    let docs: Vec<&String> = ids.map(|id| index.passage(id).document).filter(|d| seen.insert(*d)).take(10).map(|d| &full[&d]).collect();
    let mut out = serde_json::Map::new();
    for k in [1, 2, 5, 10] {
        let top = &docs[..docs.len().min(k)];
        let hit = gold.iter().filter(|g| top.contains(g)).count();
        out.insert(format!("Recall@{k}"), json!(hit as f64 / gold.len() as f64));
        out.insert(format!("AllEvidence@{k}"), json!((hit == gold.len()) as u8));
    }
    Value::Object(out)
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let (data, name, kind, out) = (&args[1], args[2].as_str(), args[3].as_str(), &args[4]);
    let option = |flag: &str| args.iter().position(|a| a == flag).and_then(|at| args.get(at + 1)).cloned();
    let limit: usize = option("--limit").map(|v| v.parse().unwrap()).unwrap_or(usize::MAX);
    let offset: usize = option("--offset").map(|v| v.parse().unwrap()).unwrap_or(0);
    let workers: usize = option("--workers").map(|v| v.parse().unwrap()).unwrap_or(8);

    let mut service = Service::new(option("--journal").map(Into::into))?;
    if let Some(budget) = option("--budget") {
        service = service.with_budget(budget.parse()?);
    }
    let with_trace = args.iter().any(|a| a == "--trace");
    let with_enough = args.iter().any(|a| a == "--enough");
    let only = option("--only");
    if args.iter().any(|a| a == "--offline") {
        service = service.offline();
    }
    let chat_url = option("--url").unwrap_or_else(|| "https://api.deepseek.com/chat/completions".into());
    let chat_model = option("--model").unwrap_or_else(|| "deepseek-flash".into());
    let reply = Reply::named(&option("--reply").unwrap_or_else(|| "json-object".into()))?;
    let suffix = option("--suffix").unwrap_or_default();
    let unread = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let per_request: usize = option("--per-request").map(|v| v.parse().unwrap()).unwrap_or(25);
    let embedding: std::sync::OnceLock<Embedding> = std::sync::OnceLock::new();
    let make = |service: Service| -> Box<dyn Judge> {
        match kind {
            "jev" => Box::new(Decision::jev(service, "proxy-injected")),
            // One store of passage vectors for all workers.
            "embed" => Box::new(embedding.get_or_init(|| Embedding::new(service.clone(), &chat_url, &chat_model, "proxy-injected")).clone()),
            "chat-number" | "chat-order" => Box::new({
                let mut chat = Chat::new(service, &chat_url, &chat_model, "proxy-injected", if kind == "chat-number" { Form::Number } else { Form::Order });
                chat.per_request = per_request;
                chat
            }
                    .with_reply(reply)
                    .with_suffix(&suffix)
                    .counting(unread.clone()),
            ),
            other => panic!("unknown judge: {other}"),
        }
    };

    let corpus: Vec<Value> = serde_json::from_reader(std::fs::File::open(format!("{data}/{name}_corpus.json"))?)?;
    let samples: Vec<Value> = serde_json::from_reader(std::fs::File::open(format!("{data}/{name}.json"))?)?;
    let mut builder = Builder::default();
    let mut full: HashMap<u32, String> = HashMap::new();
    for (i, row) in corpus.iter().enumerate() {
        let (title, text) = (row["title"].as_str().unwrap(), row["text"].as_str().unwrap());
        if builder.add(title, text, None, &i.to_string()).is_some() {
            full.insert(i as u32 + 1, format!("{}\n{}", title.trim(), text));
        }
    }
    let index = builder.finish();

    let done: HashSet<u64> = std::fs::read_to_string(out).unwrap_or_default().lines().filter_map(|line| serde_json::from_str::<Value>(line).ok()).filter_map(|row| row["question_index"].as_u64()).collect();
    let todo: Vec<usize> = (offset..samples.len().min(offset.saturating_add(limit))).filter(|i| !done.contains(&(*i as u64))).filter(|i| match only.as_deref() { Some("even") => i % 2 == 0, Some("odd") => i % 2 == 1, _ => true }).collect();
    eprintln!("{name}: {} passages; {} questions to run, {} already done", index.len(), todo.len(), done.len());
    let file = Mutex::new(std::fs::OpenOptions::new().create(true).append(true).open(out)?);
    let next = AtomicUsize::new(0);
    let failed = Mutex::new(Vec::<String>::new());
    // --gate STOP,FLAG: ask after each round whether the best ten are enough, and act on it.
    let gate = option("--gate").map(|text| {
        let (stop, flag) = text.split_once(',').expect("--gate STOP,FLAG");
        memst_sag::Gate { stop: stop.parse().unwrap(), flag: flag.parse().unwrap() }
    });
    // --follow N: the judge chooses each hop's terms from the N weightiest. --terms L, --pool B: sizes.
    let mut config = Config { gate, chosen_from: option("--follow").map(|v| v.parse().unwrap()), ..Config::default() };
    if let Some(terms) = option("--terms") {
        config.terms = terms.parse().unwrap();
    }
    if let Some(pool) = option("--pool") {
        config.pool = pool.parse().unwrap();
    }

    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                let mut judge = make(service.clone());
                loop {
                    let at = next.fetch_add(1, Ordering::SeqCst);
                    if at >= todo.len() || service.spent() || failed.lock().unwrap().len() >= 5 {
                        break;
                    }
                    let i = todo[at];
                    let sample = &samples[i];
                    let question = sample["question"].as_str().unwrap().trim();
                    let gold = gold_of(name, sample);
                    let found = match index.search(question, judge.as_mut(), &config) {
                        Ok(found) => found,
                        Err(error) => {
                            eprintln!("question {i}: {error:#}");
                            failed.lock().unwrap().push(format!("{i}: {error:#}"));
                            continue;
                        }
                    };
                    let mut stages = serde_json::Map::new();
                    stages.insert("bm25".into(), metrics(&index, &full, &gold, found.first_pool.iter().map(|h| h.id)));
                    let mut last = Value::Null;
                    for hop in 0..3 {
                        if let Some(step) = found.trace.hops.get(hop).filter(|step| !step.scored.is_empty()) {
                            last = metrics(&index, &full, &gold, step.scored.iter().map(|s| s.0));
                        }
                        stages.insert(format!("h{hop}"), last.clone());
                    }
                    let mut seen = HashSet::new();
                    let top: Vec<u32> = found.passages.iter().map(|p| index.passage(p.id).document).filter(|d| seen.insert(*d)).take(10).collect();
                    let row = json!({
                        "question_index": i, "id": sample.get("_id").or(sample.get("id")), "question": question, "gold": gold.len(),
                        "metrics": metrics(&index, &full, &gold, found.passages.iter().map(|p| p.id)),
                        "stages": stages, "judgments": found.trace.judgments, "term_judgments": found.trace.term_judgments, "hops": found.trace.hops.len(), "ended": found.trace.ended,
                        "documents": top, "retrieved_docs": top.iter().map(|d| &full[d]).collect::<Vec<_>>(),
                        "scores": found.passages.iter().take(10).map(|p| p.score).collect::<Vec<_>>(),
                        "verdict": format!("{:?}", found.verdict), "asked": found.trace.hops.iter().map(|step| step.enough).collect::<Vec<_>>(),
                        "pool_gold": found.trace.hops.iter().map(|step| step.pool.iter().filter(|id| gold.contains(&full[&index.passage(**id).document])).count()).collect::<Vec<_>>(),
                    });
                    let mut row = row;
                    // Asked of the best ten after each round: do they hold everything?
                    let mut enough: Vec<Option<f64>> = Vec::new();
                    if with_enough {
                        for step in &found.trace.hops {
                            let top: Vec<&memst_sag::Passage> = step.scored.iter().take(10).map(|(id, _)| index.passage(*id)).collect();
                            enough.push(if top.is_empty() { None } else { judge.enough(question, &top).unwrap_or_else(|error| { eprintln!("question {i}: {error:#}"); None }) });
                        }
                        row["enough"] = json!(enough);
                    }
                    if with_trace {
                        // Everything a later analysis needs, so that it can be made without the judge.
                        let is_gold = |id: u32| gold.contains(&full[&index.passage(id).document]);
                        row["trace"] = json!({
                            "gold_passages": index.passages().iter().filter(|p| is_gold(p.id)).map(|p| p.id).collect::<Vec<_>>(),
                            "failures": memst_sag::assess::failures(&found, &index.passages().iter().filter(|p| is_gold(p.id)).map(|p| p.id).collect::<Vec<_>>(), 10, 0.1).into_iter().map(|(id, class)| json!([id, class.name()])).collect::<Vec<_>>(),
                            "final": found.passages.iter().take(20).map(|p| json!([p.id, p.score, is_gold(p.id) as u8])).collect::<Vec<_>>(),
                            "hops": found.trace.hops.iter().map(|step| json!({
                                "pool": step.pool,
                                "scored": step.scored.iter().map(|(id, score)| json!([id, score, is_gold(*id) as u8])).collect::<Vec<_>>(),
                                "seeds": step.seeds, "evidence": step.evidence,
                                "terms": step.terms.len(), "searched": step.searched.len(),
                            })).collect::<Vec<_>>(),
                        });
                    }
                    let mut file = file.lock().unwrap();
                    writeln!(file, "{row}").unwrap();
                    if at % 25 == 0 {
                        let usage = service.usage();
                        eprintln!("{at}/{} | requests {} (+{} replayed) | ${:.3}", todo.len(), usage.requests, usage.replayed, usage.cost);
                    }
                }
            });
        }
    });
    let usage = service.usage();
    println!("{}", json!({"dataset": name, "judge": kind, "ran": next.load(Ordering::SeqCst).min(todo.len()), "failed": *failed.lock().unwrap(), "unread_replies": unread.load(Ordering::SeqCst), "requests": usage.requests, "replayed": usage.replayed, "input_tokens": usage.input_tokens, "output_tokens": usage.output_tokens, "cost": usage.cost, "replayed_cost": usage.replayed_cost, "stopped_by_budget": service.spent()}));
    Ok(())
}
