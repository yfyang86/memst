//! Why bridges break: for each needed passage that was never brought in though a needed passage
//! was a seed, what stood in the way. Replays the judge from a journal; makes no request.
//!
//!     cargo run --release -p memst-sag --example bridges -- <data dir> <dataset> <journal> [--only even|odd]
use memst_sag::assess::{failures, Failure};
use memst_sag::judge::{Decision, Service};
use memst_sag::token::{phrase, tokenize};
use memst_sag::{Builder, Config};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};

fn holds(text: &[String], part: &[String]) -> bool {
    !part.is_empty() && text.windows(part.len()).any(|window| window == part)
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

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let (data, name, journal) = (&args[1], args[2].as_str(), &args[3]);
    let only = args.iter().position(|a| a == "--only").and_then(|at| args.get(at + 1)).cloned();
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
    let service = Service::new(Some(journal.into()))?.offline();
    let mut judge = Decision::jev(service, "proxy-injected");
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    let mut ranks: Vec<usize> = Vec::new();
    let mut terms_view: BTreeMap<String, usize> = BTreeMap::new();
    let (mut broken, mut questions) = (0, 0);
    for (i, sample) in samples.iter().enumerate() {
        match only.as_deref() {
            Some("even") if i % 2 == 1 => continue,
            Some("odd") if i % 2 == 0 => continue,
            _ => {}
        }
        let question = sample["question"].as_str().unwrap().trim();
        let gold = gold_of(name, sample);
        let needed: Vec<u32> = index.passages().iter().filter(|p| gold.contains(&full[&p.document])).map(|p| p.id).collect();
        let Ok(found) = index.search(question, &mut judge, &Config::default()) else { continue };
        questions += 1;
        let needed_set: HashSet<u32> = needed.iter().copied().collect();
        // Every seed's words, and those of the needed seeds.
        let seeds: Vec<u32> = found.trace.hops.iter().flat_map(|hop| hop.seeds.iter().copied()).collect();
        let seed_words: Vec<(u32, Vec<String>)> = seeds.iter().map(|id| (*id, tokenize(&index.passage(*id).content))).collect();
        // Passages brought in by the last hop are never seeds: a third hop would have used them.
        let late: Vec<Vec<String>> = found.passages.iter().take(10).filter(|p| !seeds.contains(&p.id)).map(|p| tokenize(&index.passage(p.id).content)).collect();
        let terms: Vec<String> = found.trace.hops.iter().flat_map(|hop| hop.searched.iter().cloned().chain(hop.terms.iter().map(|t| t.term.clone()))).collect();
        let seen: HashSet<u32> = found.trace.hops.iter().flat_map(|hop| hop.pool.iter().copied()).collect();
        for (id, class) in failures(&found, &needed, 10, 0.1) {
            if class != Failure::BridgeBroke {
                continue;
            }
            broken += 1;
            let passage = index.passage(id);
            let title = tokenize(&passage.title);
            let in_needed_seed = seed_words.iter().any(|(seed, words)| needed_set.contains(seed) && holds(words, &title));
            let in_any_seed = seed_words.iter().any(|(_, words)| holds(words, &title));
            let chosen = terms.iter().any(|term| *term == title.join(" "));
            let partly = terms.iter().any(|term| { let words: Vec<String> = term.split(' ').map(str::to_string).collect(); holds(&title, &words) || holds(&words, &title) });
            let what = if chosen {
                // The title was searched and the passage still did not come: how far down is it?
                let ranking = index.rank(&[phrase(&title.join(" "))]);
                let list = index.top(&ranking, Some(&phrase(&title.join(" "))), &HashSet::new(), 5000);
                ranks.push(list.iter().position(|hit| hit.id == id).map(|at| at + 1).unwrap_or(0));
                "its title was searched; it did not come within the pool"
            } else if in_needed_seed && partly {
                "its title stands in a needed seed; only part of it was searched"
            } else if in_needed_seed {
                "its title stands in a needed seed; it was not among the terms"
            } else if in_any_seed {
                "its title stands only in a seed that is not needed"
            } else if late.iter().any(|words| holds(words, &title)) {
                "its title stands only in a passage of the last hop (a third hop)"
            } else if seen.iter().any(|other| holds(&tokenize(&index.passage(*other).content), &title)) {
                "its title stands in a judged passage that was never a seed"
            } else {
                // Nothing found names it. Does it name something found, or hang on another miss?
                let own = tokenize(&passage.content);
                let seed_titles: Vec<Vec<String>> = seeds.iter().filter(|seed| needed_set.contains(seed)).map(|seed| tokenize(&index.passage(*seed).title)).collect();
                let names_seed = seed_titles.iter().find(|title| holds(&own, title));
                let through_miss = needed.iter().any(|other| *other != id && !seen.contains(other) && holds(&tokenize(&index.passage(*other).content), &title));
                match names_seed {
                    Some(seed_title) if terms.iter().any(|term| *term == seed_title.join(" ")) => "it names a needed seed by its title; that title was searched and it did not come",
                    Some(seed_title) if holds(&tokenize(question), seed_title) => "it names a needed seed by its title, which is in the question",
                    Some(_) => "it names a needed seed by its title; the title was not searched",
                    None if through_miss => "its title stands only in another needed passage that was missed",
                    None => "no title links it to anything found, either way",
                }
            };
            *counts.entry(what).or_default() += 1;
            // By terms, whatever the title: which of the terms a needed seed could give does it hold?
            let mut own = tokenize(&passage.title);
            own.push("|".to_string());
            own.extend(tokenize(&passage.content));
            let mut best: Option<(bool, usize, usize)> = None; // (chosen, place among the seed's terms, rank under the term)
            for hop in &found.trace.hops {
                let from: Vec<(u32, f64)> = hop.seeds.iter().map(|seed| (*seed, hop.scored.iter().find(|(id, _)| id == seed).map(|(_, score)| *score).unwrap_or(0.0))).collect();
                if !from.iter().any(|(seed, _)| needed_set.contains(seed)) {
                    continue;
                }
                for (place, term) in index.expansion_terms(question, &from, 2000).into_iter().enumerate() {
                    let words: Vec<String> = term.term.split(' ').map(str::to_string).collect();
                    if !needed_set.contains(&term.seed) || !holds(&own, &words) {
                        continue;
                    }
                    let ranking = index.rank(&[phrase(&term.term)]);
                    let rank = index.top(&ranking, Some(&phrase(&term.term)), &HashSet::new(), 100_000).iter().position(|hit| hit.id == id).map(|at| at + 1).unwrap_or(usize::MAX);
                    let one = (place < 20, place + 1, rank);
                    // Prefer a chosen term, then the one under which the passage stands highest.
                    if best.map(|known| (!one.0, one.2) < (!known.0, known.2)).unwrap_or(true) {
                        best = Some(one);
                    }
                }
            }
            let by_term = match best {
                None => "no term of a needed seed occurs in it".to_string(),
                Some((true, _, rank)) => format!("a chosen term occurs in it; it stands at rank {} under that term", if rank <= 5 { "1-5" } else if rank <= 20 { "6-20" } else if rank <= 100 { "21-100" } else { "over 100" }),
                Some((false, place, rank)) => format!("a term occurs in it that was not chosen (place {}); rank {} under it", if place <= 40 { "21-40" } else if place <= 100 { "41-100" } else { "over 100" }, if rank <= 5 { "1-5" } else if rank <= 20 { "6-20" } else { "over 20" }),
            };
            *terms_view.entry(by_term).or_default() += 1;
        }
    }
    ranks.sort();
    println!("{}", serde_json::json!({"dataset": name, "questions": questions, "broken_bridges": broken, "by_cause": counts, "by_term": terms_view, "rank_when_searched": ranks}));
    Ok(())
}
