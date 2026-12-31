//! An embedding model as judge, for a machine that has one and no model that judges well.
//!
//! The score of a passage is how near its vector is to the vector of the question together with
//! what is already found. This is a ranking by meaning and not a judgment: it cannot say that
//! nothing is needed, and its numbers are not probabilities, only an order. It makes one short
//! request per passage the first time a passage is seen and none after, so it is fast where a chat
//! model asked about every passage is slow.

use super::Service;
use crate::index::Passage;
use crate::search::{Evidence, Judge};
use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// The instruction put before a question, in the form instruction-following embedding models
/// (Qwen3-Embedding, E5-instruct) are trained with. Passages get none.
pub const INSTRUCTION: &str = "Instruct: Given a question and the passages found so far, retrieve the passages that state a fact needed to answer the question\nQuery: ";

/// A judge backed by an embedding model behind the OpenAI-style `/embeddings` interface.
#[derive(Clone)]
pub struct Embedding {
    service: Service,
    url: String,
    model: String,
    key: String,
    /// Put before the question; empty for a model that takes no instruction.
    pub instruction: String,
    /// How many of the passages found so far are put after the question.
    pub evidence: usize,
    /// Passage vectors, by passage id, shared by copies of this judge. Right for one index only.
    vectors: Arc<Mutex<HashMap<u32, Arc<Vec<f32>>>>>,
}

/// How many texts one request holds, and how many characters of a text are sent.
const BATCH: usize = 32;
const LONGEST: usize = 6000;

fn cut(text: &str) -> &str {
    match text.char_indices().nth(LONGEST) {
        Some((at, _)) => &text[..at],
        None => text,
    }
}

fn unit(mut vector: Vec<f32>) -> Vec<f32> {
    let length = vector.iter().map(|x| x * x).sum::<f32>().sqrt();
    if length > 0.0 {
        vector.iter_mut().for_each(|x| *x /= length);
    }
    vector
}

impl Embedding {
    /// An embedding judge. `url` is the full address of the embeddings endpoint.
    pub fn new(service: Service, url: &str, model: &str, key: &str) -> Embedding {
        Embedding { service, url: url.to_string(), model: model.to_string(), key: key.to_string(), instruction: INSTRUCTION.to_string(), evidence: 3, vectors: Arc::default() }
    }

    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        let mut out = Vec::with_capacity(texts.len());
        for batch in texts.chunks(BATCH) {
            let body = json!({"model": self.model, "input": batch});
            let answer = self.service.post(&self.url, &self.key, &serde_json::to_string(&body)?)?;
            let mut rows: Vec<&Value> = answer["data"].as_array().context("the embedding model gave no vectors")?.iter().collect();
            anyhow::ensure!(rows.len() == batch.len(), "{} vectors for {} texts", rows.len(), batch.len());
            rows.sort_by_key(|row| row["index"].as_u64().unwrap_or(0));
            for row in rows {
                let vector: Vec<f32> = row["embedding"].as_array().context("a vector that is not a list")?.iter().map(|x| x.as_f64().unwrap_or(0.0) as f32).collect();
                out.push(unit(vector));
            }
        }
        Ok(out)
    }
}

impl Judge for Embedding {
    fn score(&mut self, question: &str, candidates: &[&Passage], evidence: &[Evidence]) -> Result<Vec<f64>> {
        let missing: Vec<&&Passage> = {
            let known = self.vectors.lock().unwrap();
            candidates.iter().filter(|p| !known.contains_key(&p.id)).collect()
        };
        if !missing.is_empty() {
            let texts: Vec<String> = missing.iter().map(|p| cut(&format!("{}\n{}", p.title, p.content)).to_string()).collect();
            let made = self.embed(&texts)?;
            let mut known = self.vectors.lock().unwrap();
            for (passage, vector) in missing.iter().zip(made) {
                known.insert(passage.id, Arc::new(vector));
            }
        }
        // The question, then the best of what is found: a passage reached through another is near
        // the two together and may be far from the question alone.
        let mut asked = format!("{}{question}", self.instruction);
        let mut found: Vec<&Evidence> = evidence.iter().collect();
        found.sort_by(|a, b| b.earlier.unwrap_or(1.0).total_cmp(&a.earlier.unwrap_or(1.0)));
        for known in found.iter().take(self.evidence) {
            asked.push_str(&format!("\nFound: {}. {}", known.passage.title, cut(&known.passage.content).chars().take(400).collect::<String>()));
        }
        let query = self.embed(&[asked])?.pop().context("no vector for the question")?;
        let known = self.vectors.lock().unwrap();
        Ok(candidates
            .iter()
            .map(|p| {
                let cosine: f32 = known[&p.id].iter().zip(&query).map(|(a, b)| a * b).sum();
                ((cosine as f64 + 1.0) / 2.0).clamp(0.0, 1.0)
            })
            .collect())
    }
}
