//! Compare this crate's words with the reference's, text by text.
//!
//!     cargo run --release -p memst-sag --example tokens -- <data dir> <reference dir> <dataset>
use std::io::{BufRead, BufReader};

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let (data, reference, name) = (&args[1], &args[2], &args[3]);
    let corpus: Vec<serde_json::Value> = serde_json::from_reader(std::fs::File::open(format!("{data}/{name}_corpus.json"))?)?;
    let samples: Vec<serde_json::Value> = serde_json::from_reader(std::fs::File::open(format!("{data}/{name}.json"))?)?;
    let mut texts: Vec<(&str, String)> = Vec::new();
    for row in &corpus {
        texts.push(("title", row["title"].as_str().unwrap().to_string()));
        texts.push(("text", row["text"].as_str().unwrap().to_string()));
    }
    for sample in &samples {
        texts.push(("question", sample["question"].as_str().unwrap().trim().to_string()));
    }
    let lines = BufReader::new(std::fs::File::open(format!("{reference}/{name}.tokens.jsonl"))?).lines();
    let (mut at, mut same, mut shown) = (0, 0, 0);
    for line in lines {
        let row: serde_json::Value = serde_json::from_str(&line?)?;
        for _ in 0..row.as_object().unwrap().len() {
            let (kind, text) = &texts[at];
            let expected = &row[*kind];
            let expected: Vec<&str> = expected.as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
            let got = memst_sag::token::tokenize(text);
            if got == expected {
                same += 1;
            } else if shown < 12 {
                shown += 1;
                let first = got.iter().zip(&expected).position(|(a, b)| a != b).unwrap_or(got.len().min(expected.len()));
                let from = first.saturating_sub(2);
                println!("differs ({kind}) at word {first}: ours {:?} | theirs {:?}", &got[from..(first + 4).min(got.len())], &expected[from..(first + 4).min(expected.len())]);
            }
            at += 1;
        }
    }
    println!("{name}: {same} of {at} texts give the same words ({:.3}%)", 100.0 * same as f64 / at as f64);
    Ok(())
}
