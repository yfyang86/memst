//! The crate against SAG2's own code, on a small made-up corpus.
//!
//! `fixture/reference.json` was written by `benchmarks/sag/fixture.py` from the reference
//! implementation (commit `bb7f827`) with a judge that needs no model. Every step has to agree:
//! the words, the passages, the first pool with its scores, the search terms with their weights,
//! each later pool, what was judged, what was shown as context, and the final order.

use memst_sag::chunk::chunk_document;
use memst_sag::token::tokenize;
use memst_sag::{Builder, Config, Evidence, Index, Passage};
use serde_json::Value;
use sha2::{Digest, Sha256};

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixture/reference.json")).unwrap()
}

fn index(fixture: &Value) -> Index {
    let mut builder = Builder::default();
    for doc in fixture["docs"].as_array().unwrap() {
        builder.add(doc["title"].as_str().unwrap(), doc["text"].as_str().unwrap(), None, "");
    }
    builder.finish()
}

fn h(question: &str, passage: u32) -> f64 {
    let digest = Sha256::digest(format!("{question}\n{passage}").as_bytes());
    u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]]) as f64 / 4294967296.0
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * b.abs().max(1.0)
}

#[test]
fn words_are_the_references_words() {
    for pair in fixture()["tokens"].as_array().unwrap() {
        let expected: Vec<&str> = pair[1].as_array().unwrap().iter().map(|w| w.as_str().unwrap()).collect();
        assert_eq!(tokenize(pair[0].as_str().unwrap()), expected, "{}", pair[0]);
    }
}

#[test]
fn documents_are_cut_where_the_reference_cuts_them() {
    for case in fixture()["chunks"].as_array().unwrap() {
        let (path, source, target) = (case["path"].as_str().unwrap(), case["source"].as_str().unwrap(), case["target"].as_u64().unwrap() as usize);
        let ours = chunk_document(source, target, Some(path));
        let theirs = case["chunks"].as_array().unwrap();
        assert_eq!(ours.len(), theirs.len(), "{path}");
        for (chunk, expected) in ours.iter().zip(theirs) {
            assert_eq!(chunk.heading, expected[0].as_str().unwrap(), "{path}");
            let spans: Vec<(usize, usize)> = expected[1].as_array().unwrap().iter().map(|s| (s[0].as_u64().unwrap() as usize, s[1].as_u64().unwrap() as usize)).collect();
            assert_eq!(chunk.spans, spans, "{path}");
            assert_eq!(chunk.content, expected[2].as_str().unwrap(), "{path}");
        }
    }
}

#[test]
fn the_index_holds_the_references_passages() {
    let fixture = fixture();
    let index = index(&fixture);
    let theirs = fixture["passages"].as_array().unwrap();
    assert_eq!(index.len(), theirs.len());
    for (ours, expected) in index.passages().iter().zip(theirs) {
        assert_eq!((ours.id as u64, ours.document as u64), (expected[0].as_u64().unwrap(), expected[1].as_u64().unwrap()));
        assert_eq!((ours.title.as_str(), ours.heading.as_str(), ours.content.as_str()), (expected[2].as_str().unwrap(), expected[3].as_str().unwrap(), expected[4].as_str().unwrap()));
    }
}

#[test]
fn every_step_of_every_search_is_the_references() {
    let fixture = fixture();
    let index = index(&fixture);
    for case in fixture["searches"].as_array().unwrap() {
        let question = case["question"].as_str().unwrap();
        let small = case["small"].as_bool().unwrap();
        let gold: Vec<&str> = case["gold"].as_array().unwrap().iter().map(|g| g.as_str().unwrap()).collect();
        let mut shown: Vec<Vec<u64>> = Vec::new();
        let mut judge = |q: &str, candidates: &[&Passage], evidence: &[Evidence]| {
            shown.push(evidence.iter().map(|e| e.passage.id as u64).collect());
            Ok(candidates.iter().map(|p| if gold.contains(&p.title.as_str()) { 0.9 + 0.1 * h(q, p.id) } else { 0.5 * h(q, p.id) }).collect::<Vec<f64>>())
        };
        let config = if small { Config { pool: 12, seeds: 3, terms: 6, ..Config::default() } } else { Config::default() };
        let found = index.search(question, &mut judge, &config).unwrap();
        let label = format!("{question} (small: {small})");

        let words: Vec<&str> = case["words"].as_array().unwrap().iter().map(|w| w.as_str().unwrap()).collect();
        assert_eq!(found.trace.words, words, "{label}");

        let hop0 = case["hop0"].as_array().unwrap();
        assert_eq!(found.first_pool.len(), hop0.len(), "{label}");
        for (ours, theirs) in found.first_pool.iter().zip(hop0) {
            assert_eq!(ours.id as u64, theirs[0].as_u64().unwrap(), "{label}");
            assert!(close(ours.score, theirs[1].as_f64().unwrap()), "{label}: {} vs {}", ours.score, theirs[1]);
        }

        let later: Vec<_> = found.trace.hops.iter().skip(1).collect();
        let terms = case["terms"].as_array().unwrap();
        assert_eq!(later.len(), terms.len(), "{label}");
        for ((hop, theirs), searched) in later.iter().zip(terms).zip(case["searched"].as_array().unwrap()) {
            let theirs = theirs.as_array().unwrap();
            assert_eq!(hop.terms.iter().map(|t| t.term.as_str()).collect::<Vec<_>>(), theirs.iter().map(|t| t[0].as_str().unwrap()).collect::<Vec<_>>(), "{label}");
            for (ours, expected) in hop.terms.iter().zip(theirs) {
                assert!(close(ours.score, expected[1].as_f64().unwrap()), "{label}: {} {} vs {}", ours.term, ours.score, expected[1]);
            }
            assert_eq!(hop.searched.iter().map(String::as_str).collect::<Vec<_>>(), searched.as_array().unwrap().iter().map(|t| t.as_str().unwrap()).collect::<Vec<_>>(), "{label}");
        }

        let ids = |v: &Value| v.as_array().unwrap().iter().map(|x| x.as_u64().unwrap()).collect::<Vec<u64>>();
        let pools: Vec<Vec<u64>> = case["pools"].as_array().unwrap().iter().map(ids).collect();
        assert_eq!(found.trace.hops.iter().map(|hop| hop.pool.iter().map(|&id| id as u64).collect::<Vec<_>>()).collect::<Vec<_>>(), pools, "{label}");

        let judged = case["judged"].as_array().unwrap();
        let ours: Vec<_> = found.trace.hops.iter().filter(|hop| !hop.scored.is_empty()).collect();
        assert_eq!(ours.len(), judged.len(), "{label}");
        for (hop, theirs) in ours.iter().zip(judged) {
            let theirs: Vec<(u64, f64)> = theirs.as_array().unwrap().iter().map(|x| (x[0].as_u64().unwrap(), x[1].as_f64().unwrap())).collect();
            assert_eq!(hop.scored.iter().map(|x| x.0 as u64).collect::<Vec<_>>(), theirs.iter().map(|x| x.0).collect::<Vec<_>>(), "{label}");
        }
        assert_eq!(shown, case["evidence"].as_array().unwrap().iter().map(ids).collect::<Vec<_>>(), "{label}");

        let last: Vec<(u64, f64)> = case["final"].as_array().unwrap().iter().map(|x| (x[0].as_u64().unwrap(), x[1].as_f64().unwrap())).collect();
        assert_eq!(found.passages.iter().map(|p| p.id as u64).collect::<Vec<_>>(), last.iter().map(|x| x.0).collect::<Vec<_>>(), "{label}");
        assert_eq!(found.trace.judgments, judged.iter().map(|round| round.as_array().unwrap().len()).sum::<usize>(), "{label}");
    }
}

#[test]
fn a_name_without_its_accents_finds_the_page_with_them() {
    let fixture = fixture();
    let index = index(&fixture);
    let case = fixture["searches"].as_array().unwrap().iter().find(|c| c["question"] == "What did Tomas O'Brien direct?").unwrap();
    assert!(case["words"].as_array().unwrap().iter().any(|w| w == "á"), "the reference mended the name");
    assert_eq!(index.repair_names("What did Tomas O'Brien direct?", &Default::default()), "What did tomás o'brien direct?");
}
